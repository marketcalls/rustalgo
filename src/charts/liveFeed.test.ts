import type { Bar, LiveBarMeta } from "openalgo-charts";
import { afterEach, describe, expect, it, vi } from "vitest";

import { LiveHub, LiveStream } from "./liveHub";
import { ist, tick } from "./testUtil";
import { emitTickBatch } from "@/lib/tickBus";
import type { NativeIntervalCode, TickView } from "@/lib/types";
import { EMPTY_MD, EMPTY_SESSION, useApp } from "@/stores/app";

const sec = (ms: number) => ms / 1000;
const paise = (rupees: number) => Math.round(rupees * 100);

function stream(code: NativeIntervalCode, exchange: string, seed?: Bar) {
  const out: { bar: Bar; meta?: LiveBarMeta }[] = [];
  const onResync = vi.fn();
  const s = new LiveStream(code, exchange, (bar, meta) => out.push({ bar, meta }), { ...(seed ? { seedFrom: seed } : {}), onResync });
  const feed = (p: Partial<TickView> & { t: number; ltp: number }) => {
    const { ltp, ...rest } = p;
    s.onTick(tick({ exchange, ltpPaise: paise(ltp), ...rest }));
  };
  return { s, out, feed, onResync, last: () => out[out.length - 1] };
}

describe("live candles through CandleBuilder", () => {
  it("continues a seeded bar in the same bucket", () => {
    const seed: Bar = { time: sec(ist(2026, 12, 14, 10, 0)), open: 100, high: 101, low: 99, close: 100.5, volume: 100 };
    const { feed, last } = stream("5m", "NSE", seed);
    feed({ t: ist(2026, 12, 14, 10, 2), ltp: 102, volume: 5000 });
    expect(last().bar).toEqual({ time: seed.time, open: 100, high: 102, low: 99, close: 102, volume: 100 });
    expect(last().meta?.provisional).toBe(false);
    feed({ t: ist(2026, 12, 14, 10, 3), ltp: 98, volume: 5050 });
    expect(last().bar).toMatchObject({ low: 98, close: 98, volume: 150 });
  });

  it("marks the first bar of a newer bucket provisional, and the next rollover not", () => {
    const seed: Bar = { time: sec(ist(2026, 12, 14, 10, 0)), open: 100, high: 101, low: 99, close: 100.5, volume: 100 };
    const { feed, last } = stream("5m", "NSE", seed);
    feed({ t: ist(2026, 12, 14, 10, 7), ltp: 103, volume: 6000 });
    expect(last().bar.time).toBe(sec(ist(2026, 12, 14, 10, 5)));
    expect(last().meta?.provisional).toBe(true);
    feed({ t: ist(2026, 12, 14, 10, 11), ltp: 104, volume: 6100 });
    expect(last().bar.time).toBe(sec(ist(2026, 12, 14, 10, 10)));
    expect(last().meta?.provisional).toBe(false);
  });

  it("rolls over at 09:15 plus n intervals on NSE and 09:00 plus n intervals on MCX", () => {
    const nse = stream("15m", "NSE");
    nse.feed({ t: ist(2026, 12, 14, 9, 29, 59), ltp: 10 });
    expect(nse.last().bar.time).toBe(sec(ist(2026, 12, 14, 9, 15)));
    nse.feed({ t: ist(2026, 12, 14, 9, 30), ltp: 10 });
    expect(nse.last().bar.time).toBe(sec(ist(2026, 12, 14, 9, 30)));
    const hour = stream("1h", "NSE");
    hour.feed({ t: ist(2026, 12, 14, 15, 20), ltp: 10 });
    expect(hour.last().bar.time).toBe(sec(ist(2026, 12, 14, 15, 15)));
    const mcx = stream("15m", "MCX");
    mcx.feed({ t: ist(2026, 12, 14, 9, 14, 59), ltp: 10 });
    expect(mcx.last().bar.time).toBe(sec(ist(2026, 12, 14, 9, 0)));
    mcx.feed({ t: ist(2026, 12, 14, 9, 15), ltp: 10 });
    expect(mcx.last().bar.time).toBe(sec(ist(2026, 12, 14, 9, 15)));
    const day = stream("1d", "MCX");
    day.feed({ t: ist(2026, 12, 14, 23, 20), ltp: 10 });
    expect(day.last().bar.time).toBe(sec(ist(2026, 12, 14)));
  });

  it("takes bar volume from the cumulative day volume, restarting on a new IST day", () => {
    const { feed, last } = stream("1m", "NSE");
    feed({ t: ist(2026, 12, 14, 14, 0, 10), ltp: 10, volume: 1000 });
    expect(last().bar.volume).toBe(0);
    feed({ t: ist(2026, 12, 14, 14, 0, 40), ltp: 10, volume: 1100 });
    expect(last().bar.volume).toBe(100);
    feed({ t: ist(2026, 12, 14, 14, 1, 5), ltp: 10, volume: 1130 });
    expect(last().bar.volume).toBe(30);
    feed({ t: ist(2026, 12, 15, 9, 15, 2), ltp: 11, volume: 50 });
    expect(last().bar).toMatchObject({ time: sec(ist(2026, 12, 15, 9, 15)), volume: 50 });
  });

  it("measures a new stream's first tick from the hub's day-volume baseline", () => {
    // The loading controller seeds a new stream without cumDayVolumeSoFar
    // after every refresh; the hub's last total stands in for it.
    const seed: Bar = { time: sec(ist(2026, 12, 14, 10, 0)), open: 100, high: 101, low: 99, close: 100.5, volume: 100 };
    const out: Bar[] = [];
    const s = new LiveStream("5m", "NSE", (bar) => out.push(bar), { seedFrom: seed }, { cumDayVolume: 5000 });
    s.onTick(tick({ exchange: "NSE", ltpPaise: paise(101), volume: 5040, t: ist(2026, 12, 14, 10, 1) }));
    expect(out[out.length - 1].volume).toBe(140);
    s.onTick(tick({ exchange: "NSE", ltpPaise: paise(101), volume: 5100, t: ist(2026, 12, 14, 10, 2) }));
    expect(out[out.length - 1].volume).toBe(200);
  });

  it("widens the bar with the batch high and low without adding volume", () => {
    const { feed, last } = stream("1m", "NSE");
    feed({ t: ist(2026, 12, 14, 10, 0, 1), ltp: 100, volume: 500 });
    feed({ t: ist(2026, 12, 14, 10, 0, 30), ltp: 101, volume: 520, windowHighPaise: paise(104), windowLowPaise: paise(97) });
    expect(last().bar).toMatchObject({ open: 100, high: 104, low: 97, close: 101, volume: 20 });
  });

  it("drops late ticks and ticks outside the regular session", () => {
    const { feed, out } = stream("5m", "NSE");
    feed({ t: ist(2026, 12, 14, 10, 6), ltp: 100 });
    const n = out.length;
    feed({ t: ist(2026, 12, 14, 10, 3), ltp: 90 });
    feed({ t: ist(2026, 12, 14, 15, 35), ltp: 95 });
    feed({ t: ist(2026, 12, 14, 9, 5), ltp: 95 });
    expect(out).toHaveLength(n);
    feed({ t: ist(2026, 12, 14, 10, 7), ltp: 0 });
    expect(out).toHaveLength(n);
  });

  it("uses the exchange time when there is no last trade time, and carries no volume for indices", () => {
    const { s, out } = stream("1m", "NSE_INDEX");
    s.onTick(tick({ exchange: "NSE_INDEX", ltpPaise: 2_600_000, t: 0, lastTradeTimeMs: undefined, exchangeTimeMs: ist(2026, 12, 14, 11, 0, 5), volume: 10 }));
    expect(out[0].bar.time).toBe(sec(ist(2026, 12, 14, 11, 0)));
    expect(out[0].bar.volume).toBeUndefined();
  });
});

describe("live hub", () => {
  afterEach(() => {
    useApp.setState({ md: EMPTY_MD, session: EMPTY_SESSION });
  });

  it("fans md:ticks out to the streams of the ticked instrument only", () => {
    const hub = new LiveHub();
    const a = { onTick: vi.fn(), resync: vi.fn() };
    const b = { onTick: vi.fn(), resync: vi.fn() };
    const stopA = hub.register({ symbol: "RELIANCE", exchange: "NSE" }, a);
    hub.register({ symbol: "INFY", exchange: "NSE" }, b);
    emitTickBatch([tick({ symbol: "RELIANCE", exchange: "NSE", ltpPaise: 100, t: ist(2026, 12, 14, 10, 0) })]);
    expect(a.onTick).toHaveBeenCalledTimes(1);
    expect(b.onTick).not.toHaveBeenCalled();
    stopA();
    emitTickBatch([tick({ symbol: "RELIANCE", exchange: "NSE", ltpPaise: 100, t: ist(2026, 12, 14, 10, 1) })]);
    expect(a.onTick).toHaveBeenCalledTimes(1);
    hub.destroy();
  });

  it("keeps the last day volume of instruments with streams, and keeps tick-built bars", () => {
    const hub = new LiveHub();
    const item = { symbol: "RELIANCE", exchange: "NSE" };
    const stop = hub.register(item, { onTick: vi.fn(), resync: vi.fn() });
    emitTickBatch([tick({ ...item, ltpPaise: 100, volume: 777, t: ist(2026, 12, 14, 10, 0) })]);
    expect(hub.lastCumVolume(item)).toBe(777);
    hub.record(item, "1m", { time: 60, open: 1, high: 1, low: 1, close: 1 });
    hub.record(item, "1m", { time: 120, open: 1, high: 2, low: 1, close: 2 });
    hub.record(item, "1m", { time: 120, open: 1, high: 3, low: 1, close: 3 });
    expect(hub.recentBars(item, "1m", 100, 200)).toEqual([{ time: 120, open: 1, high: 3, low: 1, close: 3 }]);
    stop();
    expect(hub.lastCumVolume(item)).toBeUndefined();
    hub.destroy();
  });

  it("calls onResync once per live subscription when md:status returns to live after a drop", () => {
    useApp.setState({ session: { ...EMPTY_SESSION, state: "active", generation: 1 }, md: { ...EMPTY_MD, state: "live" } });
    const hub = new LiveHub();
    const one = stream("5m", "NSE");
    const two = stream("1h", "NSE");
    hub.register({ symbol: "RELIANCE", exchange: "NSE" }, one.s);
    hub.register({ symbol: "RELIANCE", exchange: "NSE" }, two.s);
    useApp.setState({ md: { ...EMPTY_MD, state: "backoff" } });
    expect(one.onResync).not.toHaveBeenCalled();
    useApp.setState({ md: { ...EMPTY_MD, state: "connecting" } });
    useApp.setState({ md: { ...EMPTY_MD, state: "live" } });
    expect(one.onResync).toHaveBeenCalledTimes(1);
    expect(two.onResync).toHaveBeenCalledTimes(1);
    // The first connection after a login is not a reconnect.
    useApp.setState({ md: { ...EMPTY_MD, state: "idle" } });
    useApp.setState({ md: { ...EMPTY_MD, state: "live" } });
    expect(one.onResync).toHaveBeenCalledTimes(1);
    hub.destroy();
  });

  it("reseeds on resync so the bucket opened after the gap is provisional", () => {
    const { s, feed, last } = stream("1m", "NSE");
    feed({ t: ist(2026, 12, 14, 10, 0, 5), ltp: 100 });
    feed({ t: ist(2026, 12, 14, 10, 1, 5), ltp: 101 });
    expect(last().meta?.provisional).toBe(false);
    s.resync();
    feed({ t: ist(2026, 12, 14, 10, 9, 5), ltp: 102 });
    expect(last().meta?.provisional).toBe(true);
  });
});
