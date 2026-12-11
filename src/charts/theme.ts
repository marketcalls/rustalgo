// The chart palette follows the app theme (spec section 2.5): the library's
// light or dark theme with our surface, grid, text and profit and loss colours
// read from the app's CSS variables.

import { darkTheme, lightTheme, type ChartTheme } from "openalgo-charts";

import { cssColor } from "@/lib/cssColor";
import type { Theme } from "@/lib/utils";

export function appChartTheme(theme: Theme): ChartTheme {
  const base = theme === "dark" ? darkTheme : lightTheme;
  const border = cssColor("--border");
  const profit = cssColor("--profit");
  const loss = cssColor("--loss");
  return {
    ...base,
    background: cssColor("--card"),
    grid: cssColor("--border", 0.6),
    axisText: cssColor("--muted-foreground"),
    axisLine: border,
    paneSeparator: border,
    upColor: profit,
    wickUpColor: profit,
    lastPriceUp: profit,
    profit,
    downColor: loss,
    wickDownColor: loss,
    lastPriceDown: loss,
    loss,
    buy: cssColor("--buy"),
    sell: cssColor("--sell"),
  };
}
