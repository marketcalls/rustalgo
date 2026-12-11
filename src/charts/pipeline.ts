// The chart data stack (spec section 3.0, Amendment A): the same openalgo-charts
// parts the OpenAlgo /trading terminal is built from, used through the
// library's public API. Per chart, outermost first:
//
//   widget DataLoadingController (loading options in options.ts)
//   withSessionWindows   sizes first loads by trading sessions (ours, tiny)
//   withTimeframes       builds 2m, 4m, 45m, 2h, 3h, 4h, 1w, 1MO and dialog codes
//   withBarCache         warm-load cache of closed bars, one per window
//   RustAlgoFeed         the raw Kite feed, native intervals only (feed.ts)
//
// The native sources describe how Kite stamps its candles: intraday buckets
// anchored at the exchange session open and clipped at its close, and IST
// calendar days for "day".

import {
  isSecondsInterval,
  isTickInterval,
  planTimeframe,
  tryResolveInterval,
  withBarCache,
  withTimeframes,
  type BarCache,
  type BarsRequest,
  type DataFeed,
  type SessionCalendar,
  type TimeframeBucket,
  type TimeframeFeed,
  type TimeframeMarket,
  type TimeframeSource,
} from "openalgo-charts";

import { NATIVE_INTERVAL_CODES, UNKNOWN_INTERVAL_SENTENCE, intervalShape, kiteIntervalFor, maxRangeMs, nativeIntervalSeconds } from "./intervals";
import { marketCalendarFor } from "./sessions";
import { ensureChartSetup, ensureIntervalCode } from "./setup";
import { MAX_PERIOD_RANGE_MS, istDayStartMs, loadFromMs } from "./window";
import { sessionOpenOffsetMs } from "@/lib/candles";
import type { NativeIntervalCode } from "@/lib/types";

/** How long closed bars stay warm in the window cache (the value OpenAlgo uses). */
export const BAR_CACHE_TTL_MS = 600_000;

/**
 * Where a Kite candle of a native interval starts and ends. Intraday: buckets
 * of the interval from the exchange session open (09:15 IST, 09:00 for MCX
 * and CDS), the last one clipped at the session close (NSE 1h: 15:15 to
 * 15:30). Day: the IST calendar day.
 */
export function sourceBounds(code: NativeIntervalCode, exchange: string, calendar: SessionCalendar): (time: number) => TimeframeBucket | null {
  if (code === "1d") {
    return (time) => {
      const from = istDayStartMs(time * 1000) / 1000;
      return { time: from, from, to: from + 86_400 };
    };
  }
  const seconds = nativeIntervalSeconds(code);
  const openOffset = sessionOpenOffsetMs(exchange) / 1000;
  return (time) => {
    if (!Number.isFinite(time)) return null;
    const open = istDayStartMs(time * 1000) / 1000 + openOffset;
    const from = open + Math.floor((time - open) / seconds) * seconds;
    let to = from + seconds;
    const session = calendar.sessionAt(time);
    if (session && to > session.close && from < session.close) to = session.close;
    return { time: from, from, to };
  };
}

/**
 * The eight Kite sources of an exchange, with the widest range one
 * get_chart_bars call takes. The day source is capped at 15 years (3 Kite
 * requests), the longest weekly or monthly window, so one source page of a
 * 1w or 1MO scroll back stays small.
 */
export function nativeSources(exchange: string, calendar: SessionCalendar): TimeframeSource[] {
  return NATIVE_INTERVAL_CODES.map((code) => {
    const range = maxRangeMs(kiteIntervalFor(code));
    return {
      interval: code,
      bounds: sourceBounds(code, exchange, calendar),
      maxSpanSeconds: Math.floor((code === "1d" ? Math.min(range, MAX_PERIOD_RANGE_MS) : range) / 1000),
    };
  });
}

const markets = new Map<string, TimeframeMarket>();

/** One cached market per exchange per window (spec section 3.0). */
export function marketFor(exchange: string): TimeframeMarket {
  ensureChartSetup();
  const key = exchange.toUpperCase();
  let market = markets.get(key);
  if (!market) {
    const calendar = marketCalendarFor(key);
    market = { key: `kite-${key}-v1`, calendar, sources: nativeSources(key, calendar) };
    markets.set(key, market);
  }
  return market;
}

/**
 * True when Kite data can build this interval for the exchange: a native
 * code, or one planTimeframe can derive from whole native candles. Seconds
 * and tick intervals are refused (Kite has no second data).
 */
export function canServeInterval(code: string, exchange = "NSE"): boolean {
  if (!intervalShape(code)) return false;
  try {
    ensureIntervalCode(code);
    if (tryResolveInterval(code) === null) return false;
    if (isSecondsInterval(code) || isTickInterval(code)) return false;
    planTimeframe({ symbol: "", exchange, interval: code }, marketFor(exchange || "NSE"));
    return true;
  } catch {
    return false;
  }
}

/** The window's warm-load cache over the raw feed. */
export function createBarCache(raw: DataFeed): BarCache {
  return withBarCache(raw, { ttlMs: BAR_CACHE_TTL_MS, timezone: "Asia/Kolkata" });
}

/**
 * Sizes load-shaped history requests by trading sessions before they reach
 * withTimeframes (the widget's first window is clock time). Narrow requests
 * pass unchanged. Codes Kite data cannot build reject with a plain sentence.
 */
export function withSessionWindows(feed: TimeframeFeed): TimeframeFeed {
  const check = (req: BarsRequest): void => {
    try {
      ensureIntervalCode(req.interval);
      feed.resolve(req);
    } catch (e) {
      if (e instanceof Error && /destroyed/i.test(e.message)) throw e;
      throw new Error(UNKNOWN_INTERVAL_SENTENCE, { cause: e });
    }
  };
  const widen = (req: BarsRequest): BarsRequest => {
    if (req.to === undefined) return req;
    const from = loadFromMs(req.interval, req.exchange, req.from === undefined ? undefined : req.from * 1000, req.to * 1000, req.countBack);
    return from === null ? req : { ...req, from: from / 1000 };
  };
  const out: TimeframeFeed = {
    resolve: (req) => feed.resolve(req),
    destroy: () => feed.destroy(),
    getBars: async (req) => {
      check(req);
      return feed.getBars(widen(req));
    },
  };
  const page = feed.getBarsPage;
  if (page) {
    out.getBarsPage = async (req) => {
      check(req);
      return page(req);
    };
  }
  const cached = feed.getCachedBars;
  if (cached) out.getCachedBars = (req) => cached(widen(req));
  const subscribe = feed.subscribeBars;
  if (subscribe) out.subscribeBars = (req, onBar, opts) => subscribe(req, onBar, opts);
  const search = feed.searchSymbols;
  if (search) out.searchSymbols = (q) => search(q);
  return out;
}

/** The per-chart stack above the bar cache: timeframes, then session-sized loads. */
export function buildChartFeed(source: DataFeed): TimeframeFeed {
  ensureChartSetup();
  return withSessionWindows(withTimeframes(source, { market: (req) => marketFor(req.exchange) }));
}
