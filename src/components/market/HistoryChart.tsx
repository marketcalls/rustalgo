// History chart (lightweight-charts, Apache-2.0): candles plus volume.
// History loads once per (instrument, interval, range, session, resync); the
// last candle then follows live ticks from the ticks store (event driven). If
// Kite refuses history, the error text shows and candles build from ticks.

import {
  CandlestickSeries,
  ColorType,
  HistogramSeries,
  createChart,
  type IChartApi,
  type ISeriesApi,
  type UTCTimestamp,
} from "lightweight-charts";
import { useEffect, useRef, useState } from "react";

import { Segmented } from "@/components/common/Segmented";
import { INTERVALS, barFromCandle, chartTime, mergePrice, type Bar } from "@/lib/candles";
import { formatPaise, istArg, istMidnightMs } from "@/lib/format";
import { getHistory, toAppError } from "@/lib/ipc";
import type { HistoryInterval, SymbolRow } from "@/lib/types";
import { useApp } from "@/stores/app";
import { instrumentKey, useTicks } from "@/stores/ticks";
import { errorSentence } from "@/stores/toasts";

type Range = "today" | "5d";
const DAY_MS = 86_400_000;

/** Resolves a CSS colour (including oklch variables) to rgba for the canvas chart. */
function cssColor(varName: string, alpha = 1): string {
  const raw = getComputedStyle(document.documentElement).getPropertyValue(varName).trim() || "gray";
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  const ctx = canvas.getContext("2d");
  if (!ctx) return raw;
  ctx.fillStyle = raw;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function palette() {
  return {
    text: cssColor("--muted-foreground"),
    grid: cssColor("--border", 0.6),
    background: cssColor("--card"),
    up: cssColor("--profit"),
    down: cssColor("--loss"),
    upVol: cssColor("--profit", 0.35),
    downVol: cssColor("--loss", 0.35),
  };
}

export function HistoryChart({ instrument, canLoad }: { instrument: SymbolRow; canLoad: boolean }) {
  const [interval, setChartInterval] = useState<HistoryInterval>("5minute");
  const [range, setRange] = useState<Range>("today");
  const [status, setStatus] = useState<{ loading: boolean; error?: string; count: number }>({ loading: false, count: 0 });
  const theme = useApp((s) => s.theme);
  const resyncCount = useApp((s) => s.resyncCount);
  const generation = useApp((s) => s.session.generation);

  const host = useRef<HTMLDivElement>(null);
  const chart = useRef<IChartApi | null>(null);
  const candles = useRef<ISeriesApi<"Candlestick"> | null>(null);
  const volume = useRef<ISeriesApi<"Histogram"> | null>(null);
  const bars = useRef<Bar[]>([]);
  const lastVol = useRef<number | undefined>(undefined);
  const lastRecv = useRef<number | undefined>(undefined);
  const colors = useRef(palette());

  // Create the chart once.
  useEffect(() => {
    if (!host.current) return;
    const c = colors.current;
    const ch = createChart(host.current, {
      autoSize: true,
      // The attribution logo is an image; text attribution is shown in the header instead (no icons).
      layout: { background: { type: ColorType.Solid, color: c.background }, textColor: c.text, fontSize: 12, attributionLogo: false },
      grid: { vertLines: { color: c.grid }, horzLines: { color: c.grid } },
      timeScale: { timeVisible: true, secondsVisible: false, borderColor: c.grid },
      rightPriceScale: { borderColor: c.grid },
    });
    const cs = ch.addSeries(CandlestickSeries, {
      upColor: c.up,
      downColor: c.down,
      borderUpColor: c.up,
      borderDownColor: c.down,
      wickUpColor: c.up,
      wickDownColor: c.down,
      priceFormat: { type: "custom", minMove: 0.01, formatter: (p: number) => formatPaise(Math.round(p * 100)) },
    });
    const vs = ch.addSeries(HistogramSeries, { priceFormat: { type: "volume" }, priceScaleId: "" });
    vs.priceScale().applyOptions({ scaleMargins: { top: 0.8, bottom: 0 } });
    cs.priceScale().applyOptions({ scaleMargins: { top: 0.05, bottom: 0.25 } });
    chart.current = ch;
    candles.current = cs;
    volume.current = vs;
    return () => {
      ch.remove();
      chart.current = null;
      candles.current = null;
      volume.current = null;
    };
  }, []);

  // Re-colour on theme change.
  useEffect(() => {
    const c = palette();
    colors.current = c;
    chart.current?.applyOptions({
      layout: { background: { type: ColorType.Solid, color: c.background }, textColor: c.text },
      grid: { vertLines: { color: c.grid }, horzLines: { color: c.grid } },
    });
    candles.current?.applyOptions({
      upColor: c.up,
      downColor: c.down,
      borderUpColor: c.up,
      borderDownColor: c.down,
      wickUpColor: c.up,
      wickDownColor: c.down,
    });
    volume.current?.setData(bars.current.map((b) => volBar(b)));
  }, [theme]);

  function volBar(b: Bar) {
    const c = colors.current;
    return { time: chartTime(b.t) as UTCTimestamp, value: b.v, color: b.c >= b.o ? c.upVol : c.downVol };
  }
  function candleBar(b: Bar) {
    return {
      time: chartTime(b.t) as UTCTimestamp,
      open: b.o / 100,
      high: b.h / 100,
      low: b.l / 100,
      close: b.c / 100,
    };
  }

  // Load history once per instrument, interval, range, session and resync.
  useEffect(() => {
    let cancelled = false;
    bars.current = [];
    lastVol.current = undefined;
    lastRecv.current = undefined;
    candles.current?.setData([]);
    volume.current?.setData([]);
    if (!canLoad) {
      setStatus({ loading: false, count: 0, error: "History loads after login. Candles build from live ticks." });
      return;
    }
    setStatus({ loading: true, count: 0 });
    const now = Date.now();
    const from = range === "today" ? istMidnightMs(now) : istMidnightMs(now) - 5 * DAY_MS;
    getHistory({
      symbol: instrument.symbol,
      exchange: instrument.exchange,
      interval,
      from: istArg(from),
      to: istArg(now),
    })
      .then((list) => {
        if (cancelled) return;
        // Ticks that arrived during the load are merged on top of history.
        const live = bars.current;
        const hist = list.map(barFromCandle).sort((a, b) => a.t - b.t);
        const lastT = hist.length ? hist[hist.length - 1].t : -Infinity;
        bars.current = [...hist, ...live.filter((b) => b.t > lastT)];
        candles.current?.setData(bars.current.map(candleBar));
        volume.current?.setData(bars.current.map(volBar));
        chart.current?.timeScale().fitContent();
        setStatus({ loading: false, count: list.length });
      })
      .catch((err) => {
        if (cancelled) return;
        const e = toAppError(err);
        setStatus({
          loading: false,
          count: 0,
          error: `History could not be loaded: ${errorSentence(e)}${e.detail ? ` ${e.detail}` : ""} Candles build from live ticks.`,
        });
      });
    return () => {
      cancelled = true;
    };
  }, [instrument.symbol, instrument.exchange, interval, range, canLoad, resyncCount, generation]);

  // Follow live ticks for this instrument.
  useEffect(() => {
    const key = instrumentKey(instrument);
    const unsub = useTicks.subscribe((state, prev) => {
      const t = state.ticks[key];
      if (!t || t === prev.ticks[key]) return;
      if (lastRecv.current === t.receivedAtMs) return;
      lastRecv.current = t.receivedAtMs;
      let delta = 0;
      if (t.volume !== undefined) {
        if (lastVol.current !== undefined && t.volume >= lastVol.current) delta = t.volume - lastVol.current;
        lastVol.current = t.volume;
      }
      const at = t.lastTradeTimeMs ?? t.exchangeTimeMs ?? t.receivedAtMs;
      const changed = mergePrice(bars.current, at, t.ltpPaise, delta, interval, instrument.exchange);
      if (!changed) return;
      candles.current?.update(candleBar(changed));
      volume.current?.update(volBar(changed));
    });
    return unsub;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instrument.symbol, instrument.exchange, interval]);

  return (
    <div className="flex flex-col rounded-lg border bg-card">
      <div className="flex flex-wrap items-center gap-3 border-b px-3 py-2">
        <h2 className="text-sm font-semibold">Chart</h2>
        <Segmented<HistoryInterval> label="Interval" value={interval} onChange={setChartInterval} options={INTERVALS} />
        <Segmented<Range>
          label="Range"
          value={range}
          onChange={setRange}
          options={[
            { value: "today", label: "Today" },
            { value: "5d", label: "5 days" },
          ]}
        />
        <span className="ml-auto text-xs text-muted-foreground">
          {status.loading ? "Loading history" : status.error ? "" : `${status.count} candles from history, times in IST`}
        </span>
        <span className="text-xs text-muted-foreground">Chart: TradingView Lightweight Charts</span>
      </div>
      {status.error && <p className="border-b px-3 py-1.5 text-xs text-muted-foreground">{status.error}</p>}
      <div ref={host} className="h-80 w-full" />
    </div>
  );
}
