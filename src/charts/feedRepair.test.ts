// The loading controller over the full section 3.0 stack: repairs while
// history is refused (spec 3.8), the full reload after it comes back, narrow
// derived repairs and out-of-session candles.

import { DataLoadingController, type BarsRequest } from "openalgo-charts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { HistoryGate, RustAlgoFeed, paneSource, type FeedApi } from "./feed";
import { LiveHub } from "./liveHub";
import { buildChartFeed, createBarCache } from "./pipeline";
import { reloadHistory } from "./reload";
import { ist, tick } from "./testUtil";
import { emitTickBatch } from "@/lib/tickBus";
import type { AppError, Candle, ChartBars, ChartBarsArgs } from "@/lib/types";

const START = ist(2026, 12, 14, 10, 0, 30); // a Monday, in the NSE session
const PERMISSION: AppError = {
  kind: "kite",
  message: "Historical data is not enabled for this Kite Connect app.",
  detail: "PermissionException: no",
};

function minuteCandles(a: ChartBarsArgs): Candle[] {
  const out: Candle[] = [];
  const step = 60_000;
  for (let t = Math.ceil(a.fromMs / step) * step; t <= a.toMs; t += step) {
    out.push({ t, oPaise: 10000, hPaise: 10100, lPaise: 9900, cPaise: 10050, v: 5 });
  }
  return out;
}

function stack(history: (a: ChartBarsArgs) => Promise<ChartBars>) {
  const calls: ChartBarsArgs[] = [];
  const api: FeedApi = {
    getChartBars: (a) => {
      calls.push(a);
      return history(a);
    },
    mdSubscribe: vi.fn(async () => []),
    mdUnsubscribe: vi.fn(async () => []),
    searchSymbols: vi.fn(async () => []),
  };
  const gate = new HistoryGate(api.getChartBars);
  const hub = new LiveHub();
  const historyFeed = new RustAlgoFeed("test", "history", { api, history: gate, hub });
  const cache = createBarCache(historyFeed);
  const live = new RustAlgoFeed("test", "p1", { api, history: gate, hub, tickFallback: true });
  const feed = buildChartFeed(paneSource(live, cache, gate));
  const controller = new DataLoadingController(feed, {
    timeoutMs: 60_000,
    pollIntervalMs: 0,
    maxBars: 50_000,
    refreshOnBarClose: true,
    refreshOnGap: true,
    refreshWindowBars: 3,
  });
  const destroy = () => {
    controller.destroy();
    feed.destroy();
    hub.destroy();
  };
  return { calls, gate, controller, destroy };
}

function sendTick(atMs: number, ltpPaise: number, volume: number) {
  emitTickBatch([tick({ symbol: "RELIANCE", exchange: "NSE", ltpPaise, volume, t: atMs })]);
}

describe("history refused (spec 3.8)", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    vi.setSystemTime(START);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("stays ready on tick-built bars through bar-close repairs", async () => {
    const s = stack(async () => Promise.reject(PERMISSION));
    const now = Math.floor(START / 1000);
    const req: BarsRequest = { symbol: "RELIANCE", exchange: "NSE", interval: "1m", from: now - 500 * 60, to: now };
    await s.controller.load(req);
    expect(s.gate.permissionMissing).toBe(true);

    sendTick(START + 1_000, 10000, 1000);
    sendTick(START + 20_000, 10100, 1100);
    await vi.advanceTimersByTimeAsync(3_000);
    // The minute closes: the next tick opens 10:01 and schedules the repair.
    vi.setSystemTime(START + 40_000);
    sendTick(START + 40_000, 10200, 1300);
    await vi.advanceTimersByTimeAsync(20_000);
    sendTick(START + 61_000, 10150, 1400);
    await vi.advanceTimersByTimeAsync(20_000);

    const state = s.controller.getState();
    expect(state.status).toBe("ready");
    expect(state.error).toBeUndefined();
    expect(s.controller.bars().length).toBeGreaterThanOrEqual(2);
    expect(s.calls).toHaveLength(1);
    s.destroy();
  });

  it("reloads the whole window, not a tail, once history is permitted again", async () => {
    let refused = true;
    const s = stack(async (a) =>
      refused ? Promise.reject(PERMISSION) : { candles: minuteCandles(a), fromMs: a.fromMs, toMs: a.toMs, requests: 1 },
    );
    const now = Math.floor(START / 1000);
    const req: BarsRequest = { symbol: "RELIANCE", exchange: "NSE", interval: "1m", from: now - 500 * 60, to: now };
    await s.controller.load(req);
    sendTick(START + 1_000, 10000, 1000);
    await vi.advanceTimersByTimeAsync(1_000);

    refused = false;
    s.gate.reset();
    const widget = {
      isDestroyed: false,
      dataController: s.controller,
      reload: vi.fn(async () => {}),
      symbol: () => "RELIANCE",
      exchange: () => "NSE",
      interval: () => "1m",
    };
    await reloadHistory(widget as unknown as Parameters<typeof reloadHistory>[0], now);
    expect(widget.reload).not.toHaveBeenCalled();
    const last = s.calls[s.calls.length - 1];
    // A full load reaches back about 500 bars of sessions, far past a 3-bar tail.
    expect(last.toMs - last.fromMs).toBeGreaterThan(400 * 60_000);
    expect(s.controller.getState().status).toBe("ready");
    s.destroy();
  });
});

/** A history-only raw feed under withTimeframes, and the get_chart_bars calls it made. */
function derived(history: (a: ChartBarsArgs) => Candle[]) {
  const calls: ChartBarsArgs[] = [];
  const load = async (a: ChartBarsArgs): Promise<ChartBars> => {
    calls.push(a);
    return { candles: history(a), fromMs: a.fromMs, toMs: a.toMs, requests: 1 };
  };
  const api: FeedApi = { getChartBars: load, mdSubscribe: vi.fn(), mdUnsubscribe: vi.fn(), searchSymbols: vi.fn() };
  const raw = new RustAlgoFeed("t", "p", { api, history: new HistoryGate(load), hub: { register: () => () => {} } });
  return { feed: buildChartFeed(raw), raw, calls };
}

describe("derived intervals over Kite candles", () => {
  const NOW = ist(2026, 12, 14, 11, 0);
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(NOW);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("drops a Saturday session candle instead of failing a 2h load", async () => {
    const saturday = ist(2026, 12, 12, 10, 15);
    const monday = ist(2026, 12, 14, 9, 15);
    const { feed } = derived((a) =>
      [saturday, monday]
        .filter((t) => t >= a.fromMs && t <= a.toMs)
        .map((t) => ({ t, oPaise: 100, hPaise: 100, lPaise: 100, cPaise: 100, v: 1 })),
    );
    const bars = await feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "2h", from: NOW / 1000 - 7 * 86_400, to: NOW / 1000 });
    expect(bars.map((b) => b.time)).toEqual([monday / 1000]);
    feed.destroy();
  });

  it("asks Kite for about the repair range of a 2m tail repair, not a page of minutes", async () => {
    const { feed, calls } = derived(minuteCandles);
    const now = NOW / 1000;
    await feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "2m", from: now - 360, to: now, noCache: true });
    expect(calls.length).toBeGreaterThan(0);
    for (const c of calls) expect(c.toMs - c.fromMs).toBeLessThanOrEqual(10 * 60_000);
    feed.destroy();
  });

  it("ends a 1d scroll back at an empty year (before the listing)", async () => {
    const { raw } = derived(() => []);
    const page = await raw.getBarsPage({ symbol: "RELIANCE", exchange: "NSE", interval: "1d", before: NOW / 1000 - 3650 * 86_400, countBack: 500 });
    expect(page.bars).toEqual([]);
    expect(page.hasMore).toBe(false);
  });
});

describe("paneSource", () => {
  it("sends a narrow noCache repair past the bar cache and a load through it", async () => {
    const raw = { getBars: vi.fn(async () => []), getBarsPage: vi.fn(), subscribeBars: vi.fn(), searchSymbols: vi.fn() };
    const cache = { getBars: vi.fn(async () => []), getCachedBars: vi.fn() };
    const gate = new HistoryGate(vi.fn());
    const src = paneSource(raw as unknown as RustAlgoFeed, cache as unknown as Parameters<typeof paneSource>[1], gate);
    const now = Math.floor(ist(2026, 12, 14, 11, 0) / 1000);
    await src.getBars({ symbol: "X", exchange: "NSE", interval: "1m", from: now - 180, to: now, noCache: true });
    expect(raw.getBars).toHaveBeenCalledTimes(1);
    expect(cache.getBars).not.toHaveBeenCalled();
    await src.getBars({ symbol: "X", exchange: "NSE", interval: "1m", from: now - 500 * 60, to: now, noCache: true });
    expect(cache.getBars).toHaveBeenCalledTimes(1);
  });
});
