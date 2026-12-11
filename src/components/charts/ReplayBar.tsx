// Bar replay transport (spec section 5.5), drawn by us over the library's
// headless ReplayController. Text buttons only. Opening the bar fences the
// chart's live data; leaving it stops replay first and then lets the live
// data through again. Playback is armed only between Play and Pause, Stop,
// End, Exit or unmount (requestAnimationFrame, see src/charts/replay.ts).

import type { Widget } from "openalgo-charts/widget";
import { useCallback, useEffect, useRef, useState } from "react";

import { NativeSelect } from "@/components/common/NativeSelect";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  REPLAY_SPEEDS,
  ReplaySession,
  defaultStartIndex,
  fenceLive,
  formatBarTimeIst,
  lastIndexAtOrBefore,
  parseIstDateTime,
  registerActiveReplay,
  shiftSpeed,
  snapshotBars,
  unfenceLive,
  type ReplayView,
} from "@/charts/replay";
import { formatCount } from "@/lib/format";

function inTextField(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || !el.tagName) return false;
  const tag = el.tagName.toLowerCase();
  return tag === "input" || tag === "select" || tag === "textarea" || el.isContentEditable;
}

function speedLabel(s: number): string {
  return `${s}x`;
}

interface ReplayBarProps {
  widget: Widget;
  /**
   * False while the bar's chart is hidden (the main window shows another
   * page): the replay keys are then left to that page.
   */
  active?: boolean;
  /** Called after the replay ended for any reason; the host removes the bar. */
  onClose: () => void;
}

export function ReplayBar({ widget, active = true, onClose }: ReplayBarProps) {
  const [session, setSession] = useState<ReplaySession | null>(null);
  const [view, setView] = useState<ReplayView | null>(null);
  const [speed, setSpeed] = useState(1);
  const [pickedTime, setPickedTime] = useState<number | null>(null);
  const [dateText, setDateText] = useState("");
  const [barText, setBarText] = useState("");
  const [message, setMessage] = useState<string | null>(null);
  const [label] = useState(() => `${widget.symbol()} ${widget.exchange()} ${widget.interval()}`.trim());
  const sessionRef = useRef<ReplaySession | null>(null);
  const closedRef = useRef(false);
  const barRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  useEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);

  /** Ends replay (stop, then resume live data) and closes the bar. */
  const finish = useCallback(() => {
    if (closedRef.current) return;
    closedRef.current = true;
    const s = sessionRef.current;
    sessionRef.current = null;
    if (s) s.exit();
    else unfenceLive(widget);
    onCloseRef.current();
  }, [widget]);

  // Fence live data while the bar is open; end replay on symbol or interval
  // change, chart destruction, window unload and unmount.
  useEffect(() => {
    closedRef.current = false;
    fenceLive(widget);
    const unregister = registerActiveReplay(widget, finish);
    const offSymbol = widget.on("symbol", () => finish());
    const offInterval = widget.on("interval", () => finish());
    const offDestroy = widget.chart.on("destroy", () => {
      // The library ended the replay with the chart; only our state is cleared.
      sessionRef.current?.abandon();
      sessionRef.current = null;
      if (!closedRef.current) {
        closedRef.current = true;
        onCloseRef.current();
      }
    });
    const onUnload = () => finish();
    window.addEventListener("pagehide", onUnload);
    return () => {
      window.removeEventListener("pagehide", onUnload);
      offSymbol();
      offInterval();
      offDestroy();
      unregister();
      const s = sessionRef.current;
      sessionRef.current = null;
      if (s) s.exit();
      else unfenceLive(widget);
    };
  }, [widget, finish]);

  // Choose start: a click on the chart picks the last bar at or before it.
  useEffect(() => {
    if (session) return;
    return widget.chart.on("click", (e) => {
      if (Number.isFinite(e.time)) {
        setPickedTime(e.time);
        setMessage(null);
      }
    });
  }, [widget, session]);

  // Follow the session's state.
  useEffect(() => {
    if (!session) return;
    setView(session.view());
    return session.subscribe(setView);
  }, [session]);

  const start = useCallback(() => {
    const bars = snapshotBars(widget);
    if (bars.length === 0) {
      setMessage("This chart has no bars loaded yet. Wait for history or ticks, then start again.");
      return;
    }
    let index = defaultStartIndex(bars.length);
    if (pickedTime !== null) index = lastIndexAtOrBefore(bars, pickedTime);
    const s = new ReplaySession(widget, index, speed, bars);
    sessionRef.current = s;
    setSession(s);
  }, [widget, pickedTime, speed]);

  const pickDate = () => {
    const t = parseIstDateTime(dateText);
    if (t === null) {
      setMessage("Enter the date as YYYY-MM-DD HH:MM (IST).");
      return null;
    }
    setMessage(null);
    return t;
  };

  const pickBar = (total: number) => {
    const n = Number(barText);
    if (!Number.isInteger(n) || n < 1 || n > total) {
      setMessage(`Enter a bar number from 1 to ${formatCount(total)}.`);
      return null;
    }
    setMessage(null);
    return n - 1;
  };

  const changeSpeed = useCallback(
    (next: number) => {
      setSpeed(next);
      sessionRef.current?.setSpeed(next);
    },
    [],
  );

  // Replay keys while a session runs and the chart is shown; captured so the
  // chart does not also pan.
  useEffect(() => {
    if (!session || !active) return;
    const onKey = (e: KeyboardEvent) => {
      const inBar = barRef.current?.contains(e.target as Node | null) ?? false;
      if (e.key === "Escape" && inBar) {
        e.preventDefault();
        e.stopPropagation();
        finish();
        return;
      }
      if (inTextField(e.target)) return;
      let handled = true;
      if (e.altKey && !e.ctrlKey && !e.metaKey && (e.key === "r" || e.key === "R")) finish();
      else if (e.key === " " && !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) session.toggle();
      else if (e.shiftKey && !e.altKey && !e.ctrlKey && e.key === "ArrowRight") session.step();
      else if (e.shiftKey && !e.altKey && !e.ctrlKey && e.key === "ArrowLeft") session.stepBack();
      else if (e.shiftKey && !e.altKey && !e.ctrlKey && e.key === "ArrowUp") changeSpeed(shiftSpeed(session.currentSpeed(), 1));
      else if (e.shiftKey && !e.altKey && !e.ctrlKey && e.key === "ArrowDown") changeSpeed(shiftSpeed(session.currentSpeed(), -1));
      else handled = false;
      if (handled) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [session, active, finish, changeSpeed]);

  const speedSelect = (
    <NativeSelect
      aria-label="Replay speed"
      className="w-20 shrink-0"
      value={String(speed)}
      onChange={(e) => changeSpeed(Number(e.target.value))}
    >
      {REPLAY_SPEEDS.map((s) => (
        <option key={s} value={String(s)}>
          {speedLabel(s)}
        </option>
      ))}
    </NativeSelect>
  );

  if (!session || !view) {
    return (
      <div
        ref={barRef}
        role="toolbar"
        aria-label="Replay start"
        className="flex shrink-0 flex-wrap items-center gap-2 border-t bg-card px-3 py-2 text-sm"
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            finish();
          }
        }}
      >
        <span className="font-medium">Replay: {label}</span>
        <span className="text-muted-foreground">
          Choose where replay starts: click a bar on the chart, or enter a date and time (IST).
        </span>
        <Input
          aria-label="Replay start date and time (IST)"
          placeholder="YYYY-MM-DD HH:MM"
          className="h-8 w-40"
          value={dateText}
          onChange={(e) => setDateText(e.target.value)}
          onBlur={() => {
            if (dateText.trim()) {
              const t = pickDate();
              if (t !== null) setPickedTime(t);
            }
          }}
        />
        <Input
          aria-label="Replay start bar number"
          placeholder="Bar number"
          inputMode="numeric"
          className="h-8 w-28"
          value={barText}
          onChange={(e) => setBarText(e.target.value)}
          onBlur={() => {
            if (!barText.trim()) return;
            const bars = snapshotBars(widget);
            const i = pickBar(bars.length);
            if (i !== null && bars[i]) setPickedTime(bars[i].time);
          }}
        />
        {speedSelect}
        <span className="tabular-nums text-muted-foreground">
          {pickedTime !== null ? `Starts at ${formatBarTimeIst(pickedTime)} IST` : "Starts 100 bars before the last bar"}
        </span>
        <div className="ml-auto flex gap-2">
          <Button size="sm" className="h-8" onClick={start}>
            Start
          </Button>
          <Button size="sm" variant="outline" className="h-8" onClick={finish}>
            Cancel
          </Button>
        </div>
        {message && <p className="w-full text-xs text-loss">{message}</p>}
      </div>
    );
  }

  const total = view.total;
  const barTime = view.bar ? formatBarTimeIst(view.bar.time) : "--";
  return (
    <div ref={barRef} role="toolbar" aria-label="Replay" className="flex shrink-0 flex-col gap-2 border-t bg-card px-3 py-2 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-medium">Replay: {label}</span>
        <span className="tabular-nums">{barTime} IST</span>
        <span className="tabular-nums text-muted-foreground">
          Bar {formatCount(view.index + 1)} of {formatCount(total)}
        </span>
        <span className="text-muted-foreground">Live updates paused</span>
        <div className="ml-auto flex flex-wrap gap-2">
          <Button size="sm" variant="outline" className="h-8" aria-label="Step back one bar" onClick={() => session.stepBack()}>
            Step back
          </Button>
          <Button
            size="sm"
            className="h-8 w-20"
            aria-label={view.playing ? "Pause replay" : "Play replay"}
            disabled={view.ended && !view.playing}
            onClick={() => session.toggle()}
          >
            {view.playing ? "Pause" : "Play"}
          </Button>
          <Button
            size="sm"
            variant="outline"
            className="h-8"
            aria-label="Step forward one bar"
            disabled={view.ended}
            onClick={() => session.step()}
          >
            Step
          </Button>
          {speedSelect}
          <Button size="sm" variant="outline" className="h-8" onClick={finish}>
            Exit replay
          </Button>
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <input
          type="range"
          aria-label="Replay position"
          className="min-w-48 flex-1 accent-primary"
          min={0}
          max={Math.max(0, total - 1)}
          value={Math.max(0, view.index)}
          onChange={(e) => session.seek(Number(e.target.value))}
        />
        <span className="text-muted-foreground">Go to</span>
        <Input
          aria-label="Go to date and time (IST)"
          placeholder="YYYY-MM-DD HH:MM"
          className="h-8 w-40"
          value={dateText}
          onChange={(e) => setDateText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              const t = pickDate();
              if (t !== null) session.seekTime(t);
            }
          }}
        />
        <Input
          aria-label="Go to bar number"
          placeholder="Bar number"
          inputMode="numeric"
          className="h-8 w-28"
          value={barText}
          onChange={(e) => setBarText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              const i = pickBar(total);
              if (i !== null) session.seek(i);
            }
          }}
        />
        <Button
          size="sm"
          variant="outline"
          className="h-8"
          onClick={() => {
            if (dateText.trim()) {
              const t = pickDate();
              if (t !== null) session.seekTime(t);
            } else if (barText.trim()) {
              const i = pickBar(total);
              if (i !== null) session.seek(i);
            } else {
              setMessage("Enter a date and time or a bar number to go to.");
            }
          }}
        >
          Go
        </Button>
      </div>
      {view.ended && <p className="text-xs text-muted-foreground">End of loaded history. Exit replay to return to live.</p>}
      {message && <p className="text-xs text-loss">{message}</p>}
    </div>
  );
}
