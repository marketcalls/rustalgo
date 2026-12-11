// Typed wrappers for every Tauri command and event (spec section 12).
// Owned by the shared foundation; the UI calls these and never `invoke` or
// `listen` directly.
//
// Startup order for the UI: subscribe to every event first (listenAll or the
// individual on* functions), then call getAppSnapshot, then getBook and
// getLatestTicks. Drop any event whose seq is <= snapshot.lastSeq. On
// ui:resync, fetch the snapshot again.
//
// Nothing here polls. Every fetch is a one-shot call triggered by an event or
// a user action.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import type {
  AlertView,
  AppError,
  AppSnapshot,
  BookDataByView,
  BookSnapshot,
  BookSnapshotOf,
  BookView,
  BrokerConfigView,
  Candle,
  ChartBars,
  ChartBarsArgs,
  ChartIntervalCode,
  ChartWindowView,
  EventName,
  EventPayloads,
  HistoryArgs,
  InstrumentRef,
  InstrumentsStatus,
  JournalEntry,
  LtpView,
  MdMode,
  MdStatus,
  Mode,
  ModeView,
  MtmUpdate,
  OrderChanges,
  OrderRequest,
  OrderUpdateView,
  PaperAccountView,
  PlaceResult,
  QuoteView,
  SaveBrokerConfigArgs,
  SessionView,
  Started,
  SubscriptionView,
  SymbolRow,
  TickView,
  UiEnvelope,
  UiSubscriptionOwner,
  WatchlistSummary,
  WatchlistView,
} from "./types";

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

const ERROR_KINDS = new Set([
  "notLoggedIn",
  "instrumentsNotReady",
  "validation",
  "busy",
  "kite",
  "rateLimited",
  "sessionDead",
  "network",
  "internal",
  "staleExpectation",
  "notFound",
]);

/** True when a thrown value is an AppError from Rust. */
export function isAppError(e: unknown): e is AppError {
  return (
    typeof e === "object" &&
    e !== null &&
    typeof (e as AppError).kind === "string" &&
    ERROR_KINDS.has((e as AppError).kind) &&
    typeof (e as AppError).message === "string"
  );
}

/** Normalises anything thrown by invoke into an AppError. */
export function toAppError(e: unknown): AppError {
  if (isAppError(e)) return e;
  if (e instanceof Error) return { kind: "internal", message: e.message };
  if (typeof e === "string") return { kind: "internal", message: e };
  return { kind: "internal", message: "Unexpected error." };
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (e) {
    throw toAppError(e);
  }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

export const getAppSnapshot = (): Promise<AppSnapshot> => call("get_app_snapshot");

// Session and broker configuration
export const getBrokerConfig = (): Promise<BrokerConfigView> => call("get_broker_config");
export const saveBrokerConfig = (args: SaveBrokerConfigArgs): Promise<BrokerConfigView> =>
  call("save_broker_config", { ...args });
export const startLogin = (): Promise<Started> => call("start_login");
export const completeLoginFromUrl = (url: string): Promise<SessionView> => call("complete_login_from_url", { url });
export const cancelLogin = (): Promise<SessionView> => call("cancel_login");
export const logout = (): Promise<SessionView> => call("logout");
export const getSession = (): Promise<SessionView> => call("get_session");

// Instruments
export const getInstrumentsStatus = (): Promise<InstrumentsStatus> => call("get_instruments_status");
export const downloadInstruments = (force?: boolean): Promise<Started> => call("download_instruments", { force });
export const searchSymbols = (query: string, exchange?: string, limit?: number): Promise<SymbolRow[]> =>
  call("search_symbols", { query, exchange, limit });
export const getDashboardInstrument = (): Promise<SymbolRow> => call("get_dashboard_instrument");
/** The default dashboard instrument (nearest CRUDEOIL future), whatever the user saved. */
export const getDefaultDashboardInstrument = (): Promise<SymbolRow> => call("get_default_dashboard_instrument");
/** Saves the dashboard choice; null goes back to the default instrument. Returns the instrument now shown. */
export const setDashboardInstrument = (item: InstrumentRef | null): Promise<SymbolRow> =>
  call("set_dashboard_instrument", { item });

// Market data
export const mdSubscribe = (
  items: InstrumentRef[],
  mode: MdMode,
  owner: UiSubscriptionOwner,
): Promise<SubscriptionView[]> => call("md_subscribe", { items, mode, owner });
export const mdUnsubscribe = (items: InstrumentRef[], owner: UiSubscriptionOwner): Promise<SubscriptionView[]> =>
  call("md_unsubscribe", { items, owner });
export const getMdStatus = (): Promise<MdStatus> => call("get_md_status");
export const getLatestTicks = (items: InstrumentRef[]): Promise<TickView[]> => call("get_latest_ticks", { items });
export const getQuotes = (items: InstrumentRef[]): Promise<QuoteView[]> => call("get_quotes", { items });
export const getLtp = (items: InstrumentRef[]): Promise<LtpView[]> => call("get_ltp", { items });
export const getHistory = (args: HistoryArgs): Promise<Candle[]> => call("get_history", { ...args });
/** Removes one owner from every token. */
export const mdReleaseOwner = (owner: UiSubscriptionOwner): Promise<void> => call("md_release_owner", { owner });
/** Removes the calling window's chartView owners (and watchlist in main). Called once at pipeline start. */
export const mdReleaseWindowOwners = (): Promise<void> => call("md_release_window_owners");
/** Chart history over [fromMs, toMs], split by the backend into at most 10 Kite requests. */
export const getChartBars = (args: ChartBarsArgs): Promise<ChartBars> => call("get_chart_bars", { ...args });

// Chart windows (pop-outs)
export const openChartWindow = (item: InstrumentRef, interval?: ChartIntervalCode): Promise<ChartWindowView> =>
  call("open_chart_window", { symbol: item.symbol, exchange: item.exchange, interval });
export const getChartWindowInit = (): Promise<ChartWindowView> => call("get_chart_window_init");
export const setChartWindowInstrument = (item: InstrumentRef, interval: ChartIntervalCode): Promise<ChartWindowView> =>
  call("set_chart_window_instrument", { symbol: item.symbol, exchange: item.exchange, interval });
export const listChartWindows = (): Promise<ChartWindowView[]> => call("list_chart_windows");

// Watchlists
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

// Mode
export const getMode = (): Promise<Mode> => call("get_mode");
/** Rejects with kind staleExpectation (detail = actual mode) when expectedCurrent is outdated. */
export const setMode = (target: Mode, expectedCurrent: Mode): Promise<Mode> =>
  call("set_mode", { target, expectedCurrent });

// Books
export function getBook<V extends BookView>(mode: Mode, view: V): Promise<BookSnapshotOf<V>> {
  return call("get_book", { mode, view });
}
export const refreshBooks = (mode: Mode, views?: BookView[]): Promise<Started> =>
  call("refresh_books", { mode, views });

// Orders (mode is always explicit)
export const placeOrder = (mode: Mode, order: OrderRequest): Promise<PlaceResult> =>
  call("place_order", { mode, order });
export const modifyOrder = (mode: Mode, orderId: string, changes: OrderChanges): Promise<PlaceResult> =>
  call("modify_order", { mode, orderId, changes });
export const cancelOrder = (mode: Mode, orderId: string): Promise<PlaceResult> =>
  call("cancel_order", { mode, orderId });

// Paper
export const getPaperAccount = (): Promise<PaperAccountView> => call("get_paper_account");
export const resetPaperAccount = (capitalPaise: number): Promise<PaperAccountView> =>
  call("reset_paper_account", { capitalPaise });

// Journal
export const getJournal = (limit: number, beforeSeq?: number): Promise<JournalEntry[]> =>
  call("get_journal", { limit, beforeSeq });

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

/** Envelope metadata passed to handlers next to the payload. */
export interface EventMeta {
  seq: number;
  atMs: number;
  mode?: Mode;
}

export type EventHandler<T> = (payload: T, meta: EventMeta) => void;

/** Listens to one enveloped event. Returns the unlisten function. */
export async function onEvent<E extends EventName>(
  name: E,
  handler: EventHandler<EventPayloads[E]>,
): Promise<UnlistenFn> {
  return listen<UiEnvelope<EventPayloads[E]>>(name, (event) => {
    const env = event.payload;
    handler(env.payload, { seq: env.seq, atMs: env.atMs, mode: env.mode });
  });
}

export const onSessionChanged = (h: EventHandler<SessionView>) => onEvent("session:changed", h);
export const onInstrumentsStatus = (h: EventHandler<InstrumentsStatus>) => onEvent("instruments:status", h);
export const onMdStatus = (h: EventHandler<MdStatus>) => onEvent("md:status", h);
export const onMdTicks = (h: EventHandler<TickView[]>) => onEvent("md:ticks", h);
export const onModeChanged = (h: EventHandler<ModeView>) => onEvent("mode:changed", h);
export const onBooksSnapshot = (h: EventHandler<BookSnapshot>) => onEvent("books:snapshot", h);
export const onBooksMtm = (h: EventHandler<MtmUpdate>) => onEvent("books:mtm", h);
export const onOrderUpdate = (h: EventHandler<OrderUpdateView>) => onEvent("order:update", h);
export const onAlert = (h: EventHandler<AlertView>) => onEvent("alert", h);
export const onJournalAppended = (h: EventHandler<JournalEntry>) => onEvent("journal:appended", h);

/** ui:resync: the backend dropped events for this window; fetch the snapshot again. */
export async function onResync(handler: () => void): Promise<UnlistenFn> {
  return listen("ui:resync", () => handler());
}

/** Handlers for listenAll. Every handler is optional. */
export type AllHandlers = { [E in EventName]?: EventHandler<EventPayloads[E]> } & { resync?: () => void };

/**
 * Subscribes to every event in one call and returns one function that removes
 * all listeners. Call before getAppSnapshot.
 */
export async function listenAll(handlers: AllHandlers): Promise<UnlistenFn> {
  const names = Object.keys(handlers).filter((k) => k !== "resync") as EventName[];
  const unlisteners = await Promise.all(
    names.map((name) => onEvent(name, handlers[name] as EventHandler<EventPayloads[typeof name]>)),
  );
  if (handlers.resync) unlisteners.push(await onResync(handlers.resync));
  return () => {
    for (const u of unlisteners) u();
  };
}

/** Narrows a snapshot to one view. */
export function isBookView<V extends BookView>(snap: BookSnapshot, view: V): snap is Extract<BookSnapshot, { view: V }> {
  return snap.view === view;
}

/** Re-exported for callers that need the per-view data type. */
export type { BookDataByView };
