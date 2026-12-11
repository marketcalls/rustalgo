// Live candles (spec sections 3.9 and 3.10, Amendment A). One hub per window
// fans the window's md:ticks batches out to the live streams of the charts;
// each stream owns one of the library's CandleBuilder instances, so RustAlgo
// has no candle aggregation of its own. The hub also watches the feed: when
// md:status comes back to live after a drop, every stream is reseeded and
// asks the chart to resync (an event-triggered tail repair). Nothing here
// polls.

import {
  CandleBuilder,
  type Bar,
  type BarSubscriptionOptions,
  type CandleUpdate,
  type LiveBarMeta,
  type SessionCalendar,
  type Tick,
} from "openalgo-charts";

import { nativeIntervalSeconds } from "./intervals";
import { calendarFor } from "./sessions";
import { useChartStatus } from "./status";
import { istDayStartMs } from "./window";
import { sessionOpenOffsetMs } from "@/lib/candles";
import { IST_OFFSET_MS } from "@/lib/format";
import { onTickBatch } from "@/lib/tickBus";
import type { InstrumentRef, NativeIntervalCode, TickView } from "@/lib/types";
import { useApp } from "@/stores/app";
import { instrumentKey } from "@/stores/ticks";

export type BarListener = (bar: Bar, meta?: LiveBarMeta) => void;

/** One live subscription as the hub sees it. */
export interface LiveSink {
  onTick(t: TickView): void;
  /** The feed dropped and came back: reseed and ask the chart to repair. */
  resync(): void;
}

/** Index exchanges carry no traded volume. */
export function hasVolume(exchange: string): boolean {
  return !exchange.toUpperCase().endsWith("_INDEX");
}

/** UTC seconds of one session open of an exchange (2020-01-01, 09:15 or 09:00 IST). */
export function sessionAnchorSec(exchange: string): number {
  return (Date.UTC(2020, 0, 1) - IST_OFFSET_MS + sessionOpenOffsetMs(exchange)) / 1000;
}

/** The tick's own time in UTC seconds: last trade, else exchange time, else arrival. */
export function tickTimeSec(t: TickView): number {
  return Math.floor((t.lastTradeTimeMs ?? t.exchangeTimeMs ?? t.receivedAtMs) / 1000);
}

/** What a live stream gets from its window's hub. */
export interface StreamLink {
  /**
   * Kite's cumulative day volume last seen for the instrument while it had
   * live streams. The loading controller never passes cumDayVolumeSoFar, so
   * without this a new stream's first tick only sets the day-volume baseline
   * and its traded volume is lost.
   */
  cumDayVolume?: number;
  /** Receives every bar the stream emits (the hub's ring of tick-built bars). */
  record?: (bar: Bar) => void;
}

/**
 * Builds one native interval's live candles for one chart from ticks,
 * through the library's CandleBuilder: day-delta volume from Kite's
 * cumulative day volume, buckets anchored at the exchange session open (IST
 * midnight for 1d), late ticks dropped.
 */
export class LiveStream implements LiveSink {
  private readonly builder: CandleBuilder;
  private readonly calendar: SessionCalendar | null;
  private readonly volume: boolean;

  constructor(
    code: NativeIntervalCode,
    exchange: string,
    private readonly onBar: BarListener,
    private readonly opts: BarSubscriptionOptions = {},
    private readonly link: StreamLink = {},
  ) {
    const daily = code === "1d";
    this.calendar = daily ? null : calendarFor(exchange);
    this.volume = hasVolume(exchange);
    this.builder = new CandleBuilder({
      intervalSec: nativeIntervalSeconds(code),
      sessionAnchorSec: sessionAnchorSec(exchange),
      volumeMode: "day-delta",
      lateTickPolicy: "dropOlderThanPrevBar",
      ...(daily ? { bucketStart: (t: number) => istDayStartMs(t * 1000) / 1000 } : {}),
    });
    if (opts.seedFrom) {
      const baseline = this.volume ? (opts.cumDayVolumeSoFar ?? link.cumDayVolume) : undefined;
      this.builder.seed(opts.seedFrom, baseline);
    }
  }

  /** The bar the builder holds now (tests and diagnostics). */
  current(): Bar | null {
    return this.builder.current();
  }

  onTick(t: TickView): void {
    if (!(t.ltpPaise > 0)) return;
    const time = tickTimeSec(t);
    // A closing-price packet after the bell must not open a bar.
    if (this.calendar && !this.calendar.sessionAt(time)) return;
    const base: Tick = { time, price: t.ltpPaise / 100 };
    if (this.volume && t.volume !== undefined) base.cumDayVolume = t.volume;

    let last: CandleUpdate | null = null;
    // The highest and lowest prices since the previous batch widen the bar
    // (same time and day volume, so they add no volume). They are fed only
    // when the tick continues the current bar: on a rollover they may belong
    // to the bar that just closed, which the bar-close repair corrects.
    const current = this.builder.current();
    if (current !== null && this.builder.bucketStart(time) === current.time) {
      for (const p of [t.windowHighPaise, t.windowLowPaise]) {
        if (p === undefined || !(p > 0) || p === t.ltpPaise) continue;
        const u = this.builder.onTick({ ...base, price: p / 100 });
        if (u) last = u;
      }
    }
    const tick: Tick = t.oi !== undefined ? { ...base, oi: t.oi } : base;
    const u = this.builder.onTick(tick);
    if (u) last = u;
    if (!last) return;
    const bar: Bar = { ...last.bar };
    if (!this.volume) delete bar.volume;
    this.link.record?.({ ...bar });
    this.onBar(bar, { provisional: last.provisional === true });
  }

  resync(): void {
    // As the live-data guide says: reseed from the current bar so the bucket
    // opened after the gap is provisional, then let the chart refresh. The
    // day-volume baseline is left unset on purpose: the trades of the gap
    // belong to the buckets history fills, not to the bar after the gap, so
    // the first tick after it sets the baseline. The controller's onResync
    // refresh then opens a new stream seeded with the hub's baseline.
    const cur = this.builder.current();
    if (cur) this.builder.seed(cur);
    this.opts.onResync?.();
  }
}

/** Tick-built bars kept per instrument and native interval (the newest ones). */
export const RING_BARS = 500;
/** Instruments whose tick-built bars a hub keeps; the least recently fed is dropped first. */
export const RING_INSTRUMENTS = 32;

/** Bars a window's streams built, for answering repairs while history is refused (spec 3.8). */
export class BarRing {
  private readonly byKey = new Map<string, Map<NativeIntervalCode, Bar[]>>();

  record(key: string, code: NativeIntervalCode, bar: Bar): void {
    let codes = this.byKey.get(key);
    if (codes) {
      this.byKey.delete(key);
    } else {
      codes = new Map();
      while (this.byKey.size >= RING_INSTRUMENTS) {
        const oldest = this.byKey.keys().next().value;
        if (oldest === undefined) break;
        this.byKey.delete(oldest);
      }
    }
    this.byKey.set(key, codes);
    let ring = codes.get(code);
    if (!ring) {
      ring = [];
      codes.set(code, ring);
    }
    const tail = ring[ring.length - 1];
    if (tail && bar.time < tail.time) return;
    if (tail && tail.time === bar.time) ring[ring.length - 1] = bar;
    else ring.push(bar);
    if (ring.length > RING_BARS) ring.splice(0, ring.length - RING_BARS);
  }

  /** Copies of the bars with from <= time <= to (UTC seconds), oldest first. */
  bars(key: string, code: NativeIntervalCode, from: number, to: number): Bar[] {
    const ring = this.byKey.get(key)?.get(code) ?? [];
    return ring.filter((b) => b.time >= from && b.time <= to).map((b) => ({ ...b }));
  }
}

/** Fans one window's ticks out to its live streams and resyncs them after a feed drop. */
export class LiveHub {
  private readonly sinks = new Map<string, Set<LiveSink>>();
  private readonly cumVolume = new Map<string, number>();
  private readonly ring = new BarRing();
  private interrupted = false;
  private readonly stops: (() => void)[] = [];

  constructor() {
    this.stops.push(onTickBatch((batch) => this.onBatch(batch)));
    this.stops.push(useApp.subscribe((s, prev) => this.onApp(s, prev)));
  }

  /**
   * Kite's cumulative day volume last seen for an instrument that has live
   * streams; undefined when it has none, so a stale total never seeds a
   * stream after a pause in the instrument's ticks.
   */
  lastCumVolume(item: InstrumentRef): number | undefined {
    return this.cumVolume.get(instrumentKey(item));
  }

  /** Keeps a bar a stream built (see BarRing). */
  record(item: InstrumentRef, code: NativeIntervalCode, bar: Bar): void {
    this.ring.record(instrumentKey(item), code, bar);
  }

  /** The tick-built bars of an instrument and native interval with from <= time <= to. */
  recentBars(item: InstrumentRef, code: NativeIntervalCode, from: number, to: number): Bar[] {
    return this.ring.bars(instrumentKey(item), code, from, to);
  }

  /** Streams ticks of one instrument to a sink. Returns the call that stops it. */
  register(item: InstrumentRef, sink: LiveSink): () => void {
    const key = instrumentKey(item);
    let set = this.sinks.get(key);
    if (!set) {
      set = new Set();
      this.sinks.set(key, set);
    }
    set.add(sink);
    let done = false;
    return () => {
      if (done) return;
      done = true;
      const s = this.sinks.get(key);
      if (!s) return;
      s.delete(sink);
      if (s.size === 0) {
        this.sinks.delete(key);
        this.cumVolume.delete(key);
      }
    };
  }

  /** Live subscriptions in this window. */
  streamCount(): number {
    let n = 0;
    for (const s of this.sinks.values()) n += s.size;
    return n;
  }

  destroy(): void {
    for (const stop of this.stops) stop();
    this.stops.length = 0;
    this.sinks.clear();
    this.cumVolume.clear();
  }

  private onBatch(batch: readonly TickView[]): void {
    for (const t of batch) {
      const key = instrumentKey(t);
      const set = this.sinks.get(key);
      if (!set) continue;
      for (const sink of [...set]) sink.onTick(t);
      // After the fan-out: a stream opened later takes this total as the
      // baseline its first tick's volume is measured from.
      if (t.volume !== undefined && hasVolume(t.exchange)) this.cumVolume.set(key, t.volume);
    }
  }

  private resyncAll(): void {
    for (const set of [...this.sinks.values()]) for (const sink of [...set]) sink.resync();
  }

  private onApp(s: ReturnType<typeof useApp.getState>, prev: ReturnType<typeof useApp.getState>): void {
    // A new or ended Kite session reloads the charts instead (feed.ts).
    if (s.session.state !== "active" || s.session.generation !== prev.session.generation) this.interrupted = false;

    const dropped = s.md.state === "backoff" || s.md.state === "connecting";
    if (prev.md.state === "live" && dropped && this.streamCount() > 0) this.interrupted = true;

    if (s.md.state === "live" && prev.md.state !== "live" && this.interrupted) {
      this.interrupted = false;
      this.resyncAll();
      useChartStatus.getState().setReconnected(Date.now());
      return;
    }
    // ui:resync: the backend dropped events, ticks among them.
    if (s.resyncCount !== prev.resyncCount && this.streamCount() > 0) this.resyncAll();
  }
}
