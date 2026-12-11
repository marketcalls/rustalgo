import { planTimeframe, type Bar, type BarsRequest, type DataFeed } from "openalgo-charts";
import { describe, expect, it } from "vitest";

import { buildChartFeed, canServeInterval, marketFor } from "./pipeline";
import { ist } from "./testUtil";

const sec = (ms: number) => ms / 1000;

function source(market: string, code: string) {
  const s = marketFor(market).sources.find((x) => x.interval === code);
  if (!s) throw new Error(code);
  return s;
}

describe("native sources", () => {
  it("anchor intraday buckets at the session open: 09:15 on NSE, 09:00 on MCX", () => {
    expect(source("NSE", "1m").bounds(sec(ist(2026, 12, 14, 10, 0, 30)))).toEqual({
      time: sec(ist(2026, 12, 14, 10, 0)),
      from: sec(ist(2026, 12, 14, 10, 0)),
      to: sec(ist(2026, 12, 14, 10, 1)),
    });
    expect(source("NSE", "15m").bounds(sec(ist(2026, 12, 14, 9, 29)))?.from).toBe(sec(ist(2026, 12, 14, 9, 15)));
    expect(source("MCX", "15m").bounds(sec(ist(2026, 12, 14, 9, 14)))?.from).toBe(sec(ist(2026, 12, 14, 9, 0)));
    expect(source("MCX", "1h").bounds(sec(ist(2026, 12, 14, 9, 59)))?.from).toBe(sec(ist(2026, 12, 14, 9, 0)));
  });

  it("run NSE hours 09:15 to 10:15 and clip the last at 15:30", () => {
    const h = source("NSE", "1h");
    expect(h.bounds(sec(ist(2026, 12, 14, 9, 30)))).toEqual({
      time: sec(ist(2026, 12, 14, 9, 15)),
      from: sec(ist(2026, 12, 14, 9, 15)),
      to: sec(ist(2026, 12, 14, 10, 15)),
    });
    expect(h.bounds(sec(ist(2026, 12, 14, 15, 20)))).toEqual({
      time: sec(ist(2026, 12, 14, 15, 15)),
      from: sec(ist(2026, 12, 14, 15, 15)),
      to: sec(ist(2026, 12, 14, 15, 30)),
    });
  });

  it("make 1d the IST calendar day", () => {
    expect(source("NSE", "1d").bounds(sec(ist(2026, 12, 14, 15, 0)))).toEqual({
      time: sec(ist(2026, 12, 14)),
      from: sec(ist(2026, 12, 14)),
      to: sec(ist(2026, 12, 15)),
    });
  });

  it("declare the widest range one get_chart_bars call takes", () => {
    expect(source("NSE", "1m").maxSpanSeconds).toBe(600 * 86_400 - 1);
    // The day source is capped at 15 years (3 Kite requests) so a 1w or 1MO page stays small.
    expect(source("NSE", "1d").maxSpanSeconds).toBe(15 * 365 * 86_400);
  });
});

describe("planTimeframe over the Kite market", () => {
  const plan = (interval: string, exchange = "NSE") =>
    planTimeframe({ symbol: "X", exchange, interval, from: sec(ist(2026, 12, 14, 9, 15)) }, marketFor(exchange));

  it("serves native codes natively", () => {
    for (const code of ["1m", "3m", "5m", "10m", "15m", "30m", "1h", "1d"]) {
      const p = plan(code);
      expect(p.native).toBe(true);
      expect(p.source.interval).toBe(code);
    }
  });

  it("derives the others from the coarsest whole source", () => {
    const picked = ["2m", "4m", "45m", "2h", "3h", "4h", "1w", "1MO"].map((code) => [code, plan(code).source.interval, plan(code).native]);
    expect(picked).toEqual([
      ["2m", "1m", false],
      ["4m", "1m", false],
      ["45m", "15m", false],
      ["2h", "1h", false],
      ["3h", "1h", false],
      ["4h", "1h", false],
      ["1w", "1d", false],
      ["1MO", "1d", false],
    ]);
    expect(plan("4h", "MCX").source.interval).toBe("1h");
  });

  it("can serve minute, hour, day, week and month codes but not seconds or ticks", () => {
    for (const code of ["1m", "2m", "7m", "45m", "90m", "2h", "1d", "D", "2D", "W", "1w", "1MO", "3MO"]) expect(canServeInterval(code)).toBe(true);
    for (const code of ["30s", "5s", "T500", "V10K", "1Q", "nonsense"]) expect(canServeInterval(code)).toBe(false);
    // The dialog writes months as "3M"; served, it would draw 3-minute bars.
    for (const code of ["3M", "M"]) expect(canServeInterval(code)).toBe(false);
  });
});

/** A raw feed that serves generated native bars over [from, to). */
function fakeRaw(make: (req: BarsRequest) => Bar[]): DataFeed & { requests: BarsRequest[] } {
  const requests: BarsRequest[] = [];
  return {
    requests,
    async getBars(req) {
      requests.push(req);
      return make(req).filter((b) => (req.from === undefined || b.time >= req.from) && (req.to === undefined || b.time < req.to));
    },
  };
}

describe("withTimeframes over the Kite sources", () => {
  it("builds 45m bars from 15m bars on NSE", async () => {
    const day = ist(2026, 12, 14);
    const raw = fakeRaw((req) => {
      expect(req.interval).toBe("15m");
      const bars: Bar[] = [];
      for (let i = 0; i < 25; i++) {
        const t = sec(day) + 9 * 3600 + 15 * 60 + i * 900;
        bars.push({ time: t, open: 100 + i, high: 101 + i, low: 99 + i, close: 100.5 + i, volume: 10 });
      }
      return bars;
    });
    const feed = buildChartFeed(raw);
    const bars = await feed.getBars({ symbol: "X", exchange: "NSE", interval: "45m", from: sec(ist(2026, 12, 14, 9, 15)), to: sec(ist(2026, 12, 14, 15, 30)) });
    expect(bars.map((b) => b.time)).toEqual(
      [[9, 15], [10, 0], [10, 45], [11, 30], [12, 15], [13, 0], [13, 45], [14, 30], [15, 15]].map(([h, m]) => sec(ist(2026, 12, 14, h, m))),
    );
    expect(bars[0]).toMatchObject({ open: 100, high: 103, low: 99, close: 102.5, volume: 30 });
    expect(bars[8]).toMatchObject({ open: 124, close: 124.5, volume: 10 });
    feed.destroy();
  });

  it("builds weeks from Monday 00:00 IST out of day bars", async () => {
    const days = [7, 8, 9, 10, 11, 14, 15];
    const raw = fakeRaw((req) => {
      expect(req.interval).toBe("1d");
      return days.map((d, i) => ({ time: sec(ist(2026, 12, d)), open: 10 + i, high: 12 + i, low: 9 + i, close: 11 + i, volume: 1 }));
    });
    const feed = buildChartFeed(raw);
    const bars = await feed.getBars({ symbol: "X", exchange: "NSE", interval: "1w", from: sec(ist(2026, 12, 7)), to: sec(ist(2026, 12, 19)) });
    // Monday 14 December 00:00 IST is Sunday 13 December 18:30 UTC, and it opens the second week.
    expect(sec(ist(2026, 12, 14))).toBe(Date.UTC(2026, 11, 13, 18, 30) / 1000);
    expect(bars.map((b) => b.time)).toEqual([sec(ist(2026, 12, 7)), sec(ist(2026, 12, 14))]);
    expect(bars[0]).toMatchObject({ open: 10, high: 16, low: 9, close: 15, volume: 5 });
    expect(bars[1]).toMatchObject({ open: 15, close: 17, volume: 2 });
    feed.destroy();
  });

  it("refuses an interval Kite data cannot build with a plain sentence", async () => {
    const feed = buildChartFeed(fakeRaw(() => []));
    await expect(feed.getBars({ symbol: "X", exchange: "NSE", interval: "30s", from: 0, to: 60 })).rejects.toThrow(/cannot be built from Kite data/);
    feed.destroy();
  });
});
