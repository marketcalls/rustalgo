// Candle helpers for the history chart: bucket start times that match Kite's
// historical candles (aligned to the exchange session open in IST) and the
// merge of a live tick into the last candle. Prices are integer paise.

import { IST_OFFSET_MS, istMidnightMs } from "./format";
import type { Candle, HistoryInterval } from "./types";

export const INTERVALS: { value: HistoryInterval; label: string }[] = [
  { value: "minute", label: "1m" },
  { value: "3minute", label: "3m" },
  { value: "5minute", label: "5m" },
  { value: "15minute", label: "15m" },
  { value: "30minute", label: "30m" },
  { value: "60minute", label: "60m" },
  { value: "day", label: "Day" },
];

const INTERVAL_MS: Record<Exclude<HistoryInterval, "day">, number> = {
  minute: 60_000,
  "3minute": 180_000,
  "5minute": 300_000,
  "10minute": 600_000,
  "15minute": 900_000,
  "30minute": 1_800_000,
  "60minute": 3_600_000,
};

/** Session open offset from IST midnight: MCX, MCX_INDEX, CDS and BCD 09:00, the rest 09:15. */
export function sessionOpenOffsetMs(exchange: string): number {
  const x = exchange.toUpperCase();
  if (x.startsWith("MCX") || x === "CDS" || x === "BCD") return 9 * 3_600_000;
  return (9 * 60 + 15) * 60_000;
}

/** Start of the candle containing tMs (UTC epoch ms). */
export function bucketStart(tMs: number, interval: HistoryInterval, exchange: string): number {
  const midnight = istMidnightMs(tMs);
  if (interval === "day") return midnight;
  const len = INTERVAL_MS[interval];
  const anchor = midnight + sessionOpenOffsetMs(exchange);
  return anchor + Math.floor((tMs - anchor) / len) * len;
}

export interface Bar {
  t: number;
  o: number;
  h: number;
  l: number;
  c: number;
  v: number;
}

export function barFromCandle(c: Candle): Bar {
  return { t: c.t, o: c.oPaise, h: c.hPaise, l: c.lPaise, c: c.cPaise, v: c.v };
}

/**
 * Merges one price into the bar list. Returns the bar that changed (the
 * updated last bar or a new bar), or null when the price is older than the
 * last bar. volumeDelta is added to the changed bar.
 */
export function mergePrice(
  bars: Bar[],
  tMs: number,
  pricePaise: number,
  volumeDelta: number,
  interval: HistoryInterval,
  exchange: string,
): Bar | null {
  if (pricePaise <= 0) return null;
  const start = bucketStart(tMs, interval, exchange);
  const last = bars.length > 0 ? bars[bars.length - 1] : undefined;
  if (last && start < last.t) return null;
  if (last && start === last.t) {
    last.h = Math.max(last.h, pricePaise);
    last.l = Math.min(last.l, pricePaise);
    last.c = pricePaise;
    last.v += Math.max(0, volumeDelta);
    return last;
  }
  const bar: Bar = { t: start, o: pricePaise, h: pricePaise, l: pricePaise, c: pricePaise, v: Math.max(0, volumeDelta) };
  bars.push(bar);
  return bar;
}

/**
 * Chart time in seconds. lightweight-charts shows UTC, so the IST offset is
 * added to make the axis read in IST.
 */
export function chartTime(tMs: number): number {
  return Math.floor((tMs + IST_OFFSET_MS) / 1000);
}
