# RustAlgo 1.0.1: Charts and Watchlist build specification

> **Amendment A (applies over everything below):** chart data follows the OpenAlgo /trading design built from openalgo-charts parts: `CandleBuilder` for live candles, `withBarCache`, `withTimeframes` for every derived interval, and event-triggered history repair (`refreshOnBarClose`, `refreshOnGap`, `onResync`) with `pollIntervalMs: 0`. See section 3.0.

Status: authoritative build contract for release 1.0.1. Date: 2026-12-11.
App folder: the repository root (paths are relative to it).
Companions: `docs/charts-interfaces.md` (the new commands, events, types and owners in one place), `docs/phase1-spec.md` and `docs/phase1-interfaces.md` (architecture and conventions, still in force).

Two build agents work in parallel and never talk to each other:

- **BACKEND** owns `src-tauri/**`.
- **FRONTEND** owns `src/**`, `package.json`, `package-lock.json`, `vite.config.ts`, `eslint.config.js`, `tsconfig*.json`, `index.html` and `THIRD-PARTY-NOTICES.md`.

Everything one side needs from the other is written here. Where this document gives a name, a JSON shape, an argument name or a constant, use it exactly. Section 8 is the file ownership table. Neither agent edits `docs/charts-spec.md` or `docs/charts-interfaces.md`; deviations go in the agent's final report.

## 0. Rules (unchanged from Phase 1, restated because they bind every line)

1. **No polling.** No `setInterval` in our code, no refetch intervals, no timed REST loops, no `tokio::time::interval`. Live prices come only from the Kite WebSocket pipeline (`md:ticks`). History comes from Kite's historical API only when a chart asks for bars: its initial load, a scroll back (paging), an interval or symbol change, a preset range or Go to that needs older bars, the user's own Reload, and a load after a new Kite session. Section 6 lists every timer that may exist and why.
2. **Money in the backend is integer paise.** IPC stays in paise (`Candle.oPaise` and so on). Conversion to rupees happens only at the chart boundary (the feed, section 3) and in display formatters.
3. **OpenAlgo is AGPL-3.0.** Its `/trading` page was read for layout ideas only. Never copy or translate its code. Never read its `.env`, `keys` or `db`.
4. **openalgo-charts is Apache-2.0**, used as an npm dependency pinned exactly at `2.7.5`. Write our own code against its API. A block adapted from its examples carries the comment `// Adapted from openalgo-charts (Apache-2.0) examples.`
5. **No icons or icon packages, no emoji, no en or em dashes** anywhere we write: code, comments, UI text, docs, logs. Plain hyphens are fine. Note: the widget tier draws its own small vector glyphs in its toolbar and drawing rail. They are part of the library the user chose (decision 1); we add no icon package and draw no icons ourselves. We turn the library's corner logo off (section 2.4).
6. **Light theme is the default.** Dark must work. The chart theme follows the app theme (section 2.5).
7. **Secrets never cross IPC or reach logs.** Nothing in this release touches the API secret or the access token outside `SessionHandle::auth()`.
8. **No git commits, tags or releases. No version number changes** (`package.json`, `Cargo.toml` and `tauri.conf.json` stay at 1.0.0; the release step bumps them later).
9. **Disk.** Drive D: has about 3 GB free. Debug builds only (`cargo build`, `cargo test`, `npm run build`, never `tauri build`). If free space drops under 1.5 GB, delete `src-tauri/target/debug/incremental` and say so in the final report.

## 1. Scope

### 1.1 The five user decisions

1. **Charts page** in the main window with a multi-chart grid (1 to 16 charts, `createChartGrid`). Clicking a symbol in the Watchlist, Positions or Orders page loads it in the active chart and shows the Charts page. Any chart can be popped out into its own native Tauri window (for a second monitor).
2. **View only.** No order entry or order management from a chart. We never pass `onOrder`, `tradingCapabilities`, `tradingMode`, `tradingLocked`, `account`, a broker, an `OrderFeed` or any trade-tier controller, and we never import `openalgo-charts/trade`.
3. **Bar replay** with a transport bar we draw ourselves (play, pause, step back and forward, speed, jump to a date or bar, exit), driven by the library's headless `ReplayController`.
4. **Watchlist page:** several named watchlists in SQLite; add symbols through the existing instrument search; remove and reorder; live LTP, change and change % from WebSocket ticks; click a row to chart it; a "Pop out" action opens it in a new chart window.
5. **Launch a chart** from Watchlist rows, Positions rows and Orders rows: a text "Chart" action, a click on the symbol text, and double-click on the row.

### 1.2 In scope

- The Charts page (grid, grid bar, bottom bar, our notices, replay transport), the pop-out chart window, the Watchlist page, the launch actions, the Rust history chunking command, new subscription owners, the chart window registry, migration 0002, the CSP and capability changes, `THIRD-PARTY-NOTICES.md`, tests.
- Built-in indicators (113, the indicators tier), drawing tools (the draw tier through the widget rail), chart types including transforms (Heikin Ashi, Renko, range bars, line break, point and figure, Kagi through the transform tier), the widget's settings dialogs, Objects and Data panels, capture (PNG, SVG, CSV, copy), Go to date, preset ranges, link groups, keyboard shortcuts and the shortcuts editor, undo and redo.

### 1.3 Out of scope for 1.0.1

- Chart trading of any kind (decision 2): order lines, right-click order rows, brackets, DOM, account status.
- Alert delivery. The widget owns an `AlertController` and an Alerts button that cannot be removed; alerts may be created and fire the widget's own in-chart toast. RustAlgo adds no delivery: no sound, no OS notification, no journal entry, no event. Alerts persist with the chart layout as the library does.
- Footprint, order flow, market profile and volume profile tiers (`openalgo-charts/profile`), WebGL (`openalgo-charts/webgl`), workspace documents and the Layouts menu (`openalgo-charts/workspace`), the widget's own watchlist and news panels, symbol comparison UI beyond what the widget offers by default, tick or volume bars, seconds intervals, `ReplayGroup` (replay of several charts on one clock), replay `subBars` and `simulate`.
- Exchange holiday calendars (the session calendars know weekends only; section 3.7).
- Changing the Dashboard's existing lightweight-charts history chart.

## 2. Library integration

### 2.1 Package and tiers

`package.json` already has `"openalgo-charts": "2.7.5"` (exact, no caret) and `package-lock.json` is updated. Keep both. `lightweight-charts` stays (the Dashboard uses it).

Exact imports (FRONTEND). All chart code lives under `src/charts/` and `src/components/charts/`; the Charts page and the pop-out root are loaded with `React.lazy` so none of the chart tiers load until a chart is shown.

| File | Import | Why |
| --- | --- | --- |
| `src/charts/setup.ts` | `import "openalgo-charts/indicators";` | registers the 113 built-in indicators for the picker |
| `src/charts/setup.ts` | `import "openalgo-charts/transform";` | registers the transform chart types (Heikin Ashi, Renko, range bars, line break, point and figure, Kagi) |
| `src/charts/setup.ts` | `import { registerInterval, isKnownInterval } from "openalgo-charts";` | our interval codes (section 3.3) |
| `src/charts/feed.ts` | `import type { Bar, BarsPage, BarsPageRequest, BarsRequest, BarSubscriptionOptions, DataFeed, LiveBarMeta, SymbolMatch, SymbolSearchRequest, UnsubscribeFn } from "openalgo-charts";` | the feed (section 3.1) |
| `src/charts/sessions.ts` | `import { SessionCalendar } from "openalgo-charts";` | trading hours (section 3.7) |
| `src/charts/theme.ts` | `import { darkTheme, lightTheme, type ChartTheme } from "openalgo-charts";` | theme mapping |
| `src/charts/replay.ts` | `import { ReplayController, type ReplayScheduler, type ReplayState } from "openalgo-charts";` | replay (section 5.5) |
| `src/components/charts/ChartDesk.tsx` | `import { createChartGrid, createIndexedDbWidgetStorage, type ChartGrid, type ChartGridOptions } from "openalgo-charts/widget";` | the main grid |
| `src/components/charts/ChartWindowRoot.tsx` | `import { createWidget, createIndexedDbWidgetStorage, type Widget, type WidgetOptions } from "openalgo-charts/widget";` | the pop-out chart |

Not imported, ever: `openalgo-charts/trade`, `openalgo-charts/profile`, `openalgo-charts/webgl`, `openalgo-charts/workspace`, `OpenAlgoDataFeed`, `OpenAlgoLiveDataFeed`, `OpenAlgoWsFeed`, `FakeDataFeed`. The widget entry imports the base engine and the draw tier itself.

Amendment A (section 3.0): `src/charts/pipeline.ts` imports `CandleBuilder`, `withBarCache`, `withTimeframes`, `planTimeframe`, `timeframeBucketAt`, `aggregateTimeframeBars` and the types `CandleBuilderOptions`, `TimeframeFeed`, `TimeframeMarket`, `TimeframeSource`, `TimeframePlan` from `"openalgo-charts"`.

`src/charts/setup.ts` runs once per window (module side effects plus an exported `ensureChartSetup()` that is idempotent: it checks `isKnownInterval` results and a module flag before registering).

### 2.2 Options we set

Shared widget options (one function `baseWidgetOptions(theme)` in `src/charts/options.ts`, used by the grid and the pop-out):

| Option | Value | Reason |
| --- | --- | --- |
| `timezone` | `"Asia/Kolkata"` | IST everywhere; the library default, set explicitly |
| `theme` | `appChartTheme(appTheme)` (section 2.5) | follows the app |
| `interval` | `"5m"` (grid seed and pop-out default) | |
| `intervals` | `["1m","2m","3m","4m","5m","10m","15m","30m","45m","1h","2h","3h","4h","1d","1w","1MO"]` | the native Kite intervals plus derived ones built by `withTimeframes` (section 3.0) |
| `canSelectInterval` | `(code) => canServeInterval(code, activeExchange)` | the custom-interval dialog may offer any code `planTimeframe` can build from a native Kite source; seconds and tick intervals are refused (Kite has no second data) |
| `lookbackBars` | `500` | bars per initial load (the feed widens the window by trading sessions, section 3.4) |
| `loading` | `{ timeoutMs: 60_000, pollIntervalMs: 0, maxBars: 50_000, refreshOnBarClose: true, refreshOnGap: true, refreshWindowBars: 3 }` | the OpenAlgo /trading repair model (section 3.0): event-triggered tail refreshes after each bar close and after a skipped bucket; `pollIntervalMs: 0` keeps clock polling off. 60 s timeout because a load can wait for the 3 per second Kite limiter behind other charts |
| `sessionCalendar` | `({ exchange }) => calendarFor(exchange)` | market status, ranges in sessions, shading (section 3.7) |
| `sessionShading` | `true` | default; shades pre-open on NSE and BSE |
| `drawingScope` | `"instrument"` | each symbol keeps its own drawings, the trader's expectation; also what the grid does |
| `branding` | `false` | no corner logo (it is a glyph and a click opens a web link inside our webview); attribution is text in our page header and `THIRD-PARTY-NOTICES.md` |
| `watermark` | `false` | default, set explicitly |
| `rail`, `topbar`, `statusline`, `indicators`, `panels`, `drawingToolbar`, `typingNavigation`, `shortcutsEditor` | left at their defaults (on) | full charting controls |
| `fullscreen` | `false` | the pop-out window is the large view |
| `mobile` | `"never"` | desktop app; cells in a 4x4 grid are narrow but must keep desktop chrome |
| `contextMenuItems` | not set in 1.0.1 | |
| `onOrder`, `tradingCapabilities`, `tradingMode`, `tradingLocked`, `account` | never set | decision 2 |
| `watchlist`, `news`, `workspaces`, `layouts`, `drawingTemplates` | not set | out of scope (we build our own Watchlist page) |
| `symbolSearch` | not set | the feed's `searchSymbols` is used (section 3.2) |
| `styleNonce` | not set | our CSP allows inline styles (section 2.6) |

Grid only (`createChartGrid(container, options)` in `ChartDesk.tsx`), in addition to the above:

| Option | Value |
| --- | --- |
| `feed` | `({ id }) => paneFeed("main", id)`: one `RustAlgoFeed` facade per pane id, cached in a `Map` so a repeated call for the same id returns the same object |
| `symbol`, `exchange` | the dashboard instrument (`getDashboardInstrument()`, fetched once before creating the grid). If that fails (logged out, instruments not ready), `symbol: ""` so nothing loads until the user picks one |
| `preset` | `"1x1"` when nothing is restored |
| `links` | `{ crosshair: true, viewport: false }` (crosshair follows across charts; each chart keeps its own window because charts often show different intervals) |
| `toolbar` | `true` (layout picker 1 to 16 charts, maximize, link menu, capture) |
| `bottombar` | `true` (one bar under the grid for the active chart: ranges, Go to, market status, IST clock, scale toggles) |
| `presets` | left out (every `CHART_GRID_LAYOUTS` entry) |
| `persist` | `"rustalgo-desk"` |
| `storage` | `createIndexedDbWidgetStorage(indexedDB, "rustalgo-charts")` |
| `compactWidth` | `0` (never collapse to tabs inside the desktop window) |

Pop-out only (`createWidget(container, options)` in `ChartWindowRoot.tsx`):

| Option | Value |
| --- | --- |
| `feed` | `paneFeed(<window label>, "single")` |
| `symbol`, `exchange`, `interval` | from `getChartWindowInit()` (section 4.5) |
| `persist` | `"rustalgo-popout-<n>"` where `<n>` is the number in the window label `chart-<n>` |
| `storage` | `createIndexedDbWidgetStorage(indexedDB, "rustalgo-charts")` |
| `bottombar` | `true` |

After `await widget.ready` the pop-out compares the restored symbol, exchange and interval with the init values and calls `setSymbol` and `setInterval` when they differ, so the window always opens on what was asked for.

### 2.3 Persistence and storage choice

- **IndexedDB through `createIndexedDbWidgetStorage(indexedDB, "rustalgo-charts")`** for the grid (`persist: "rustalgo-desk"`) and the pop-outs (`persist: "rustalgo-popout-<n>"`). Reasons: drawings per instrument, indicator layouts and up to 16 chart states can exceed what `localStorage` comfortably holds; IndexedDB writes are asynchronous (no main-thread stalls during drags); the library announces landed writes to other windows on the same database, so two windows never write over each other; pending writes survive a window close through the library's small `localStorage` journal. All windows of the app share one WebView2 profile and one origin, so they share the database. The library's own debounce (`SAVE_DEBOUNCE_MS`, 250 ms) is event-armed, not a poll.
- Pop-out slots are bounded (`chart-1` to `chart-8`, section 4.5), so at most eight pop-out namespaces exist. A pop-out's drawings belong to its slot namespace, not to the grid: drawings made in a pop-out do not appear in the main grid and the other way round. This is a known 1.0.1 limitation (the grid does not take a `drawingStore`).
- The app theme stays in `localStorage` key `rustalgo-theme` (Phase 1). Nothing chart-related goes into SQLite. Watchlists do (section 4.6).
- We never use `persist: true` (the shared `default` namespace) and never pass `storage: localStorage`.

### 2.4 Branding and attribution

- `branding: false`, `watermark: false`.
- The Charts page header and the pop-out header end with the muted text `Charts: openalgo-charts (Apache-2.0)`.
- `THIRD-PARTY-NOTICES.md` at the repository root (FRONTEND creates it). Content, in this order:
  1. A one-paragraph intro: RustAlgo is MIT licensed; it bundles the following third-party software under their own licenses.
  2. `## openalgo-charts 2.7.5`: license Apache-2.0, source `https://github.com/marketcalls/openalgo-charts`, then the full text of `node_modules/openalgo-charts/NOTICE` verbatim inside a fenced block (it begins `OpenAlgo Charts` / `Copyright 2026 OpenAlgo`), then a line saying the full Apache License 2.0 text is at `https://www.apache.org/licenses/LICENSE-2.0` and that the app carries it under Settings, Third-party licenses.
  3. `## lightweight-charts 5.4.0`: license Apache-2.0, copyright TradingView, Inc., source `https://github.com/tradingview/lightweight-charts`, used by the Dashboard history chart. (The package ships no NOTICE file; state that.)
  4. Plain text only, no dashes other than hyphens.
- Reported deviation (review fix): the installers must carry the license texts too (Apache-2.0 sections 4(a) and 4(d)), and `node_modules` ships in none of them. The Settings page therefore ends with a "Third-party licenses" section (`src/components/settings/ThirdPartyLicenses.tsx`) that renders `THIRD-PARTY-NOTICES.md`, `node_modules/openalgo-charts/NOTICE`, `node_modules/openalgo-charts/LICENSE` and `node_modules/lightweight-charts/LICENSE`, inlined at build time through Vite `?raw` imports. The attribution text in the Charts header opens Settings.

### 2.5 Theme

- `src/charts/theme.ts` exports `appChartTheme(theme: "light" | "dark"): ChartTheme`. It spreads `lightTheme` or `darkTheme` and overrides colours read from the app's CSS variables, resolved to `rgba(...)` through a 1x1 canvas exactly like `cssColor` in `src/components/market/HistoryChart.tsx` (move that helper to `src/lib/cssColor.ts` and import it from both places): `background` from `--card`, `grid` from `--border` at alpha 0.6, `axisText` from `--muted-foreground`, `axisLine` and `paneSeparator` from `--border`, `upColor`, `wickUpColor`, `lastPriceUp` and `profit` from `--profit`, `downColor`, `wickDownColor`, `lastPriceDown` and `loss` from `--loss`, `buy` from `--buy`, `sell` from `--sell`. Everything else comes from the built-in palette. The widget chrome derives its own tokens from this theme.
- App to chart: a `useEffect` on `useApp((s) => s.theme)` calls `grid.setTheme(appChartTheme(theme))` (and `widget.setTheme(...)` in a pop-out). After `await grid.ready` it is applied once more, because a restored desk carries the theme it was saved with.
- Chart to app: the top bar's theme button inside a chart changes the chart. Listen to `grid.on("theme", ({ theme }) => ...)` (pop-out: `widget.on("theme", ...)`) and, when `theme` differs from the app theme, call `useApp.getState().setTheme(theme)`; the app effect then reapplies our mapped palette. A module flag ignores the event our own `setTheme` call causes, so there is no loop.
- Across windows: the main window writes `rustalgo-theme` to `localStorage` (Phase 1). A pop-out listens to the window `storage` event for that key (an event, not a poll), applies the theme to its document (`applyTheme`) and to its widget. When the pop-out's own chart button changes the theme it calls `setTheme` in its own app store, which writes `localStorage`, which the main window hears through its own `storage` listener (FRONTEND adds that listener in `src/lib/events.ts` for every window).

### 2.6 CSP and Tauri configuration (BACKEND edits `tauri.conf.json`)

What the library needs, checked against the 2.7.5 bundles:

- Inline styles: the widget injects one `<style id="oac-widget-css">` and sets inline style attributes for its tokens and layout. Already allowed by `style-src 'self' 'unsafe-inline'`.
- Dynamic chunks: the widget loads first-use parts (`openalgo-charts.widget.<part>-<hash>.mjs`) with `import()`. Vite bundles them as same-origin chunks, so `script-src 'self'` is enough. No change.
- Workers: none. `eval` or `new Function`: none.
- Images: the draw tier builds `data:image/svg+xml` previews (already allowed by `img-src data:`). Capture uses canvases and `URL.createObjectURL` for downloads; allow `blob:` in `img-src` so a captured image can be previewed or copied.
- Network: the base engine contains `fetch` and `WebSocket` only inside the OpenAlgo adapters we never construct. `connect-src` does not change.
- IndexedDB and `BroadcastChannel` (used by the widget storage) are not governed by CSP.

New CSP (one change, `blob:` added to `img-src`):

```
default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self'; object-src 'none'; base-uri 'self'; form-action 'none'
```

Reported deviation (review fix): `object-src 'none'`, `base-uri 'self'` and `form-action 'none'` are added. `base-uri` and `form-action` do not fall back to `default-src`, so without them an injected `<base href>` or `<form action>` could point the page elsewhere. The widget needs neither.

Reported deviation (review fix): command permissions. `src-tauri/build.rs` declares an app manifest listing every registered command (`src-tauri/src/command_names.rs`, equal to `generate_handler!`), so a window may call a command only when one of its capabilities allows it. `main-window` allows every command; `chart-windows` allows only what a view-only pop-out uses (section 4.5). A pop-out calling `place_order`, `set_mode`, `save_broker_config`, `logout` or a watchlist change is refused by Tauri's ACL. `src-tauri/tests/capabilities.rs` checks both lists. Manual check: in a pop-out's devtools, `window.__TAURI_INTERNALS__.invoke("place_order", {})` rejects with a "not allowed" error.

`tauri.conf.json` also changes `app.security.capabilities` to `["main-window", "chart-windows"]` (section 4.5). Nothing else in `tauri.conf.json` changes (no version change, no new window entries: pop-outs are created at runtime).

## 3. The data feed

### 3.0 Data pipeline (Amendment A: the same design as OpenAlgo /trading)

The user asked for chart data to work the way the OpenAlgo /trading terminal works. That terminal is built from openalgo-charts parts (all Apache-2.0, all in the 2.7.5 package), so RustAlgo uses the same parts. OpenAlgo's own code is AGPL and is not copied; only the library is used. Where this section disagrees with any other part of this spec, this section wins. It replaces the custom history cache (old 3.5), our own weekly and monthly aggregation (old 3.6), our own tick aggregator (old 3.9) and the manual reconnect reload (old 3.10).

The stack for each chart (every grid pane and every pop-out), outermost first:

1. The widget's `DataLoadingController`, configured through the widget `loading` option: `{ timeoutMs: 60_000, pollIntervalMs: 0, maxBars: 50_000, refreshOnBarClose: true, refreshOnGap: true, refreshWindowBars: 3 }`.
2. `withTimeframes(cached, { market, now })` returns a `TimeframeFeed`. It serves native intervals as they are and builds every other interval from whole native candles: exchange-session buckets for intraday, calendar buckets for a day and longer. It never upsamples. `feed.destroy()` is called when the pane or window that owns it closes.
3. `withBarCache(raw, { ttlMs: 600_000 })`: the warm-load cache of closed bars (10 minutes, the value OpenAlgo uses). Share one cache per window if the 2.7.5 API allows it; otherwise one per pane.
4. `RustAlgoFeed` (section 3.1), the raw feed. It only ever receives native Kite interval codes: `getBars` and `getBarsPage` through `get_chart_bars` (backend chunking, 3.4), `subscribeBars` from `md:ticks` through the library's `CandleBuilder` (3.9), and `searchSymbols`.

Native sources. `market(request)` returns one cached `TimeframeMarket` per exchange with `key: "kite-<exchange>-v1"`, `calendar: calendarFor(exchange)` (3.7; exchanges without a calendar use a 09:15 to 15:30 IST weekday calendar) and these `sources`:

| Source code | Kite interval | `bounds(time)` |
| --- | --- | --- |
| `1m` | `minute` | 60 s buckets anchored at the exchange session open (09:15 IST, or 09:00 IST for MCX, MCX_INDEX, CDS and BCD) |
| `3m` | `3minute` | 180 s buckets from the session open |
| `5m` | `5minute` | 300 s buckets from the session open |
| `10m` | `10minute` | 600 s buckets from the session open |
| `15m` | `15minute` | 900 s buckets from the session open |
| `30m` | `30minute` | 1800 s buckets from the session open |
| `1h` | `60minute` | 3600 s buckets from the session open (NSE 09:15 to 10:15, the last one 15:15 to 15:30) |
| `1d` | `day` | the IST calendar day |

Each source's `maxSpanSeconds` is the widest range one `get_chart_bars` call accepts for that Kite interval (`KITE_MAX_DAYS[interval] * 10` days, section 3.4). Derived intervals offered in the widget list: `2m` and `4m` (from `1m`), `45m` (from `15m`), `2h`, `3h` and `4h` (from `1h`), `1w` and `1MO` (from `1d`). The custom-interval dialog may add any other code that `planTimeframe` resolves against these sources (`canServeInterval` in `pipeline.ts`).

Live updates. The raw feed streams native intervals only. For a derived interval, `withTimeframes` subscribes to its source interval and folds the live source candle into the forming derived bucket (it replaces the source candle's contribution, volume included). A 45m chart therefore streams through the 15m source and a 2h chart through the 1h source, all from the same ticks.

History repair, event-driven, as OpenAlgo /trading does it:

- `refreshOnBarClose`: a pushed bar that opens a new bucket means the bar before it just closed. One tail refresh of the last `refreshWindowBars` bars runs 2.5 s later (library default delay and retries), so every closed bar is replaced by Kite's authoritative OHLCV and volume.
- `refreshOnGap`: a pushed bar that skips whole buckets (socket drop, sleeping machine) triggers one immediate tail refresh reaching back to the last streamed bar.
- `onResync`: when `md:status` returns to `live` after `backoff` or `connecting`, the raw feed calls `opts.onResync()` once for every live subscription; the controller refreshes the gap and re-seeds the stream.
- No clock polling: `pollIntervalMs` stays 0. OpenAlgo adds a 30 s tail poll only because its depth stream carries no traded volume. Kite quote and full ticks carry the cumulative day volume, so RustAlgo does not need it, and the project rule forbids it.
- These are event-triggered one-shot requests, the same category as Phase 1's single 2 s order follow-up, and they are allowed under section 0. At most one tail request per chart per bar close: sixteen 1m charts make about sixteen small requests a minute, far below Kite's 3 per second, all through the backend limiter.

### 3.1 The class

`src/charts/feed.ts` exports `class RustAlgoFeed implements DataFeed` (the raw feed of section 3.0) and `function paneFeed(window: string, pane: string): TimeframeFeed` (memoised per `window + "/" + pane`), which builds the section 3.0 stack around one `RustAlgoFeed`. Each raw facade carries its subscription owner `{ chartView: { window, pane } }` and shares the per-window live hub (`src/charts/liveHub.ts`), which fans `md:ticks` out to the `CandleBuilder` of every live subscription.

The installed declaration (`node_modules/openalgo-charts/dist/index.d.ts`, 2.7.5) that the class implements:

```ts
interface DataFeed {
    getBars(req: BarsRequest): Promise<Bar[]>;
    getBarsPage?(req: BarsPageRequest): Promise<BarsPage>;
    dataVariants?(query: DataVariantQuery): DataVariantCapabilities | Promise<DataVariantCapabilities>;
    getCachedBars?(req: BarsRequest): Promise<Bar[] | undefined>;
    subscribeBars?(req: BarsRequest, onBar: (bar: Bar, meta?: LiveBarMeta) => void, opts?: BarSubscriptionOptions): UnsubscribeFn;
    subscribeDepth?(req: BarsRequest, onDepth: (depth: MarketDepth) => void, opts?: {
        depthLevel?: number;
    }): UnsubscribeFn;
    searchSymbols?(request: SymbolSearchRequest): Promise<SymbolMatch[]>;
}
interface BarsRequest {
    symbol: string;
    exchange: string;
    interval: string;
    from?: UTCSeconds;
    to?: UTCSeconds;
    noCache?: boolean;
    signal?: AbortSignal | undefined;
    timeoutMs?: number;
    countBack?: number;
    variant?: DataVariant;
}
interface BarsPageRequest extends BarsRequest {
    before: UTCSeconds;
    countBack: number;
}
interface BarsPage {
    bars: Bar[];
    hasMore?: boolean;
    nextBefore?: UTCSeconds;
}
interface BarSubscriptionOptions {
    seedFrom?: Bar;
    cumDayVolumeSoFar?: number;
    onResync?: () => void;
}
interface LiveBarMeta {
    provisional?: boolean;
}
interface Bar {
    time: UTCSeconds;      // UTC seconds
    open: number; high: number; low: number; close: number;
    volume?: number;
    oi?: number;
}
interface SymbolMatch {
    symbol: string;
    exchange?: string;
    name?: string;
    assetClass?: string;
    iconUrl?: string;
    contractGroup?: { label?: string; contracts: readonly SymbolMatch[] };
}
interface SymbolSearchRequest {
    query: string;
    signal?: AbortSignal | undefined;
}
type UnsubscribeFn = () => void;
type UTCSeconds = number;
```

Our class implements exactly: `getBars`, `getBarsPage`, `subscribeBars`, `searchSymbols`. It does **not** implement `dataVariants` (we serve one series per instrument), `getCachedBars` (the controller would then always pass `noCache`), or `subscribeDepth`.

Conversions at the boundary (the only place rupees exist in chart code): `Bar.time = candle.t / 1000`; `open = oPaise / 100` and so on; `volume = v` (omitted when the instrument has no volume, that is index exchanges); `oi` copied when present, never invented. Seeds coming back in (`opts.seedFrom`) are converted to paise with `Math.round(x * 100)`.

Errors: every rejection is a plain `Error` whose `message` is a full sentence the widget shows on its status line (built with `errorSentence` from `src/stores/toasts.ts` plus the detail when useful). When `req.signal` is aborted the method rejects with `req.signal.reason` and drops any late reply.

### 3.2 Symbol search

`searchSymbols({ query, signal })` calls the existing `searchSymbols(query, undefined, 50)` IPC wrapper (Rust `search_symbols`, OpenAlgo symbols and exchanges). An aborted signal means the reply is ignored (invoke cannot be cancelled). Each `SymbolRow` maps to:

- `symbol`: `row.symbol` (OpenAlgo symbol, for example `CRUDEOIL18DEC26FUT`, `NIFTY`).
- `exchange`: `row.exchange` (for example `MCX`, `NFO`, `NSE_INDEX`).
- `name`: `row.name`, then for derivatives `" " + expiry` (`DD MON YYYY`) and for options `" " + strikeText + " " + instrumentType`.
- `assetClass`: `"Index"` when the exchange ends in `_INDEX`; `"Futures"` for `FUT`; `"Options"` for `CE` and `PE`; `"Equity"` otherwise.
- No `iconUrl`, no `contractGroup` (a flat ranked list of at most 50).

When the instrument index is not ready, the IPC call rejects with `instrumentsNotReady`; the feed rejects with "The master contract is not loaded yet. Download it on the Instruments page." and the widget shows "Search unavailable".

### 3.3 Interval registry

Native codes (served by the raw feed; TypeScript `NativeIntervalCode`; the backend `get_chart_bars` takes the matching Kite interval): `1m` (`minute`), `3m` (`3minute`), `5m` (`5minute`), `10m` (`10minute`), `15m` (`15minute`), `30m` (`30minute`), `1h` (`60minute`), `1d` (`day`, Kite candles stamped 00:00 IST). Derived codes are listed in section 3.0 and are built by `withTimeframes`, never by our code.

Session open (all intraday alignment, history requests and live buckets): `MCX` and `MCX_INDEX` 09:00 IST; `NSE`, `BSE`, `NFO`, `BFO`, `NSE_INDEX`, `BSE_INDEX` 09:15 IST; `CDS`, `BCD` 09:00 IST; anything else 09:15 IST. `src/lib/candles.ts` already has `sessionOpenOffsetMs` and `bucketStart`; extend `sessionOpenOffsetMs` with the `CDS`/`BCD` case and keep its tests green.

Registration in `src/charts/setup.ts` (the built-in grammar is case-insensitive and a bare `M` means minute, so the monthly code must be registered; daily and weekly are registered so their engine buckets start at IST midnight and on Mondays instead of at the epoch). Check these descriptors against what `withTimeframes` and `planTimeframe` expect in 2.7.5 and adjust them if the library needs a different form:

```ts
registerInterval({ code: "1d", bucketing: { mode: "interval", seconds: 86_400, anchorSec: -19_800 } });   // 1970-01-01 00:00 IST
registerInterval({ code: "1w", bucketing: { mode: "interval", seconds: 604_800, anchorSec: 325_800 } });  // Monday 1970-01-05 00:00 IST
registerInterval({ code: "1MO", bucketing: { mode: "calendar", unit: "month", timezone: "Asia/Kolkata" } });
```

Mapping helpers in `src/charts/intervals.ts`:

```ts
export const NATIVE_INTERVAL_CODES: readonly NativeIntervalCode[];
export const CHART_INTERVAL_CODES: readonly string[];   // the widget list of section 3.0
export function kiteIntervalFor(code: NativeIntervalCode): HistoryInterval;
export function isNativeIntervalCode(code: string): code is NativeIntervalCode;
export function intervalMinutes(code: NativeIntervalCode): number | null; // null for 1d
```

A code that `planTimeframe` cannot build (for example from an old saved layout, or a seconds interval) makes `getBars` reject with "This interval cannot be built from Kite data. Pick a minute, hour, day, week or month interval."

### 3.4 History loading and paging

Kite per-request range limits. The Kite docs in `zerodha docs/historical.md` do not state them. `zerodha docs/sandbox.md` and `agent-setup-sandbox-prompt.md` say a single `day` call accepts about 1900 days. The rest use the agreed defaults:

| Kite interval | Max days per request |
| --- | --- |
| `minute` | 60 |
| `3minute`, `5minute`, `10minute` | 100 |
| `15minute`, `30minute` | 200 |
| `60minute` | 400 |
| `day` | 1900 |

Rate limit: 3 requests per second (`zerodha docs/exceptions.md`), already enforced by `KiteClient::history_limiter()`.

Chunking is done **in the backend** (section 4.2, command `get_chart_bars`): one IPC call covers a range of up to `MAX_HISTORY_CHUNKS = 10` Kite requests. The frontend mirrors the same table as `KITE_MAX_DAYS` in `src/charts/intervals.ts` and never asks for more than `KITE_MAX_DAYS[interval] * 10` days in one call.

Window sizing (pure function `historyWindow(code, exchange, toMs, bars)` in `src/charts/window.ts`, returns `{ fromMs, toMs }`):

- Intraday codes: `sessionMinutes` is 375 for the 09:15 exchanges and 870 for MCX and MCX_INDEX (09:00 to 23:30); `barsPerSession = ceil(sessionMinutes / intervalMinutes)`; `tradingDays = ceil(bars / barsPerSession)`; `calendarDays = ceil(tradingDays * 7 / 5) + 4` (weekends plus a holiday margin).
- `1d`: `calendarDays = ceil(bars * 7 / 5) + 10`.
- `1w`: `calendarDays = bars * 7 + 7`; `fromMs` is then moved back to the Monday 00:00 IST on or before it, so the first week is whole.
- `1MO`: `calendarDays = bars * 31 + 31`; `fromMs` is moved back to the 1st of its month 00:00 IST.
- Every result is clamped to `KITE_MAX_DAYS[kiteIntervalFor(code)] * 10` days and, for `1w` and `1MO`, to at most 15 years.

`getBars(req)` (the initial load and every reload):

1. Validate the code (3.3). `to = min(req.to ?? now, now)` in ms.
2. `want = historyWindow(code, req.exchange, to, max(req.countBack ?? 0, 500))`; `from = min(req.from * 1000 if given, want.fromMs)`, then clamped by the same rules (the widget's own window is time-based and would ask for 500 minutes on a Sunday; ours is session-based).
3. Ask the history cache for `[from, to]` (3.5). It answers from memory or calls `getChartBars` for the missing part only.
4. Convert to `Bar` and return them sorted ascending. (The raw feed only receives native codes; `withTimeframes` builds weeks, months and every other derived interval.)

`getBarsPage(req)` (scroll back): `before = req.before * 1000` (exclusive); `win = historyWindow(code, exchange, before - 1, req.countBack)`; fetch `[win.fromMs, before - 1000]` through the cache; return `{ bars, nextBefore: win.fromMs / 1000 }` with `hasMore` left undefined (Kite cannot tell us where history starts; the controller stops after its `maxEmptyPages` empty windows per gesture). On a permission error (3.8) it returns `{ bars: [], hasMore: false }`.

The widget's other history requests (preset ranges, Go to a date) go through the same two methods; their `from` is honoured up to the clamp.

### 3.5 History cache (Amendment A)

`withBarCache` (section 3.0) is the history cache. The raw feed keeps no cache of its own, except that identical in-flight `get_chart_bars` calls are shared (one promise). `noCache: true` from the controller's refreshes (bar close, gap, resync, visibility) reaches Kite by design: those are the event-triggered repairs of section 3.0. Our Reload action (5.6) runs a full load with `noCache` on every chart of the window (`src/charts/reload.ts`), so the whole visible window is fetched again; during replay it falls back to `widget.reload()`.

### 3.6 Weekly, monthly and other derived intervals (Amendment A)

Built by `withTimeframes` from the `1d` source (weeks, months) and from the intraday sources (2m, 4m, 45m, 2h, 3h, 4h and dialog codes), with the bucket rules of the library and the calendars of 3.7. RustAlgo has no aggregation code of its own; `src/charts/aggregate.ts` and `src/charts/liveBars.ts` are not written (delete them if they already exist).

### 3.7 Session calendars

`src/charts/sessions.ts` exports `calendarFor(exchange: string): SessionCalendar | null` (one cached instance per exchange per window). Day numbers follow the library: 1 is Sunday, so Monday to Friday is `23456`.

| Exchanges | `sessions` | Extras |
| --- | --- | --- |
| `NSE`, `BSE` | `["0915-1530:23456"]` | `preMarketMinutes: 15` |
| `NFO`, `BFO`, `NSE_INDEX`, `BSE_INDEX` | `["0915-1530:23456"]` | none |
| `MCX`, `MCX_INDEX` | `["0900-2330:23456"]` | `exceptions`: every weekday date from 3 years before today to 1 year after on which the United States is on standard time maps to `["0900-2355"]` |
| `CDS`, `BCD` | `["0900-1700:23456"]` | none |
| others | `null` (no status, no shading) | |

`timezone: "Asia/Kolkata"` on every calendar. The US standard time rule is the same as Rust `clock::us_on_standard_time`: standard time from the first Sunday of November until the day before the second Sunday of March. Implement it as `usOnStandardTime(dateIst: string): boolean` in TypeScript with the same arithmetic (no `Intl` time zone lookups) and test it against the dates Rust tests. Holidays are not known (out of scope): on an exchange holiday the bar says the market is open. The library re-checks the market status with one-shot timers at the next phase change, which is not polling.

The live hub uses the same calendars to drop ticks that fall outside a regular session for intraday codes (a closing-price packet at 15:35 must not open a 15:35 bar).

### 3.8 Without permission or session

- **Logged out or session not active:** `get_chart_bars` rejects with `notLoggedIn` (or `sessionDead`). `getBars` rejects with "Log in to Kite to load chart history." The widget shows the error with its Retry button; the Charts page shows the session notice (5.6). When a session becomes active with a new generation, every chart calls `widget.reload()` once (an event-triggered load, not a poll).
- **No historical data permission:** Kite answers HTTP 403 with `error_type: "PermissionException"`; the classifier maps that to `KiteError::Rejected` (not `SessionDead`), and `get_chart_bars` returns an `AppError` with `kind: "kite"`, `message: "Historical data is not enabled for this Kite Connect app."` and `detail` starting with `PermissionException`. The feed then resolves `getBars` with `[]` (not a rejection) so the controller reaches `empty` and still starts the live stream: candles build from ticks. It records a window-level flag that makes the Charts page and the pop-out show: "Historical data is not enabled for this Kite Connect app. Charts build candles from live ticks only. Enable the historical data add-on on the Kite developer console to see history." The flag clears when a later request succeeds.
- **No permission, repeated requests:** after a PermissionException the raw feed answers every later `getBars` and `getBarsPage` with `[]` without calling `get_chart_bars`, so bar-close and gap refreshes do not send a failing request every minute. The flag is cleared when a new session generation becomes active and by the Reload action.
- **Instruments not ready:** `instrumentsNotReady`; the feed rejects with the sentence from 3.2.
- **Unknown instrument** (an expired contract in a restored layout): `notFound`; the feed rejects with "This instrument is not in the master contract. It may have expired. Pick another symbol."

### 3.9 Live bars (Amendment A: the library's CandleBuilder)

`src/charts/liveHub.ts` (one per window) fans the window's `md:ticks` out to live subscriptions. There is no aggregator of our own.

Inside `RustAlgoFeed.subscribeBars(req, onBar, opts)` (native codes only):

1. Validate the code; `item = { symbol: req.symbol, exchange: req.exchange }`.
2. Per facade, a reference count per item and a serial promise chain for its IPC calls (the controller subscribes the new stream before it releases the old one, often for the same item). On the first reference: `mdSubscribe([item], "full", { chartView: { window, pane } })`. Full mode carries the last trade time, the exchange timestamp and the cumulative day volume. A failed subscribe is reported once through the widget's error path and the chart stays on history.
3. Create `new CandleBuilder({ intervalSec, sessionAnchorSec, volumeMode: "day-delta", lateTickPolicy: "dropOlderThanPrevBar" })`. `intervalSec` is the native interval in seconds. `sessionAnchorSec` is the UTC seconds of one session open of the exchange (for example 2020-01-01 09:15 IST for NSE, 09:00 IST for MCX); every native interval divides 24 hours, so one anchor aligns every day. For `1d` pass `bucketStart: (t) => IST midnight of t` instead of relying on the anchor. When `opts.seedFrom` is present call `builder.seed(opts.seedFrom, opts.cumDayVolumeSoFar)`, and seed again after every reconnect as the library's live-data guide says.
4. For each tick of the item: `time` is `lastTradeTimeMs ?? exchangeTimeMs ?? receivedAtMs` in seconds, `price` is `ltpPaise / 100`, `cumDayVolume` is the tick's cumulative `volume` (left out for indices, which have none), `oi` when present. Ticks with `ltpPaise <= 0` are ignored; for intraday codes ticks outside the regular session (`calendarFor(exchange)`) are ignored. When the tick carries `windowHighPaise` or `windowLowPaise` (section 4.3) that differ from the LTP, feed them first as price-only ticks with the same time and the same `cumDayVolume` (so intrabar extremes between two 150 ms batches widen the bar without adding volume), then the real tick. `const u = builder.onTick(tick); if (u) onBar(u.bar, { provisional: u.provisional })`.
5. Follow the library's live-data guide for provisional bars and reconcile: when a refresh brings an authoritative bar for the forming bucket, the forming bar takes its open and the union of the extremes, and keeps the live close.
6. Return an `UnsubscribeFn` that unregisters the builder and, on the last reference for that item, calls `mdUnsubscribe([item], owner)`.

### 3.10 Feed reconnects (Amendment A)

When `md:status` returns to `live` after `backoff` or `connecting` while charts were streaming, the raw feed calls `opts.onResync()` once per live subscription (section 3.0), and `refreshOnGap` repairs skipped buckets. The repair is automatic. The notices strip shows "The live feed reconnected at HH:MM:SS IST. Recent bars were refreshed from history." with Dismiss.

## 4. Backend contract (BACKEND)

Conventions as Phase 1: commands are thin and call handles in `AppState`; arguments arrive camelCase from JavaScript and are snake_case in Rust; returns are camelCase (`#[serde(rename_all = "camelCase")]`); errors are `AppError`; optional fields are omitted when absent.

### 4.1 Types (`src-tauri/src/types.rs`, mirrored by FRONTEND in `src/lib/types.ts`)

```rust
/// Interval codes offered in the widget list (Amendment A, section 3.0). Chart windows may carry these
/// and any other well-formed derived code (`is_chart_interval_code`).
pub const CHART_INTERVALS: [&str; 16] = ["1m", "2m", "3m", "4m", "5m", "10m", "15m", "30m", "45m", "1h", "2h", "3h", "4h", "1d", "1w", "1MO"];
/// True for a code in CHART_INTERVALS or matching `^[1-9][0-9]{0,2}m$`, `^[1-9][0-9]?h$`, `^[1-9][0-9]?d$`,
/// `^[1-9][0-9]?w$` or `^[1-9][0-9]?MO$` (what the custom-interval dialog can produce). Seconds and tick codes are refused.
pub fn is_chart_interval_code(code: &str) -> bool;
pub const DEFAULT_CHART_INTERVAL: &str = "5m";

/// Owner of one chart pane's subscription. JSON `{ "window": "main", "pane": "<grid pane id>" }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartViewOwner {
    pub window: String,
    pub pane: String,
}

// SubscriptionOwner gains two variants, appended after the existing ones:
pub enum SubscriptionOwner {
    DashboardView,
    PaperOrder(String),
    Positions,
    QuotePanel,
    Watchlist,                  // JSON "watchlist"
    ChartView(ChartViewOwner),  // JSON { "chartView": { "window": "...", "pane": "..." } }
}

#[serde(rename_all = "camelCase")]
pub struct ChartBars {
    pub candles: Vec<Candle>,   // sorted by t, unique t, paise
    pub from_ms: i64,           // effective range after clamping
    pub to_ms: i64,
    pub requests: u32,          // Kite requests made (0 when the range was empty or in the future)
}

#[serde(rename_all = "camelCase")]
pub struct ChartWindowView {
    pub label: String,          // "chart-1" .. "chart-8"
    pub symbol: String,
    pub exchange: String,
    pub interval: String,       // is_chart_interval_code
    pub reused: bool,           // true when an open window was focused instead of opening a new one
}

#[serde(rename_all = "camelCase")]
pub struct WatchlistSummary { pub id: i64, pub name: String, pub position: i64, pub item_count: u32 }

#[serde(rename_all = "camelCase")]
pub struct WatchlistItemView {
    pub id: i64,
    pub symbol: String,
    pub exchange: String,
    pub position: i64,
    pub resolved: bool,                    // false when not in the current master contract (expired, or index not loaded)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrument: Option<SymbolRow>,     // present when resolved
}

#[serde(rename_all = "camelCase")]
pub struct WatchlistView { pub id: i64, pub name: String, pub position: i64, pub items: Vec<WatchlistItemView> }

// TickView gains two optional fields (omitted when absent):
pub window_high_paise: Option<Paise>,   // JSON windowHighPaise
pub window_low_paise: Option<Paise>,    // JSON windowLowPaise
```

`SubscriptionOwner::ui_allowed()` stays (false only for `PaperOrder`). Add `pub fn check_ui_owner(owner: &SubscriptionOwner, caller_label: &str) -> AppResult<()>`:

- `PaperOrder`: validation error "The UI cannot subscribe on behalf of a paper order." (existing text).
- `ChartView { window, pane }`: `window` must equal `caller_label`; `pane` must be 1 to 64 characters with no control characters. Otherwise validation error "A chart can only subscribe for its own window."
- `DashboardView`, `Positions`, `QuotePanel`, `Watchlist`: `caller_label` must be `"main"`. Otherwise validation error "Only the main window can use this subscription owner."

### 4.2 Market commands (`src-tauri/src/commands/market.rs`)

Changed signatures (the injected `window` parameter is not a JavaScript argument; the TypeScript wrappers do not change):

```rust
#[tauri::command]
pub async fn md_subscribe(window: tauri::WebviewWindow, state: State<'_, AppState>, items: Vec<InstrumentRef>, mode: MdMode, owner: SubscriptionOwner) -> AppResult<Vec<SubscriptionView>>
#[tauri::command]
pub async fn md_unsubscribe(window: tauri::WebviewWindow, state: State<'_, AppState>, items: Vec<InstrumentRef>, owner: SubscriptionOwner) -> AppResult<Vec<SubscriptionView>>
```

Both call `check_ui_owner(&owner, window.label())` first.

New commands:

```rust
/// Removes one owner from every token. Arguments: { owner }.
#[tauri::command]
pub async fn md_release_owner(window: tauri::WebviewWindow, state: State<'_, AppState>, owner: SubscriptionOwner) -> AppResult<()>

/// Removes every ChartView owner whose window is the caller, and Watchlist when the caller is "main".
/// The frontend calls it once when a window's event pipeline starts, so owners left by a reloaded webview are released.
#[tauri::command]
pub async fn md_release_window_owners(window: tauri::WebviewWindow, state: State<'_, AppState>) -> AppResult<()>

/// Chart history over [fromMs, toMs] (UTC epoch ms), split into Kite-sized requests. Arguments:
/// { symbol, exchange, interval, fromMs, toMs }. interval is a Kite word (HistoryInterval).
#[tauri::command]
pub async fn get_chart_bars(state: State<'_, AppState>, symbol: String, exchange: String, interval: HistoryInterval, from_ms: i64, to_ms: i64) -> AppResult<ChartBars>
```

`get_chart_bars` delegates to `MarketDataHandle::chart_bars(instrument, interval, from_ms, to_ms)`, which uses a new pure module `src-tauri/src/market/history.rs`:

```rust
pub const MAX_HISTORY_CHUNKS: usize = 10;
/// Kite's per-request span in days (section 3.4 table).
pub fn max_days_per_request(interval: HistoryInterval) -> i64;
/// Splits [from_ms, to_ms] into consecutive non-overlapping chunks, oldest first. Each chunk spans at most
/// max_days * 86_400_000 - 1_000 ms; the next chunk starts 1_000 ms after the previous end (Kite's from and
/// to are inclusive at second resolution). Errors (validation) when from_ms > to_ms or more than
/// MAX_HISTORY_CHUNKS chunks would be needed: "This history range needs more than 10 requests to Kite. Ask for a shorter range."
pub fn plan_chunks(interval: HistoryInterval, from_ms: i64, to_ms: i64) -> AppResult<Vec<(i64, i64)>>;
/// Merges chunk results: sorted by t, one candle per t (a later chunk wins).
pub fn merge_candles(parts: Vec<Vec<Candle>>) -> Vec<Candle>;
```

Behaviour of `chart_bars`:

1. Clamp `to_ms` to `clock.now_utc_ms()`. When `from_ms > clamped to_ms` return `ChartBars { candles: [], from_ms, to_ms: clamped, requests: 0 }` without calling Kite.
2. `plan_chunks` (errors before any request).
3. Resolve the instrument (`instruments.resolve`), take `session.auth()` (so `notLoggedIn` fails fast).
4. For each chunk, oldest first: `kite.historical(&auth, token, interval, &format_ist_datetime(from), &format_ist_datetime(to))` (the existing call already waits on the 3 per second limiter and passes `oi=1`). On the first error stop and return it (no partial result); a `SessionDead` error is reported with `session.report_token_rejected(auth.generation)` as `kite_error` does today.
5. `KiteError::Rejected { error_type: "PermissionException", .. }` maps to `AppError::new(ErrorKind::Kite, "Historical data is not enabled for this Kite Connect app.").with_detail(format!("PermissionException: {message}"))`. Every other error keeps the existing mapping.
6. Log at `debug`: symbol, exchange, interval, chunk count, candle count. Never the URL or any header.

The existing `get_history` command stays unchanged for the Dashboard.

Market handle additions (`src-tauri/src/market/mod.rs`, `subscriptions.rs`):

- `SubscriptionBook::remove_owners_where(&mut self, pred: impl Fn(&SubscriptionOwner) -> bool) -> Vec<Change>`.
- `MarketDataHandle::release_window_owners(&self, label: &str)`: removes `ChartView` owners with `window == label`, plus `Watchlist` when `label == "main"`; applies the changes to the socket.
- `subscribe_now`: `ChartView` and `Watchlist` owners are lenient like `Positions` (skip instruments that cannot be resolved, log at debug) so one expired watchlist row does not fail the whole list. Currency instruments are skipped for lenient owners as today.
- `ui_ticks.rs`: register the UI consumer with `track_windows = true` and fill `window_high_paise` / `window_low_paise` from `Drained.window` (`(min, max)`), so `windowLowPaise = min`, `windowHighPaise = max`. `batch_views` gets the window from each `Drained`. Paper and MTM consumers are unchanged.

### 4.3 Events to chart windows (`src-tauri/src/events.rs`)

- New pure function `pub fn is_ui_window(label: &str) -> bool`: `label == "main"` or `label` is `chart-` followed by digits.
- `spawn_ui_emitter` emits every UI event (and `ui:resync`) to every open webview window whose label passes `is_ui_window`, by iterating `app.webview_windows()` and calling `emit_to(label, ...)` per window. The `kite-login` window never receives events. Payloads and the envelope are unchanged. `md:ticks` therefore reaches chart windows; each window filters by instrument.
- No new event names in 1.0.1. The list in `phase1-interfaces.md` section 7 stays complete.
- `set_main_title` is unchanged (pop-out titles are set by the chart window registry).

### 4.4 Subscription owners and how they are released

| Owner | JSON | Who subscribes | Mode | Released by |
| --- | --- | --- | --- | --- |
| `ChartView` | `{ "chartView": { "window": "main", "pane": "<pane id>" } }` or `{ "chartView": { "window": "chart-3", "pane": "single" } }` | a chart pane's feed facade | `full` | `md_unsubscribe` when the pane's stream ends (symbol change, interval change, pane removed by a smaller layout, chart destroyed); `md_release_window_owners` at window pipeline start; the backend's `release_window_owners(label)` when a chart window is destroyed |
| `Watchlist` | `"watchlist"` | the Watchlist page (main window only) | `quote` | `md_release_owner("watchlist")` when the page unmounts or switches list; `md_release_window_owners` from main at startup |

Existing owners are unchanged. One token keeps its highest mode across owners as before. Logout (`SessionEnded`) stops the socket but keeps the desired set, exactly as Phase 1 does for the dashboard: when a session becomes active again the supervisor resends it. Mode change (LIVE or PAPER) does not touch subscriptions or charts.

### 4.5 Chart windows (pop-outs)

New module `src-tauri/src/chart_windows.rs` and `src-tauri/src/commands/charts.rs`. `AppState` gains `pub chart_windows: ChartWindows` (clone, `Arc<Mutex<BTreeMap<String, ChartWindowEntry>>>` inside, `ChartWindowEntry { symbol, exchange, interval }`).

```rust
pub const CHART_WINDOW_PREFIX: &str = "chart-";
pub const MAX_CHART_WINDOWS: u32 = 8;
/// Lowest free n in 1..=8 given the labels in use, or None.
pub fn next_free_label(in_use: &[String]) -> Option<String>;
/// "RustAlgo chart - <symbol> <exchange> <interval>"
pub fn window_title(symbol: &str, exchange: &str, interval: &str) -> String;
```

Commands:

```rust
/// Opens a chart window for an instrument, or focuses the open one that already shows it.
/// Arguments: { symbol, exchange, interval? }. interval defaults to "5m"; must pass is_chart_interval_code.
#[tauri::command]
pub async fn open_chart_window(app: tauri::AppHandle, state: State<'_, AppState>, symbol: String, exchange: String, interval: Option<String>) -> AppResult<ChartWindowView>

/// What the calling chart window should show. notFound when the caller is not a registered chart window.
#[tauri::command]
pub async fn get_chart_window_init(window: tauri::WebviewWindow, state: State<'_, AppState>) -> AppResult<ChartWindowView>

/// The calling chart window reports what it shows now (after the user changed symbol or interval in it).
/// Arguments: { symbol, exchange, interval }. Updates the registry and the native title.
#[tauri::command]
pub async fn set_chart_window_instrument(window: tauri::WebviewWindow, state: State<'_, AppState>, symbol: String, exchange: String, interval: String) -> AppResult<ChartWindowView>

/// Every open chart window, by label.
#[tauri::command]
pub async fn list_chart_windows(state: State<'_, AppState>) -> AppResult<Vec<ChartWindowView>>
```

`open_chart_window` (async command: on Windows a window must not be built from a synchronous command):

1. Validate `interval` (default `"5m"`): validation error "Unknown chart interval." otherwise.
2. Resolve the instrument through `instruments.resolve(&InstrumentRef)` (propagates `instrumentsNotReady` or `notFound`). Use the resolved `symbol` and `exchange`.
3. If a registered window shows the same symbol and exchange: `unminimize`, `show`, `set_focus`; return it with `reused: true`.
4. `next_free_label`; none free: validation error "At most 8 chart windows can be open. Close one first."
5. Insert the registry entry first (so the new window's `get_chart_window_init` finds it), then build:
   `WebviewWindowBuilder::new(&app, label, WebviewUrl::App("index.html".into())).title(window_title(..)).inner_size(1200.0, 760.0).min_inner_size(640.0, 420.0).resizable(true).focused(true).build()`.
   Not incognito: the window must share `localStorage` and IndexedDB with the main window. On a build error remove the entry and return `AppError::internal("Could not open the chart window.")` with the error as detail.
6. Return `reused: false`.

The page a pop-out loads is the same `index.html` as the main window; `src/main.tsx` renders the pop-out root when the window label starts with `chart-` (section 5.3). The window learns its instrument only through `get_chart_window_init`; no query string is used.

Window lifecycle (`src-tauri/src/lib.rs`, `on_window_event`):

- A `chart-*` window `Destroyed`: remove the registry entry, then `state.market.release_window_owners(label)`.
- A `chart-*` window `Focused(true)`: the same triggers as the main window (`session.on_trigger()`, `market.retry_feed()`).
- The `main` window `CloseRequested`: destroy every `chart-*` window so the app exits with its main window (otherwise a pop-out would keep the backend alive without a main window).
- Logout: chart windows stay open; their feeds stop with the socket; charts keep the bars they have and show the session notice; after the next login they reload (3.8). Mode change: nothing happens in chart windows.

Capability file `src-tauri/capabilities/chart-windows.json`:

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "chart-windows",
  "description": "Pop-out chart windows (labels chart-1 to chart-8), view only: ...",
  "windows": ["chart-*"],
  "permissions": [
    "core:event:allow-listen",
    "core:event:allow-unlisten",
    "allow-get-app-snapshot", "allow-get-session", "allow-get-md-status", "allow-get-latest-ticks",
    "allow-search-symbols", "allow-md-subscribe", "allow-md-unsubscribe", "allow-md-release-owner",
    "allow-md-release-window-owners", "allow-get-chart-bars", "allow-get-chart-window-init",
    "allow-set-chart-window-instrument", "allow-open-chart-window"
  ]
}
```

`capabilities/main.json` adds an `allow-<command>` entry for every registered command (reported deviation, section 2.6). `tauri.conf.json` lists both identifiers (section 2.6).

### 4.6 Watchlists in SQLite

Migration `src-tauri/migrations/0002_watchlists.sql`, registered in `src-tauri/src/db/mod.rs` as `(2, "0002_watchlists", include_str!("../../migrations/0002_watchlists.sql"))`:

```sql
CREATE TABLE watchlists (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (length(trim(name)) BETWEEN 1 AND 40),
  position INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
CREATE TABLE watchlist_items (
  id INTEGER PRIMARY KEY,
  watchlist_id INTEGER NOT NULL REFERENCES watchlists(id) ON DELETE CASCADE,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  position INTEGER NOT NULL,
  added_at_ms INTEGER NOT NULL,
  UNIQUE (watchlist_id, exchange, symbol)
);
CREATE INDEX watchlist_items_order ON watchlist_items(watchlist_id, position);

-- Seed: one list with NIFTY 50 and NIFTY BANK (OpenAlgo index symbols on NSE_INDEX).
INSERT INTO watchlists (id, name, position, created_at_ms, updated_at_ms)
  VALUES (1, 'Default', 0, CAST(strftime('%s','now') AS INTEGER) * 1000, CAST(strftime('%s','now') AS INTEGER) * 1000);
INSERT INTO watchlist_items (watchlist_id, symbol, exchange, position, added_at_ms) VALUES
  (1, 'NIFTY', 'NSE_INDEX', 0, CAST(strftime('%s','now') AS INTEGER) * 1000),
  (1, 'BANKNIFTY', 'NSE_INDEX', 1, CAST(strftime('%s','now') AS INTEGER) * 1000);
-- The current CRUDEOIL future depends on the date and the master contract, so it is added later (see below).
INSERT INTO settings (key, value, updated_at_ms) VALUES ('watchlist_seed_crudeoil', 'pending', 0);
```

Pending seed: `apply_pending_watchlist_seed(state)` runs at the start of `list_watchlists` and `get_watchlist`. When the setting `watchlist_seed_crudeoil` is `pending` and the instrument index is not empty, in one transaction: resolve `instruments.default_dashboard_instrument()` (the nearest CRUDEOIL future); if the first watchlist by position does not already hold it, shift its items' positions by one and insert it at position 0; delete the setting. When the index is empty nothing happens and it runs again next time.

Storage module `src-tauri/src/db/watchlists.rs` (pure SQL over a `&Connection` or `&Transaction`, used inside `Db::write` / `Db::read`). Limits: `MAX_WATCHLISTS = 20`, `MAX_WATCHLIST_ITEMS = 200`, names trimmed, 1 to 40 characters, no control characters, unique ignoring case. Positions are always rewritten as `0..n-1` after any insert, delete or reorder.

Commands (`src-tauri/src/commands/watchlists.rs`):

| Command | Rust arguments | JS arguments | Returns | Errors (validation unless noted) |
| --- | --- | --- | --- | --- |
| `list_watchlists` | none | none | `Vec<WatchlistSummary>` ordered by position | |
| `get_watchlist` | `id: i64` | `{ id }` | `WatchlistView` (items ordered by position; each item resolved against the current index) | `notFound` "This watchlist no longer exists." |
| `create_watchlist` | `name: String` | `{ name }` | `WatchlistSummary` (appended last) | "Give the watchlist a name of 1 to 40 characters.", "A watchlist with this name exists already.", "At most 20 watchlists can be kept." |
| `rename_watchlist` | `id: i64, name: String` | `{ id, name }` | `WatchlistSummary` | as create, plus `notFound` |
| `delete_watchlist` | `id: i64` | `{ id }` | `Vec<WatchlistSummary>` (the remaining lists) | "The last watchlist cannot be deleted.", `notFound` |
| `reorder_watchlists` | `ids: Vec<i64>` | `{ ids }` | `Vec<WatchlistSummary>` | "Send every watchlist id exactly once." (must be a permutation) |
| `add_watchlist_item` | `watchlist_id: i64, item: InstrumentRef` | `{ watchlistId, item: { symbol, exchange } }` | `WatchlistView` (item appended last) | "This instrument is already in the watchlist.", "A watchlist holds at most 200 instruments.", `notFound`; the instrument must resolve in the current index (`instrumentsNotReady` or `notFound` otherwise); the stored symbol and exchange are the resolved ones |
| `remove_watchlist_item` | `watchlist_id: i64, item_id: i64` | `{ watchlistId, itemId }` | `WatchlistView` | `notFound` |
| `reorder_watchlist_items` | `watchlist_id: i64, item_ids: Vec<i64>` | `{ watchlistId, itemIds }` | `WatchlistView` | "Send every item id of the watchlist exactly once." |

Writes go through `Db::write` (one transaction each). No event is emitted: the Watchlist page lives only in the main window and every command returns the new state. Watchlist changes are not journaled.

### 4.7 Registration (`src-tauri/src/lib.rs`)

Add to `generate_handler!`: `commands::market::md_release_owner`, `commands::market::md_release_window_owners`, `commands::market::get_chart_bars`, `commands::charts::open_chart_window`, `commands::charts::get_chart_window_init`, `commands::charts::set_chart_window_instrument`, `commands::charts::list_chart_windows`, `commands::watchlists::list_watchlists`, `commands::watchlists::get_watchlist`, `commands::watchlists::create_watchlist`, `commands::watchlists::rename_watchlist`, `commands::watchlists::delete_watchlist`, `commands::watchlists::reorder_watchlists`, `commands::watchlists::add_watchlist_item`, `commands::watchlists::remove_watchlist_item`, `commands::watchlists::reorder_watchlist_items`. Add `pub mod chart_windows;` and the `commands` submodules. No new crates.

## 5. Frontend contract (FRONTEND)

### 5.1 IPC wrappers (`src/lib/ipc.ts`) and types (`src/lib/types.ts`)

Add the types of section 4.1 exactly (TypeScript names: `ChartIntervalCode`, `ChartViewOwner`, `ChartBarsArgs`, `ChartBars`, `ChartWindowView`, `WatchlistSummary`, `WatchlistItemView`, `WatchlistView`; `TickView.windowHighPaise?`, `TickView.windowLowPaise?`; `SubscriptionOwner` and `UiSubscriptionOwner` gain `"watchlist"` and `{ chartView: ChartViewOwner }`). `ChartWindowView.interval` is typed `ChartIntervalCode`.

```ts
export const mdReleaseOwner = (owner: UiSubscriptionOwner): Promise<void> => call("md_release_owner", { owner });
export const mdReleaseWindowOwners = (): Promise<void> => call("md_release_window_owners");
export const getChartBars = (args: ChartBarsArgs): Promise<ChartBars> => call("get_chart_bars", { ...args });
export const openChartWindow = (item: InstrumentRef, interval?: ChartIntervalCode): Promise<ChartWindowView> =>
  call("open_chart_window", { symbol: item.symbol, exchange: item.exchange, interval });
export const getChartWindowInit = (): Promise<ChartWindowView> => call("get_chart_window_init");
export const setChartWindowInstrument = (item: InstrumentRef, interval: ChartIntervalCode): Promise<ChartWindowView> =>
  call("set_chart_window_instrument", { symbol: item.symbol, exchange: item.exchange, interval });
export const listChartWindows = (): Promise<ChartWindowView[]> => call("list_chart_windows");
export const listWatchlists = (): Promise<WatchlistSummary[]> => call("list_watchlists");
export const getWatchlist = (id: number): Promise<WatchlistView> => call("get_watchlist", { id });
export const createWatchlist = (name: string): Promise<WatchlistSummary> => call("create_watchlist", { name });
export const renameWatchlist = (id: number, name: string): Promise<WatchlistSummary> => call("rename_watchlist", { id, name });
export const deleteWatchlist = (id: number): Promise<WatchlistSummary[]> => call("delete_watchlist", { id });
export const reorderWatchlists = (ids: number[]): Promise<WatchlistSummary[]> => call("reorder_watchlists", { ids });
export const addWatchlistItem = (watchlistId: number, item: InstrumentRef): Promise<WatchlistView> =>
  call("add_watchlist_item", { watchlistId, item });
export const removeWatchlistItem = (watchlistId: number, itemId: number): Promise<WatchlistView> =>
  call("remove_watchlist_item", { watchlistId, itemId });
export const reorderWatchlistItems = (watchlistId: number, itemIds: number[]): Promise<WatchlistView> =>
  call("reorder_watchlist_items", { watchlistId, itemIds });
```

where `ChartBarsArgs = { symbol: string; exchange: string; interval: HistoryInterval; fromMs: EpochMs; toMs: EpochMs }`. `mdSubscribe` and `mdUnsubscribe` keep their signatures with the widened owner type.

### 5.2 Pages and navigation

- `PageId` gains `"charts"` and `"watchlist"`. `PAGES` order: Dashboard, Charts, Watchlist, Orders, Trades, Positions, Holdings, Funds, Instruments, Settings, Activity.
- `src/pages/Charts.tsx` (lazy) and `src/pages/Watchlist.tsx`.
- The Charts page stays mounted once it has been shown: `App.tsx` renders it in a container with the `hidden` attribute while another page is current, so the grid, its live streams and any replay survive page switches. Every other page keeps today's mount and unmount behaviour. The grid is created only once its container has a non-zero size (a `ResizeObserver` callback, an event, then disconnected).
- Session gating: the Charts and Watchlist pages are not replaced by `SessionGate`; they show notices instead (5.6), because the layout and lists are useful while logged out.

### 5.3 Window roots

`src/main.tsx` reads `getCurrentWebviewWindow().label` from `@tauri-apps/api/webviewWindow` (no IPC). Label `main`: today's `App`. Label starting with `chart-`: `ChartWindowRoot` (lazy). Both share `QueryClientProvider`, `index.css` and the theme script in `index.html`.

Event pipeline for a chart window (`startChartWindowPipeline()` in `src/lib/events.ts`): subscribe first to `session:changed`, `instruments:status`, `md:status`, `md:ticks`, `alert` (toast) and `ui:resync`, with the same `seq` gating as the main pipeline; then `getAppSnapshot()`; then `mdReleaseWindowOwners()`; then `getChartWindowInit()`. The main pipeline also calls `mdReleaseWindowOwners()` once after its snapshot. Both pipelines register the `storage` listener for the theme key (2.5).

`ChartWindowRoot` layout: a thin header (text "RustAlgo chart", the symbol, exchange and interval, the Kite and Feed chips from `StatusChips` drawn as plain chips (`interactive={false}`, `show={["kite", "feed"]}`: a pop-out has no pages to open), the attribution text), the notices (5.6), the widget filling the rest, and the replay transport bar (5.5) at the bottom. On the widget's `symbol` and `interval` events it calls `setChartWindowInstrument(...)` so the backend title and registry follow. A failed `getChartWindowInit` shows "This chart window lost its instrument. Close it and pop the chart out again."

### 5.4 Launching a chart

`src/stores/charts.ts` (zustand):

```ts
export interface ChartLaunch { symbol: string; exchange: string; interval?: ChartIntervalCode; seq: number }
interface ChartsState {
  pending: ChartLaunch | null;
  /** Load an instrument into the active chart of the main grid and show the Charts page. */
  openChart: (item: InstrumentRef, interval?: ChartIntervalCode) => void;
  /** Taken by ChartDesk once the grid is ready. */
  takePending: () => ChartLaunch | null;
}
/** Opens or focuses a pop-out window; errors become toasts. */
export function popOutChart(item: InstrumentRef, interval?: ChartIntervalCode): Promise<void>;
```

`openChart` sets `pending` (with a new `seq`) and calls `useApp.getState().setPage("charts")`. `ChartDesk` subscribes to `pending`; once `await grid.ready` has settled it takes it and, on the active cell: stops a replay on that chart if one runs (5.5), then `widget.setSymbol(symbol, exchange)` and `widget.setInterval(interval)` when given. If symbol linking is on, the library propagates to linked charts.

Launch points (all text, no icons):

| Page | Click symbol text | "Chart" action | Double-click row | "Pop out" action |
| --- | --- | --- | --- | --- |
| Watchlist | charts it (`openChart`) | yes | yes | yes (`popOutChart`) |
| Positions (`PositionsTable`) | charts it | yes, last column | yes | no |
| Orders (`OrdersTable`) | charts it | yes, before Modify and Cancel | yes (but not when the double-click lands on a button) | no |

Rows with `symbolMapped: false` show the actions disabled with the tooltip text "This Kite symbol is not in the master contract." Double-clicking a disabled row does nothing.

Keyboard on the Charts page (main window, not in a text field): `Alt+P` pops out the active chart; `Alt+R` starts or exits replay on the active chart. These chords are not used by the library's default keymap (checked against `keyboard-shortcuts.mdx`: the library uses Alt with F, V, H, M, T, J, C, Alt+Shift+S and Alt+Enter).

### 5.5 Replay transport bar

Files: `src/charts/replay.ts` (a small controller wrapper, no React) and `src/components/charts/ReplayBar.tsx`. One replay at a time per window, on the active chart (grid) or the window's chart (pop-out). Other charts keep streaming.

Start ("Replay" text button in the Charts header and the pop-out header, or `Alt+R`):

1. The bar opens in **choose start** state: "Choose where replay starts: click a bar on the chart, or enter a date and time (IST)." with a date-time input (`YYYY-MM-DD HH:MM`), a bar number input, "Start" and "Cancel". A click on the chart (`widget.chart.on("click", e => e.time)`, listener removed when the state ends) picks the last bar whose time is at or before `e.time`. "Start" without a choice starts 100 bars before the last bar (or at bar 0).
2. Fence live data: `widget.alerts.setPaused(true)` and `widget.dataController?.setPaused(true)` before anything moves (the library pauses alerts itself only from `replay:start`). The live store keeps collecting.
3. `bars = [...(widget.dataController?.bars() ?? widget.series.getData())]`.
4. `new ReplayController(widget.chart, { series: widget.series, bars, startIndex, barMs: 1000, speed, scheduler: rafScheduler })`. Constructing it enters replay.

`rafScheduler: ReplayScheduler` drives playback from `requestAnimationFrame` and returns a cancel function. It runs only between Play and Pause, Stop, End, Exit or unmount (the library computes bars owed from its own clock, so a frame-paced callback plays at the right speed). It is the one user-armed animation clock allowed in our code (section 6); no `setInterval`.

Controls (text buttons, `aria-label`s, tabular numbers):

- "Play" / "Pause" (`replay.play({ speed })` / `replay.pause()`).
- "Step back" and "Step" (`stepBack()`, `step()`).
- Speed select: 0.5x, 1x, 2x, 4x, 8x, 16x (calls `play({ speed })` when playing, else stores it).
- A range slider `0..total-1` (seeks on input).
- "Go to": a date-time input (IST) and a bar number input with "Go": the date resolves by binary search to the last bar at or before it, then `seek(index)`.
- Readout: "Replay: SYMBOL EXCHANGE INTERVAL", the current bar time (`DD MON YYYY HH:MM` IST), "Bar i of N", and "Live updates paused".
- "Exit replay": `replay.stop()`, then `widget.dataController?.setPaused(false)`, then `widget.alerts.setPaused(false)` (stop first, then resume data, then alerts, as the library requires); the bar closes and the chart is back on live data with the bars collected meanwhile.

State comes only from `replay.state()` and the chart events `replay:frame`, `replay:play`, `replay:pause`, `replay:end`, `replay:stop`. On `replay:end` the bar shows "End of loaded history. Exit replay to return to live." and disables Play and Step.

Keyboard while a replay is active (a capturing `keydown` listener on `window`, ignored when focus is in an input, select or textarea; `preventDefault` and `stopPropagation` on a match so the chart does not also pan): `Space` play or pause; `Shift+ArrowRight` step; `Shift+ArrowLeft` step back; `Shift+ArrowUp` and `Shift+ArrowDown` next and previous speed; `Alt+R` exit; `Escape` exits only when focus is inside the replay bar. In the main window these keys act only while the Charts page is shown (ReplayBar `active`), so a replay left running behind another page never takes Space or Shift+Arrow from it. While the bar waits for a start, the window's own `Alt+R` handler ends it.

Replay ends automatically (with the same stop then resume order) when: the replayed widget emits `symbol` or `interval`; the cell is removed by a layout change or the chart is destroyed (the library also ends it on `destroy`; our wrapper listens and clears its state); the window unloads; a chart launch targets that chart (5.4). Alerts are suspended by the library during replay. Order entry does not exist (decision 2).

### 5.6 Notices, empty and error states

A notices strip above the grid (and under the pop-out header), plain text with a coloured left border like `UnverifiedNotice`:

| Condition | Text | Action |
| --- | --- | --- |
| session gated (`isSessionGated`) | "Log in to Kite to load chart history and live prices. Saved layouts and drawings are kept." | "Go to Settings" (main window only) |
| session `unverified` | the session's own message | "Go to Settings" (main) |
| instruments not ready | "The master contract is not loaded yet. Symbol search and charts need it." | "Go to Instruments" (main) |
| permission flag (3.8) | the sentence in 3.8 | Dismiss |
| feed reconnected (3.10) | the sentence in 3.10 | Dismiss |
| grid failed to build | "The chart desk could not start: <reason>." | "Try again" (rebuilds) |

Inside each chart the widget shows its own loading, empty, stale, error and Retry states; we do not duplicate them.

### 5.7 Grid layout persistence

Handled by the library (`persist: "rustalgo-desk"`, IndexedDB, section 2.3): layout preset, splitter weights, link groups, each chart's symbol, interval, chart type, indicators, drawings per instrument, panes, scales, alerts and keymap. Restored when the Charts page is first shown in a session (`await grid.ready` before reading state). A restored desk loads each chart's history through the feed (one request per chart, rate limited, 3.4). Nothing chart-related is written to SQLite.

### 5.8 Watchlist page

`src/pages/Watchlist.tsx` with components under `src/components/watchlist/`. Data with react-query (no refetch interval, as configured in Phase 1): `["watchlists"]` for summaries, `["watchlist", id]` for a list; mutations replace the cached value with the command reply.

Layout: header "Watchlist" with a native select of lists (`NativeSelect`), "New list", "Rename", "Delete" (confirm dialog; disabled for the last list); an add box reusing `SymbolSearch` from `src/components/market/SymbolSearch.tsx` (choosing a result calls `addWatchlistItem`); then the table.

Columns: Symbol (text button, charts it), Exchange, LTP, Change (signed, coloured), Change %, Volume, Last tick (HH:MM:SS IST, muted when stale), Actions: "Chart", "Pop out", "Up", "Down", "Remove". Missing values show `--`. A stale tick shows the price in muted text with the title "No tick for 10 s".

Live prices: when the page shows a list, `mdReleaseOwner("watchlist")`, then `mdSubscribe(resolvedItems, "quote", "watchlist")`, then one `getLatestTicks(resolvedItems)` for the initial render (an event-triggered read, not a poll). Values then come from `useTicks` (fed by `md:ticks`). Change and change % use `TickView.changePaise` and `changePct`. Add and remove subscribe or unsubscribe that one item. Switching lists or leaving the page calls `mdReleaseOwner("watchlist")`. When `instruments:status` becomes ready or a new session becomes active, the page subscribes the current list again (items may resolve now).

States: empty list "This watchlist is empty. Search above to add instruments."; logged out: the list shows with `--` prices and "Log in to Kite for live prices."; instruments not ready: "Prices start once the master contract is loaded."; unresolved item: the row shows "Not in the master contract (expired?)" in the LTP cell, only Remove and the Up and Down buttons enabled; command errors become toasts with `errorSentence`.

Keyboard: in the table, `Enter` charts the focused row; `Alt+ArrowUp` and `Alt+ArrowDown` move the focused row; `Delete` asks to remove it.

### 5.9 Other frontend changes

- `src/lib/cssColor.ts` (moved helper, 2.5).
- `src/lib/candles.ts`: CDS and BCD session open (3.3).
- `eslint.config.js`: already forbids global `setInterval`; keep it. No other rule change is required.
- `vite.config.ts`: no change expected. If the build needs it, `optimizeDeps.include` for `openalgo-charts/widget` is the only allowed addition.
- `THIRD-PARTY-NOTICES.md` (2.4).

## 6. The no polling rule, applied

| Part | How data moves | Timers that exist and why they are allowed |
| --- | --- | --- |
| Chart history | `get_chart_bars` only from `getBars` and `getBarsPage`, which the widget calls on initial load, symbol or interval change, paging, preset ranges and Go to; our Reload; a new session | the backend history limiter's one sleep per request (Phase 1) |
| Library refreshes | `loading.pollIntervalMs: 0`. `refreshOnBarClose` (one tail request 2.5 s after a tick opens a new bar), `refreshOnGap` (one tail request when a pushed bar skips buckets) and `onResync` on a feed reconnect: event-triggered one-shots, the OpenAlgo /trading repair model (3.0) | the library's one-shot delay timers armed by those events |
| Live bars | `md:ticks` events only, through the library's `CandleBuilder` in the window | none (Phase 1's event-armed 150 ms flush stays in the backend) |
| Watchlist prices | `md:ticks`; one `getLatestTicks` per list display | Phase 1's per-tick stale one-shot in `useTicks` |
| Watchlist data | commands on user action; replies update the cache | none |
| Chart windows | opened on user action; backend releases owners on the `Destroyed` window event | none |
| Theme across windows | `storage` events | none |
| Replay | user-driven | `rafScheduler`, armed by Play and disarmed by Pause, Stop, End, Exit or unmount; it animates replay and reads no data |
| Library chrome | | the widget's own UI timers (bottom bar clock, market status one-shots at the next phase change, toasts, tooltip dwell, the 250 ms save debounce, the symbol search debounce): user-interface timers inside the dependency, not data polling. Our code adds none |

Static checks that must pass (both agents run the ones for their side):

- `rg -n "(^|[^.\w])setInterval\s*\(" src` finds nothing (method calls such as `widget.setInterval(code)` are fine).
- `rg -n "pollIntervalMs" src` finds only `pollIntervalMs: 0`.
- `rg -n "refreshOnBarClose|refreshOnGap|refreshWindowBars" src` finds only the `loading` option of section 3.0.
- `rg -n "tokio::time::interval|interval_at" src-tauri/src` finds nothing.
- No emoji, U+2013 or U+2014 in any file either agent touched (`rg -n "[\x{2013}\x{2014}]"` and an emoji range check).
- `npm ls openalgo-charts` shows exactly 2.7.5; no icon package in `package.json`.

## 7. Tests

### 7.1 Rust (`cargo test` in `src-tauri`, debug)

- `market/history.rs`: `max_days_per_request` for all eight intervals; `plan_chunks` for a range inside one chunk, exactly one span, one second over a span (two chunks), the 10 chunk limit (10 is fine, 11 is a validation error), `from > to` error, chunks are contiguous, non-overlapping, oldest first and cover the whole range; `merge_candles` sorts and de-duplicates by `t` with the later part winning.
- `chart_bars` with a mock HTTP server or a test `KiteClient` base URL if one exists; otherwise the pure parts above plus: a future range returns no candles and `requests: 0` (with `FixedClock`); the PermissionException mapping (`classify_response` on the 403 body, then the mapping function) gives `kind: kite`, the fixed message and a detail starting with `PermissionException`.
- `types.rs`: JSON of `SubscriptionOwner::Watchlist` is `"watchlist"`; `ChartView` is `{"chartView":{"window":"main","pane":"p1"}}` and round-trips; `ChartBars`, `ChartWindowView`, `WatchlistView` and `TickView` (with and without the window fields) serialise camelCase and omit absent fields.
- `check_ui_owner`: every row of 4.1 (accept and refuse).
- `subscriptions.rs`: `remove_owners_where` removes only matching owners, unsubscribes tokens whose last owner left, lowers the mode when a higher owner leaves; `release_window_owners("chart-2")` leaves `main` panes and `chart-3` panes alone; `"main"` also removes `Watchlist`.
- `ui_ticks.rs`: `batch_views` copies the drained window as `windowLowPaise` and `windowHighPaise`.
- `events.rs`: `is_ui_window` accepts `main`, `chart-1`, `chart-8`; refuses `kite-login`, `chart-`, `chart-x`, `charts-1`.
- `chart_windows.rs`: `next_free_label` (empty gives `chart-1`; reuses the lowest gap; none when eight are used); `window_title`; interval validation with `is_chart_interval_code` (list codes, derived codes such as `45m`, `2h`, `3MO`, and refusals such as `30s`, `100T`, `0m`, `1000m`).
- `db/watchlists.rs` on a temp database with migrations 0001 and 0002: seed rows exist (Default with NIFTY and BANKNIFTY on NSE_INDEX, setting `watchlist_seed_crudeoil` pending); create, rename (case-insensitive uniqueness), delete with cascade, refuse deleting the last list, 20 list and 200 item limits, duplicate item refused, remove and reorder rewrite positions `0..n-1`, reorder refuses non-permutations; the pending seed inserts the CRUDEOIL future at position 0 once and deletes the setting (use the fixture index), and does nothing while the index is empty.
- `db/mod.rs`: migration 2 applies on a fresh database and on a database that already has migration 1 with data.

### 7.2 TypeScript (`npm test`, vitest)

- `intervals.test.ts`: `kiteIntervalFor` and `intervalMinutes` for every native code; `isNativeIntervalCode`; after `ensureChartSetup()`, `resolveInterval("1MO")` is a calendar month in Asia/Kolkata, `resolveInterval("1m")` is 60 seconds, `resolveInterval("1d")` has `anchorSec` -19800; `KITE_MAX_DAYS` equals the table in 3.4.
- `window.test.ts`: `historyWindow` for 1m on NSE (500 bars gives 7 calendar days), 1m on MCX, 1h, 1d, 1w (starts on a Monday 00:00 IST), 1MO (starts on the 1st), and the clamps (never more than `KITE_MAX_DAYS * 10` days; 1w and 1MO at most 15 years).
- `pipeline.test.ts`: the market sources per exchange (1m bounds align to 09:15 on NSE and 09:00 on MCX; the NSE 1h buckets run 09:15 to 10:15 and the last 15:15 to 15:30; 1d is the IST day); `planTimeframe` picks the native source for 5m and 1h, 1m for 2m and 4m, 15m for 45m, 1h for 2h, 3h and 4h, 1d for 1w and 1MO; `canServeInterval` refuses seconds and tick codes; `withTimeframes` over a fake raw feed builds 45m bars from 15m bars and weeks starting Monday 00:00 IST from day bars (a day candle stamped Monday 00:00 IST, Sunday 18:30 UTC, belongs to that week).
- `liveFeed.test.ts` (fake `md:ticks`): the builder continues a seed in the same bucket; the first tick in a newer bucket is provisional; rollover at 09:15 + n x interval on NSE and 09:00 + n x interval on MCX; `day-delta` volume from the cumulative Kite volume, including a new IST day; window high and low widen the bar without adding volume; late ticks dropped; out-of-session ticks dropped for intraday codes; indices carry no volume; `onResync` is called once per live subscription when `md:status` returns to `live`; after a PermissionException no further `get_chart_bars` call is made.
- `withBarCache` is the library's and is not unit tested here; `feed.test.ts` checks that identical in-flight raw requests share one `get_chart_bars` call.
- `feed.test.ts`: `getBars` widens a small widget window to sessions; `getBarsPage` returns `nextBefore` equal to the window start and leaves `hasMore` undefined; a PermissionException resolves `[]` and sets the permission flag; logged out rejects with the sentence of 3.8; an aborted signal rejects with its reason; `subscribeBars` reference counting (subscribe new, then release old, for the same item makes exactly one `mdSubscribe` and no `mdUnsubscribe`); `searchSymbols` maps `SymbolRow` to `SymbolMatch` (asset classes, names).
- `sessions.test.ts`: `usOnStandardTime` on the same dates as the Rust clock tests (both switch days and their neighbours); MCX exception dates get `0900-2355`; NSE calendar `marketStatusAt` open at 10:00 IST on a weekday and closed on Saturday.
- `candles.test.ts` stays green with the CDS and BCD change.

### 7.3 Build and lint

`npm run build`, `npm run lint`, `npm test`, `cargo test` all pass. `cargo clippy` warnings in new code are fixed when cheap. Debug builds only.

### 7.4 Manual acceptance checklist (the user, with a Kite Connect app)

1. Light theme on first run. Charts page shows CRUDEOIL (the dashboard instrument) at 5m with candles from history and a live forming candle that moves with ticks.
2. Switch the app to Dark: every chart, the grid bar and the bottom bar turn dark; switching back restores light. The chart's own theme button switches the whole app.
3. Grid bar: choose 2x2, then 4x4 (16 charts), then 1x1; splitters drag; maximize and restore; the layout and each chart's symbol, interval, indicators and drawings survive an app restart.
4. Symbol box search finds NIFTY (NSE_INDEX), a NIFTY option, a CRUDEOIL option and RELIANCE (NSE). Each loads history and streams live bars.
5. Intervals 1m, 3m, 5m, 10m, 15m, 30m, 1h, 1d, 1w, 1MO all load; 1h bars start at 09:15 on NSE and 09:00 on MCX; weekly bars start on Mondays; monthly bars on the 1st. Times read in IST.
6. Scroll left on a 1m chart: older days load; the app log shows `get_chart_bars` calls only while scrolling. Leave the app idle for five minutes with charts open: no `get_chart_bars` calls in the log. Minimise and restore the main window: no calls.
7. Add RSI, MACD and Supertrend; draw a trend line, a horizontal line and a Fibonacci retracement; undo and redo; switch symbol and back: the drawings belong to their symbol.
8. Chart types: Heikin Ashi, Renko, line, area render.
9. Bottom bar: market status reads open or closed correctly for NSE and MCX (including 23:55 close in US standard time); ranges 1D, 5D, 1M work; Go to a date two months back loads older history.
10. Replay: Alt+R, click a bar from this morning, Play at 4x, Pause, Step, Step back, speed change, jump to a date, jump to a bar number, Exit. During replay the chart does not move with ticks; after Exit the chart is live and up to date. The keyboard shortcuts work and do not pan the chart.
11. Pop out the active chart (Alt+P): a native window opens titled "RustAlgo chart - <symbol> <exchange> <interval>", streams live, can move to a second monitor, follows the app theme. Pop out the same instrument again: the open window is focused. Open eight windows; the ninth is refused with the message. Change the symbol inside a pop-out: its title follows. Close a pop-out: its subscriptions are released (Feed chip subscription count drops). Close the main window: all pop-outs close and the app exits.
12. Watchlist: the Default list shows NIFTY, BANKNIFTY and the current CRUDEOIL future with live LTP, change and change %. Create "Banks", add HDFCBANK and ICICIBANK through search, reorder with Up and Down, remove one, rename the list, delete it (Default cannot be deleted when it is the last). Click a row: the Charts page shows it in the active chart. "Pop out" opens a chart window.
13. Positions and Orders: "Chart", a click on the symbol and double-click each open the instrument in the active chart. Unmapped rows show the actions disabled.
14. Logout: charts keep their bars, show the login notice and stop moving; log in again: charts reload once and stream again. LIVE to PAPER switch: charts unaffected.
15. A Kite app without the historical data add-on (if available): charts show the permission notice and still build candles from ticks.
16. Feed drop (disconnect the network briefly): after reconnect the chart repairs the gap by itself and the notice says recent bars were refreshed. Bar close repair: a few seconds after a 1m bar closes, its OHLC and volume match Kite's 1m history. Derived intervals: 2m, 45m, 2h and 1w charts load history and update live.
17. No order entry anywhere on a chart: the right-click menu has no Buy or Sell rows.
18. `THIRD-PARTY-NOTICES.md` exists with the openalgo-charts NOTICE text; the Charts page shows the attribution text; no corner logo on charts.

## 8. File ownership

Each file has exactly one owner. An agent never edits a file owned by the other. Files not listed and not covered by a pattern below are not touched by either agent.

| Owner | Files (create or edit) |
| --- | --- |
| BACKEND | `src-tauri/migrations/0002_watchlists.sql` (new) |
| BACKEND | `src-tauri/capabilities/chart-windows.json` (new) |
| BACKEND | `src-tauri/tauri.conf.json` (CSP and capability list only) |
| BACKEND | `src-tauri/src/types.rs`, `src-tauri/src/events.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/state.rs` |
| BACKEND | `src-tauri/src/chart_windows.rs` (new) |
| BACKEND | `src-tauri/src/db/mod.rs` (migration list), `src-tauri/src/db/watchlists.rs` (new) |
| BACKEND | `src-tauri/src/market/mod.rs`, `src-tauri/src/market/subscriptions.rs`, `src-tauri/src/market/ui_ticks.rs`, `src-tauri/src/market/latest.rs` (only if the window plumbing needs it), `src-tauri/src/market/history.rs` (new) |
| BACKEND | `src-tauri/src/commands/mod.rs`, `src-tauri/src/commands/market.rs`, `src-tauri/src/commands/charts.rs` (new), `src-tauri/src/commands/watchlists.rs` (new) |
| BACKEND | `src-tauri/src/kite/instruments.rs` only if `default_dashboard_instrument` needs a public helper for the seed (no behaviour change) |
| BACKEND | Rust tests next to the code or in `src-tauri/tests/` |
| BACKEND | must not touch: `src-tauri/Cargo.toml` versions (no new crates expected; if one is truly needed, report it), `src-tauri/capabilities/main.json`, anything outside `src-tauri/` |
| FRONTEND | `src/lib/types.ts`, `src/lib/ipc.ts` (adds the wrappers and types exactly as in 5.1) |
| FRONTEND | `src/lib/events.ts`, `src/lib/candles.ts`, `src/lib/cssColor.ts` (new) |
| FRONTEND | `src/charts/**` (new: `setup.ts`, `options.ts`, `feed.ts` (raw feed), `pipeline.ts` (market sources, `withBarCache` and `withTimeframes` wiring, `canServeInterval`), `liveHub.ts` (tick fan-out to `CandleBuilder`s), `intervals.ts`, `window.ts`, `sessions.ts`, `theme.ts`, `replay.ts`, `symbols.ts`, and their `*.test.ts`; not `historyCache.ts`, `liveBars.ts` or `aggregate.ts`) |
| FRONTEND | `src/components/charts/**` (new: `ChartDesk.tsx`, `ChartWindowRoot.tsx`, `ReplayBar.tsx`, `ChartNotices.tsx`) |
| FRONTEND | `src/components/watchlist/**` (new) |
| FRONTEND | `src/pages/Charts.tsx`, `src/pages/Watchlist.tsx` (new) |
| FRONTEND | `src/App.tsx`, `src/main.tsx`, `src/stores/app.ts`, `src/stores/charts.ts` (new) |
| FRONTEND | `src/components/books/PositionsTable.tsx`, `src/components/books/OrdersTable.tsx`, `src/components/market/HistoryChart.tsx` (only to import the moved `cssColor`) |
| FRONTEND | `package.json`, `package-lock.json` (openalgo-charts 2.7.5 already added; no other dependency changes), `vite.config.ts`, `eslint.config.js`, `tsconfig*.json`, `index.html` |
| FRONTEND | `THIRD-PARTY-NOTICES.md` (new, repository root) |
| Neither | `docs/**` (this spec and the interfaces file are fixed; report deviations instead), `README.md`, `LICENSE`, `src-tauri/Cargo.toml` version, `package.json` version, any git operation |

How the two sides meet without talking: the command names, argument names, return shapes and the owner JSON in sections 4 and 5.1 (also listed in `docs/charts-interfaces.md`); the event names, which do not change; the interval codes in 3.3 (`CHART_INTERVALS` in Rust equals `CHART_INTERVAL_CODES` in TypeScript); the window label scheme `chart-<n>`, n from 1 to 8; the pane id `single` for a pop-out; the CSP in 2.6.
