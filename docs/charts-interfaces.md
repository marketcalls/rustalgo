# RustAlgo 1.0.1: Charts and Watchlist interfaces

> Amendment A: chart data follows the OpenAlgo /trading pipeline (CandleBuilder, withBarCache, withTimeframes, event-triggered repair). See docs/charts-spec.md section 3.0.

The new and changed commands, events, types and subscription owners for release 1.0.1, in one place. `docs/charts-spec.md` is authoritative; this file only lists the new and changed pieces. Phase 1 interfaces (`docs/phase1-interfaces.md`) are unchanged except where noted here.

Conventions: Rust arguments are snake_case and JavaScript arguments camelCase; returns are camelCase; absent optional fields are omitted; errors are `AppError { kind, message, detail? }`. Money is integer paise across IPC. The `window` and `app` parameters are injected by Tauri and are not JavaScript arguments.

## 1. Commands

| Rust command (module) | JS args | Returns | TS wrapper | Notes |
| --- | --- | --- | --- | --- |
| `md_subscribe` (market) CHANGED | `{ items, mode, owner }` | `SubscriptionView[]` | `mdSubscribe(items, mode, owner)` | now checks the owner against the caller window (`check_ui_owner`) |
| `md_unsubscribe` (market) CHANGED | `{ items, owner }` | `SubscriptionView[]` | `mdUnsubscribe(items, owner)` | same check |
| `md_release_owner` (market) | `{ owner }` | `null` | `mdReleaseOwner(owner)` | removes one owner from every token |
| `md_release_window_owners` (market) | none | `null` | `mdReleaseWindowOwners()` | removes the caller window's `chartView` owners, plus `watchlist` when the caller is `main`; called once at each window's pipeline start |
| `get_chart_bars` (market) | `{ symbol, exchange, interval, fromMs, toMs }` | `ChartBars` | `getChartBars(args)` | `interval` is a Kite word (`HistoryInterval`); backend splits into at most 10 Kite requests, 3 per second |
| `open_chart_window` (charts) | `{ symbol, exchange, interval? }` | `ChartWindowView` | `openChartWindow(item, interval?)` | focuses an open window with the same instrument (`reused: true`); at most 8 windows |
| `get_chart_window_init` (charts) | none | `ChartWindowView` | `getChartWindowInit()` | the caller's own entry; `notFound` for a non-chart window |
| `set_chart_window_instrument` (charts) | `{ symbol, exchange, interval }` | `ChartWindowView` | `setChartWindowInstrument(item, interval)` | caller reports its instrument; title follows |
| `list_chart_windows` (charts) | none | `ChartWindowView[]` | `listChartWindows()` | |
| `list_watchlists` (watchlists) | none | `WatchlistSummary[]` | `listWatchlists()` | runs the pending CRUDEOIL seed first |
| `get_watchlist` (watchlists) | `{ id }` | `WatchlistView` | `getWatchlist(id)` | runs the pending seed first |
| `create_watchlist` (watchlists) | `{ name }` | `WatchlistSummary` | `createWatchlist(name)` | 1 to 40 chars, unique ignoring case, at most 20 lists |
| `rename_watchlist` (watchlists) | `{ id, name }` | `WatchlistSummary` | `renameWatchlist(id, name)` | |
| `delete_watchlist` (watchlists) | `{ id }` | `WatchlistSummary[]` | `deleteWatchlist(id)` | refuses the last list |
| `reorder_watchlists` (watchlists) | `{ ids }` | `WatchlistSummary[]` | `reorderWatchlists(ids)` | must be a permutation |
| `add_watchlist_item` (watchlists) | `{ watchlistId, item: { symbol, exchange } }` | `WatchlistView` | `addWatchlistItem(watchlistId, item)` | must resolve; no duplicates; at most 200 items |
| `remove_watchlist_item` (watchlists) | `{ watchlistId, itemId }` | `WatchlistView` | `removeWatchlistItem(watchlistId, itemId)` | |
| `reorder_watchlist_items` (watchlists) | `{ watchlistId, itemIds }` | `WatchlistView` | `reorderWatchlistItems(watchlistId, itemIds)` | must be a permutation |

Unchanged and still used by the charts: `search_symbols`, `get_latest_ticks`, `get_dashboard_instrument`, `get_app_snapshot`. `get_history` stays for the Dashboard only.

Fixed error texts (all `kind: "validation"` unless shown):

- `get_chart_bars`: "This history range needs more than 10 requests to Kite. Ask for a shorter range."; permission: `kind: "kite"`, "Historical data is not enabled for this Kite Connect app.", detail starting `PermissionException`.
- owners: "The UI cannot subscribe on behalf of a paper order.", "A chart can only subscribe for its own window.", "Only the main window can use this subscription owner."
- chart windows: "Unknown chart interval.", "At most 8 chart windows can be open. Close one first.", `kind: "internal"` "Could not open the chart window."
- watchlists: "Give the watchlist a name of 1 to 40 characters.", "A watchlist with this name exists already.", "At most 20 watchlists can be kept.", "The last watchlist cannot be deleted.", "Send every watchlist id exactly once.", "This instrument is already in the watchlist.", "A watchlist holds at most 200 instruments.", "Send every item id of the watchlist exactly once.", `kind: "notFound"` "This watchlist no longer exists."

## 2. Events

No new event names. Changes:

- Every UI event and `ui:resync` is now delivered to the `main` window and to every `chart-<n>` window (n from 1 to 8). The `kite-login` window receives nothing. Envelope and payloads are unchanged.
- `md:ticks`: each `TickView` may carry `windowHighPaise` and `windowLowPaise` (the highest and lowest LTP since the previous batch). Additive and optional.

## 3. Types

```ts
// Amendment A: chart windows carry any interval the charts can build.
type ChartIntervalCode = string; // the widget list: "1m" "2m" "3m" "4m" "5m" "10m" "15m" "30m" "45m" "1h" "2h" "3h" "4h" "1d" "1w" "1MO", or a derived code
type NativeIntervalCode = "1m" | "3m" | "5m" | "10m" | "15m" | "30m" | "1h" | "1d"; // served by get_chart_bars through the Kite interval
// Rust: types::CHART_INTERVALS (the widget list, same order), types::is_chart_interval_code; DEFAULT_CHART_INTERVAL = "5m"

interface ChartViewOwner { window: string; pane: string }           // window "main" or "chart-<n>"; pane 1..64 chars, "single" in a pop-out

type SubscriptionOwner =
  | "dashboardView" | "positions" | "quotePanel"
  | { paperOrder: string }
  | "watchlist"                                                     // NEW
  | { chartView: ChartViewOwner };                                  // NEW
type UiSubscriptionOwner = "dashboardView" | "positions" | "quotePanel" | "watchlist" | { chartView: ChartViewOwner };   // widened

interface ChartBarsArgs { symbol: string; exchange: string; interval: HistoryInterval; fromMs: EpochMs; toMs: EpochMs }
interface ChartBars { candles: Candle[]; fromMs: EpochMs; toMs: EpochMs; requests: number }

interface ChartWindowView { label: string; symbol: string; exchange: string; interval: ChartIntervalCode; reused: boolean }

interface WatchlistSummary { id: number; name: string; position: number; itemCount: number }
interface WatchlistItemView { id: number; symbol: string; exchange: string; position: number; resolved: boolean; instrument?: SymbolRow }
interface WatchlistView { id: number; name: string; position: number; items: WatchlistItemView[] }

interface TickView {
  // ...Phase 1 fields unchanged...
  windowHighPaise?: Paise;   // NEW
  windowLowPaise?: Paise;    // NEW
}
```

Rust: `ChartViewOwner` struct; `SubscriptionOwner::{Watchlist, ChartView(ChartViewOwner)}` appended; `ChartBars`, `ChartWindowView`, `WatchlistSummary`, `WatchlistItemView`, `WatchlistView` with `#[serde(rename_all = "camelCase")]`; `TickView.window_high_paise`, `TickView.window_low_paise` as `Option<Paise>` skipped when `None`.

## 4. Subscription owners

| Owner | JSON | Window | Mode | Subscribed by | Released by |
| --- | --- | --- | --- | --- | --- |
| `chartView` | `{ "chartView": { "window": "main", "pane": "<grid pane id>" } }` | main | `full` | a chart pane's feed when its live stream starts | `md_unsubscribe` when the stream ends; `md_release_window_owners` at pipeline start |
| `chartView` | `{ "chartView": { "window": "chart-3", "pane": "single" } }` | chart-3 | `full` | the pop-out's feed | as above, plus the backend on the window's `Destroyed` event |
| `watchlist` | `"watchlist"` | main only | `quote` | the Watchlist page for the list on screen | `md_release_owner("watchlist")` on unmount or list switch; `md_release_window_owners` from main |

## 5. Windows, capability, storage

- Window labels: `main`, `kite-login` (Phase 1), `chart-1` to `chart-8` (new, created at runtime, URL `index.html`, 1200x760, min 640x420, not incognito). Title: `RustAlgo chart - <symbol> <exchange> <interval>`.
- `src/main.tsx` renders `ChartWindowRoot` when the window label starts with `chart-`.
- Capability `src-tauri/capabilities/chart-windows.json`: identifier `chart-windows`, windows `["chart-*"]`, permissions `core:event:allow-listen`, `core:event:allow-unlisten`. `tauri.conf.json` capabilities: `["main-window", "chart-windows"]`.
- CSP: `default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self'`.
- SQLite migration 2 `0002_watchlists.sql`: tables `watchlists`, `watchlist_items`; seed list `Default` (id 1) with `NIFTY` and `BANKNIFTY` on `NSE_INDEX`; setting `watchlist_seed_crudeoil = pending` (the nearest CRUDEOIL future is inserted at position 0 once the master contract is loaded).
- Chart layouts and drawings: IndexedDB database `rustalgo-charts`, namespaces `rustalgo-desk` (main grid) and `rustalgo-popout-<n>` (pop-outs). Theme: `localStorage` key `rustalgo-theme` (unchanged).

## 6. Owners of these interfaces

| Piece | Owner |
| --- | --- |
| Rust commands, Rust types, events emitter, chart window registry, migration 0002, capability file, CSP | BACKEND (`src-tauri/**`) |
| `src/lib/types.ts`, `src/lib/ipc.ts` wrappers, the feed, stores, pages, `THIRD-PARTY-NOTICES.md` | FRONTEND (`src/**`, root config files) |
