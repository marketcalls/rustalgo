# RustAlgo 1.0.1: Charts and Watchlist manual test guide

This guide walks through the manual acceptance checks of `docs/charts-spec.md` section 7.4, step by step. Do the steps in order. Each step lists what to do and what you should see. Write down anything that does not match, with the time (IST), the symbol, the interval and a screenshot if you can.

Charts are view only in 1.0.1: nothing in this guide places an order. The Phase 1 checks (login, books, PAPER engine, test orders) are in `docs/phase1-testing.md`.

## 1. Prerequisites

1. Everything in `docs/phase1-testing.md` section 1: a Kite Connect app with the redirect URL `http://127.0.0.1:5000/zerodha/callback`, its API key and API secret, Windows 11 with WebView2, Rust stable (MSVC) and Node.js.
2. **The Kite historical data add-on.** Chart history comes from Kite's historical candle API, which is a paid add-on of a Kite Connect app (enable it on the Kite developer console, https://developers.kite.trade/, under the app's subscription). Without it Kite answers every history request with a `PermissionException`. RustAlgo then shows a notice and builds candles from live ticks only, starting when the chart opened. Most steps below need the add-on; step 16 tests the case without it.
3. Open markets for the live steps: NSE and NFO from 09:15 to 15:30 IST, MCX from 09:00 to 23:30 IST (23:55 IST while the United States is on standard time, from the first Sunday of November until the second Sunday of March), Monday to Friday. Outside these hours history still loads, but no candle moves.
4. A second monitor is useful for step 11 but not required.
5. Optional, to see every Kite request in the app log: start the app with debug logging for the Kite client. In PowerShell, from the repository root:

   ```
   $env:RUSTALGO_LOG = "info,rustalgo_lib::kite::client=debug"
   npm run tauri dev
   ```

   Each Kite call then writes a `kite request` line with its `path`. History calls have a path that starts with `/instruments/historical/`. The log file is `%LOCALAPPDATA%\com.rustalgo.desktop\logs\rustalgo.log.<date>`.

## 2. Start and log in

1. Start the app (`npm run tauri dev`, or the debug binary as in `docs/phase1-testing.md` section 2).
2. Log in with Kite from Settings if the session is not active. Wait until the Instruments page (or the status chips) says the master contract is loaded.
3. The sidebar lists, in this order: Dashboard, Charts, Watchlist, Orders, Trades, Positions, Holdings, Funds, Instruments, Settings, Activity.

## 3. First chart

1. Make sure the app is on the light theme (the default on a first run).
2. Open Charts. The header reads "Charts" with the text buttons "Replay", "Pop out" and "Reload charts", and ends with the muted text "Charts: openalgo-charts (Apache-2.0)". There is no logo in a chart corner.
3. One chart shows the dashboard instrument (the current CRUDEOIL future, MCX) at 5m. Candles load from history, and while MCX is open the last candle moves with ticks: its close follows the LTP and its high and low widen.
4. Times on the time axis and in the crosshair read in IST. The bottom bar shows the market status (open or closed) and an IST clock.
5. Click the attribution text: the Settings page opens. Scroll to "Third-party licenses": it shows `THIRD-PARTY-NOTICES.md`, the openalgo-charts NOTICE and LICENSE, and the lightweight-charts LICENSE. Go back to Charts.

## 4. Symbols

1. Click the symbol box in the chart toolbar and search for each of these, loading each one:
   - `NIFTY` on NSE_INDEX
   - a NIFTY option, for example `NIFTY` followed by an expiry and strike such as `NIFTY15DEC2625950CE` (NFO)
   - a CRUDEOIL option (MCX)
   - `RELIANCE` on NSE
2. Each one loads history and, while its market is open, a live forming candle. Indices have no volume.
3. A symbol that is not in the master contract (for example an expired contract restored from an old layout) shows "This instrument is not in the master contract. It may have expired. Pick another symbol." inside the chart.

## 5. Intervals

1. Open the interval menu. It offers 16 intervals: 1m, 2m, 3m, 4m, 5m, 10m, 15m, 30m, 45m, 1h, 2h, 3h, 4h, 1d, 1w and 1MO (monthly).
2. On RELIANCE (NSE), select each interval in turn. Every one loads.
3. On 1h, the first bar of each day starts at 09:15. Switch to the CRUDEOIL future (MCX): the first 1h bar of each day starts at 09:00.
4. On 2h, 3h and 4h, buckets start at the session open (09:15 NSE, 09:00 MCX), not at midnight.
5. On 1w, every bar starts on a Monday. On 1MO, every bar starts on the 1st of the month (or the first trading day shown for it).
6. Open the custom interval dialog. Codes such as `6m` or `90m` are accepted and load. Seconds and tick intervals are refused (Kite has no second data). A code like `3M` (capital M without O) is not offered.
7. Derived intervals (2m, 4m, 45m, 2h, 3h, 4h, 1w, 1MO) update live as well as the native ones: watch a 2m chart across a bar boundary while the market is open.

## 6. Scroll back and ranges

1. On a 1m chart, drag the chart to the right (scroll back in time). Older days load as you reach the left edge. If debug logging is on (section 1, item 5), history requests appear in the log only while you scroll.
2. Scroll back on 1d: years of history load. On 1w and 1MO, scrolling past the listing date stops loading (no endless requests).
3. In the bottom bar, use the ranges 1D, 5D and 1M: each fits the chart to that range.
4. Use Go to (bottom bar) with a date two months back: older history loads and the chart shows that date.
5. Leave the app idle for five minutes with charts open. With debug logging on, no new `/instruments/historical/` requests appear, except one short tail request a few seconds after each bar closes (the bar close repair). Minimise and restore the main window: no burst of history requests.

## 7. Indicators, drawings and chart types

1. Add RSI, MACD and Supertrend from the indicators picker. Each draws, with RSI and MACD in their own panes. Open an indicator's settings, change a length, and see it redraw.
2. From the drawing rail, draw a trend line, a horizontal line and a Fibonacci retracement. Move and resize them.
3. Undo (Ctrl+Z) and redo (Ctrl+Y or Ctrl+Shift+Z): the last drawing change goes away and comes back.
4. Switch to another symbol and back: the drawings belong to their symbol (they are not shown on the other symbol, and they return with the first).
5. Change the chart type to Heikin Ashi, Renko, line and area: each renders. Switch back to candles.
6. Right-click the chart: the menu has view items (such as Reset view) and no Buy, Sell or order rows.
7. Capture: save a PNG and export CSV from the toolbar. Both files are written.

## 8. Theme

1. Switch the app to dark (the theme toggle in the top bar). Every chart, the grid bar and the bottom bar turn dark.
2. Switch back to light: everything returns to light.
3. Use the chart's own theme control: the whole app switches with it.
4. With a pop-out window open (step 11), switch the theme in the main window: the pop-out follows.

## 9. Grid

1. In the grid bar, choose a 2x2 layout: four charts. Click a chart to make it active (it is outlined). Load a different symbol or interval in each.
2. Choose a 4x4 layout (16 charts). Each loads its history. Return to 1x1.
3. In 2x2, drag a splitter between charts: the panes resize. Maximize one chart and restore it.
4. Move the crosshair over one chart: the crosshair follows on the others (crosshair link on). Scrolling one chart does not scroll the others.
5. Close and restart the app. Open Charts: the layout, each chart's symbol and interval, the indicators and the drawings are restored.
6. Switch to another page and back to Charts while charts are streaming: the charts are still there and up to date (the Charts page stays mounted).

## 10. Bar replay

1. On the active chart, press Alt+R (or click "Replay"). The transport bar opens at the bottom with "Choose where replay starts: click a bar on the chart, or enter a date and time (IST)."
2. Click a bar from earlier today (or the last session), then "Start". The chart cuts back to that bar. The readout shows "Replay: SYMBOL EXCHANGE INTERVAL", the bar time in IST, "Bar i of N" and "Live updates paused".
3. Click "Play" at 4x: bars appear one by one. "Pause" stops them.
4. "Step" adds one bar; "Step back" removes one.
5. Change the speed (0.5x to 16x) while playing: the pace changes.
6. Drag the slider: the replay seeks to that bar.
7. Go to a date and time (IST) and press "Go": the replay jumps to the last bar at or before it. Go to a bar number: it jumps to that bar.
8. Keyboard, with focus on the chart (not in an input): Space plays and pauses; Shift+Right steps; Shift+Left steps back; Shift+Up and Shift+Down change the speed. The chart does not pan with these keys.
9. During replay, ticks do not move the replayed chart. Other charts in the grid keep streaming.
10. Let the replay play to the end: the bar says "End of loaded history. Exit replay to return to live." and Play and Step are disabled.
11. Click "Exit replay" (or Alt+R): the chart returns to live and is up to date, including the bars that formed during replay.
12. Start a replay, then switch to the Watchlist page and press Space and Shift+Right there: nothing happens to the replay, and the keys work normally on that page. Return to Charts and exit the replay.
13. Start a replay and, without starting it, press Alt+R: the transport bar closes.
14. Start a replay and change the chart's symbol or interval: the replay ends by itself and the chart is live.

## 11. Pop-out windows

1. On the Charts page, press Alt+P (or click "Pop out"). A native window opens titled "RustAlgo chart - SYMBOL EXCHANGE INTERVAL". It streams live, has its own toolbar and bottom bar, and its header shows "RustAlgo chart", the instrument, plain Kite and Feed chips (not buttons) and the attribution text.
2. Move it to a second monitor and resize it: the chart fills the window.
3. Pop out the same instrument again: the open window comes to the front; no second window opens.
4. Change the symbol or the interval inside the pop-out: its window title follows.
5. Replay works in the pop-out too (its "Replay" button or Alt+R), as in step 10.
6. Open pop-outs for eight different instruments. The ninth is refused with "At most 8 chart windows can be open. Close one first."
7. Close a pop-out: its live subscriptions are released (the subscription count in the main window's Feed chip drops).
8. Close the main window: every pop-out closes and the app exits.

## 12. Watchlist

1. Open Watchlist. The "Default" list shows NIFTY and BANKNIFTY (NSE_INDEX) and the current CRUDEOIL future (MCX), with live LTP, Change (signed and coloured), Change %, Volume and Last tick (HH:MM:SS IST).
2. When a symbol gets no tick for 10 seconds, its price turns muted with the tooltip "No tick for 10 s". It returns to normal on the next tick.
3. Click "New list" and create "Banks". Add HDFCBANK and ICICIBANK (NSE) through the search box. Both show live prices.
4. Reorder with "Up" and "Down", or focus a row and press Alt+Up and Alt+Down.
5. Remove one with "Remove" (or the Delete key on a focused row, which asks first).
6. Rename the list, then delete it (with the confirmation). When only one list is left, "Delete" is disabled.
7. Click a symbol, click "Chart", press Enter on a focused row, or double-click a row: the Charts page opens with that instrument in the active chart.
8. Click "Pop out" on a row: a chart window opens for it.
9. Restart the app: the lists, their items and their order are kept (they live in SQLite).

## 13. Launching charts from Positions and Orders

1. Open Positions with at least one position (LIVE or PAPER). On a row, click "Chart" (last column), click the symbol text, and double-click the row: each opens that instrument in the active chart on the Charts page.
2. Open Orders with at least one order. On a row, click "Chart" (before Modify and Cancel), click the symbol text, and double-click the row: each opens the instrument. Double-clicking on a Modify or Cancel button does not open a chart.
3. A row whose Kite symbol is not in the master contract shows the actions disabled with the tooltip "This Kite symbol is not in the master contract." Double-clicking it does nothing.

## 14. Logged out

1. With charts and the Watchlist open, log out in Settings.
2. Charts keep their bars, stop moving, and show "Log in to Kite to load chart history and live prices. Saved layouts and drawings are kept." with "Go to Settings".
3. Loading a new symbol shows "Log in to Kite to load chart history." inside the chart, with the chart's Retry button.
4. The Watchlist shows the lists with `--` prices and "Log in to Kite for live prices."
5. Log in again: every chart reloads once and streams again; the Watchlist prices return.
6. Switch LIVE to PAPER and back: the charts are not affected.

## 15. Feed reconnect and bar repair

1. While the market is open and a 1m chart streams, disconnect the network for about 30 seconds, then reconnect.
2. After the feed is live again, the notice "The live feed reconnected at HH:MM:SS IST. Recent bars were refreshed from history." appears with Dismiss, and the bars missed during the drop are filled from history by themselves.
3. A few seconds after a 1m bar closes, compare its open, high, low, close and volume with Kite's own 1m chart (Kite web): they match.
4. "Reload charts" reloads the full history window of every chart.

## 16. Without the historical data add-on

Do this with a Kite Connect app that does not have the historical data add-on, if you have one.

1. Open Charts. Instead of history, the notice says: "Historical data is not enabled for this Kite Connect app. Charts build candles from live ticks only. Enable the historical data add-on on the Kite developer console to see history." with Dismiss.
2. While the market is open, candles still form from live ticks, starting when the chart opened, and keep forming across bar closes (the chart does not stop or show an error).
3. With debug logging on, after the first refused history request the app sends no more history requests for that session (no failing request every minute).
4. After enabling the add-on on the developer console, log in again (or click "Reload charts"): history loads and the notice goes away.

## 17. Final checks

1. No chart has order entry: no Buy or Sell buttons, no order lines, no right-click order rows, no depth-of-market ladder.
2. `THIRD-PARTY-NOTICES.md` exists at the repository root with the openalgo-charts NOTICE text, and Settings shows the license texts (step 3, item 5).
3. No icons, emoji or decorative symbols in RustAlgo's own text (the chart toolbar and drawing rail glyphs belong to the chart library).

## Known limitations in 1.0.1

- Exchange holidays are not known: on a holiday the bottom bar says the market is open.
- Drawings made in a pop-out window belong to that window's slot and do not appear in the main grid, and the other way round.
- Alerts can be created on a chart and show the chart's own toast; RustAlgo adds no sound, OS notification or journal entry for them.
- No seconds, tick or volume bars, no footprint or volume profile, and no replay of several charts on one clock.
