// Root of a pop-out chart window (labels chart-1 to chart-8, spec sections
// 4.5 and 5.3): a thin header, the notices, one openalgo-charts widget and
// the replay transport. The window learns what to show from
// get_chart_window_init and reports the user's symbol and interval changes
// back with set_chart_window_instrument, so the native title follows.

import {
  createIndexedDbWidgetStorage,
  createWidget,
  type Widget,
  type WidgetOptions,
} from "openalgo-charts/widget";
import { useCallback, useEffect, useRef, useState } from "react";

import { CHART_ATTRIBUTION, ThemeBridge, reloadWidgets } from "./ChartDesk";
import { ChartNotices } from "./ChartNotices";
import { ReplayBar } from "./ReplayBar";
import { StatusChips } from "@/components/layout/StatusChips";
import { Toasts } from "@/components/layout/Toasts";
import { Button } from "@/components/ui/button";
import { paneFeed, releasePaneFeeds } from "@/charts/feed";
import { ipcIntervalCode } from "@/charts/intervals";
import { baseWidgetOptions } from "@/charts/options";
import { reloadHistory } from "@/charts/reload";
import { ensureIntervalCode, loadChartTiers } from "@/charts/setup";
import { endReplay, replayWidget } from "@/charts/replay";
import { useChartStatus } from "@/charts/status";
import { startChartWindowPipeline, type ChartWindowStart } from "@/lib/events";
import { setChartWindowInstrument } from "@/lib/ipc";
import type { ChartWindowView } from "@/lib/types";
import { useApp } from "@/stores/app";

const STORAGE_DB = "rustalgo-charts";

let pipeline: Promise<{ stop: () => void; start: ChartWindowStart }> | null = null;

function startOnce() {
  pipeline ??= startChartWindowPipeline();
  return pipeline;
}

function slotOf(label: string): string {
  const m = /^chart-(\d+)$/.exec(label);
  return m ? m[1] : label;
}

interface Shown {
  symbol: string;
  exchange: string;
  interval: string;
}

function ChartWindowBody({ label, init }: { label: string; init: ChartWindowView }) {
  const host = useRef<HTMLDivElement>(null);
  const widgetRef = useRef<Widget | null>(null);
  const bridge = useRef(new ThemeBridge());
  const [ready, setReady] = useState(false);
  const [buildError, setBuildError] = useState<string | null>(null);
  const [shown, setShown] = useState<Shown>({ symbol: init.symbol, exchange: init.exchange, interval: init.interval });
  const [replaying, setReplaying] = useState<Widget | null>(null);
  const theme = useApp((s) => s.theme);
  const reloadSeq = useChartStatus((s) => s.reloadSeq);

  useEffect(() => {
    document.title = `RustAlgo chart - ${shown.symbol} ${shown.exchange} ${shown.interval}`;
  }, [shown]);

  // Build the widget once the container has a size.
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let cancelled = false;
    let widget: Widget | null = null;
    const offs: (() => void)[] = [];

    const build = async () => {
      try {
        await loadChartTiers();
        if (cancelled) return;
        ensureIntervalCode(init.interval);
        const options: WidgetOptions = {
          ...baseWidgetOptions(useApp.getState().theme, () => widgetRef.current?.exchange() || init.exchange),
          feed: paneFeed(label, "single"),
          symbol: init.symbol,
          exchange: init.exchange,
          interval: init.interval,
          persist: `rustalgo-popout-${slotOf(label)}`,
          storage: createIndexedDbWidgetStorage(indexedDB, STORAGE_DB),
          bottombar: true,
        };
        const w = createWidget(el, options);
        widget = w;
        widgetRef.current = w;
        offs.push(w.on("theme", ({ theme: t }) => bridge.current.fromChart(t)));
        await w.ready;
        if (cancelled || w.isDestroyed) return;
        // The window always opens on what was asked for, whatever the slot restored.
        if (w.symbol() !== init.symbol || w.exchange() !== init.exchange) w.setSymbol(init.symbol, init.exchange);
        if (w.interval() !== init.interval) w.setInterval(init.interval);
        bridge.current.apply(w, useApp.getState().theme);
        const report = () => {
          const code = w.interval();
          setShown({ symbol: w.symbol(), exchange: w.exchange(), interval: code });
          // The dialog's "D", "2D", "W" and "2W" cross IPC as "1d", "2d", "1w" and "2w".
          const wire = ipcIntervalCode(code);
          if (!w.symbol() || wire === undefined) return;
          void setChartWindowInstrument({ symbol: w.symbol(), exchange: w.exchange() }, wire).catch(() => undefined);
        };
        offs.push(w.on("symbol", report));
        offs.push(w.on("interval", report));
        setReady(true);
      } catch (e) {
        if (!cancelled) setBuildError(e instanceof Error ? e.message : String(e));
      }
    };

    const observer = new ResizeObserver((entries) => {
      const box = entries[0]?.contentRect;
      if (!box || box.width <= 0 || box.height <= 0) return;
      observer.disconnect();
      void build();
    });
    observer.observe(el);

    return () => {
      cancelled = true;
      observer.disconnect();
      for (const off of offs) off();
      endReplay();
      setReplaying(null);
      setReady(false);
      if (widget && !widget.isDestroyed) widget.destroy();
      releasePaneFeeds(label);
      if (widgetRef.current === widget) widgetRef.current = null;
    };
  }, [label, init]);

  useEffect(() => {
    const w = widgetRef.current;
    if (!ready || !w || w.isDestroyed) return;
    bridge.current.apply(w, theme);
  }, [theme, ready]);

  const lastReload = useRef(reloadSeq);
  useEffect(() => {
    if (reloadSeq === lastReload.current) return;
    lastReload.current = reloadSeq;
    const w = widgetRef.current;
    if (ready && w && !w.isDestroyed) void reloadHistory(w);
  }, [reloadSeq, ready]);

  const reloadCharts = useCallback(() => {
    useChartStatus.getState().setReconnected(null);
    const w = widgetRef.current;
    if (w) reloadWidgets([w]);
  }, []);

  const toggleReplay = useCallback(() => {
    if (replayWidget()) {
      endReplay();
      return;
    }
    const w = widgetRef.current;
    if (w && !w.isDestroyed) setReplaying(w);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || e.key.toLowerCase() !== "r") return;
      const el = e.target as HTMLElement | null;
      const tag = el?.tagName?.toLowerCase();
      if (tag === "input" || tag === "select" || tag === "textarea" || el?.isContentEditable) return;
      // While a replay plays, ReplayBar takes Alt+R first; while it waits for
      // a start, this ends it (toggleReplay ends a replay that is open).
      e.preventDefault();
      toggleReplay();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggleReplay]);

  return (
    <div className="flex h-full flex-col">
      <header className="flex h-11 shrink-0 items-center gap-3 border-b bg-card px-3">
        <span className="text-sm font-semibold whitespace-nowrap">RustAlgo chart</span>
        <span className="text-sm whitespace-nowrap tabular-nums">
          {shown.symbol || "--"} {shown.exchange} {shown.interval}
        </span>
        <StatusChips interactive={false} show={["kite", "feed"]} />
        <Button size="sm" variant="outline" className="h-8" disabled={!ready} onClick={toggleReplay} title="Alt+R">
          {replaying ? "Exit replay" : "Replay"}
        </Button>
        <Button size="sm" variant="outline" className="h-8" disabled={!ready} onClick={reloadCharts}>
          Reload
        </Button>
        <span className="ml-auto text-xs whitespace-nowrap text-muted-foreground">{CHART_ATTRIBUTION}</span>
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-2 p-2">
        <ChartNotices mainWindow={false} deskError={buildError} />
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-md border bg-card">
          <div ref={host} className="relative min-h-0 flex-1" />
          {replaying && <ReplayBar widget={replaying} active onClose={() => setReplaying(null)} />}
        </div>
      </div>
    </div>
  );
}

export function ChartWindowRoot({ label }: { label: string }) {
  const [start, setStart] = useState<ChartWindowStart | null>(null);

  useEffect(() => {
    let alive = true;
    void startOnce().then((r) => {
      if (alive) setStart(r.start);
    });
    return () => {
      alive = false;
    };
  }, []);

  return (
    <>
      {start === null ? (
        <div className="flex h-full items-center justify-center text-sm text-muted-foreground">Opening the chart</div>
      ) : start.ok ? (
        <ChartWindowBody label={label} init={start.view} />
      ) : (
        <div className="flex h-full items-center justify-center p-6">
          <p className="max-w-md text-center text-sm">This chart window lost its instrument. Close it and pop the chart out again.</p>
        </div>
      )}
      <Toasts />
    </>
  );
}

export default ChartWindowRoot;
