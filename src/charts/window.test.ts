import { describe, expect, it } from "vitest";

import { DAY_MS, kiteIntervalFor, maxRangeMs } from "./intervals";
import { ist } from "./testUtil";
import { MAX_PERIOD_RANGE_MS, historyWindow, loadFromMs } from "./window";

const IST = 330 * 60_000;
// Friday 11 December 2026, 14:00 IST.
const TO = ist(2026, 12, 11, 14, 0);

describe("historyWindow", () => {
  it("1m on NSE: 500 bars is 7 calendar days", () => {
    const w = historyWindow("1m", "NSE", TO, 500);
    expect(w.toMs).toBe(TO);
    expect(TO - w.fromMs).toBe(7 * DAY_MS);
  });

  it("1m on MCX uses the long session", () => {
    // 870 bars a session: one trading day, ceil(7 / 5) + 4 = 6 days.
    expect(TO - historyWindow("1m", "MCX", TO, 500).fromMs).toBe(6 * DAY_MS);
    // 2000 bars: three trading days, ceil(21 / 5) + 4 = 9 days.
    expect(TO - historyWindow("1m", "MCX", TO, 2000).fromMs).toBe(9 * DAY_MS);
  });

  it("1h on NSE", () => {
    // ceil(375 / 60) = 7 bars a session; 72 trading days; ceil(100.8) + 4 = 105.
    expect(TO - historyWindow("1h", "NSE", TO, 500).fromMs).toBe(105 * DAY_MS);
  });

  it("1d", () => {
    expect(TO - historyWindow("1d", "NSE", TO, 500).fromMs).toBe(710 * DAY_MS);
  });

  it("1w starts on a Monday at 00:00 IST", () => {
    const w = historyWindow("1w", "NSE", TO, 100);
    const d = new Date(w.fromMs + IST);
    expect(d.getUTCDay()).toBe(1);
    expect(d.getUTCHours()).toBe(0);
    expect(d.getUTCMinutes()).toBe(0);
    expect(w.fromMs).toBeLessThanOrEqual(TO - 707 * DAY_MS);
    expect(w.fromMs).toBeGreaterThan(TO - 714 * DAY_MS);
  });

  it("1MO starts on the 1st at 00:00 IST", () => {
    const w = historyWindow("1MO", "MCX", TO, 24);
    const d = new Date(w.fromMs + IST);
    expect(d.getUTCDate()).toBe(1);
    expect(d.getUTCHours()).toBe(0);
    expect(w.fromMs).toBeLessThanOrEqual(TO - 775 * DAY_MS);
  });

  it("never asks for more than ten Kite requests", () => {
    for (const code of ["1m", "3m", "5m", "10m", "15m", "30m", "1h", "1d"] as const) {
      const w = historyWindow(code, "NSE", TO, 10_000_000);
      expect(w.toMs - w.fromMs).toBeLessThanOrEqual(maxRangeMs(kiteIntervalFor(code)));
    }
    expect(TO - historyWindow("1m", "NSE", TO, 10_000_000).fromMs).toBe(600 * DAY_MS - 1000);
  });

  it("keeps weekly and monthly windows within 15 years and on whole periods", () => {
    const w = historyWindow("1w", "NSE", TO, 5000);
    expect(TO - w.fromMs).toBeLessThanOrEqual(MAX_PERIOD_RANGE_MS);
    expect(new Date(w.fromMs + IST).getUTCDay()).toBe(1);
    const m = historyWindow("1MO", "NSE", TO, 500);
    expect(TO - m.fromMs).toBeLessThanOrEqual(MAX_PERIOD_RANGE_MS);
    expect(new Date(m.fromMs + IST).getUTCDate()).toBe(1);
    expect(TO - m.fromMs).toBeGreaterThan(MAX_PERIOD_RANGE_MS - 32 * DAY_MS);
  });
});

describe("historyWindow for derived codes", () => {
  it("sizes 45m by its own bars and 2h by sessions", () => {
    // ceil(375 / 45) = 9 bars a session; 56 trading days; ceil(78.4) + 4 = 83.
    expect(TO - historyWindow("45m", "NSE", TO, 500).fromMs).toBe(83 * DAY_MS);
    // ceil(375 / 120) = 4 bars a session; 125 trading days; 175 + 4 = 179.
    expect(TO - historyWindow("2h", "NSE", TO, 500).fromMs).toBe(179 * DAY_MS);
  });
});

describe("loadFromMs", () => {
  it("widens a load-sized clock window to trading sessions", () => {
    const from = loadFromMs("1m", "NSE", TO - 500 * 60_000, TO);
    expect(TO - from!).toBe(7 * DAY_MS);
  });

  it("keeps a wider request as asked", () => {
    expect(loadFromMs("1m", "NSE", TO - 20 * DAY_MS, TO)).toBe(TO - 20 * DAY_MS);
  });

  it("keeps a narrow repair request as asked", () => {
    expect(loadFromMs("1m", "NSE", TO - 180_000, TO)).toBe(TO - 180_000);
    expect(loadFromMs("45m", "NSE", TO - 45 * 60_000, TO)).toBe(TO - 45 * 60_000);
  });

  it("returns the session window without a start, and null for unknown codes", () => {
    expect(TO - loadFromMs("1m", "NSE", undefined, TO)!).toBe(7 * DAY_MS);
    expect(loadFromMs("30s", "NSE", TO - 1000, TO)).toBeNull();
  });
});
