// History window sizing (spec section 3.4): how far back a load reaches so
// that it shows about `bars` bars of trading sessions, clamped to what one
// get_chart_bars call may ask for. Works for native and derived codes; a
// derived code is sized by its own bar length and clamped by its source.

import {
  DAY_MS,
  LOOKBACK_BARS,
  approxBarMs,
  intervalShape,
  kiteIntervalFor,
  maxRangeMs,
  sourceCodeFor,
  type IntervalShape,
} from "./intervals";
import { IST_OFFSET_MS } from "@/lib/format";

/** Longest weekly or monthly window, in ms (15 years). */
export const MAX_PERIOD_RANGE_MS = 15 * 365 * DAY_MS;

/** Start of the IST calendar day holding t, as UTC ms. */
export function istDayStartMs(t: number): number {
  return Math.floor((t + IST_OFFSET_MS) / DAY_MS) * DAY_MS - IST_OFFSET_MS;
}

/** Monday 00:00 IST on or before t. */
export function weekStartIstMs(t: number): number {
  const day = istDayStartMs(t);
  const weekday = new Date(day + IST_OFFSET_MS).getUTCDay(); // 0 Sunday
  return day - ((weekday + 6) % 7) * DAY_MS;
}

/** The 1st of t's IST month, 00:00 IST. */
export function monthStartIstMs(t: number): number {
  const d = new Date(t + IST_OFFSET_MS);
  return Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1) - IST_OFFSET_MS;
}

/** The 1st of the IST month after t's, 00:00 IST. */
export function nextMonthStartIstMs(t: number): number {
  const d = new Date(t + IST_OFFSET_MS);
  return Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + 1, 1) - IST_OFFSET_MS;
}

/** Regular session length in minutes for an exchange. */
export function sessionMinutes(exchange: string): number {
  const x = exchange.toUpperCase();
  if (x === "MCX" || x === "MCX_INDEX") return 870; // 09:00 to 23:30
  if (x === "CDS" || x === "BCD") return 480; // 09:00 to 17:00
  return 375; // 09:15 to 15:30
}

function shapeOf(code: string): IntervalShape {
  const shape = intervalShape(code);
  if (!shape) throw new Error(`Unknown chart interval ${code}`);
  return shape;
}

/** Calendar days back from the end of a window to cover `bars` bars. */
export function calendarDaysFor(code: string, exchange: string, bars: number): number {
  const n = Math.max(1, Math.ceil(bars));
  const shape = shapeOf(code);
  switch (shape.kind) {
    case "intraday": {
      const barsPerSession = Math.ceil(sessionMinutes(exchange) / shape.minutes);
      const tradingDays = Math.ceil(n / barsPerSession);
      return Math.ceil((tradingDays * 7) / 5) + 4;
    }
    case "days":
      return Math.ceil((n * shape.days * 7) / 5) + 10;
    case "weeks":
      return n * shape.weeks * 7 + 7;
    default:
      return n * shape.months * 31 + 31;
  }
}

/** The widest window one load of this code may ask for, in ms. */
export function maxWindowMs(code: string): number {
  const shape = shapeOf(code);
  const limit = maxRangeMs(kiteIntervalFor(sourceCodeFor(shape)));
  return shape.kind === "weeks" || shape.kind === "months" ? Math.min(limit, MAX_PERIOD_RANGE_MS) : limit;
}

/** The earliest start a window ending at toMs may have for a code. */
export function earliestFromMs(code: string, toMs: number): number {
  return toMs - maxWindowMs(code);
}

/**
 * Applies the clamp to a start, and for weekly and monthly codes moves it
 * back to a whole period (or forward to the next one when going back would
 * break the clamp). Starts are whole seconds.
 */
export function clampFromMs(code: string, fromMs: number, toMs: number): number {
  const shape = shapeOf(code);
  const min = earliestFromMs(code, toMs);
  let from = Math.max(fromMs, min);
  if (shape.kind === "weeks") {
    const start = weekStartIstMs(from);
    from = start >= min ? start : start + 7 * DAY_MS;
  } else if (shape.kind === "months") {
    const start = monthStartIstMs(from);
    from = start >= min ? start : nextMonthStartIstMs(from);
  }
  return Math.ceil(Math.min(from, toMs) / 1000) * 1000;
}

/** The window [fromMs, toMs] that holds about `bars` bars of `code` ending at toMs. */
export function historyWindow(code: string, exchange: string, toMs: number, bars: number): { fromMs: number; toMs: number } {
  const days = calendarDaysFor(code, exchange, bars);
  return { fromMs: clampFromMs(code, toMs - days * DAY_MS, toMs), toMs };
}

/**
 * The start a history load should use. The widget sizes its first window by
 * clock time (500 one-minute bars is 500 minutes, which is empty on a
 * Sunday); a load-sized request is widened to LOOKBACK_BARS bars of trading
 * sessions. A narrow request (a tail repair after a bar close, a gap repair,
 * the forming bucket of a derived interval, a warm-cache tail) is kept as
 * asked, so those stay small. Returns null for a code whose size is unknown.
 */
export function loadFromMs(code: string, exchange: string, fromMs: number | undefined, toMs: number, countBack?: number): number | null {
  const shape = intervalShape(code);
  if (!shape) return null;
  const want = historyWindow(code, exchange, toMs, Math.max(countBack ?? 0, LOOKBACK_BARS)).fromMs;
  if (fromMs === undefined) return want;
  return clampFromMs(code, isNarrowWindow(code, fromMs, toMs) ? fromMs : Math.min(fromMs, want), toMs);
}

/**
 * True for a range narrower than half a load (LOOKBACK_BARS / 2 bars of the
 * code): a tail repair, a gap repair, the forming bucket of a derived
 * interval or a warm-cache tail. Such a range is fetched as asked and never
 * replaces a warm cache entry. False for a code whose size is unknown.
 */
export function isNarrowWindow(code: string, fromMs: number, toMs: number): boolean {
  const shape = intervalShape(code);
  if (!shape || !Number.isFinite(fromMs) || !Number.isFinite(toMs)) return false;
  return toMs - fromMs < (LOOKBACK_BARS / 2) * approxBarMs(shape);
}
