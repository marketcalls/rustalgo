// Bar replay over the library's headless ReplayController (spec section 5.5).
// No React here: ReplayBar draws the transport and drives this wrapper.
//
// Order that matters: live data is fenced (dataController.setPaused(true))
// before replay takes the series, and on exit replay is stopped first and the
// live data resumed after, as the library requires.

import { ReplayController, type Bar, type ReplayScheduler, type ReplayState } from "openalgo-charts";
import type { Widget } from "openalgo-charts/widget";

import { IST_OFFSET_MS } from "@/lib/format";

declare module "openalgo-charts" {
  interface ChartEventMap {
    "replay:start": ReplayState;
    "replay:frame": ReplayState;
    "replay:play": ReplayState;
    "replay:pause": ReplayState;
    "replay:end": ReplayState;
    "replay:stop": ReplayState;
  }
}

export const REPLAY_SPEEDS: readonly number[] = [0.5, 1, 2, 4, 8, 16];
/** Bars before the last one where replay starts when the user picks nothing. */
export const DEFAULT_START_BACK = 100;
/** Wall-clock ms per bar at speed 1. */
export const REPLAY_BAR_MS = 1000;

/**
 * Drives playback from requestAnimationFrame. Armed by Play, cancelled by
 * Pause, Stop, End, Exit or unmount. The library computes the bars owed from
 * its own clock, so frame pacing plays at the requested speed. This is the
 * one user-armed animation clock in our code; it reads no data.
 */
export const rafScheduler: ReplayScheduler = (cb) => {
  let active = true;
  let id = 0;
  const loop = () => {
    if (!active) return;
    cb();
    if (active) id = requestAnimationFrame(loop);
  };
  id = requestAnimationFrame(loop);
  return () => {
    active = false;
    cancelAnimationFrame(id);
  };
};

/** Index of the last bar whose time is at or before timeSec; 0 when every bar is later. */
export function lastIndexAtOrBefore(bars: readonly { time: number }[], timeSec: number): number {
  let lo = 0;
  let hi = bars.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (bars[mid].time <= timeSec) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return Math.max(0, found);
}

/** The default start: DEFAULT_START_BACK bars before the last bar, or bar 0. */
export function defaultStartIndex(total: number): number {
  return Math.max(0, total - 1 - DEFAULT_START_BACK);
}

/** Next or previous speed in REPLAY_SPEEDS. */
export function shiftSpeed(speed: number, dir: 1 | -1): number {
  const i = REPLAY_SPEEDS.indexOf(speed);
  const at = i < 0 ? REPLAY_SPEEDS.indexOf(1) : i;
  return REPLAY_SPEEDS[Math.min(REPLAY_SPEEDS.length - 1, Math.max(0, at + dir))];
}

/** "YYYY-MM-DD HH:MM" (or "YYYY-MM-DD") read as IST, to UTC seconds; null when it does not parse. */
export function parseIstDateTime(text: string): number | null {
  const m = /^\s*(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{1,2}):(\d{2}))?\s*$/.exec(text);
  if (!m) return null;
  const [y, mo, d, h, mi] = [Number(m[1]), Number(m[2]), Number(m[3]), Number(m[4] ?? 0), Number(m[5] ?? 0)];
  if (mo < 1 || mo > 12 || d < 1 || d > 31 || h > 23 || mi > 59) return null;
  return (Date.UTC(y, mo - 1, d, h, mi) - IST_OFFSET_MS) / 1000;
}

const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/** UTC seconds as "DD MON YYYY HH:MM" in IST. */
export function formatBarTimeIst(timeSec: number): string {
  const d = new Date(timeSec * 1000 + IST_OFFSET_MS);
  const p = (n: number) => n.toString().padStart(2, "0");
  return `${p(d.getUTCDate())} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()} ${p(d.getUTCHours())}:${p(d.getUTCMinutes())}`;
}

/** The bars the chart holds now: the loading controller's, else the series'. */
export function snapshotBars(widget: Widget): Bar[] {
  const fromController = widget.dataController?.bars();
  return [...(fromController && fromController.length > 0 ? fromController : widget.series.getData())];
}

/**
 * Stops live chart writes while a replay is chosen or played; the live store
 * keeps collecting. The widget's alerts pause too: the library suspends them
 * itself only from replay:start, so the choose-start phase needs the host
 * pause (market-replay guide).
 */
export function fenceLive(widget: Widget): void {
  if (widget.isDestroyed) return;
  widget.alerts.setPaused(true);
  widget.dataController?.setPaused(true);
}

/**
 * Lets live chart writes through again, with what arrived meanwhile, and
 * then resumes the alerts. Callers stop replay before this.
 */
export function unfenceLive(widget: Widget): void {
  if (widget.isDestroyed) return;
  widget.dataController?.setPaused(false);
  widget.alerts.setPaused(false);
}

export interface ReplayView extends ReplayState {
  ended: boolean;
}

/** One replay on one widget. Constructing it enters replay. */
export class ReplaySession {
  readonly bars: readonly Bar[];
  private readonly controller: ReplayController;
  private readonly listeners = new Set<(v: ReplayView) => void>();
  private readonly offs: (() => void)[] = [];
  private ended = false;
  private closed = false;
  private speed: number;

  constructor(
    readonly widget: Widget,
    startIndex: number,
    speed = 1,
    bars?: readonly Bar[],
  ) {
    this.bars = bars ?? snapshotBars(widget);
    this.speed = speed;
    const chart = widget.chart;
    const emit = () => this.emit();
    this.offs.push(chart.on("replay:frame", () => {
      this.ended = false;
      emit();
    }));
    this.offs.push(chart.on("replay:play", emit));
    this.offs.push(chart.on("replay:pause", emit));
    this.offs.push(chart.on("replay:end", () => {
      this.ended = true;
      emit();
    }));
    this.offs.push(chart.on("replay:stop", emit));
    this.controller = new ReplayController(chart, {
      series: widget.series,
      bars: this.bars,
      startIndex,
      barMs: REPLAY_BAR_MS,
      speed,
      scheduler: rafScheduler,
    });
  }

  view(): ReplayView {
    return { ...this.controller.state(), ended: this.ended };
  }

  subscribe(cb: (v: ReplayView) => void): () => void {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }

  get isClosed(): boolean {
    return this.closed;
  }

  play(): void {
    if (this.closed) return;
    this.controller.play({ speed: this.speed });
  }

  pause(): void {
    if (!this.closed) this.controller.pause();
  }

  toggle(): void {
    if (this.view().playing) this.pause();
    else this.play();
  }

  step(): void {
    if (!this.closed) this.controller.step();
  }

  stepBack(): void {
    if (this.closed) return;
    this.ended = false;
    this.controller.stepBack();
  }

  seek(index: number): void {
    if (this.closed) return;
    this.ended = false;
    this.controller.seek(index);
  }

  /** Seeks to the last bar at or before timeSec. */
  seekTime(timeSec: number): void {
    this.seek(lastIndexAtOrBefore(this.bars, timeSec));
  }

  setSpeed(speed: number): void {
    this.speed = speed;
    if (this.closed) return;
    if (this.view().playing) this.controller.play({ speed });
    else this.emit();
  }

  currentSpeed(): number {
    return this.speed;
  }

  /** Leaves replay: stop first, then let live data through. Safe to call twice. */
  exit(): void {
    if (this.closed) return;
    this.closed = true;
    if (!this.widget.isDestroyed) {
      this.controller.stop();
      unfenceLive(this.widget);
    }
    for (const off of this.offs) off();
    this.offs.length = 0;
    this.listeners.clear();
  }

  /** The chart was destroyed: the library ended replay itself; only our state is cleared. */
  abandon(): void {
    this.closed = true;
    for (const off of this.offs) off();
    this.offs.length = 0;
    this.listeners.clear();
  }

  private emit(): void {
    const v = { ...this.view(), speed: this.speed };
    for (const cb of [...this.listeners]) cb(v);
  }
}

// One replay at a time per window. ReplayBar registers how to end it so a
// chart launch or a layout change can end it first.
let active: { widget: Widget; end: () => void } | null = null;

export function registerActiveReplay(widget: Widget, end: () => void): () => void {
  const entry = { widget, end };
  active = entry;
  return () => {
    if (active === entry) active = null;
  };
}

/** Ends the window's replay if it runs on this widget (or on any widget when none is given). */
export function endReplay(widget?: Widget): void {
  if (!active) return;
  if (widget && active.widget !== widget) return;
  const { end } = active;
  active = null;
  end();
}

export function replayWidget(): Widget | null {
  return active?.widget ?? null;
}
