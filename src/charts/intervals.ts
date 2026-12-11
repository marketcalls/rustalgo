// The chart interval registry (spec sections 3.0 and 3.3) and the Kite
// history limits (section 3.4). Pure data and lookups, no side effects.
//
// Kite serves eight native intervals. Every other code in the widget list
// (2m, 4m, 45m, 2h, 3h, 4h, 1w, 1MO) and any code the custom-interval dialog
// makes is built by the library's withTimeframes from whole native candles;
// RustAlgo has no aggregation code of its own.

import type { ChartIntervalCode, HistoryInterval, NativeIntervalCode } from "@/lib/types";

/** The codes Kite serves, finest first. */
export const NATIVE_INTERVAL_CODES: readonly NativeIntervalCode[] = ["1m", "3m", "5m", "10m", "15m", "30m", "1h", "1d"];

/** The widget's interval list, in order. Equal to Rust CHART_INTERVALS. */
export const CHART_INTERVAL_CODES: readonly ChartIntervalCode[] = [
  "1m",
  "2m",
  "3m",
  "4m",
  "5m",
  "10m",
  "15m",
  "30m",
  "45m",
  "1h",
  "2h",
  "3h",
  "4h",
  "1d",
  "1w",
  "1MO",
];

export const DEFAULT_CHART_INTERVAL: ChartIntervalCode = "5m";

/** Bars per initial load (the widget's lookbackBars). */
export const LOOKBACK_BARS = 500;

const KITE_INTERVAL: Record<NativeIntervalCode, HistoryInterval> = {
  "1m": "minute",
  "3m": "3minute",
  "5m": "5minute",
  "10m": "10minute",
  "15m": "15minute",
  "30m": "30minute",
  "1h": "60minute",
  "1d": "day",
};

const MINUTES: Record<NativeIntervalCode, number | null> = {
  "1m": 1,
  "3m": 3,
  "5m": 5,
  "10m": 10,
  "15m": 15,
  "30m": 30,
  "1h": 60,
  "1d": null,
};

/** Kite's per-request span in days (the agreed defaults; Kite's docs do not state them). */
export const KITE_MAX_DAYS: Readonly<Record<HistoryInterval, number>> = {
  minute: 60,
  "3minute": 100,
  "5minute": 100,
  "10minute": 100,
  "15minute": 200,
  "30minute": 200,
  "60minute": 400,
  day: 1900,
};

/** Kite requests one get_chart_bars call may make (Rust MAX_HISTORY_CHUNKS). */
export const MAX_HISTORY_CHUNKS = 10;

export const DAY_MS = 86_400_000;

/** Shown when a code cannot be built from Kite's native candles. */
export const UNKNOWN_INTERVAL_SENTENCE =
  "This interval cannot be built from Kite data. Pick a minute, hour, day, week or month interval.";

export function isNativeIntervalCode(code: string): code is NativeIntervalCode {
  return (NATIVE_INTERVAL_CODES as readonly string[]).includes(code);
}

export function kiteIntervalFor(code: NativeIntervalCode): HistoryInterval {
  return KITE_INTERVAL[code];
}

/** Minutes per bar for the intraday native codes; null for 1d. */
export function intervalMinutes(code: NativeIntervalCode): number | null {
  return MINUTES[code];
}

/** Length of one native bar in seconds (1d is one IST calendar day). */
export function nativeIntervalSeconds(code: NativeIntervalCode): number {
  const m = MINUTES[code];
  return m === null ? 86_400 : m * 60;
}

/** The widest range in ms one get_chart_bars call accepts for a Kite interval. */
export function maxRangeMs(interval: HistoryInterval): number {
  return KITE_MAX_DAYS[interval] * MAX_HISTORY_CHUNKS * DAY_MS - 1000;
}

const DERIVED_PATTERNS: readonly RegExp[] = [
  /^[1-9][0-9]{0,2}m$/,
  /^[1-9][0-9]?h$/,
  /^[1-9][0-9]?d$/,
  /^[1-9][0-9]?w$/,
  /^[1-9][0-9]?MO$/,
];

/**
 * The shape check Rust is_chart_interval_code makes: a code of the widget
 * list, or a well-formed minute, hour, day, week or month code. Seconds and
 * tick codes are refused. Whether Kite data can build it is asked separately
 * (canServeInterval in pipeline.ts).
 */
export function isChartIntervalCode(code: string): boolean {
  if ((CHART_INTERVAL_CODES as readonly string[]).includes(code)) return true;
  return DERIVED_PATTERNS.some((re) => re.test(code));
}

/**
 * The code as it crosses IPC (open_chart_window, set_chart_window_instrument):
 * the dialog's day and week forms become the lowercase ones Rust accepts
 * ("D" is "1d", "2D" is "2d", "W" is "1w", "2W" is "2w"). Undefined for a code
 * Rust would refuse.
 */
export function ipcIntervalCode(code: string): ChartIntervalCode | undefined {
  const dw = /^([1-9][0-9]?)?([DW])$/.exec(code);
  const out = dw ? `${dw[1] ?? "1"}${dw[2].toLowerCase()}` : code;
  return isChartIntervalCode(out) ? out : undefined;
}

/** The kind and size of a code, read from its text (no registry lookup). */
export type IntervalShape =
  | { kind: "intraday"; minutes: number }
  | { kind: "days"; days: number }
  | { kind: "weeks"; weeks: number }
  | { kind: "months"; months: number };

/**
 * Reads the size of a minute, hour, day, week or month code. "MO" is a month.
 * An uppercase "M" without "O" is refused: the custom-interval dialog writes
 * months that way ("3M", "M"), while the library's case-blind grammar reads
 * it as minutes, so serving it would draw 3-minute bars for 3 months. Null
 * for anything else (seconds, ticks, volume bars, malformed codes).
 */
export function intervalShape(code: string): IntervalShape | null {
  const mo = /^([1-9][0-9]*)MO$/.exec(code);
  if (mo) return { kind: "months", months: Number(mo[1]) };
  // The custom-interval dialog writes one day and one week as a bare "D" and "W".
  const m = /^([1-9][0-9]*)([mhHdDwW])$/.exec(code) ?? /^()([dDwW])$/.exec(code);
  if (!m) return null;
  const n = m[1] === "" ? 1 : Number(m[1]);
  switch (m[2].toLowerCase()) {
    case "m":
      return { kind: "intraday", minutes: n };
    case "h":
      return n * 60 >= 1440 && (n * 60) % 1440 === 0 ? { kind: "days", days: (n * 60) / 1440 } : { kind: "intraday", minutes: n * 60 };
    case "d":
      return n % 7 === 0 ? { kind: "weeks", weeks: n / 7 } : { kind: "days", days: n };
    default:
      return { kind: "weeks", weeks: n };
  }
}

/** Approximate bar length in ms (months count 30 days). */
export function approxBarMs(shape: IntervalShape): number {
  switch (shape.kind) {
    case "intraday":
      return shape.minutes * 60_000;
    case "days":
      return shape.days * DAY_MS;
    case "weeks":
      return shape.weeks * 7 * DAY_MS;
    default:
      return shape.months * 30 * DAY_MS;
  }
}

/**
 * The native code a shape is built from: itself when native, else the
 * coarsest intraday native whose length divides it (2m and 4m from 1m, 45m
 * from 15m, 2h from 1h), and 1d for a day or longer. This mirrors what
 * planTimeframe picks and is used only to size history windows.
 */
export function sourceCodeFor(shape: IntervalShape): NativeIntervalCode {
  if (shape.kind !== "intraday" || shape.minutes >= 1440) return "1d";
  let best: NativeIntervalCode = "1m";
  for (const code of NATIVE_INTERVAL_CODES) {
    const m = MINUTES[code];
    if (m !== null && m <= shape.minutes && shape.minutes % m === 0) best = code;
  }
  return best;
}
