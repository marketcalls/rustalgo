// The raw Kite feed for openalgo-charts (spec sections 3.0 to 3.10). It serves
// only the eight native Kite intervals; withTimeframes (pipeline.ts) builds
// every other interval from them and withBarCache keeps closed bars warm.
//
// History comes from get_chart_bars only when a chart asks for bars: a first
// load, a scroll back, an interval or symbol change, a range or Go to, the
// event-triggered repairs of the loading controller (bar close, gap, feed
// resync, page shown again), Reload, and a load after a new Kite session.
// Live bars come only from md:ticks through the library's CandleBuilder
// (liveHub.ts). Prices cross IPC in paise; this file and liveHub.ts are where
// they become rupees.

import type {
  Bar,
  BarCache,
  BarsPage,
  BarsPageRequest,
  BarsRequest,
  BarSubscriptionOptions,
  DataFeed,
  LiveBarMeta,
  SymbolMatch,
  SymbolSearchRequest,
  TimeframeFeed,
  UnsubscribeFn,
} from "openalgo-charts";

import { DAY_MS, LOOKBACK_BARS, UNKNOWN_INTERVAL_SENTENCE, isNativeIntervalCode, kiteIntervalFor } from "./intervals";
import { LiveHub, LiveStream, hasVolume, type LiveSink } from "./liveHub";
import { buildChartFeed, createBarCache } from "./pipeline";
import { calendarFor } from "./sessions";
import { useChartStatus } from "./status";
import { symbolMatch } from "./symbols";
import { clampFromMs, historyWindow, isNarrowWindow, loadFromMs } from "./window";
import { getChartBars, mdSubscribe, mdUnsubscribe, searchSymbols, toAppError } from "@/lib/ipc";
import type {
  AppError,
  Candle,
  ChartBars,
  ChartBarsArgs,
  ChartViewOwner,
  InstrumentRef,
  MdMode,
  NativeIntervalCode,
  SymbolRow,
  UiSubscriptionOwner,
} from "@/lib/types";
import { useApp } from "@/stores/app";
import { instrumentKey } from "@/stores/ticks";
import { errorSentence, toast } from "@/stores/toasts";

export { LOOKBACK_BARS };

export const LOGIN_SENTENCE = "Log in to Kite to load chart history.";
export const INSTRUMENTS_SENTENCE = "The master contract is not loaded yet. Download it on the Instruments page.";
export const NOT_FOUND_SENTENCE = "This instrument is not in the master contract. It may have expired. Pick another symbol.";

export interface FeedApi {
  getChartBars: (args: ChartBarsArgs) => Promise<ChartBars>;
  mdSubscribe: (items: InstrumentRef[], mode: MdMode, owner: UiSubscriptionOwner) => Promise<unknown>;
  mdUnsubscribe: (items: InstrumentRef[], owner: UiSubscriptionOwner) => Promise<unknown>;
  searchSymbols: (query: string, exchange?: string, limit?: number) => Promise<SymbolRow[]>;
}

export interface LiveRegistry {
  register(item: InstrumentRef, sink: LiveSink): () => void;
  /** Kite's cumulative day volume last seen for an instrument with live streams. */
  lastCumVolume?(item: InstrumentRef): number | undefined;
  /** Keeps a bar a live stream built. */
  record?(item: InstrumentRef, code: NativeIntervalCode, bar: Bar): void;
  /** Tick-built bars with from <= time <= to (UTC seconds). */
  recentBars?(item: InstrumentRef, code: NativeIntervalCode, from: number, to: number): Bar[];
}

/** True when Kite refused history because the app has no historical data permission. */
export function isPermissionError(e: AppError): boolean {
  return (
    e.kind === "kite" &&
    ((e.detail ?? "").startsWith("PermissionException") || e.message === "Historical data is not enabled for this Kite Connect app.")
  );
}

/** The sentence the widget shows on its status line for a failed history read. */
export function historyErrorSentence(e: AppError): string {
  switch (e.kind) {
    case "notLoggedIn":
    case "sessionDead":
      return LOGIN_SENTENCE;
    case "instrumentsNotReady":
      return INSTRUMENTS_SENTENCE;
    case "notFound":
      return NOT_FOUND_SENTENCE;
    default: {
      const s = errorSentence(e);
      return e.detail ? `${s} ${e.detail}` : s;
    }
  }
}

function abortReason(signal: AbortSignal): unknown {
  return signal.reason ?? new DOMException("The request was cancelled.", "AbortError");
}

/** Rejects with the signal's reason as soon as it aborts; a late reply is dropped. */
function raceAbort<T>(p: Promise<T>, signal: AbortSignal | undefined): Promise<T> {
  if (!signal) return p;
  if (signal.aborted) return Promise.reject(abortReason(signal));
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(abortReason(signal));
    signal.addEventListener("abort", onAbort, { once: true });
    p.then(
      (v) => {
        signal.removeEventListener("abort", onAbort);
        resolve(v);
      },
      (e) => {
        signal.removeEventListener("abort", onAbort);
        reject(e);
      },
    );
  });
}

/** A Kite candle (paise, ms) as a chart bar (rupees, seconds). */
export function candleToBar(c: Candle, withVolume: boolean): Bar {
  const bar: Bar = { time: c.t / 1000, open: c.oPaise / 100, high: c.hPaise / 100, low: c.lPaise / 100, close: c.cPaise / 100 };
  if (withVolume) bar.volume = c.v;
  if (c.oi !== undefined) bar.oi = c.oi;
  return bar;
}

/**
 * The window's door to get_chart_bars. Identical requests in flight share one
 * call. After Kite answers PermissionException (no historical data add-on)
 * no further call is made until reset (a new Kite session or Reload), so the
 * bar-close and gap repairs do not send a failing request every minute.
 */
export class HistoryGate {
  private readonly inflight = new Map<string, Promise<ChartBars>>();
  private refused = false;

  constructor(
    private readonly load: (args: ChartBarsArgs) => Promise<ChartBars>,
    private readonly onPermission?: (missing: boolean) => void,
  ) {}

  /** True while history is known to be refused for this session. */
  get permissionMissing(): boolean {
    return this.refused;
  }

  /** Candles for the range; null when the Kite app has no historical data permission. */
  async candles(args: ChartBarsArgs): Promise<Candle[] | null> {
    if (this.refused) return null;
    const key = `${args.exchange}|${args.symbol}|${args.interval}|${args.fromMs}|${args.toMs}`;
    let p = this.inflight.get(key);
    if (!p) {
      const call = this.load(args);
      p = call;
      this.inflight.set(key, call);
      const clear = () => {
        if (this.inflight.get(key) === call) this.inflight.delete(key);
      };
      call.then(clear, clear);
    }
    try {
      const reply = await p;
      this.onPermission?.(false);
      return reply.candles;
    } catch (e) {
      const err = toAppError(e);
      if (isPermissionError(err)) {
        this.refused = true;
        this.onPermission?.(true);
        return null;
      }
      throw e;
    }
  }

  /** Lets history be asked again (new Kite session, Reload). */
  reset(): void {
    this.refused = false;
  }
}

export interface FeedDeps {
  api: FeedApi;
  history: HistoryGate;
  hub: LiveRegistry;
  now?: () => number;
  /** A live subscription could not start. */
  onSubscribeError?: (sentence: string) => void;
  /**
   * While history is refused, answer repairs with the bars the live streams
   * built (spec 3.8). Off for the feed under the bar cache, so tick-built
   * bars are never cached as history.
   */
  tickFallback?: boolean;
}

/** One year in ms: an empty day page at least this wide is before the listing. */
const YEAR_MS = 365 * DAY_MS;

/**
 * The raw feed of one chart pane. It carries the pane's subscription owner;
 * history and the live hub are shared by every pane of the window.
 */
export class RustAlgoFeed implements DataFeed {
  readonly owner: { chartView: ChartViewOwner };
  private readonly refs = new Map<string, number>();
  private readonly chains = new Map<string, Promise<void>>();
  private readonly now: () => number;

  constructor(
    readonly windowLabel: string,
    readonly pane: string,
    private readonly deps: FeedDeps,
  ) {
    this.owner = { chartView: { window: windowLabel, pane } };
    this.now = deps.now ?? (() => Date.now());
  }

  async getBars(req: BarsRequest): Promise<Bar[]> {
    const code = this.codeOf(req.interval);
    const now = this.now();
    const toMs = Math.floor(Math.min(req.to !== undefined ? req.to * 1000 : now, now) / 1000) * 1000;
    const fromMs =
      loadFromMs(code, req.exchange, req.from !== undefined ? req.from * 1000 : undefined, toMs, req.countBack) ??
      historyWindow(code, req.exchange, toMs, LOOKBACK_BARS).fromMs;
    if (fromMs > toMs) return [];
    const candles = await this.read(req, code, fromMs, toMs);
    if (candles === null) return this.tickBars(req, code, fromMs / 1000, toMs / 1000);
    return this.toBars(candles, code, req.exchange, Number.POSITIVE_INFINITY);
  }

  async getBarsPage(req: BarsPageRequest): Promise<BarsPage> {
    const code = this.codeOf(req.interval);
    const beforeMs = Math.floor(req.before) * 1000;
    const toMs = beforeMs - 1000;
    let fromMs: number;
    if (req.from !== undefined && isNarrowWindow(code, Math.floor(req.from) * 1000, beforeMs)) {
      // A narrow range (withTimeframes asking for the source of a tail repair
      // or of the forming bucket) is fetched as named.
      fromMs = clampFromMs(code, Math.floor(req.from) * 1000, toMs);
    } else {
      // A page holds about one load of bars counted in trading sessions, and
      // at least the range the caller named (withTimeframes names its source range).
      const count = Math.min(Math.max(1, req.countBack), LOOKBACK_BARS);
      fromMs = historyWindow(code, req.exchange, toMs, count).fromMs;
      if (req.from !== undefined) fromMs = clampFromMs(code, Math.min(fromMs, Math.floor(req.from) * 1000), toMs);
    }
    const nextBefore = fromMs / 1000;
    if (fromMs > toMs) return { bars: [], nextBefore };
    const candles = await this.read(req, code, fromMs, toMs);
    if (candles === null) {
      const bars = this.tickBars(req, code, fromMs / 1000, toMs / 1000);
      return { bars, hasMore: false };
    }
    const bars = this.toBars(candles, code, req.exchange, beforeMs);
    // Kite's day history runs unbroken from the listing date, so an empty
    // day window of a year or more means there is nothing older.
    if (code === "1d" && candles.length === 0 && toMs - fromMs >= YEAR_MS) return { bars, hasMore: false, nextBefore };
    return { bars, nextBefore };
  }

  subscribeBars(req: BarsRequest, onBar: (bar: Bar, meta?: LiveBarMeta) => void, opts?: BarSubscriptionOptions): UnsubscribeFn {
    if (!isNativeIntervalCode(req.interval)) return () => {};
    const item: InstrumentRef = { symbol: req.symbol, exchange: req.exchange };
    const key = instrumentKey(item);
    const n = (this.refs.get(key) ?? 0) + 1;
    this.refs.set(key, n);
    if (n === 1) {
      this.chain(key, () =>
        this.deps.api.mdSubscribe([item], "full", this.owner).then(
          () => undefined,
          (e) => this.deps.onSubscribeError?.(`Live prices for ${item.symbol} could not start. ${errorSentence(toAppError(e))}`),
        ),
      );
    }
    const hub = this.deps.hub;
    const code = req.interval;
    const cumDayVolume = hub.lastCumVolume?.(item);
    const stream = new LiveStream(code, req.exchange, onBar, opts, {
      ...(cumDayVolume !== undefined ? { cumDayVolume } : {}),
      ...(hub.record ? { record: (bar: Bar) => hub.record?.(item, code, bar) } : {}),
    });
    const stop = hub.register(item, stream);
    let done = false;
    return () => {
      if (done) return;
      done = true;
      stop();
      const left = (this.refs.get(key) ?? 1) - 1;
      if (left > 0) {
        this.refs.set(key, left);
        return;
      }
      this.refs.delete(key);
      this.chain(key, () => this.deps.api.mdUnsubscribe([item], this.owner).then(() => undefined, () => undefined));
    };
  }

  async searchSymbols(request: SymbolSearchRequest): Promise<SymbolMatch[]> {
    const query = request.query.trim();
    if (query.length === 0) return [];
    let rows: SymbolRow[];
    try {
      rows = await this.deps.api.searchSymbols(query, undefined, 50);
    } catch (e) {
      if (request.signal?.aborted) throw abortReason(request.signal);
      const err = toAppError(e);
      throw new Error(err.kind === "instrumentsNotReady" ? INSTRUMENTS_SENTENCE : errorSentence(err), { cause: e });
    }
    if (request.signal?.aborted) throw abortReason(request.signal);
    return rows.map(symbolMatch);
  }

  private codeOf(interval: string): NativeIntervalCode {
    if (!isNativeIntervalCode(interval)) throw new Error(UNKNOWN_INTERVAL_SENTENCE);
    return interval;
  }

  /** Candles for [fromMs, toMs]; null when history is not permitted for this Kite app. */
  private async read(req: BarsRequest, code: NativeIntervalCode, fromMs: number, toMs: number): Promise<Candle[] | null> {
    if (req.signal?.aborted) throw abortReason(req.signal);
    const args: ChartBarsArgs = { symbol: req.symbol, exchange: req.exchange, interval: kiteIntervalFor(code), fromMs, toMs };
    try {
      return await raceAbort(this.deps.history.candles(args), req.signal);
    } catch (e) {
      if (req.signal?.aborted) throw abortReason(req.signal);
      throw new Error(historyErrorSentence(toAppError(e)), { cause: e });
    }
  }

  /**
   * History is refused for this Kite app: a repair (noCache with a finite
   * start) is answered with the bars the live streams built, so the loading
   * controller's merge changes nothing and the chart stays ready on ticks
   * (spec 3.8). Anything else gets no bars.
   */
  private tickBars(req: BarsRequest, code: NativeIntervalCode, from: number, to: number): Bar[] {
    if (!this.deps.tickFallback || req.noCache !== true || req.from === undefined || !Number.isFinite(req.from)) return [];
    return this.deps.hub.recentBars?.({ symbol: req.symbol, exchange: req.exchange }, code, from, to) ?? [];
  }

  /**
   * Kite candles as bars, oldest first. Intraday candles outside the regular
   * session (a Saturday budget session, a muhurat session) are dropped, the
   * same rule the live streams apply to ticks (spec 3.7): withTimeframes
   * cannot bucket them and would fail the whole load of a derived interval.
   */
  private toBars(candles: Candle[], code: NativeIntervalCode, exchange: string, beforeMs: number): Bar[] {
    const withVolume = hasVolume(exchange);
    const calendar = code === "1d" ? null : calendarFor(exchange);
    return candles
      .filter((c) => c.t < beforeMs && (calendar === null || calendar.sessionAt(c.t / 1000) !== null))
      .sort((a, b) => a.t - b.t)
      .map((c) => candleToBar(c, withVolume));
  }

  /** Runs IPC calls for one instrument one after another, in the order asked. */
  private chain(key: string, fn: () => Promise<void>): void {
    const prev = this.chains.get(key) ?? Promise.resolve();
    const next = prev.then(fn, fn);
    this.chains.set(key, next);
    void next.finally(() => {
      if (this.chains.get(key) === next) this.chains.delete(key);
    });
  }
}

// ---------------------------------------------------------------------------
// Window singletons
// ---------------------------------------------------------------------------

interface WindowParts {
  gate: HistoryGate;
  hub: LiveHub;
  /** The shared bar cache over the window's history-only raw feed (no tick fallback). */
  cache: BarCache;
}

let parts: WindowParts | null = null;
const panes = new Map<string, TimeframeFeed>();
const reported = new Set<string>();

function reportOnce(sentence: string): void {
  if (reported.has(sentence)) return;
  reported.add(sentence);
  toast("warning", "Chart live prices", sentence);
}

const API: FeedApi = { getChartBars, mdSubscribe, mdUnsubscribe, searchSymbols };

function windowParts(windowLabel: string): WindowParts {
  if (parts) return parts;
  const gate = new HistoryGate(getChartBars, (missing) => useChartStatus.getState().setPermissionMissing(missing));
  const hub = new LiveHub();
  const historyFeed = new RustAlgoFeed(windowLabel, "history", { api: API, history: gate, hub });
  const cache = createBarCache(historyFeed);
  parts = { gate, hub, cache };
  // A new Kite session: history may be permitted now, and every chart of the
  // window reloads once (an event-triggered load, not a poll).
  useApp.subscribe((s, prev) => {
    const fresh = s.session.state === "active" && (prev.session.state !== "active" || prev.session.generation !== s.session.generation);
    if (!fresh) return;
    gate.reset();
    useChartStatus.getState().setPermissionMissing(false);
    useChartStatus.getState().setReconnected(null);
    useChartStatus.getState().requestReload();
  });
  return parts;
}

/**
 * The source under withTimeframes for one pane. Load-shaped history goes
 * through the window's bar cache, which keeps the wide window warm. A narrow
 * noCache request (a bar-close or gap repair, the forming bucket of a
 * derived interval, the tail after a warm hit) goes straight to the pane's
 * raw feed, so it never replaces the cache's wide entry with a few bars. So
 * does every noCache request while history is refused, so tick-built bars
 * never reach the cache.
 */
export function paneSource(raw: RustAlgoFeed, cache: BarCache, gate: HistoryGate): DataFeed {
  const direct = (req: BarsRequest): boolean =>
    req.noCache === true &&
    (gate.permissionMissing ||
      (req.from !== undefined && req.to !== undefined && isNarrowWindow(req.interval, req.from * 1000, req.to * 1000)));
  return {
    getBars: (req) => (direct(req) ? raw.getBars(req) : cache.getBars(req)),
    getBarsPage: (req) => raw.getBarsPage(req),
    getCachedBars: (req) => cache.getCachedBars(req),
    subscribeBars: (req, onBar, opts) => raw.subscribeBars(req, onBar, opts),
    searchSymbols: (req) => raw.searchSymbols(req),
  };
}

/** The feed of one chart pane: the section 3.0 stack, memoised per window and pane. */
export function paneFeed(windowLabel: string, pane: string): TimeframeFeed {
  const key = `${windowLabel}/${pane}`;
  const known = panes.get(key);
  if (known) return known;
  const p = windowParts(windowLabel);
  const live = new RustAlgoFeed(windowLabel, pane, {
    api: API,
    history: p.gate,
    hub: p.hub,
    onSubscribeError: reportOnce,
    tickFallback: true,
  });
  const feed = buildChartFeed(paneSource(live, p.cache, p.gate));
  panes.set(key, feed);
  return feed;
}

/**
 * Destroys the feeds of a window's panes that are gone (all of them when
 * `keep` is not given): their requests are cancelled and their live streams
 * released. A pane that comes back gets a fresh feed.
 */
export function releasePaneFeeds(windowLabel: string, keep?: ReadonlySet<string>): void {
  for (const [key, feed] of [...panes]) {
    const slash = key.indexOf("/");
    if (key.slice(0, slash) !== windowLabel) continue;
    if (keep?.has(key.slice(slash + 1))) continue;
    panes.delete(key);
    feed.destroy();
  }
}

/** The Reload action: history may be asked again and the warm cache is dropped. */
export function resetWindowHistory(): void {
  if (!parts) return;
  parts.gate.reset();
  void parts.cache.clear();
  useChartStatus.getState().setPermissionMissing(false);
}
