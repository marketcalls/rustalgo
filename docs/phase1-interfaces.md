# RustAlgo: Phase 1 internal interfaces

Status: integrated (all feature bodies implemented; section 4 lists the signatures as first agreed). Date: 2026-12-10.
Companion to `phase1-spec.md` (the authoritative contract). This file describes the Rust handles and their methods, who owns which files, how modules call each other, the event names, and every deviation from the spec.

Rules that apply to every file: no polling (see spec section 0), no icons or emoji, no en or em dashes, money in integer paise, secrets never cross IPC or reach logs, LIVE by default, light theme by default.

## 1. Versions pinned

Rust (`src-tauri/Cargo.toml`, edition 2021, rust-version 1.92, built with 1.99 MSVC):

| Crate | Version | Notes |
| --- | --- | --- |
| tauri | 2.13.0 | stable 2.x; 3.0 alpha is not used |
| tauri-build | 2.8.0 | |
| tokio | 1 (1.54) | `full`; dev adds `test-util` |
| reqwest | 0.12.28 | default features off; `rustls-tls`, `gzip`, `json`, `http2`, `charset` (form encoding is built in on 0.12). TLS provider is ring; no aws-lc, no native-tls |
| tokio-tungstenite | 0.30.0 | `rustls-tls-webpki-roots` |
| rusqlite | 0.37.0 | `bundled` |
| keyring | 3.6.3 | `windows-native`, `apple-native`, `linux-native` |
| csv 1.4, flate2 1.1, sha2 0.10.9, hex 0.4, serde 1, serde_json 1, chrono 0.4.45, chrono-tz 0.10.4, thiserror 2.0, tracing 0.1, tracing-subscriber 0.3.23, tracing-appender 0.2.5, url 2.5, rand 0.9, zeroize 1.9, arc-swap 1.9, futures-util 0.3, parking_lot 0.12 | | |
| tempfile 3.27 | dev only | |

Frontend (`package.json`, exact versions): react and react-dom 19.3.1, typescript 5.9.3, vite 8.4.2, @vitejs/plugin-react 6.3.1, tailwindcss and @tailwindcss/vite 4.3.5, tw-animate-css 1.4.0, radix-ui 1.8.4, class-variance-authority 0.7.1, clsx 2.1.1, tailwind-merge 3.7.3, zustand 5.1.0, @tanstack/react-query 5.108.7, react-hook-form 7.93.0, @hookform/resolvers 7.0.13, zod 4.6.7, lightweight-charts 5.4.0, @tauri-apps/api 2.13.0, @tauri-apps/cli 2.13.0 (dev), eslint 10.16.0, typescript-eslint 8.75.0, eslint-plugin-react-hooks 7.1.1. No icon package.

Scripts: `npm run dev`, `npm run build` (`tsc -b && vite build`), `npm run lint`, `npm run tauri`.

## 2. Ownership for the next stage

| Owner | Files |
| --- | --- |
| AGENT KITE | `src-tauri/src/kite/{client,auth,session,login_window,instruments,rest}.rs`, `src-tauri/src/symbols/*`, `src-tauri/src/books/*`, `src-tauri/src/orders/*`, `src-tauri/src/commands/{session,instruments,books,orders}.rs`. Behaviour: session, master contract, books (LIVE plus the books actor for both modes), LIVE orders. |
| AGENT STREAM | `src-tauri/src/kite/{ticker,parser}.rs`, `src-tauri/src/market/*`, `src-tauri/src/paper/*`, `src-tauri/src/commands/{market,mode,paper,journal}.rs`. Behaviour: WebSocket, LatestStore, UI ticks, paper engine. |
| AGENT UI | everything in `src/` except `src/lib/types.ts` and `src/lib/ipc.ts`. |
| Foundation (shared) | everything else: `src-tauri/src/{lib,main,state,error,events,types,clock,money,secrets,logging}.rs`, `src-tauri/src/db/*`, `src-tauri/src/kite/mod.rs`, `src-tauri/src/commands/mod.rs`, `src-tauri/migrations/*`, `src-tauri/Cargo.toml`, `tauri.conf.json`, `capabilities/`, `icons/`, `src/lib/types.ts`, `src/lib/ipc.ts`, root config files, this document. |

A change to a shared file (a new event variant, a new IPC field, a new dependency) must keep `types.rs` and `types.ts` in step and be noted in section 8 of this file.

## 3. Shared foundation (implemented)

### error.rs

`AppError { kind: ErrorKind, message: String, detail: Option<String> }`, serialised as `{ kind, message, detail? }`. `ErrorKind` is the spec list. Constructors: `not_logged_in`, `instruments_not_ready`, `validation`, `busy`, `not_found`, `internal`, `network`, `stale_expectation(actual)` (actual mode in `detail`), `not_implemented(what)` (kind `internal`, message `Not implemented yet: ...`; `is_not_implemented()` detects it). `From` impls for rusqlite, io, serde_json, tauri, JoinError and `KiteError`. `AppResult<T>`.

### types.rs and src/lib/types.ts

Every IPC type of spec section 12, camelCase. Optional fields are omitted when absent (TypeScript `field?: T`). Enum words: `Mode` live/paper; `SessionState` loggedOut/loggingIn/exchanging/unverified/active/expired; `MdState` idle/connecting/live/backoff/authRejected; `MdMode` ltp/quote/full (ordered); `PriceType` MARKET/LIMIT/SL/SL-M; `PlaceOutcome` accepted/rejected/notSent/unknown; `BookSource` "Zerodha"/"Paper engine"; `HistoryInterval` minute/3minute/.../day. `BookData` is untagged; in TypeScript `BookSnapshot` is a union discriminated by `view`. `SubscriptionOwner` is `"dashboardView" | "positions" | "quotePanel" | { paperOrder: id }` (the UI may not use `paperOrder`).

### clock.rs

`trait Clock { now_utc_ms(); now_ist(); today_ist() }`, `SharedClock = Arc<dyn Clock>`, `SystemClock`, `FixedClock` (`new`, `at_ist`, `set`, `advance_ms`). Helpers: `IST`, `ist_from_ms`, `ist_date`, `ist_ms(y,m,d,h,mi,s)`, `ist_date_time_ms`, `format_ist_datetime`, `format_ist_hms`, `format_date`, `format_date_compact`, `parse_ist_datetime`, `parse_date`, `next_6am_ist_after` (session expiry, strictly after), `is_weekend`, `us_on_standard_time`, `mcx_close_ist` (23:55 or 23:30), `mcx_squareoff_ist` (23:45 or 23:20).

### money.rs

`Paise = i64`. `rupees_f64_to_paise` (half away from zero), `parse_rupees_exact` (None when not a whole paisa, for strikes and ticks), `parse_rupees_rounded`, `paise_to_rupee_string` (two decimals, Kite form params), `paise_to_trimmed_string` (strike text: 25950, 292.5), `is_tick_multiple`, `round_to_tick(price, tick, TickRound::{Nearest, Down, Up})`, `mul_div_round` (i128, half away from zero). Serde helpers for Kite JSON: `serde_rupees::deserialize`, `serde_rupees_opt::deserialize`, `ser_rupees`, `ser_rupees_opt`.

### events.rs

- `AppEvent` variants (UI name in brackets, internal otherwise): `SessionChanged(SessionView)` [session:changed], `SessionActivated { generation, origin: Login|Reuse }`, `SessionEnded { generation, reason: Logout|Expired|TokenRejected|CredentialsChanged }`, `InstrumentsStatusChanged(InstrumentsStatus)` [instruments:status], `InstrumentsLoaded { generation, rows }`, `MdStatusChanged(MdStatus)` [md:status], `FeedReconnected { connection }`, `Ticks(Vec<TickView>)` [md:ticks], `OrderFrameReceived(OrderFrame)`, `ModeChanged { from, to }` [mode:changed], `BookSnapshot(Box<BookSnapshot>)` [books:snapshot], `BooksMtm(MtmUpdate)` [books:mtm], `BooksRefreshRequested { mode, views }`, `OrderUpdate(OrderUpdateView)` [order:update], `AppOrderIntent { mode, tag, request }`, `AppOrderOutcome(AppOrderOutcome)`, `PaperCommitted { views }`, `PaperDayRolledOver { from_day, to_day }`, `PaperSquareOff { exchange, closed, cancelled }`, `PaperAccountReset { epoch, capital_paise }`, `Alert(AlertView)` [alert], `JournalAppended(JournalEntry)` [journal:appended].
- `Envelope { seq, at_ms, mode: Option<Mode>, event }`.
- `EventBus` (clone): `publish(mode, event) -> Arc<Envelope>` (sync, never blocks), `publish_global`, `alert(mode, severity, title, detail)`, `subscribe()` (broadcast, best effort, capacity 4096), `inbox(name, filter) -> Inbox` (lossless unbounded mpsc, filtered), `last_seq()`, `clock()`. `Inbox::{recv, try_recv, depth}`.
- Ready filters in `events::filters`: `books`, `paper`, `market`, `instruments`, `orders`, `journal`.
- `spawn_ui_emitter(app, &bus)`: the one task that calls `emit_to("main", ...)`. Each UI event is sent as `{ seq, atMs, mode?, payload }`. On broadcast lag it emits `ui:resync` with `{}`. On `ModeChanged` it also sets the window title (`set_main_title`).

### db/

- `Db` (clone): `open_in_dir(dir, clock)`, `open(path, clock)`; pragmas WAL, foreign_keys, busy_timeout 5000, synchronous NORMAL; embedded migration runner (`schema_migrations`); startup repair marks `running` loads as `failed`; first-run `paper_account` row from `paper_config.capital_paise`.
- Writes go to one writer thread: `write(|tx| ...)` (one transaction, commit on Ok, rollback on Err, oneshot reply), `write_blocking`, `with_writer(|conn| ...)` (no implicit transaction, for the bulk instruments import). Reads: `read(|conn| ...)` on pooled read-only connections via `spawn_blocking`, `read_blocking`.
- `db::settings`: keys `kite_api_key`, `kite_redirect_url`, `dashboard_instrument`; `get`, `set`, `delete`, `validate_api_key`, `validate_api_secret`, `validate_redirect_url`, `mask_api_key`, `DEFAULT_REDIRECT_URL`, `REDIRECT_URL_HELP`, `BrokerSettings { api_key, redirect_url }.view(secret_set)`, `load_broker_settings`; `Db::{get_setting, set_setting, broker_settings}`.
- `db::journal`: `JournalRecord { mode, kind, severity, source, message, payload }`; `insert(conn, at_ms, &rec) -> JournalEntry` (use inside your own transaction); `list(conn, limit, before_seq)`; `is_journaled`, `record_for_event`; `Journal` (clone) with `append`, `append_at`, `announce(entry)` (publish after your commit), `list`, `spawn_mirror()`.
- Migration `migrations/0001_phase1.sql`: the full schema of spec section 11 plus seed rows (index_map 9 rows, contract_multipliers 8 rows, paper_config 3 rows, order_counters `app_order_tag`, `paper_order_seq`, `paper_trade_seq`).

### secrets.rs

`SecretStore` trait (`get`, `set`, `delete`), `KeyringStore` (service `RustAlgo`), `MemoryStore` (tests). `Secrets` (clone, redacted Debug): `os()`, `memory()`, `api_secret()`, `has_api_secret()`, `set_api_secret()`, `delete_api_secret()`, `access_token(api_key)` (only when issued for that key), `set_access_token(api_key, token)`, `delete_access_token()`. Payloads: `{purpose:"kite_api_secret", apiSecret}` and `{purpose:"kite_access_token", apiKey, accessToken}`. Values are `Zeroizing<String>`. Keyring calls block; use `spawn_blocking` on async paths.

### state.rs

`AppState { clock, bus, db, journal, secrets, kite, mode, session, instruments, market, books, orders, paper }` (all clone). `ModeHandle { get(), set(target, expected_current) }`: LIVE at launch, same target no-op, mismatch `staleExpectation`, change publishes `ModeChanged`.

### logging.rs

`init(log_dir)`: daily rolling file `rustalgo.log.YYYY-MM-DD` in the Tauri app log dir (plus stderr in debug builds), level from `RUSTALGO_LOG` (default `info`). Every line passes through `redact()`, which hides values of `access_token`, `request_token`, `api_secret`, `checksum`, `enctoken`, `public_token`, `refresh_token` (and camelCase forms) and `token key:value` header values.

### lib.rs

`run()`: logging, `build_state` (DB, bus, UI emitter, journal mirror, handles in dependency order: session, instruments, paper, market, books, orders), `manage(AppState)`, window title, then a background `startup` task (instrument index from DB, then session reuse). Main window focus calls `SessionHandle::on_trigger()` (the allowed retry trigger for an unverified session). Registers all 29 commands of spec section 12 plus `set_dashboard_instrument` (deviation 13).

## 4. Feature interfaces (signatures in place, bodies pending)

Handle methods called by commands return `AppError::not_implemented(...)` until implemented. Pure inner functions use `todo!("AGENT ...")` and are not called at runtime yet. Background `spawn*` functions start empty tasks.

### kite (AGENT KITE except ticker and parser)

- `kite::KiteAuth { api_key, access_token: Zeroizing<String>, generation }` (redacted Debug; internal only).
- `kite::OrderFrame`: WebSocket order frame `data`, prices in paise, plus `received_at_ms` and `raw` (for `order_frames`).
- `client.rs`: constants `API_BASE`, `LOGIN_URL`, `WS_URL`, `KITE_VERSION`, `timeouts::{DEFAULT 10 s, SESSION_TOKEN 15 s, ORDER 5 s, INSTRUMENTS_TOTAL 120 s, CONNECT 10 s}`. `KiteError { SessionDead, RateLimited, Transient, Rejected { error_type, message }, NotSent, Unknown }` with `From<KiteError> for AppError`. `classify_response(status, body)` (pending). `authorization_header(&KiteAuth)` (done; the only place the header is built). `RateLimiter::per_second(n).acquire()` (done; one-shot sleep). `KiteRequest` (method, path, query, form, json, timeout, is_order_write). `KiteClient::{new, with_base_url, http, api_base, quote_limiter (1/s), history_limiter (3/s), order_limiter (10/s), send<T>(req, auth), send_raw(req, auth, on_progress)}`.
- `rest.rs` (all `async`, return `Result<_, KiteError>`): `create_session(api_key, request_token, checksum) -> KiteSessionData`, `delete_session(auth)`, `profile(auth) -> KiteProfile`, `margins(auth) -> KiteMargins`, `instruments_dump(auth, on_progress) -> Vec<u8>`, `quote(auth, keys) -> HashMap<String, KiteQuote>`, `ltp(auth, keys) -> HashMap<String, KiteLtp>`, `historical(auth, token, interval, from, to) -> KiteHistorical`, `place_order(auth, &KiteOrderParams) -> KiteOrderId`, `modify_order(auth, order_id, &KiteModifyParams)`, `cancel_order(auth, order_id)`, `orders(auth) -> Vec<KiteOrder>`, `order_history(auth, order_id)`, `trades(auth) -> Vec<KiteTrade>`, `positions(auth) -> KitePositions { net, day }`, `holdings(auth) -> Vec<KiteHolding>`, `order_margins(auth, &[KiteMarginOrderParams]) -> Vec<KiteOrderMargin>`. Raw Kite types decode rupees straight into paise. `KiteOrderParams::to_form()` is done.
- `auth.rs`: `checksum()` (done, tested), `PendingLogin::{create, matches}`, `login_url`, `RedirectParams`, `is_redirect`, `parse_redirect`, `validate_redirect`, `PENDING_LOGIN_TTL_MS`.
- `session.rs`: `SessionDeps { app, db, bus, clock, secrets, kite }`. `SessionHandle::spawn(deps)`, `view()`, `generation()`, `auth() -> AppResult<Arc<KiteAuth>>` (internal only), `is_active()`, `startup()`, `start_login()`, `deliver_redirect(url)` (from the login window), `complete_login_from_url(url)`, `cancel_login()`, `logout()`, `broker_config()` (done), `save_broker_config(SaveBrokerConfig)`, `report_token_rejected(generation)`, `on_trigger()`.
- `login_window.rs`: `LOGIN_WINDOW_LABEL = "kite-login"`, `open(app, login_url, redirect_url, on_redirect)`, `close(app)`.
- `instruments.rs`: `InstrumentDeps { db, bus, clock, kite, session }`. `InstrumentService::{new, index() -> Arc<InstrumentIndex>, index_handle() -> IndexHandle, status(), load_from_db(), download(origin, force) -> Started, spawn_listener(), resolve(&InstrumentRef) -> InstrumentRecord, search(query, exchange, limit), dashboard_instrument()}`. Pure: `freshness(last_success_ms, now_ms)` (done, tested), `maybe_gunzip`, `parse_dump -> ParsedDump`, `import_records(conn, records, origin, started_at_ms, bytes) -> ImportReport`, `load_all`, `load_index_map`. `LoadOrigin::{Login, Reuse, Manual, Test}`, `MIN_ROWS = 50_000`.
- `ticker.rs` (AGENT STREAM): `BACKOFF_SECS`, `backoff_delay(attempt)`, `READ_TIMEOUT` 10 s, `SUBSCRIBE_CHUNK` 200, `TickerCommand::{Connect { auth }, Disconnect, Subscribe { tokens }, Unsubscribe { tokens }}`, `TickerHandle::{channel, send}`.
- `parser.rs` (AGENT STREAM): `segments::*`, `PacketKind::{from_len, mode}`, `Packet`, `PacketError`, `ParsedMessage`, `TextMessage::{Order, Error, Message, Other}`, `is_heartbeat`, `parse_binary(frame)`, `parse_text(text, received_at_ms)`.

### symbols (AGENT KITE)

- `transform.rs`: `MONTHS`, `KiteInstrumentRow` (CSV row by header, all text), `InstrumentRecord { symbol, exchange, brsymbol, brexchange, token, exchange_token, name, expiry, strike_paise, strike_text, instrument_type, segment, lot_size, tick_size, tick_size_paise, tradable }` with `instrument_ref`, `is_index`, `kite_key`, `to_symbol_row` (done). `SkipReason` (counted by `as_str`). `IndexMap`. `transform(row, &IndexMap) -> Result<InstrumentRecord, SkipReason>`, `expiry_code(date)`.
- `index.rs`: `IndexHandle = Arc<ArcSwap<InstrumentIndex>>`, `Chain { expiries, futures, options }`, `InstrumentIndex::{empty, build(records, generation), generation, len, is_empty, records, get(exchange, symbol), by_broker(brexchange, brsymbol), by_token(token), all_by_token, chain(exchange, underlying), record(i), nearest_future(exchange, underlying, on_or_after)}`.
- `search.rs`: `search(index, query, exchange, limit) -> Vec<SymbolRow>`, `DEFAULT_LIMIT = 50`.

### market (AGENT STREAM)

- `MarketDeps { db, bus, clock, kite, session, instruments }`. `MarketDataHandle::{spawn, latest() -> Arc<LatestStore>, status(), subscribe(items, mode, owner), unsubscribe(items, owner), release_owner(owner), latest_ticks(&items), quotes(items), ltp(items), history(instrument, interval, from, to)}`.
- `latest.rs`: `STALE_AFTER_MS = 10_000`, `Slot` (merged values, `is_stale`, `best_bid`, `best_ask`, `to_tick_view`), `Drained { slot, window }`, `LatestStore::{new, apply(packet, received_at_ms), get, remove, register(name, track_windows) -> TickConsumer}`, `TickConsumer::{changed().await, drain()}`.
- `subscriptions.rs`: `MAX_TOKENS = 3000`, `Change::{Subscribe, SetMode, Unsubscribe}`, `SubscriptionBook::{new, len, add, remove, remove_owner, effective_mode, desired, view, rekey}`.
- `ui_ticks.rs`: `FLUSH_DELAY = 150 ms`, `spawn(latest, bus, index, clock)` publishes `AppEvent::Ticks`.

### books (AGENT KITE)

- `BooksSource` trait (`funds`, `orders`, `trades`, `positions`, `holdings`; `async` methods returning `AppResult`), `fetch_view(source, view)` (done).
- `BooksDeps { bus, clock, kite, session, instruments, market, paper }`. `BooksHandle::{spawn, get(mode, view) -> BookSnapshot, refresh(mode, views) -> Started, cached(mode, view)}`. `ORDERS_DEBOUNCE` 300 ms, `FILL_DEBOUNCE` 500 ms.
- `live.rs`: `KiteBooks { kite, session, index }` implements `BooksSource`; `map_funds`, `map_order`, `map_trade`, `map_position`, `map_holding`.
- `mtm.rs`: `MTM_THROTTLE` 150 ms, `position_pnl(buy_value, sell_value, net_qty, ltp, multiplier)`.
- PAPER books come from `PaperHandle::book(view)`.

### orders (AGENT KITE)

- `OrderDeps { db, bus, clock, kite, session, instruments, paper }`. `OrderRouter::{new, place(mode, req), modify(mode, order_id, changes), cancel(mode, order_id), spawn_followups()}`. Routing by mode is done (PAPER goes to `PaperHandle`); LIVE paths are pending.
- `validate_order(req, instrument) -> ValidatedOrder` (shared with paper), `is_working_status` (done).
- `tags.rs`: `TAG_PREFIX`, `COUNTER_NAME`, `format_tag(counter)`, `is_app_tag` (done), `next_tag(conn)`.
- `outcome.rs`: `UNKNOWN_FOLLOWUP_DELAY` 2 s, `classify_failure(&KiteError)`, `outcome_sentence`, `insert_intent`, `record_outcome`.

### paper (AGENT STREAM)

- `PaperDeps { db, bus, clock, journal, kite, session, instruments }`. `PaperHandle::{spawn, attach_market(market), place(req), modify(order_id, changes), cancel(order_id), account(), reset(capital_paise), book(view) -> BookData}`. The handle and `PaperCommand` messages with oneshot replies are done; the actor loop currently answers `not implemented`.
- `validate.rs`: `MAX_MODIFICATIONS = 25`, `market_hours(exchange, date)`, `is_market_open(exchange, at)`.
- `fill.rs`: `FillQuote`, `WorkingOrder`, `FillDecision::{Wait, Trigger, Fill { price_paise }}`, `evaluate(order, quote, now_ms, slippage_ticks)`.
- `netting.rs`: `PositionState { buy_qty, sell_qty, buy_value_paise, sell_value_paise, realised_paise, multiplier }` with `net_qty` (done), `apply_fill`, `pnl`; `FillEffect`.
- `funds.rs`: `CHARGES_NOTE`, `available(capital, realised_total, used_margin, unrealised)`.
- `rollover.rs`: `RolloverReport`, `squareoff_time(exchange, date)`, `rollover(conn, to_day, now_ms)`.
- `store.rs`: `AccountRow`, `PaperOrderRow`, `PaperConfig`, `load_account`, `load_config`, `load_working_orders`, `next_order_id`, `next_trade_id`.

## 5. How modules call each other

- Commands (`commands/*`) only call handles in `AppState`. They never touch SQL or Kite directly.
- Every Kite call takes `SessionHandle::auth()` (an `Arc<KiteAuth>`). On `KiteError::SessionDead` the caller calls `SessionHandle::report_token_rejected(auth.generation)`; it never logs the token or retries.
- Readers never await an actor to read state: `SessionHandle::view`, `InstrumentService::{index, status}`, `MarketDataHandle::status`, `ModeHandle::get`, `BooksHandle::cached` are lock-free or short-lock snapshots.
- Event flow:
  - SessionActor publishes `SessionChanged` on every transition, `SessionActivated` on activation, `SessionEnded` on logout, expiry, confirmed rejection or credential change.
  - `SessionActivated` is consumed by: InstrumentService (download after login; on reuse only when not fresh), MarketData (connect), BooksActor (one-shot LIVE fetch of all views), PaperExchange (day rollover check).
  - `InstrumentsLoaded` is consumed by: MarketData (`SubscriptionBook::rekey`, subscribe the dashboard instrument in full mode), PaperExchange (re-resolve tokens), BooksActor (re-map LIVE symbols).
  - The ticker applies binary frames to `LatestStore`; consumers (`ui_ticks`, paper, `books::mtm`) wake on `Notify` and drain. Order text frames become `OrderFrameReceived` on the lossless path (BooksActor, order follow-up, journal) and rows in `order_frames`.
  - `OrderRouter` (LIVE) writes the `app_orders` intent row, publishes `AppOrderIntent`, sends, records the outcome, publishes `AppOrderOutcome` (BooksActor refresh, follow-up on `unknown`, journal).
  - PaperExchange commits one transaction per change (including its journal rows through `db::journal::insert`), then publishes `OrderUpdate`, `PaperCommitted { views }` and calls `Journal::announce` for each journal row.
  - BooksActor publishes `BookSnapshot` after each fetch or paper commit and `BooksMtm` from tick drains.
  - `ModeHandle::set` publishes `ModeChanged` (UI event, title, journal, BooksActor refresh).
  - Any module may publish `Alert` through `EventBus::alert`.
- Timers allowed: session expiry one-shot, paper square-off and rollover one-shots, ticker backoff after a disconnect, 10 s socket read timeout, event-armed debounces (150 ms ticks and MTM, 300 ms and 500 ms books, 2 s unknown follow-up, instruments progress at most 4 per second), the quote, history and order rate limiters (one sleep per call).

## 6. UI contract (src/lib/ipc.ts)

- One typed wrapper per command: `getAppSnapshot`, `getBrokerConfig`, `saveBrokerConfig`, `startLogin`, `completeLoginFromUrl`, `cancelLogin`, `logout`, `getSession`, `getInstrumentsStatus`, `downloadInstruments`, `searchSymbols`, `getDashboardInstrument`, `mdSubscribe`, `mdUnsubscribe`, `getMdStatus`, `getLatestTicks`, `getQuotes`, `getLtp`, `getHistory`, `getMode`, `setMode`, `getBook` (generic per view), `refreshBooks`, `placeOrder`, `modifyOrder`, `cancelOrder`, `getPaperAccount`, `resetPaperAccount`, `getJournal`. Every rejection is normalised to `AppError` (`isAppError`, `toAppError`).
- Events: `onEvent(name, (payload, meta) => ...)` unwraps the `{ seq, atMs, mode, payload }` envelope; named helpers `onSessionChanged`, `onInstrumentsStatus`, `onMdStatus`, `onMdTicks`, `onModeChanged`, `onBooksSnapshot`, `onBooksMtm`, `onOrderUpdate`, `onAlert`, `onJournalAppended`, `onResync`; `listenAll(handlers)` subscribes to everything and returns one unlisten function.
- Startup order: `listenAll` first, then `getAppSnapshot`; drop events with `meta.seq <= snapshot.lastSeq`; on `ui:resync` fetch the snapshot again.
- `src/main.tsx` configures react-query with no refetch interval, no refetch on focus or reconnect.

## 7. Event names

| Name | Payload (inside the envelope) |
| --- | --- |
| `session:changed` | `SessionView` |
| `instruments:status` | `InstrumentsStatus` |
| `md:status` | `MdStatus` |
| `md:ticks` | `TickView[]` |
| `mode:changed` | `{ mode }` |
| `books:snapshot` | `BookSnapshot` |
| `books:mtm` | `{ mode, rows }` |
| `order:update` | `OrderUpdateView` |
| `alert` | `AlertView` |
| `journal:appended` | `JournalEntry` |
| `ui:resync` | `{}` (not enveloped) |

## 8. Deviations from the spec and their reasons

1. **Event envelope on the wire.** Every UI event except `ui:resync` is sent as `{ seq, atMs, mode?, payload }` instead of the bare payload. Reason: `get_app_snapshot` returns `lastSeq` and the UI must drop events at or below it; that needs `seq` on each event. `ipc.ts` unwraps it, so handlers still receive the spec payload.
2. **`md:ticks` goes through the bus.** The spec diagram shows the UI tick emitter emitting directly. Here `ui_ticks` publishes `AppEvent::Ticks` and the single UI emitter task forwards it. Reason: one emitter, one sequence counter, consistent ordering. The 150 ms event-armed batching is unchanged.
3. **Extra IPC fields** (additions only): `InstrumentsStatus.lastDurationMs` (the Instruments page shows the duration), `OrderRow.appOrder`, `OrderRow.working`, `OrderRow.modifyCount`, `PositionRow.key`, `PositionRow.multiplierMissing` ("multiplier not set"), `JournalEntry.payload`, `FundsView.paper`. `FundsView` is `{ equity?, commodity?, paper? }`.
4. **`SubscriptionOwner` JSON shape:** `"dashboardView" | "positions" | "quotePanel" | { paperOrder: id }`; `md_subscribe` refuses `paperOrder` from the UI.
5. **Extra internal events:** `SessionEnded`, `FeedReconnected`, `BooksRefreshRequested`, `AppOrderIntent`, `AppOrderOutcome`, `PaperCommitted`, `PaperDayRolledOver`, `PaperSquareOff`, `PaperAccountReset` (internal triggers for actors and the journal).
6. **`logging.rs`** is an extra module (not in the spec layout) for the redacting tracing setup.
7. **`instruments_staging`** is an explicit copy of the `instruments` definition without UNIQUE constraints (the spec allowed this). Extra indexes: `app_orders(broker_order_id)`, `order_frames(order_id)`, `paper_orders(account_epoch, status)`, `paper_trades(account_epoch)`, `paper_ledger(account_epoch)`. `order_counters` is seeded with `app_order_tag`, `paper_order_seq`, `paper_trade_seq`. A `schema_migrations` table records applied migrations.
8. **reqwest 0.12** rather than 0.13: 0.13's rustls feature pulls aws-lc-rs, which needs CMake and NASM to build on Windows; 0.12 uses ring. **rusqlite 0.37** (inside the allowed 0.3x range).
9. **Dev profile debug info**: `debug = "line-tables-only"` for the app crate and `debug = false` for dependencies. Reason: with full debug info the MSVC linker hit LNK1318 (PDB limit) on the cdylib and the build filled the disk.
10. **Window focus as a trigger:** the main window gaining focus calls `SessionHandle::on_trigger()`, which may retry an `unverified` session once (spec section 3 step 3 allows "app focus").
11. **Capabilities**: `core:default` plus explicit `core:event:allow-listen`, `allow-unlisten`, `allow-emit`, `allow-emit-to`, `core:window:allow-set-title`, `allow-set-focus`, `allow-is-focused`, for the `main` window only. The `kite-login` window is in no capability.
12. **Paper market attach:** `PaperHandle::attach_market(market)` is called after construction because the market facade is created after the paper handle.
13. **Extra command `set_dashboard_instrument { item: {symbol, exchange} | null }`** returns `SymbolRow` (added at integration). It saves the user's dashboard choice in settings `dashboard_instrument` (`EXCHANGE:SYMBOL`); `null` deletes it, so `get_dashboard_instrument` falls back to the nearest CRUDEOIL future. Reason: the spec lets the user switch the dashboard instrument through search, and the backend subscribes the dashboard instrument after every master contract load, so the choice must live in the backend to stay consistent across restarts. The UI still moves its own `dashboardView` subscription when the user switches. `ipc.ts` wrapper: `setDashboardInstrument(item)`.
14. **Crate types** are `cdylib` and `rlib` (no `staticlib`): the static library is only needed for iOS and cost about 230 MB of disk and link time per debug build on this Windows machine.
15. **Journal of feed status:** `md:status` is also published when the subscription count changes; the journal mirror writes a row only when the feed state or reconnect attempt changes.
16. **Dev aid:** the ignored test `tests/instruments_full_import.rs` accepts `ALGO_IMPORT_INTO=<db file>` to import the dump into that database instead of a temporary one (used to seed an app database for a local smoke run).

## 9. Tests in place

`cargo test` covers: error serialisation; IPC enum words and camelCase; clock (06:00 IST expiry incl. 00:30 and exactly 06:00, MCX DST close and square-off, IST formatting); money (parsing, tick rounding, i128 rounding, serde helpers); event bus (seq, filtered inboxes, closed inbox removal, UI envelope); database (migration, seeds, rollback, reopen repair); settings; journal (append, list, announce, mirror mapping); secrets (purpose and api key checks, redacted Debug); mode rules; log redaction; Kite checksum vector; authorization header; rate limiter; freshness; working statuses; Kite JSON decoding into paise; fixture sanity (`tests/fixture_sanity.rs`, 44 real rows).

Tests the feature agents must add (spec section 15): symbol transform on the fixture, the ignored full-dump import test (`ALGO_INSTRUMENTS_CSV`), parser, LatestStore merges, paper fills, netting and margin release, funds identity, rollover idempotence, order validation.
