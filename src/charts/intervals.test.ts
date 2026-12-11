import { resolveInterval } from "openalgo-charts";
import { describe, expect, it } from "vitest";

import {
  CHART_INTERVAL_CODES,
  KITE_MAX_DAYS,
  NATIVE_INTERVAL_CODES,
  intervalMinutes,
  intervalShape,
  ipcIntervalCode,
  isChartIntervalCode,
  isNativeIntervalCode,
  kiteIntervalFor,
  maxRangeMs,
  sourceCodeFor,
} from "./intervals";
import { ensureChartSetup } from "./setup";

describe("interval registry", () => {
  it("lists the widget codes in the Rust order", () => {
    expect(CHART_INTERVAL_CODES).toEqual(["1m", "2m", "3m", "4m", "5m", "10m", "15m", "30m", "45m", "1h", "2h", "3h", "4h", "1d", "1w", "1MO"]);
  });

  it("maps every native code to a Kite interval and minutes", () => {
    const table = NATIVE_INTERVAL_CODES.map((c) => [c, kiteIntervalFor(c), intervalMinutes(c)]);
    expect(table).toEqual([
      ["1m", "minute", 1],
      ["3m", "3minute", 3],
      ["5m", "5minute", 5],
      ["10m", "10minute", 10],
      ["15m", "15minute", 15],
      ["30m", "30minute", 30],
      ["1h", "60minute", 60],
      ["1d", "day", null],
    ]);
  });

  it("tells native codes from derived ones", () => {
    expect(NATIVE_INTERVAL_CODES.every(isNativeIntervalCode)).toBe(true);
    for (const code of ["2m", "4m", "45m", "2h", "3h", "4h", "1w", "1MO", "D", "1M"]) expect(isNativeIntervalCode(code)).toBe(false);
  });

  it("accepts the codes Rust is_chart_interval_code accepts", () => {
    for (const code of [...CHART_INTERVAL_CODES, "7m", "90m", "6h", "2d", "2w", "3MO", "999m"]) expect(isChartIntervalCode(code)).toBe(true);
    for (const code of ["30s", "100T", "0m", "1000m", "1M", "D", "", "1Q", "100h"]) expect(isChartIntervalCode(code)).toBe(false);
  });

  it("writes the dialog's day and week codes as Rust accepts them", () => {
    expect(ipcIntervalCode("D")).toBe("1d");
    expect(ipcIntervalCode("2D")).toBe("2d");
    expect(ipcIntervalCode("W")).toBe("1w");
    expect(ipcIntervalCode("2W")).toBe("2w");
    expect(ipcIntervalCode("45m")).toBe("45m");
    expect(ipcIntervalCode("3M")).toBeUndefined();
    expect(ipcIntervalCode("30s")).toBeUndefined();
  });

  it("never reads the dialog's month code as minutes", () => {
    expect(intervalShape("3M")).toBeNull();
    expect(intervalShape("M")).toBeNull();
    expect(intervalShape("3MO")).toEqual({ kind: "months", months: 3 });
    expect(intervalShape("3m")).toEqual({ kind: "intraday", minutes: 3 });
  });

  it("reads code shapes and the source a derived code is built from", () => {
    expect(intervalShape("45m")).toEqual({ kind: "intraday", minutes: 45 });
    expect(intervalShape("2h")).toEqual({ kind: "intraday", minutes: 120 });
    expect(intervalShape("1d")).toEqual({ kind: "days", days: 1 });
    expect(intervalShape("1w")).toEqual({ kind: "weeks", weeks: 1 });
    expect(intervalShape("1MO")).toEqual({ kind: "months", months: 1 });
    expect(intervalShape("30s")).toBeNull();
    const source = (code: string) => sourceCodeFor(intervalShape(code)!);
    expect(["1m", "2m", "4m", "5m", "45m", "1h", "2h", "3h", "4h", "1d", "1w", "1MO"].map(source)).toEqual([
      "1m",
      "1m",
      "1m",
      "5m",
      "15m",
      "1h",
      "1h",
      "1h",
      "1h",
      "1d",
      "1d",
      "1d",
    ]);
  });

  it("keeps the Kite per-request limits of the spec", () => {
    expect(KITE_MAX_DAYS).toEqual({
      minute: 60,
      "3minute": 100,
      "5minute": 100,
      "10minute": 100,
      "15minute": 200,
      "30minute": 200,
      "60minute": 400,
      day: 1900,
    });
    expect(maxRangeMs("minute")).toBe(600 * 86_400_000 - 1000);
  });
});

describe("ensureChartSetup", () => {
  it("registers monthly, daily and weekly codes in IST and leaves minutes alone", () => {
    ensureChartSetup();
    ensureChartSetup();
    expect(resolveInterval("1MO").bucketing).toEqual({ mode: "calendar", unit: "month", timezone: "Asia/Kolkata" });
    expect(resolveInterval("1m").bucketing).toEqual({ mode: "interval", seconds: 60 });
    expect(resolveInterval("1d").bucketing).toEqual({ mode: "interval", seconds: 86_400, anchorSec: -19_800 });
    expect(resolveInterval("1w").bucketing).toEqual({ mode: "interval", seconds: 604_800, anchorSec: 325_800 });
    expect(resolveInterval("1h").bucketing).toEqual({ mode: "interval", seconds: 3600 });
  });
});
