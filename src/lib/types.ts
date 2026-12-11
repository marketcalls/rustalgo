// IPC types. Mirrors src-tauri/src/types.rs one to one (owned by the shared
// foundation; change both files together).
//
// Money and prices are integer paise (fields ending in Paise). Times are UTC
// epoch milliseconds (fields ending in Ms). Optional fields are omitted by Rust
// when absent: show "--" for them, never 0.

/** Integer paise (1 rupee = 100 paise). */
export type Paise = number;
/** UTC epoch milliseconds. */
export type EpochMs = number;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

export type ErrorKind =
  | "notLoggedIn"
  | "instrumentsNotReady"
  | "validation"
  | "busy"
  | "kite"
  | "rateLimited"
  | "sessionDead"
  | "network"
  | "internal"
  | "staleExpectation"
  | "notFound";

/** Error returned by every command. For staleExpectation, detail is the actual mode. */
export interface AppError {
  kind: ErrorKind;
  message: string;
  detail?: string;
}

// ---------------------------------------------------------------------------
// Mode and common shapes
// ---------------------------------------------------------------------------

export type Mode = "live" | "paper";

export interface ModeView {
  mode: Mode;
}

export interface Started {
  started: boolean;
}

/** An instrument in OpenAlgo identity. */
export interface InstrumentRef {
  symbol: string;
  exchange: string;
}

export type Severity = "info" | "warning" | "critical";

// ---------------------------------------------------------------------------
// Session and broker configuration
// ---------------------------------------------------------------------------

export type SessionState = "loggedOut" | "loggingIn" | "exchanging" | "unverified" | "active" | "expired";

export interface SessionView {
  state: SessionState;
  userId?: string;
  userName?: string;
  userShortname?: string;
  email?: string;
  broker?: string;
  exchanges: string[];
  products: string[];
  orderTypes: string[];
  /** Kite login_time, "YYYY-MM-DD HH:MM:SS" IST. */
  loginTime?: string;
  expiresAtMs?: EpochMs;
  generation: number;
  message?: string;
}

export interface BrokerConfigView {
  /** First 6 characters plus ********. */
  apiKeyMasked?: string;
  apiKeySet: boolean;
  apiSecretSet: boolean;
  redirectUrl: string;
  defaultRedirectUrl: string;
}

/** Arguments of save_broker_config. A blank apiSecret keeps the saved value. */
export interface SaveBrokerConfigArgs {
  apiKey?: string;
  apiSecret?: string;
  redirectUrl: string;
  confirmEndSession?: boolean;
}

// ---------------------------------------------------------------------------
// Instruments
// ---------------------------------------------------------------------------

export type InstrumentsState = "never" | "running" | "ready" | "failed";
export type Freshness = "fresh" | "beforeCutoffToday" | "previousDay" | "never";
export type LoadPhase = "downloading" | "parsing" | "saving" | "indexing";

export interface LoadProgress {
  phase: LoadPhase;
  bytes?: number;
  rows?: number;
}

export interface ExchangeCount {
  exchange: string;
  count: number;
}

export interface SkipCount {
  reason: string;
  count: number;
}

export interface InstrumentsStatus {
  state: InstrumentsState;
  freshness: Freshness;
  lastSuccessAtMs?: EpochMs;
  lastDurationMs?: number;
  rows?: number;
  countsByExchange: ExchangeCount[];
  skipped: SkipCount[];
  progress?: LoadProgress;
  error?: string;
}

export interface SymbolRow {
  symbol: string;
  exchange: string;
  brsymbol: string;
  brexchange: string;
  token: number;
  name?: string;
  /** ISO date YYYY-MM-DD. */
  expiry?: string;
  strikeText?: string;
  lotSize: number;
  tickSizePaise?: Paise;
  instrumentType: string;
  tradable: boolean;
}

// ---------------------------------------------------------------------------
// Market data
// ---------------------------------------------------------------------------

export type MdMode = "ltp" | "quote" | "full";

/** Owner of one chart pane's subscription: window "main" or "chart-<n>", pane id 1 to 64 characters ("single" in a pop-out). */
export interface ChartViewOwner {
  window: string;
  pane: string;
}

/** Subscription owner. paperOrder is internal to Rust; the UI may not use it. */
export type SubscriptionOwner =
  | "dashboardView"
  | "positions"
  | "quotePanel"
  | { paperOrder: string }
  | "watchlist"
  | { chartView: ChartViewOwner };
/** Owners the UI may pass to md_subscribe and md_unsubscribe. */
export type UiSubscriptionOwner = "dashboardView" | "positions" | "quotePanel" | "watchlist" | { chartView: ChartViewOwner };

export interface SubscriptionView {
  symbol: string;
  exchange: string;
  token: number;
  mode: MdMode;
  owners: SubscriptionOwner[];
}

export type MdState = "idle" | "connecting" | "live" | "backoff" | "authRejected";

export interface MdStatus {
  state: MdState;
  connectedAtMs?: EpochMs;
  reconnectAttempt: number;
  lastFrameAtMs?: EpochMs;
  subscriptionCount: number;
  message?: string;
}

export interface Level {
  pricePaise: Paise;
  quantity: number;
  orders: number;
}

export interface Depth {
  buy: Level[];
  sell: Level[];
}

export interface TickView {
  symbol: string;
  exchange: string;
  token: number;
  mode: MdMode;
  ltpPaise: Paise;
  lastQuantity?: number;
  averagePricePaise?: Paise;
  volume?: number;
  buyQuantity?: number;
  sellQuantity?: number;
  openPaise?: Paise;
  highPaise?: Paise;
  lowPaise?: Paise;
  /** Previous close. */
  closePaise?: Paise;
  changePaise?: Paise;
  /** Percent, display only. */
  changePct?: number;
  lastTradeTimeMs?: EpochMs;
  oi?: number;
  oiDayHigh?: number;
  oiDayLow?: number;
  exchangeTimeMs?: EpochMs;
  depth?: Depth;
  receivedAtMs: EpochMs;
  /** Last price older than 10 s. */
  stale: boolean;
  /** Highest LTP since the previous md:ticks batch (1.0.1). */
  windowHighPaise?: Paise;
  /** Lowest LTP since the previous md:ticks batch (1.0.1). */
  windowLowPaise?: Paise;
}

export interface QuoteView {
  symbol: string;
  exchange: string;
  token: number;
  ltpPaise: Paise;
  lastQuantity?: number;
  averagePricePaise?: Paise;
  volume?: number;
  buyQuantity?: number;
  sellQuantity?: number;
  openPaise?: Paise;
  highPaise?: Paise;
  lowPaise?: Paise;
  closePaise?: Paise;
  netChangePaise?: Paise;
  lowerCircuitPaise?: Paise;
  upperCircuitPaise?: Paise;
  oi?: number;
  oiDayHigh?: number;
  oiDayLow?: number;
  lastTradeTimeMs?: EpochMs;
  timestampMs?: EpochMs;
  depth?: Depth;
}

export interface LtpView {
  symbol: string;
  exchange: string;
  ltpPaise: Paise;
}

export type HistoryInterval =
  | "minute"
  | "3minute"
  | "5minute"
  | "10minute"
  | "15minute"
  | "30minute"
  | "60minute"
  | "day";

export interface Candle {
  /** Candle start, UTC epoch ms. */
  t: EpochMs;
  oPaise: Paise;
  hPaise: Paise;
  lPaise: Paise;
  cPaise: Paise;
  v: number;
  oi?: number;
}

/** Arguments of get_history. from and to are IST "YYYY-MM-DD HH:MM:SS". */
export interface HistoryArgs {
  symbol: string;
  exchange: string;
  interval: HistoryInterval;
  from: string;
  to: string;
}

// ---------------------------------------------------------------------------
// Charts and watchlists (1.0.1)
// ---------------------------------------------------------------------------

/**
 * A chart interval code: one of the widget list (Rust CHART_INTERVALS, same
 * order: 1m 2m 3m 4m 5m 10m 15m 30m 45m 1h 2h 3h 4h 1d 1w 1MO) or another
 * well-formed derived code (Rust is_chart_interval_code).
 */
export type ChartIntervalCode = string;

/** Interval codes Kite serves natively (get_chart_bars takes the matching HistoryInterval). */
export type NativeIntervalCode = "1m" | "3m" | "5m" | "10m" | "15m" | "30m" | "1h" | "1d";

/** Arguments of get_chart_bars. interval is a Kite word; fromMs and toMs are UTC epoch ms. */
export interface ChartBarsArgs {
  symbol: string;
  exchange: string;
  interval: HistoryInterval;
  fromMs: EpochMs;
  toMs: EpochMs;
}

export interface ChartBars {
  /** Sorted by t, unique t, paise. */
  candles: Candle[];
  /** Effective range after clamping. */
  fromMs: EpochMs;
  toMs: EpochMs;
  /** Kite requests made (0 when the range was empty or in the future). */
  requests: number;
}

export interface ChartWindowView {
  /** "chart-1" to "chart-8". */
  label: string;
  symbol: string;
  exchange: string;
  interval: ChartIntervalCode;
  /** True when an open window was focused instead of opening a new one. */
  reused: boolean;
}

export interface WatchlistSummary {
  id: number;
  name: string;
  position: number;
  itemCount: number;
}

export interface WatchlistItemView {
  id: number;
  symbol: string;
  exchange: string;
  position: number;
  /** False when not in the current master contract (expired, or index not loaded). */
  resolved: boolean;
  /** Present when resolved. */
  instrument?: SymbolRow;
}

export interface WatchlistView {
  id: number;
  name: string;
  position: number;
  items: WatchlistItemView[];
}

// ---------------------------------------------------------------------------
// Orders
// ---------------------------------------------------------------------------

export type Action = "BUY" | "SELL";
export type PriceType = "MARKET" | "LIMIT" | "SL" | "SL-M";
export type Product = "MIS" | "NRML" | "CNC";

/** Order request in OpenAlgo shape. quantity is units (MCX: lots, as Kite counts). */
export interface OrderRequest {
  symbol: string;
  exchange: string;
  action: Action;
  quantity: number;
  priceType: PriceType;
  product: Product;
  /** Required for LIMIT and SL. */
  pricePaise?: Paise;
  /** Required for SL and SL-M. */
  triggerPricePaise?: Paise;
}

export interface OrderChanges {
  quantity?: number;
  priceType?: PriceType;
  pricePaise?: Paise;
  triggerPricePaise?: Paise;
}

export type PlaceOutcome = "accepted" | "rejected" | "notSent" | "unknown";

export interface PlaceResult {
  outcome: PlaceOutcome;
  orderId?: string;
  tag: string;
  message?: string;
  errorType?: string;
}

export interface OrderUpdateView {
  mode: Mode;
  orderId: string;
  tag?: string;
  symbol: string;
  exchange: string;
  action: Action;
  quantity: number;
  filledQuantity: number;
  averagePricePaise?: Paise;
  status: string;
  statusMessage?: string;
  atMs: EpochMs;
}

// ---------------------------------------------------------------------------
// Books
// ---------------------------------------------------------------------------

export type BookView = "funds" | "orders" | "trades" | "positions" | "holdings";
export type BookSource = "Zerodha" | "Paper engine";
export type BookStatus = "ok" | "unavailable";

export interface FundsSegmentView {
  /** Kite net. */
  availableMarginPaise?: Paise;
  /** Kite available.live_balance. */
  availableCashPaise?: Paise;
  openingBalancePaise?: Paise;
  collateralPaise?: Paise;
  debitsPaise?: Paise;
  spanPaise?: Paise;
  exposurePaise?: Paise;
  optionPremiumPaise?: Paise;
  m2mRealisedPaise?: Paise;
  m2mUnrealisedPaise?: Paise;
}

/** LIVE fills equity and commodity. PAPER fills equity (same shape) and paper. */
export interface FundsView {
  equity?: FundsSegmentView;
  commodity?: FundsSegmentView;
  paper?: PaperAccountView;
}

export interface OrderRow {
  orderId: string;
  exchangeOrderId?: string;
  tag?: string;
  appOrder: boolean;
  symbol: string;
  exchange: string;
  brsymbol: string;
  brexchange: string;
  /** False when the Kite row could not be mapped; symbol then holds Kite's tradingsymbol. */
  symbolMapped: boolean;
  token?: number;
  action: Action;
  quantity: number;
  filledQuantity: number;
  pendingQuantity: number;
  cancelledQuantity: number;
  /** Kite order_type word. */
  priceType: string;
  product: string;
  validity?: string;
  variety?: string;
  pricePaise?: Paise;
  triggerPricePaise?: Paise;
  averagePricePaise?: Paise;
  status: string;
  statusMessage?: string;
  orderTimeMs?: EpochMs;
  exchangeTimeMs?: EpochMs;
  modifyCount?: number;
  /** Modify and Cancel allowed. */
  working: boolean;
}

export interface TradeRow {
  tradeId: string;
  orderId: string;
  exchangeOrderId?: string;
  symbol: string;
  exchange: string;
  brsymbol: string;
  brexchange: string;
  symbolMapped: boolean;
  action: Action;
  quantity: number;
  pricePaise: Paise;
  product: string;
  filledAtMs?: EpochMs;
}

export interface PositionRow {
  /** mode:exchange:symbol:product, also used by books:mtm. */
  key: string;
  symbol: string;
  exchange: string;
  brsymbol: string;
  brexchange: string;
  symbolMapped: boolean;
  token?: number;
  product: string;
  netQty: number;
  overnightQty: number;
  multiplier: number;
  buyQty: number;
  sellQty: number;
  buyValuePaise: Paise;
  sellValuePaise: Paise;
  buyAvgPaise?: Paise;
  sellAvgPaise?: Paise;
  avgPricePaise?: Paise;
  ltpPaise?: Paise;
  pnlPaise?: Paise;
  realisedPaise?: Paise;
  unrealisedPaise?: Paise;
  /** Paper MCX row using the fallback multiplier 1 ("multiplier not set"). */
  multiplierMissing: boolean;
}

export interface HoldingRow {
  symbol: string;
  exchange: string;
  brsymbol: string;
  brexchange: string;
  symbolMapped: boolean;
  token?: number;
  isin?: string;
  quantity: number;
  t1Quantity: number;
  averagePricePaise: Paise;
  ltpPaise?: Paise;
  closePaise?: Paise;
  pnlPaise?: Paise;
  dayChangePaise?: Paise;
  /** Percent, display only. */
  dayChangePct?: number;
}

/** Data type per book view. */
export interface BookDataByView {
  funds: FundsView;
  orders: OrderRow[];
  trades: TradeRow[];
  positions: PositionRow[];
  holdings: HoldingRow[];
}

interface BookSnapshotBase<V extends BookView> {
  mode: Mode;
  view: V;
  version: number;
  asOfMs: EpochMs;
  source: BookSource;
  status: BookStatus;
  error?: string;
  /** Age of data when status is unavailable. */
  ageMs?: number;
  data: BookDataByView[V];
}

/** Snapshot for one view; narrow on `view`. */
export type BookSnapshotOf<V extends BookView> = BookSnapshotBase<V>;
export type BookSnapshot = { [V in BookView]: BookSnapshotBase<V> }[BookView];

export interface MtmRow {
  key: string;
  ltpPaise: Paise;
  pnlPaise: Paise;
  unrealisedPaise: Paise;
}

export interface MtmUpdate {
  mode: Mode;
  rows: MtmRow[];
}

// ---------------------------------------------------------------------------
// Paper account
// ---------------------------------------------------------------------------

export interface PaperAccountView {
  capitalPaise: Paise;
  usedMarginPaise: Paise;
  realisedTotalPaise: Paise;
  unrealisedPaise: Paise;
  /** capital + realisedTotal - usedMargin - max(0, -unrealised). */
  availablePaise: Paise;
  accountEpoch: number;
  /** IST trading day YYYY-MM-DD. */
  currentTradingDay: string;
  /** "not calculated in Phase 1". */
  chargesNote: string;
  slippageTicks: number;
  latencyMs: number;
  updatedAtMs: EpochMs;
}

// ---------------------------------------------------------------------------
// Journal, alerts, snapshot
// ---------------------------------------------------------------------------

export interface JournalEntry {
  seq: number;
  atMs: EpochMs;
  /** "YYYY-MM-DD HH:MM:SS" IST. */
  atIst: string;
  mode?: Mode;
  kind: string;
  severity: Severity;
  source: string;
  message: string;
  payload?: unknown;
}

export interface AlertView {
  severity: Severity;
  title: string;
  detail?: string;
  atMs: EpochMs;
}

export interface AppSnapshot {
  session: SessionView;
  instruments: InstrumentsStatus;
  md: MdStatus;
  mode: Mode;
  brokerConfig: BrokerConfigView;
  /** Drop any event with seq <= lastSeq. */
  lastSeq: number;
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

/**
 * Wire shape of every event except ui:resync. The payload is the type listed
 * in EventPayloads. seq is monotonic per app run.
 */
export interface UiEnvelope<T> {
  seq: number;
  atMs: EpochMs;
  mode?: Mode;
  payload: T;
}

/** Payload type per event name (spec section 12). */
export interface EventPayloads {
  "session:changed": SessionView;
  "instruments:status": InstrumentsStatus;
  "md:status": MdStatus;
  "md:ticks": TickView[];
  "mode:changed": ModeView;
  "books:snapshot": BookSnapshot;
  "books:mtm": MtmUpdate;
  "order:update": OrderUpdateView;
  alert: AlertView;
  "journal:appended": JournalEntry;
}

export type EventName = keyof EventPayloads;

/** ui:resync has an empty payload and no envelope. */
export type ResyncEventName = "ui:resync";
