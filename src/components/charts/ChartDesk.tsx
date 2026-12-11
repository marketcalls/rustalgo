// The main window's chart desk (spec sections 2.2, 5.2 to 5.7): a grid of 1 to
// 16 openalgo-charts widgets with the library's grid bar and bottom bar, our
// notices strip and our replay transport. View only: nothing here can place
// or manage an order.
//
// The grid is built once its container has a size (one ResizeObserver
// callback, then disconnected) and lives as long as the Charts page, which
// stays mounted while other pages show. Layouts, drawings and chart states
// persist in IndexedDB ("rustalgo-charts", namespace "rustalgo-desk").

import {
  createChartGrid,
  createIndexedDbWidgetStorage,
  type ChartGrid,
  type ChartGridOptions,
  type Widget,
} from "openalgo-charts/widget";
import { useCallback, useEffect, useRef, useState } from "react";

import { ChartNotices } from "./ChartNotices";
import { ReplayBar } from "./ReplayBar";
import { Button } from "@/components/ui/button";
import { paneFeed, releasePaneFeeds, resetWindowHistory } from "@/charts/feed";
import { ipcIntervalCode } from "@/charts/intervals";
import { baseWidgetOptions } from "@/charts/options";
import { reloadHistory } from "@/charts/reload";
import { ensureIntervalCode, loadChartTiers } from "@/charts/setup";
import { endReplay, replayWidget } from "@/charts/replay";
import { useChartStatus } from "@/charts/status";
import { appChartTheme } from "@/charts/theme";
import { getDashboardInstrument } from "@/lib/ipc";
import type { Theme } from "@/lib/utils";
import { useApp } from "@/stores/app";
import { popOutChart, useCharts } from "@/stores/charts";

export const CHART_ATTRIBUTION = "Charts: openalgo-charts (Apache-2.0)";
const STORAGE_DB = "rustalgo-charts";
const DESK_NAMESPACE = "rustalgo-desk";

function inTextField(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || !el.tagName) return false;
  const tag = el.tagName.toLowerCase();
  return tag === "input" || tag === "select" || tag === "textarea" || el.isContentEditable;
}

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message.replace(/\.$/, "");
  return String(e);
}

/** Applies a theme to a grid or widget without echoing its theme event back to the app. */
export class ThemeBridge {
  private applying = false;

  apply(target: { setTheme: (t: ReturnType<typeof appChartTheme>) => void }, theme: Theme): void {
    this.applying = true;
    try {
      target.setTheme(appChartTheme(theme));
    } finally {
      this.applying = false;
    }
  }

  /** The chart's own theme button changed the theme: follow it in the app. */
  fromChart(theme: Theme): void {
    if (this.applying) return;
    if (useApp.getState().theme !== theme) useApp.getState().setTheme(theme);
  }
}

/**
 * The Reload action (spec sections 3.5 and 3.8): history may be asked again
 * after a refusal, the warm cache is dropped, and every chart of the window
 * loads its whole window from history again (not a tail refresh).
 */
export function reloadWidgets(widgets: readonly Widget[]): void {
  resetWindowHistory();
  for (const w of widgets) {
    if (!w.isDestroyed) void reloadHistory(w);
  }
}

export function ChartDesk() {
  const host = useRef<HTMLDivElement>(null);
  const gridRef = useRef<ChartGrid | null>(null);
  const bridge = useRef(new ThemeBridge());
  const [ready, setReady] = useState(false);
  const [deskError, setDeskError] = useState<string | null>(null);
  const [buildSeq, setBuildSeq] = useState(0);
  const [replaying, setReplaying] = useState<Widget | null>(null);
  const theme = useApp((s) => s.theme);
  const page = useApp((s) => s.page);
  const pending = useCharts((s) => s.pending);
  const reloadSeq = useChartStatus((s) => s.reloadSeq);

  // Build the grid once the container has a size; destroy it on unmount.
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let cancelled = false;
    let grid: ChartGrid | null = null;
    let offTheme: (() => void) | null = null;

    const build = async () => {
      let symbol = "";
      let exchange = "";
      try {
        const inst = await getDashboardInstrument();
        symbol = inst.symbol;
        exchange = inst.exchange;
      } catch {
        // Logged out or no master contract: nothing loads until the user picks a symbol.
      }
      if (cancelled) return;
      try {
        await loadChartTiers();
        if (cancelled) return;
        const options: ChartGridOptions = {
          ...baseWidgetOptions(useApp.getState().theme, () => {
            const g = gridRef.current;
            return g && !g.isDestroyed ? g.active().widget.exchange() : "NSE";
          }),
          feed: ({ id }) => paneFeed("main", id),
          symbol,
          exchange,
          preset: "1x1",
          links: { crosshair: true, viewport: false },
          toolbar: true,
          bottombar: true,
          persist: DESK_NAMESPACE,
          storage: createIndexedDbWidgetStorage(indexedDB, STORAGE_DB),
          compactWidth: 0,
        };
        grid = createChartGrid(el, options);
        gridRef.current = grid;
        const g = grid;
        const offThemeEvent = g.on("theme", ({ theme: t }) => bridge.current.fromChart(t));
        // A smaller layout removes panes: their feeds are destroyed, which
        // cancels their requests and releases their live subscriptions.
        const offLayout = g.on("layout", () => {
          if (g.isDestroyed) return;
          releasePaneFeeds("main", new Set(g.cells().map((c) => c.id)));
        });
        offTheme = () => {
          offThemeEvent();
          offLayout();
        };
        await grid.ready;
        if (cancelled || grid.isDestroyed) return;
        // A restored desk carries the theme it was saved with.
        bridge.current.apply(grid, useApp.getState().theme);
        setDeskError(null);
        setReady(true);
      } catch (e) {
        if (!cancelled) setDeskError(errorText(e));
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
      offTheme?.();
      endReplay();
      setReplaying(null);
      setReady(false);
      if (grid && !grid.isDestroyed) grid.destroy();
      releasePaneFeeds("main");
      if (gridRef.current === grid) gridRef.current = null;
    };
  }, [buildSeq]);

  // App theme to chart theme.
  useEffect(() => {
    const grid = gridRef.current;
    if (!ready || !grid || grid.isDestroyed) return;
    bridge.current.apply(grid, theme);
  }, [theme, ready]);

  // Chart launches from the Watchlist, Positions and Orders pages.
  useEffect(() => {
    const grid = gridRef.current;
    if (!ready || !grid || grid.isDestroyed || !pending) return;
    const launch = useCharts.getState().takePending();
    if (!launch) return;
    const widget = grid.active().widget;
    endReplay(widget);
    if (widget.symbol() !== launch.symbol || widget.exchange() !== launch.exchange) {
      widget.setSymbol(launch.symbol, launch.exchange);
    }
    if (launch.interval && widget.interval() !== launch.interval) {
      ensureIntervalCode(launch.interval);
      widget.setInterval(launch.interval);
    }
  }, [pending, ready]);

  // Every chart reloads once after a new Kite session (the hub raises reloadSeq).
  const lastReload = useRef(reloadSeq);
  useEffect(() => {
    if (reloadSeq === lastReload.current) return;
    lastReload.current = reloadSeq;
    const grid = gridRef.current;
    if (!ready || !grid || grid.isDestroyed) return;
    for (const cell of grid.cells()) if (!cell.widget.isDestroyed) void reloadHistory(cell.widget);
  }, [reloadSeq, ready]);

  const reloadCharts = useCallback(() => {
    const grid = gridRef.current;
    useChartStatus.getState().setReconnected(null);
    if (!grid || grid.isDestroyed) return;
    reloadWidgets(grid.cells().map((c) => c.widget));
  }, []);

  const popOutActive = useCallback(() => {
    const grid = gridRef.current;
    if (!grid || grid.isDestroyed) return;
    const w = grid.active().widget;
    if (!w.symbol()) return;
    void popOutChart({ symbol: w.symbol(), exchange: w.exchange() }, ipcIntervalCode(w.interval()));
  }, []);

  const toggleReplay = useCallback(() => {
    if (replayWidget()) {
      endReplay();
      return;
    }
    const grid = gridRef.current;
    if (!grid || grid.isDestroyed) return;
    setReplaying(grid.active().widget);
  }, []);

  // Alt+P pops out the active chart, Alt+R starts or exits replay (main window,
  // Charts page shown, focus not in a text field). While a replay plays,
  // ReplayBar takes Alt+R first; while it waits for a start, this ends it.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (useApp.getState().page !== "charts" || inTextField(e.target)) return;
      const key = e.key.toLowerCase();
      if (key === "p") {
        e.preventDefault();
        popOutActive();
      } else if (key === "r") {
        e.preventDefault();
        toggleReplay();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [popOutActive, toggleReplay]);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 p-3">
      <div className="flex shrink-0 flex-wrap items-center gap-2">
        <h1 className="text-lg font-semibold">Charts</h1>
        <Button size="sm" variant="outline" className="h-8" disabled={!ready} onClick={toggleReplay} title="Alt+R">
          {replaying ? "Exit replay" : "Replay"}
        </Button>
        <Button size="sm" variant="outline" className="h-8" disabled={!ready} onClick={popOutActive} title="Alt+P">
          Pop out
        </Button>
        <Button size="sm" variant="outline" className="h-8" disabled={!ready} onClick={reloadCharts}>
          Reload charts
        </Button>
        <button
          type="button"
          className="ml-auto rounded-sm text-xs text-muted-foreground underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
          title="Show the third-party licenses in Settings"
          onClick={() => useApp.getState().setPage("settings")}
        >
          {CHART_ATTRIBUTION}
        </button>
      </div>
      <ChartNotices
        mainWindow
        deskError={deskError}
        onRetryDesk={() => {
          setDeskError(null);
          setBuildSeq((n) => n + 1);
        }}
      />
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-md border bg-card">
        <div ref={host} key={buildSeq} className="relative min-h-0 flex-1" />
        {replaying && (
          <ReplayBar key={String(buildSeq)} widget={replaying} active={page === "charts"} onClose={() => setReplaying(null)} />
        )}
      </div>
    </div>
  );
}
