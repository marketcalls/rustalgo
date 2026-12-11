// Widget options shared by the main grid and the pop-out windows (spec
// section 2.2). View only: no order entry, trading capabilities, account or
// broker is ever passed.
//
// Loading follows the OpenAlgo /trading repair model (section 3.0): no clock
// polling (pollIntervalMs: 0); one tail refresh after each bar close and one
// after a skipped bucket, both triggered by the live stream.

import type { WidgetOptions } from "openalgo-charts/widget";

import "./setup";
import { CHART_INTERVAL_CODES, DEFAULT_CHART_INTERVAL, LOOKBACK_BARS } from "./intervals";
import { canServeInterval } from "./pipeline";
import { calendarFor } from "./sessions";
import { appChartTheme } from "./theme";
import type { Theme } from "@/lib/utils";

/**
 * @param exchangeOf the exchange of the chart whose interval menu is open,
 * so the custom-interval dialog offers only what Kite data can build there.
 */
export function baseWidgetOptions(theme: Theme, exchangeOf: () => string = () => "NSE"): WidgetOptions {
  return {
    timezone: "Asia/Kolkata",
    theme: appChartTheme(theme),
    interval: DEFAULT_CHART_INTERVAL,
    intervals: CHART_INTERVAL_CODES,
    canSelectInterval: (code) => canServeInterval(code, exchangeOf() || "NSE"),
    lookbackBars: LOOKBACK_BARS,
    loading: {
      timeoutMs: 60_000,
      pollIntervalMs: 0,
      maxBars: 50_000,
      refreshOnBarClose: true,
      refreshOnGap: true,
      refreshWindowBars: 3,
    },
    sessionCalendar: ({ exchange }) => calendarFor(exchange),
    sessionShading: true,
    drawingScope: "instrument",
    branding: false,
    watermark: false,
    fullscreen: false,
    mobile: "never",
  };
}
