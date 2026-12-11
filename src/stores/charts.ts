// Chart launches (spec section 5.4): a symbol clicked on the Watchlist,
// Positions or Orders page loads into the active chart of the main grid and
// the Charts page is shown. Pop-outs open (or focus) a native chart window.

import { create } from "zustand";

import { openChartWindow, toAppError } from "@/lib/ipc";
import type { ChartIntervalCode, InstrumentRef } from "@/lib/types";
import { useApp } from "@/stores/app";
import { toastError } from "@/stores/toasts";

export interface ChartLaunch {
  symbol: string;
  exchange: string;
  interval?: ChartIntervalCode;
  seq: number;
}

interface ChartsState {
  pending: ChartLaunch | null;
  /** Load an instrument into the active chart of the main grid and show the Charts page. */
  openChart: (item: InstrumentRef, interval?: ChartIntervalCode) => void;
  /** Taken by ChartDesk once the grid is ready. */
  takePending: () => ChartLaunch | null;
}

let seq = 0;

export const useCharts = create<ChartsState>((set, get) => ({
  pending: null,
  openChart: (item, interval) => {
    seq += 1;
    set({ pending: { symbol: item.symbol, exchange: item.exchange, interval, seq } });
    useApp.getState().setPage("charts");
  },
  takePending: () => {
    const p = get().pending;
    if (p) set({ pending: null });
    return p;
  },
}));

/** Opens or focuses a pop-out window; errors become toasts. */
export async function popOutChart(item: InstrumentRef, interval?: ChartIntervalCode): Promise<void> {
  try {
    await openChartWindow(item, interval);
  } catch (e) {
    toastError("The chart window did not open", toAppError(e));
  }
}
