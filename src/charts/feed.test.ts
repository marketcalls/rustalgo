import { describe, expect, it, vi } from "vitest";

import { HistoryGate, INSTRUMENTS_SENTENCE, LOGIN_SENTENCE, RustAlgoFeed, type FeedApi, type LiveRegistry } from "./feed";
import { DAY_MS, UNKNOWN_INTERVAL_SENTENCE } from "./intervals";
import { ist } from "./testUtil";
import type { AppError, ChartBars, ChartBarsArgs, SymbolRow } from "@/lib/types";

const NOW = ist(2026, 12, 14, 11, 0); // a Monday, in the NSE session

function makeFeed(opts: { history?: (a: ChartBarsArgs) => Promise<ChartBars>; rows?: SymbolRow[]; searchError?: AppError } = {}) {
  const calls: ChartBarsArgs[] = [];
  const history =
    opts.history ??
    (async (a: ChartBarsArgs): Promise<ChartBars> => ({
      candles: [
        { t: a.toMs - 120_000, oPaise: 10000, hPaise: 10100, lPaise: 9900, cPaise: 10050, v: 7 },
        { t: a.toMs - 60_000, oPaise: 10050, hPaise: 10200, lPaise: 10000, cPaise: 10150, v: 9 },
      ].filter((c) => c.t >= a.fromMs),
      fromMs: a.fromMs,
      toMs: a.toMs,
      requests: 1,
    }));
  const api: FeedApi = {
    getChartBars: (a) => {
      calls.push(a);
      return history(a);
    },
    mdSubscribe: vi.fn(async () => []),
    mdUnsubscribe: vi.fn(async () => []),
    searchSymbols: vi.fn(async () => {
      if (opts.searchError) throw opts.searchError;
      return opts.rows ?? [];
    }),
  };
  const unregister = vi.fn();
  const hub: LiveRegistry = { register: vi.fn(() => unregister) };
  const permission: boolean[] = [];
  const gate = new HistoryGate(api.getChartBars, (m: boolean) => permission.push(m));
  const feed = new RustAlgoFeed("main", "p1", { api, history: gate, hub, now: () => NOW });
  return { feed, api, hub, calls, permission, unregister, gate };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("RustAlgoFeed history", () => {
  it("widens a small widget window to trading sessions and converts paise to rupees", async () => {
    const { feed, calls } = makeFeed();
    const bars = await feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "1m", from: NOW / 1000 - 30_000, to: NOW / 1000 });
    expect(calls).toHaveLength(1);
    expect(calls[0]).toMatchObject({ symbol: "RELIANCE", exchange: "NSE", interval: "minute", toMs: NOW });
    expect(calls[0].fromMs).toBe(NOW - 7 * DAY_MS);
    expect(bars[bars.length - 1]).toEqual({ time: (NOW - 60_000) / 1000, open: 100.5, high: 102, low: 100, close: 101.5, volume: 9 });
  });

  it("keeps a tail repair narrow", async () => {
    const { feed, calls } = makeFeed();
    await feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "1m", from: NOW / 1000 - 180, to: NOW / 1000, noCache: true });
    expect(calls[0].fromMs).toBe(NOW - 180_000);
  });

  it("leaves volume out for index exchanges", async () => {
    const { feed } = makeFeed();
    const bars = await feed.getBars({ symbol: "NIFTY", exchange: "NSE_INDEX", interval: "5m" });
    expect(bars.length).toBeGreaterThan(0);
    expect(bars.every((b) => b.volume === undefined)).toBe(true);
  });

  it("pages back with nextBefore at the window start and hasMore unknown", async () => {
    const { feed, calls } = makeFeed();
    const before = NOW / 1000 - 3 * 86_400;
    const page = await feed.getBarsPage({ symbol: "RELIANCE", exchange: "NSE", interval: "1m", before, countBack: 500 });
    expect(page.hasMore).toBeUndefined();
    expect(calls[0].toMs).toBe(before * 1000 - 1000);
    expect(page.nextBefore).toBe(calls[0].fromMs / 1000);
    expect(Number.isInteger(page.nextBefore)).toBe(true);
    expect(page.nextBefore).toBeLessThan(before);
    expect(page.bars.every((b) => b.time < before)).toBe(true);
  });

  it("pages over the whole source range withTimeframes names", async () => {
    const { feed, calls } = makeFeed();
    const before = NOW / 1000;
    const from = before - 30 * 86_400;
    const page = await feed.getBarsPage({ symbol: "RELIANCE", exchange: "NSE", interval: "1m", from, to: before, before, countBack: 5000 });
    expect(calls[0].fromMs).toBe(from * 1000);
    expect(page.nextBefore).toBe(from);
  });

  it("resolves an empty list without the historical data permission and asks Kite no more", async () => {
    const err: AppError = { kind: "kite", message: "Historical data is not enabled for this Kite Connect app.", detail: "PermissionException: no" };
    const { feed, permission, calls, gate } = makeFeed({ history: async () => Promise.reject(err) });
    await expect(feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "5m" })).resolves.toEqual([]);
    await expect(
      feed.getBarsPage({ symbol: "RELIANCE", exchange: "NSE", interval: "5m", before: NOW / 1000, countBack: 100 }),
    ).resolves.toEqual({ bars: [], hasMore: false });
    await feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "1m", from: NOW / 1000 - 180, to: NOW / 1000 });
    expect(calls).toHaveLength(1);
    expect(permission).toEqual([true]);
    expect(gate.permissionMissing).toBe(true);
    gate.reset();
    await feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "5m" });
    expect(calls).toHaveLength(2);
  });

  it("shares one get_chart_bars call between identical requests in flight", async () => {
    let release: (v: ChartBars) => void = () => {};
    const { feed, calls } = makeFeed({ history: () => new Promise((r) => (release = r)) });
    const req = { symbol: "RELIANCE", exchange: "NSE", interval: "5m", from: NOW / 1000 - 600, to: NOW / 1000 };
    const a = feed.getBars(req);
    const b = feed.getBars(req);
    await flush();
    expect(calls).toHaveLength(1);
    release({ candles: [{ t: NOW - 300_000, oPaise: 100, hPaise: 100, lPaise: 100, cPaise: 100, v: 1 }], fromMs: 0, toMs: NOW, requests: 1 });
    expect(await a).toEqual(await b);
  });

  it("rejects with the login sentence when logged out", async () => {
    const { feed } = makeFeed({ history: async () => Promise.reject({ kind: "notLoggedIn", message: "Not logged in." }) });
    await expect(feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "5m" })).rejects.toThrow(LOGIN_SENTENCE);
  });

  it("serves only native Kite intervals", async () => {
    const { feed, calls } = makeFeed();
    await expect(feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "2h" })).rejects.toThrow(UNKNOWN_INTERVAL_SENTENCE);
    expect(calls).toHaveLength(0);
  });

  it("rejects with the abort reason and drops the late reply", async () => {
    let release: (v: ChartBars) => void = () => {};
    const { feed } = makeFeed({ history: () => new Promise((r) => (release = r)) });
    const ctrl = new AbortController();
    const p = feed.getBars({ symbol: "RELIANCE", exchange: "NSE", interval: "5m", signal: ctrl.signal });
    const reason = new Error("gone");
    ctrl.abort(reason);
    await expect(p).rejects.toBe(reason);
    release({ candles: [], fromMs: 0, toMs: NOW, requests: 1 });
  });
});

describe("RustAlgoFeed live", () => {
  it("counts references: a new stream before the old one is released subscribes once and never unsubscribes", async () => {
    const { feed, api, hub } = makeFeed();
    const req = { symbol: "CRUDEOIL18DEC26FUT", exchange: "MCX", interval: "5m" };
    const stopOld = feed.subscribeBars(req, () => {});
    const stopNew = feed.subscribeBars(req, () => {});
    stopOld();
    await flush();
    expect(api.mdSubscribe).toHaveBeenCalledTimes(1);
    expect(api.mdSubscribe).toHaveBeenCalledWith([{ symbol: "CRUDEOIL18DEC26FUT", exchange: "MCX" }], "full", {
      chartView: { window: "main", pane: "p1" },
    });
    expect(api.mdUnsubscribe).not.toHaveBeenCalled();
    expect(hub.register).toHaveBeenCalledTimes(2);
    stopNew();
    stopNew();
    await flush();
    expect(api.mdUnsubscribe).toHaveBeenCalledTimes(1);
  });
});

describe("RustAlgoFeed symbol search", () => {
  const row = (p: Partial<SymbolRow>): SymbolRow => ({
    symbol: "X",
    exchange: "NSE",
    brsymbol: "X",
    brexchange: "NSE",
    token: 1,
    lotSize: 1,
    instrumentType: "EQ",
    tradable: true,
    ...p,
  });

  it("maps rows to matches with asset classes and names", async () => {
    const { feed, api } = makeFeed({
      rows: [
        row({ symbol: "NIFTY", exchange: "NSE_INDEX", name: "NIFTY 50", instrumentType: "INDEX" }),
        row({ symbol: "RELIANCE", name: "RELIANCE INDUSTRIES" }),
        row({ symbol: "CRUDEOIL18DEC26FUT", exchange: "MCX", name: "CRUDEOIL", expiry: "2026-12-18", instrumentType: "FUT" }),
        row({ symbol: "NIFTY29DEC2626000CE", exchange: "NFO", name: "NIFTY", expiry: "2026-12-29", strikeText: "26000", instrumentType: "CE" }),
      ],
    });
    const matches = await feed.searchSymbols({ query: "  nif " });
    expect(api.searchSymbols).toHaveBeenCalledWith("nif", undefined, 50);
    expect(matches).toEqual([
      { symbol: "NIFTY", exchange: "NSE_INDEX", assetClass: "Index", name: "NIFTY 50" },
      { symbol: "RELIANCE", exchange: "NSE", assetClass: "Equity", name: "RELIANCE INDUSTRIES" },
      { symbol: "CRUDEOIL18DEC26FUT", exchange: "MCX", assetClass: "Futures", name: "CRUDEOIL 18 DEC 2026" },
      { symbol: "NIFTY29DEC2626000CE", exchange: "NFO", assetClass: "Options", name: "NIFTY 29 DEC 2026 26000 CE" },
    ]);
  });

  it("says the master contract is missing when the index is not ready", async () => {
    const { feed } = makeFeed({ searchError: { kind: "instrumentsNotReady", message: "x" } });
    await expect(feed.searchSymbols({ query: "nifty" })).rejects.toThrow(INSTRUMENTS_SENTENCE);
  });
});
