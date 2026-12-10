# RustAlgo: Phase 1 build specification

Status: authoritative build contract for Phase 1. Date: 2026-12-10.
App folder: the repository root (paths in this document are relative to it).

The project has exactly two phases.

- **Phase 1 (this document):** API settings, Kite login and session, master contract download into SQLite in OpenAlgo symbol format, a dashboard for the current-month CRUDEOIL future (live LTP, depth, history chart), Funds, Orderbook, Tradebook, Positions and Holdings in both LIVE and PAPER, the LIVE/PAPER toggle, and a test order ticket (place, modify, cancel).
- **Phase 2 (later):** the straddle manager (scheduled entry, per-leg and combined stop loss and target, exits, kill switch, recovery), an event-driven live P&L tracker and event-driven realtime logs for both modes. Phase 1 code must make these easy to add (event bus, journal, mode routing) but must not implement them.

Reference material (read the parts named in each section):

- The Kite Connect v3 documentation (https://kite.trade/docs/connect/v3/), pages: [user](https://kite.trade/docs/connect/v3/user/), [orders](https://kite.trade/docs/connect/v3/orders/), [market-quotes](https://kite.trade/docs/connect/v3/market-quotes/), [websocket](https://kite.trade/docs/connect/v3/websocket/), [historical](https://kite.trade/docs/connect/v3/historical/), [portfolio](https://kite.trade/docs/connect/v3/portfolio/), [margins](https://kite.trade/docs/connect/v3/margins/), [postbacks](https://kite.trade/docs/connect/v3/postbacks/), [exceptions](https://kite.trade/docs/connect/v3/exceptions/).
- OpenAlgo study notes: `docs/openalgo-notes` (README.md is the index; 01 auth, 02 master contract and symbols, 03 orders, 04 realtime data, 05 books, 06 and 07 paper engine and mode, 09 event bus and UI). These are the maintainers' private research notes on OpenAlgo (https://github.com/marketcalls/openalgo) and are not included in the repository; "notes NN" below refers to them.

## 0. Non-negotiable rules

1. **Event-driven, no polling.** No `setInterval`, no periodic REST refresh, no poll loops, no "check every N seconds" tasks, in Rust or TypeScript. Market data comes only from the Kite WebSocket. Live order status comes only from WebSocket `order` text frames. Books and funds reload only when an event triggers a one-shot fetch: login or session reuse, WebSocket reconnect, an order frame or fill, a mode switch, an order placed, modified or cancelled by the app, or the user pressing Refresh. Allowed timers: one-shot timers for a scheduled moment (session expiry at 06:00 IST, paper square-off, paper day rollover), reconnect backoff after a disconnect event, a debounce or throttle that is armed by an incoming event (for example: first tick after a flush arms a single 150 ms flush), and a socket read timeout. These notes override any polling suggestion in the OpenAlgo study notes (for example REST quote polling when stale, polling the orderbook after a lost response, 60 s background refresh): replace each with an event or a single one-shot fetch.
2. **No OpenAlgo code.** OpenAlgo is AGPL-3.0. Re-implement behaviour from the study notes and this spec in our own code. Never copy or translate OpenAlgo source, CSS, SQL or test vectors (notes README section 7).
3. **No icons or emoji, no em or en dashes** anywhere: UI, code, comments, logs, docs. No `lucide-react` or any icon set. Text labels, text chips, color and simple CSS shapes only. Plain hyphens are fine.
4. **Money and prices are integer paise** (`i64`) inside Rust and on the IPC wire (JSON numbers, field names end in `Paise`). Convert to rupees only for display (frontend formatter) and when building Kite form parameters.
5. **Secrets never cross IPC and never reach logs.** API secret and access token live only in the OS credential store.
6. **LIVE is the default mode on every launch.** PAPER is our own engine. The Zerodha sandbox is never used.
7. **Light theme by default**, Dark optional, persisted.

## 1. Stack and versions

Rust (edition 2021, MSVC toolchain on Windows 11):

| Crate | Version | Notes |
| --- | --- | --- |
| tauri | 2.13 | stable 2.x only (crates.io also has a 3.0 alpha: do not use) |
| tauri-build | 2.8 | |
| tokio | 1 | features full |
| reqwest | 0.12 or 0.13 | rustls TLS, gzip, json, form; no native-tls |
| tokio-tungstenite | current | rustls with webpki or native roots |
| rusqlite | 0.3x or 0.44 | feature `bundled`; WAL mode |
| keyring | 3.x | features `windows-native`, `apple-native`, `linux-native` (without them keyring 3 silently uses a mock store) |
| csv, flate2, sha2, hex, serde, serde_json, chrono, chrono-tz, thiserror, tracing, tracing-subscriber, tracing-appender, url, rand, zeroize, arc-swap, futures-util, parking_lot | current | |

Frontend (Node 26, npm 11): React 19, TypeScript 5.9, Vite (latest compatible with `@vitejs/plugin-react`), Tailwind CSS 4.3 via `@tailwindcss/vite`, shadcn/ui (CSS variables, components copied into `src/components/ui` and made icon-free), `@tauri-apps/api` 2.13, `@tauri-apps/cli` 2.13 (dev dependency), zustand, `@tanstack/react-query`, react-hook-form, zod, `lightweight-charts` (TradingView, Apache-2.0) for the history chart. Lint rule: `no-restricted-imports` for `lucide-react` and any icon package.

## 2. Repository layout

```
rustalgo/                     (repository root)
  docs/                       PRD.md (draft, rewritten in Phase 2), phase1-spec.md, openalgo-notes/ (private, not in the repository)
  package.json  vite.config.ts  tsconfig*.json  index.html  components.json
  src/
    main.tsx  App.tsx  index.css
    lib/  types.ts (IPC types)  ipc.ts (typed invoke and listen)  format.ts (paise, INR, times)  utils.ts
    stores/  app.ts (session, instruments, feed, mode, theme)  ticks.ts  books.ts
    components/ui/            shadcn primitives, icon-free
    components/layout/        TopBar, NavRail, ModeToggle, ThemeToggle, StatusChips, Toasts
    components/market/        QuoteStrip, DepthTable, HistoryChart
    components/orders/        OrderTicket, ModifyOrderDialog, ConfirmDialog
    components/books/         OrdersTable, TradesTable, PositionsTable, HoldingsTable, FundsPanel, BookHeader
    pages/  Dashboard  Orders  Trades  Positions  Holdings  Funds  Instruments  Settings  Activity
  src-tauri/
    Cargo.toml  build.rs  tauri.conf.json  capabilities/main.json  icons/
    migrations/0001_phase1.sql
    tests/fixtures/instruments_sample.csv
    src/
      main.rs  lib.rs  state.rs  error.rs  events.rs  types.rs  clock.rs  money.rs
      db/ mod.rs (open, migrate, writer)  settings.rs  journal.rs
      secrets.rs
      kite/ mod.rs  client.rs (signing, rate limits, error classifier)  auth.rs  session.rs (SessionActor)
            login_window.rs  instruments.rs (download, transform, import)  rest.rs (funds, books, quotes, history, margins, orders)
            ticker.rs (supervisor)  parser.rs (binary frames)
      symbols/ mod.rs  transform.rs (Kite row to OpenAlgo symbol)  index.rs (in-memory InstrumentIndex)  search.rs
      market/ mod.rs  latest.rs (LatestStore conflation)  subscriptions.rs  ui_ticks.rs
      books/ mod.rs (BooksActor, LIVE refresh on events)  live.rs  mtm.rs
      orders/ mod.rs (OrderRouter by mode)  tags.rs  outcome.rs
      paper/ mod.rs (PaperExchange actor)  validate.rs  fill.rs  netting.rs  funds.rs  rollover.rs  store.rs
      commands/ mod.rs  session.rs  instruments.rs  market.rs  books.rs  orders.rs  mode.rs  paper.rs  journal.rs
```

## 3. Runtime architecture (event-driven)

```mermaid
flowchart LR
  UI[React UI] -- invoke --> CMD[Tauri commands]
  CMD --> SESS[SessionActor]
  CMD --> INS[InstrumentService]
  CMD --> ROUTER[OrderRouter]
  CMD --> MD[MarketData supervisor]
  SESS -- SessionActivated --> BUS((Event bus))
  INS -- InstrumentsLoaded --> BUS
  MD -- ticks --> LATEST[LatestStore conflated]
  MD -- order frames lossless --> BUS
  LATEST -- notify --> PAPER[PaperExchange]
  LATEST -- notify --> UITICK[UI tick emitter]
  LATEST -- notify --> MTM[Positions MTM]
  ROUTER -- mode live --> KITE[Kite REST]
  ROUTER -- mode paper --> PAPER
  BUS --> BOOKS[BooksActor]
  BOOKS -- one-shot fetch --> KITE
  BUS --> JOURNAL[Journal writer]
  BUS --> UIEMIT[UI event emitter]
  UIEMIT -- emit --> UI
  UITICK -- emit --> UI
```

- **Event bus** (`events.rs`): `AppEvent` enum; a `tokio::sync::broadcast` of `Arc<Envelope>` for best-effort consumers (UI emitter, journal mirror) plus lossless `mpsc::unbounded` inboxes for actors that must not miss events (BooksActor, PaperExchange). Every envelope: `seq` (u64, monotonic), `at_ms` (UTC epoch ms), `mode` (`live` or `paper` or none), `kind`, payload. A lagging broadcast receiver logs and asks the UI to resync (`ui:resync`).
- **Actors** own their state and talk by messages; no lock is held across an await; blocking work (CSV import, SQLite) runs on `spawn_blocking` or a dedicated thread.
- **SQLite:** one database file in the Tauri app data dir (`rustalgo.db`), WAL, `foreign_keys=ON`, `busy_timeout=5000`. One writer connection owned by a writer thread (requests via channel with oneshot reply); read-only connections for queries.
- **Clock:** an injectable `Clock` trait (`now_utc_ms`, `now_ist`) so tests are deterministic. IST is computed with chrono-tz `Asia/Kolkata`, never the OS zone.

### Startup sequence

1. Open DB, run migrations, mark any `instrument_loads` row left `running` as `failed`.
2. Load settings; mode = LIVE; emit nothing until the UI subscribes (the UI calls `get_app_snapshot` after it starts listening).
3. Session reuse: if a token exists in the credential store and `now < expires_at`, call `GET /user/profile` once (10 s timeout). Same user: `Active`, publish `SessionActivated{origin: reuse}`. 403 or `TokenException`: delete the token, `LoggedOut`. Timeout, 429, 5xx or network error: state `Unverified` (token kept), message shown, Login enabled; one retry is attempted only on the next triggering event (user action or app focus), never on a timer loop.
4. On `SessionActivated`: arm the expiry one-shot timer at `expires_at`; connect the WebSocket; check master contract freshness (download always after an interactive login; on reuse only if not fresh); BooksActor does a one-shot LIVE fetch of all views; PaperExchange runs its day rollover if the trading day changed.
5. On `InstrumentsLoaded`: rebuild the in-memory index; re-resolve subscribed tokens; resolve and subscribe the dashboard instrument in full mode.

## 4. Settings, credentials and login

Settings page fields (stored in `settings` table unless noted):

| Field | Storage | Rules |
| --- | --- | --- |
| API key | settings `kite_api_key` | trim; refuse whitespace or control characters; shown masked as first 6 characters plus `********` |
| API secret | credential store, service `RustAlgo`, account `kite_api_secret` | write-only; UI shows "API secret: set" or "not set" with Replace; blank input keeps the saved value; never returned over IPC |
| Redirect URL | settings `kite_redirect_url` | default `http://127.0.0.1:5000/zerodha/callback` (same as OpenAlgo, so an existing Kite developer app works); help text "This must exactly match the redirect URL registered on the Kite developer console." |

Changing key or secret while `Active` asks for confirmation and ends the session.

Login flow (notes 01 sections 4.5 to 4.11, re-implemented):

1. `start_login` requires API key and secret saved. Generate a random 32-byte `state` (hex). Keep only `sha256(state)` in memory as `PendingLogin {digest, created_at, consumed}` (10 minute TTL, single use, at most one). Open a Tauri `WebviewWindow` labelled `kite-login` (no IPC capability) at `https://kite.zerodha.com/connect/login?v=3&api_key=KEY&redirect_params=state%3D<state>`.
2. `on_navigation` on that window: if the URL starts with the configured redirect URL, cancel the navigation (return false), parse query params, close the window from a spawned task, and send the URL to the SessionActor. Any other URL is allowed.
3. Fallback: `complete_login_from_url(url)` accepts a pasted redirect URL and goes through the same validation.
4. Validation order: `state` present and matches an unconsumed, unexpired pending login; `status == success`; `request_token` non-empty and alphanumeric. Mark consumed before the exchange.
5. Exchange: read the secret from the credential store, compute `checksum = sha256_hex(api_key + request_token + api_secret)`, zeroize the secret, `POST https://api.kite.trade/session/token` (form fields `api_key`, `request_token`, `checksum`; header `X-Kite-Version: 3`; 15 s timeout; never retried). Accept only `status: success`, non-empty `access_token`, and `data.api_key` equal to the configured key.
6. Persist in order: credential store entry `kite_access_token` as JSON `{purpose:"kite_access_token", apiKey, accessToken}`; `kite_session` row (user_id, user_name, user_shortname, email, broker, exchanges, products, order_types, login_time, expires_at); increment `generation`; state `Active`; publish `SessionActivated{generation, origin: login}`. Never store or log `enctoken`, `public_token`, `refresh_token`.
7. `expires_at` = the first 06:00 IST strictly after the exchange instant (the Kite [user](https://kite.trade/docs/connect/v3/user/) page). A one-shot timer at `expires_at` publishes `SessionExpired` if the generation still matches.
8. A logout or credential change during the exchange discards its result (generation check).
9. `logout`: stop the WebSocket, `DELETE /session/token?api_key=..&access_token=..` (10 s), always clear the local token and session row, increment generation, state `LoggedOut`. If Kite was unreachable, warn that the token stays valid at Kite until 06:00 IST.
10. Response classifier used by every REST call: HTTP 403 or `error_type == TokenException` is `SessionDead` (confirm once with `/user/profile`, then `SessionExpired`, alert "Your Kite session ended. Log in again."); 429 is `RateLimited`; 5xx, timeouts and transport errors are `Transient`; other 4xx with an envelope are `Rejected{error_type, message}`.

Session states: `loggedOut`, `loggingIn` (window open), `exchanging`, `unverified`, `active`, `expired`.

Authenticated header: `Authorization: token api_key:access_token`, built in one place (`kite/client.rs`).

## 5. Master contract and OpenAlgo symbols

Follow notes README section 4 and notes 02 section 4, with these Phase 1 decisions:

- **Download:** `GET https://api.kite.trade/instruments` with auth headers (120 s total, 10 s connect). Accept gzip content encoding and also sniff `1F 8B` magic bytes; the real dump is about 10 MB and about 127,000 rows. Single flight (a second request gets "A download is already running").
- **When:** always right after an interactive login; on session reuse only if `freshness` is not `fresh` (fresh = last success today IST at or after the 08:30 IST cutoff); `Download now` button forces it.
- **Parse** on `spawn_blocking` with the csv crate by trimmed header names; count malformed rows; never panic.
- **Transform to OpenAlgo symbols** (our own implementation):
  - Exchanges kept as tradable in Phase 1: `NSE`, `BSE` (equity, `segment` equal to the exchange), `NFO`, `BFO`, `MCX` (FUT, CE, PE). `CDS`, `BCD`, `NCO` imported with `tradable = 0`. Rows with `segment == INDICES` become index rows on `NSE_INDEX`, `BSE_INDEX`, `MCX_INDEX` (tradable 0). Other exchanges (for example `GLOBAL`, `NSEIX`) are skipped and counted.
  - Futures: `<name><DD><MON><YY>FUT` from the `name` and `expiry` columns, for example Kite `CRUDEOIL26DECFUT` (expiry 2026-12-18) becomes `CRUDEOIL18DEC26FUT` on `MCX`.
  - Options: `<name><DD><MON><YY><strike><CE|PE>`; strike text from integer paise: whole rupees print without decimals, otherwise two decimals with trailing zeros trimmed (292.5). Weekly Kite shape `NIFTY26D1525950CE` (expiry 2026-12-15) becomes `NIFTY15DEC2625950CE`.
  - Equity: Kite tradingsymbol verbatim in Phase 1.
  - Index map (our own table, seeded in the migration): NSE `NIFTY 50` to `NIFTY`, `NIFTY BANK` to `BANKNIFTY`, `NIFTY FIN SERVICE` to `FINNIFTY`, `NIFTY MID SELECT` to `MIDCPNIFTY`, `NIFTY NEXT 50` to `NIFTYNXT50`, `INDIA VIX` to `INDIAVIX`; BSE `SENSEX` to `SENSEX`, `BANKEX` to `BANKEX`, `SNSX50` to `SENSEX50`. Unmapped index names keep the Kite tradingsymbol verbatim.
  - Month names from a fixed English table. Derivative rows with blank `name` are skipped and counted.
  - Never parse Kite tradingsymbols to build symbols.
- **Import:** insert into `instruments_staging`, sanity check (row count above 50,000, at least one MCX FUT and one NFO option), then in one transaction delete from `instruments`, insert from staging, record `instrument_loads`. A failed load keeps the previous table. Then rebuild the in-memory `InstrumentIndex` (`ArcSwap`) and publish `InstrumentsLoaded{generation, rows}`.
- **Index lookups:** by `(exchange, symbol)`, by `(brexchange, brsymbol)`, by `instrument_token` (multi-valued: tokens can be reused after expiry, the current load wins), and chains by `(exchange, underlying)` with sorted expiries.
- **Dashboard instrument:** MCX, underlying `CRUDEOIL`, type FUT, the nearest expiry on or after today (IST). Today that is `CRUDEOIL18DEC26FUT` (Kite `CRUDEOIL26DECFUT`, token 147523591). The user can switch the dashboard to any symbol through search.
- **MCX quantity and multiplier:** Kite counts MCX quantity in lots and ships `lot_size = 1`; keep Kite's value (orders on MCX are in lots). Paper P&L needs the contract multiplier, which the dump does not carry: table `contract_multipliers(exchange, underlying, multiplier, as_of, note)` seeded with public MCX contract specs: CRUDEOIL 100, CRUDEOILM 10, NATURALGAS 1250, NATGASMINI 250, GOLD 100, GOLDM 10, SILVER 30, SILVERM 5. Unknown MCX underlyings use 1 and show "multiplier not set". NFO, BFO, NSE, BSE use 1. LIVE positions use Kite's own `multiplier` field.
- **Search:** ranked multi-term search over symbol, brsymbol, name and token (exact, prefix, substring), optional exchange filter, limit 50.
- **Tests:** a fixture file `src-tauri/tests/fixtures/instruments_sample.csv` with real rows (header plus about 40 rows covering NFO weekly and monthly options, BFO options, NFO and MCX futures, MCX options, indices on NSE, BSE and MCX, NSE and BSE equity, a fractional strike, CDS, NCO, GLOBAL) taken from a Kite instruments dump downloaded from https://api.kite.trade/instruments (set ALGO_INSTRUMENTS_CSV to its path). An `#[ignore]` integration test reads the full dump path from env var `ALGO_INSTRUMENTS_CSV`, imports it into a temp database, asserts counts and prints the elapsed time (target under 15 s in release).

## 6. Realtime market data (Kite WebSocket)

Follow notes 04 sections 4.2 to 4.7 and the Kite [websocket](https://kite.trade/docs/connect/v3/websocket/) page, without any polling:

- One supervisor task owns one socket: `wss://ws.kite.trade?api_key=..&access_token=..` (never log the URL). States: `idle`, `connecting`, `live`, `backoff`, `authRejected`. Reconnect backoff after a disconnect: 1, 2, 4, 8, 16, then 30 s while the session is active; reset after the first frame following a subscribe. A read timeout of 10 s with no frame (Kite sends 1-byte heartbeats) closes and reconnects. A handshake 403 asks the SessionActor to validate the session.
- On every new socket, resend the whole desired subscription set (chunks of 200 tokens) with modes.
- Subscriptions: desired set `token -> owners {DashboardView, PaperOrder(order_id), Positions, QuotePanel} -> mode`; effective mode is the highest (`ltp` < `quote` < `full`). Unsubscribe when the last owner leaves. Refuse above 3000 tokens.
- **Parser** (pure, never panics, per-packet isolation): message = `u16` packet count, then for each packet `u16` length plus bytes; big-endian. Packet lengths: 8 (ltp), 28 (index quote), 32 (index full), 44 (quote), 184 (full: plus last trade time, OI, OI day high and low, exchange timestamp, then 10 depth entries of 12 bytes: `i32` quantity, `i32` price, `i16` orders, 2 bytes padding; 5 bids then 5 offers). Segment = `token & 0xff`; prices divide by 100 for NSE, NFO, BSE, BFO, MCX and indices; CDS (divisor 10,000,000) and BCD (divisor 10,000) packets are skipped with a one-time log in Phase 1. Index packets: LTP, high, low, open, close, change, then exchange timestamp in the 32-byte form. 1-byte frames are heartbeats. Text frames: `order` goes to the lossless bus as `OrderFrameReceived`; `error` and `message` go to the journal and an alert.
- **LatestStore** (conflation): per token slot with the latest merged values and a dirty flag; merge only the fields present in each packet kind; update LTP only when above 0. Consumers are woken by `Notify`, then drain dirty tokens. For tokens with pending paper orders also keep the min and max LTP since the last drain so stop triggers are not lost. Never hold the lock across an await.
- **UI ticks:** the first dirty tick after a flush arms one 150 ms timer; the flush emits `md:ticks` with all changed slots (no periodic timer when nothing changes).
- **Freshness:** an instrument is stale when its last price is older than 10 s; stale prices never drive paper fills. Feed state and instrument quietness are shown separately.
- **REST quotes (one-shot, on demand only):** `get_quotes` uses `GET /quote` (up to 500 keys `EXCHANGE:TRADINGSYMBOL`, URL-encoded), `get_ltp` uses `GET /quote/ltp`; shared 1 request per second limiter.
- **History:** `GET /instruments/historical/{token}/{interval}?from=..&to=..&oi=1` with intervals `minute`, `3minute`, `5minute`, `10minute`, `15minute`, `30minute`, `60minute`, `day` ([Kite historical](https://kite.trade/docs/connect/v3/historical/)), limiter 3 requests per second. Loaded once when the dashboard opens or the interval or range changes; the chart then updates its last candle from live ticks in the frontend. If Kite refuses (for example no historical data permission), show the error text and still build candles from live ticks.

## 7. Funds and books

`BooksSource` with `KiteBooks` (LIVE) and `PaperBooks` (PAPER) returning identical types in paise. `BooksActor` keeps one versioned snapshot per (mode, view) and emits `books:snapshot`.

| View | LIVE source | PAPER source |
| --- | --- | --- |
| Funds | `GET /user/margins` (both `equity` and `commodity`; MCX uses commodity). Show `net` as Available margin, `available.live_balance` as Available cash, `available.opening_balance`, `available.collateral`, `utilised.debits`, `utilised.span`, `utilised.exposure`, `utilised.option_premium`, `utilised.m2m_realised`, `utilised.m2m_unrealised` | `paper_account` presented in the same shape |
| Orderbook | `GET /orders` | `paper_orders` |
| Tradebook | `GET /trades` | `paper_trades` |
| Positions | `GET /portfolio/positions` (net) | `paper_positions` |
| Holdings | `GET /portfolio/holdings` | `paper_holdings` |

- **Refresh triggers (LIVE, all one-shot):** `SessionActivated`; WebSocket reconnected; `OrderFrameReceived` (fold the frame into the cached orderbook immediately, then debounce 300 ms and fetch `/orders`; on a filled-quantity increase also fetch trades, positions and funds with a 500 ms debounce); an order placed, modified or cancelled by the app; mode switch; the user's Refresh button. Debounces are armed by events only.
- **PAPER:** snapshots are emitted after each committed paper change.
- A failed read returns `status: "unavailable"` with the last good data and its age; never an empty list and never zero.
- **Positions MTM:** subscribe open positions' tokens (owner `Positions`, mode `quote`). On tick drains recompute LIVE `pnl = (sell_value - buy_value) + net_qty * ltp * multiplier` and `unrealised = pnl - realised` (Kite fields from the last fetch); PAPER uses the same identity with the paper multiplier. Emit `books:mtm` with the same event-armed 150 ms throttle.
- Every table shows a mode chip, "Source: Zerodha" or "Source: Paper engine", and "as of HH:MM:SS".
- LIVE symbols are mapped back to OpenAlgo symbols through `(brexchange, brsymbol)`; unmapped rows show Kite's tradingsymbol with `symbolMapped: false`, never dropped.

## 8. Orders and the test order ticket

Order request (OpenAlgo shape): `symbol`, `exchange`, `action` (BUY, SELL), `quantity` (units; for MCX, lots as Kite counts them), `priceType` (MARKET, LIMIT, SL, SL-M), `product` (MIS, NRML, CNC), `pricePaise` (LIMIT, SL), `triggerPricePaise` (SL, SL-M). The command carries the mode explicitly; the router never reads the global mode.

Validation before sending (both modes): instrument exists and is tradable; not an index exchange; quantity is a positive multiple of `lot_size`; prices are multiples of the tick size and positive; CNC only for NSE or BSE equity; SL limit on the correct side of the trigger (BUY: price at or above trigger; SELL: price at or below trigger).

LIVE mapping ([Kite orders](https://kite.trade/docs/connect/v3/orders/)): `POST /orders/regular`, form fields `tradingsymbol` = brsymbol, `exchange` = brexchange, `transaction_type`, `order_type`, `quantity`, `product`, `price`, `trigger_price`, `validity=DAY`, `tag`, and `market_protection=-1` on MARKET and SL-M only. Modify `PUT /orders/regular/{order_id}`; cancel `DELETE /orders/regular/{order_id}`. Order timeout 5 s; never retried automatically.

- **Tags:** `RAMT` plus an 8 character base36 counter persisted in `order_counters` (uppercase alphanumeric, 12 characters, within Kite's 20 limit).
- **Intent row first:** write an `app_orders` row (status `intent`) before the HTTP call.
- **Outcome:** `accepted` (order id), `rejected` (Kite error_type and message), `notSent` (connect error), `unknown` (timeout after send, 5xx, unreadable body). On `unknown`, do one one-shot `GET /orders` 2 s later (armed by the outcome event) and match the tag; WebSocket order frames also resolve it. Never resend.
- **Errors** are shown as a fixed sentence with cause and next action, Kite's message in the detail (for example a static IP or market protection rejection).
- **Order ticket UI** (dashboard side panel): symbol (prefilled with the dashboard instrument, searchable), exchange, BUY or SELL, quantity with lot size shown, price type, product, price and trigger fields shown per price type, prefilled LIMIT price = current best bid for BUY or best ask for SELL rounded to tick. Default price type LIMIT. LIVE requires a confirmation dialog: "LIVE: this sends a real order to Zerodha." with the full order summary; PAPER shows "PAPER: this goes to the paper engine. Nothing is sent to Zerodha." in the ticket footer and needs no dialog.
- **Orderbook actions:** Modify (quantity, price, trigger, price type) and Cancel for working orders (OPEN, TRIGGER PENDING, and statuses ending in PENDING); LIVE actions confirm.

## 9. PAPER engine (our own)

Behaviour from notes 06 and 07 (sections 4.x), simplified for Phase 1:

- `PaperExchange` actor owns all paper state; inputs: commands (place, modify, cancel, reset), tick notifications for tokens with pending orders, and one-shot timers. Each change is one SQLite transaction (order, trade, position, account, ledger, journal); events are emitted after commit.
- **Ids:** orders `PAPER-YYYYMMDD-NNNNNN`, trades `PT-YYYYMMDD-NNNNNN`, sequence persisted in `order_counters`.
- **Validation** (rejections are stored as REJECTED orders with a readable reason): section 8 rules; market open for the exchange (market_timing table: NSE, BSE, NFO, BFO 09:15 to 15:30; MCX 09:00 to 23:30, or 23:55 when the United States is on standard time, that is from the first Sunday of November until the second Sunday of March); weekends closed; at most 25 modifications; sufficient funds.
- **Margin:** at placement call Kite `POST /margins/basket?consider_positions=false` once for the opening part of the order (LIVE API, one-shot, 3 second timeout) and block `final.total`. The basket endpoint with `consider_positions=false` is used because `POST /margins/orders` nets against the user's real Zerodha positions, which have nothing to do with the paper book. The reducible quantity is the open position minus working orders on the same side and product that already reduce it, so two exit orders cannot both be treated as reducing; an order that only reduces an existing position blocks nothing; CNC BUY blocks price times quantity. If the margin call fails or times out, reject the order with the reason. When an order fills, its whole block moves to the position it opened; release margin pro rata when a position reduces and fully when it closes; release an unfilled order's block on cancel or reject. Placement also refuses MIS after the square-off time and MCX contracts whose multiplier is not configured (rather than guessing a lot value).
- **Fills (tick driven only):** pending orders subscribe their token in full mode (owner `PaperOrder`). On each drain: MARKET fills at the best ask (BUY) or best bid (SELL) from depth when present and fresh, else the fresh LTP, plus `slippage_ticks` adverse ticks (default 0). LIMIT BUY fills when best ask (or LTP) is at or below the limit, at the better of the limit and that price; SELL mirrored. SL and SL-M trigger when LTP crosses the trigger (use the window min and max); SL then behaves as LIMIT at its price; SL-M as MARKET. An order is eligible only after `latency_ms` (default 250) from acceptance, evaluated on the next tick. Never fill on a stale price (older than 10 s).
- **Netting** (Kite shaped): per (symbol, exchange, product) keep buy and sell quantity and value in paise; `net_qty = buy_qty - sell_qty`; `pnl = (sell_value - buy_value) + net_qty * ltp * multiplier`; realised on reduce from proportional cost in `i128` with half away from zero rounding; a reversal resets the cost basis to the fill price; the average price is derived for display.
- **Funds identity:** `available = capital + realised_total - used_margin - max(0, -unrealised)` (charges are not computed in Phase 1; the charges column shows "not calculated in Phase 1"). Default capital 1,00,00,000 rupees (configurable); `reset_paper_account` in one transaction increments `account_epoch` and views filter by epoch.
- **Day rollover:** on startup and on the first event of a new IST trading day (also a one-shot timer at 06:00 IST): cancel stale DAY orders with "Expired at end of day", move CNC net quantity into `paper_holdings` (T+1 simplification), carry NRML positions as overnight, settle any MIS position still open and any derivative position whose contract expired (or is no longer in the master contract) at the last known price, booking the realised P&L, journal `PaperDayRolledOver`.
- **MIS square-off:** one-shot timers per exchange (NSE, BSE, NFO, BFO 15:20 IST; MCX 23:20 or 23:45 per the DST rule above) close open paper MIS positions with MARKET orders and cancel pending MIS orders; idempotent.
- **Holdings:** `paper_holdings` per symbol (quantity, average cost, last price, P&L). PAPER Holdings shows an explanatory empty state when there are none ("Paper holdings appear the day after a CNC buy fills.").

## 10. Mode toggle

- Mode lives in memory, starts as `live` on every launch, and is journaled on change (`ModeChanged{from, to}`).
- `set_mode{target, expectedCurrent}`: same target is a no-op; mismatch returns `StaleExpectation{actual}`. Switching to LIVE requires a UI confirmation. The UI waits for the reply (no optimistic update) and then invalidates every book view.
- Paper orders keep being processed by the paper engine in LIVE mode; LIVE orders keep being tracked in PAPER mode.
- Visuals: a small segmented text control `LIVE | PAPER` in the top bar; LIVE uses the `mode-live` token (strong red), PAPER the `mode-paper` token (blue); a thin full-width strip under the top bar in the mode colour; window title `RustAlgo - LIVE` or `RustAlgo - PAPER`.

## 11. Database schema (migration 0001_phase1.sql)

```sql
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at_ms INTEGER NOT NULL);
CREATE TABLE kite_session (
  id INTEGER PRIMARY KEY CHECK (id = 1), user_id TEXT NOT NULL, user_name TEXT, user_shortname TEXT, email TEXT,
  broker TEXT, exchanges_json TEXT NOT NULL, products_json TEXT NOT NULL, order_types_json TEXT NOT NULL,
  login_time TEXT, created_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL, generation INTEGER NOT NULL);
CREATE TABLE instruments (
  id INTEGER PRIMARY KEY, symbol TEXT NOT NULL, exchange TEXT NOT NULL, brsymbol TEXT NOT NULL, brexchange TEXT NOT NULL,
  token INTEGER NOT NULL, exchange_token INTEGER, name TEXT, expiry TEXT, strike_paise INTEGER, strike_text TEXT,
  instrument_type TEXT NOT NULL, segment TEXT NOT NULL, lot_size INTEGER NOT NULL, tick_size REAL NOT NULL,
  tick_size_paise INTEGER, tradable INTEGER NOT NULL,
  UNIQUE (exchange, symbol), UNIQUE (brexchange, brsymbol));
CREATE INDEX instruments_token ON instruments(token);
CREATE INDEX instruments_chain ON instruments(exchange, name, instrument_type, expiry);
CREATE TABLE instruments_staging AS SELECT * FROM instruments WHERE 0; -- or an explicit copy of the definition without UNIQUE
CREATE TABLE instrument_loads (
  id INTEGER PRIMARY KEY, origin TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('running','success','failed')),
  started_at_ms INTEGER NOT NULL, finished_at_ms INTEGER, rows_total INTEGER, rows_imported INTEGER, rows_skipped INTEGER,
  skipped_json TEXT, counts_json TEXT, bytes INTEGER, error TEXT);
CREATE TABLE index_map (exchange TEXT NOT NULL, kite_symbol TEXT NOT NULL, symbol TEXT NOT NULL, PRIMARY KEY (exchange, kite_symbol));
CREATE TABLE contract_multipliers (exchange TEXT NOT NULL, underlying TEXT NOT NULL, multiplier INTEGER NOT NULL,
  as_of TEXT NOT NULL, note TEXT, PRIMARY KEY (exchange, underlying));
CREATE TABLE order_counters (name TEXT PRIMARY KEY, value INTEGER NOT NULL);
CREATE TABLE app_orders (
  id INTEGER PRIMARY KEY, mode TEXT NOT NULL CHECK (mode IN ('live','paper')), tag TEXT NOT NULL UNIQUE,
  symbol TEXT NOT NULL, exchange TEXT NOT NULL, brsymbol TEXT NOT NULL, brexchange TEXT NOT NULL,
  action TEXT NOT NULL, quantity INTEGER NOT NULL, price_type TEXT NOT NULL, product TEXT NOT NULL,
  price_paise INTEGER, trigger_paise INTEGER, outcome TEXT NOT NULL, broker_order_id TEXT,
  error_type TEXT, error_message TEXT, created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL);
CREATE TABLE order_frames (id INTEGER PRIMARY KEY, received_at_ms INTEGER NOT NULL, order_id TEXT, status TEXT, payload_json TEXT NOT NULL);
CREATE TABLE journal (
  seq INTEGER PRIMARY KEY, at_ms INTEGER NOT NULL, at_ist TEXT NOT NULL, mode TEXT, kind TEXT NOT NULL,
  severity TEXT NOT NULL CHECK (severity IN ('info','warning','critical')), source TEXT NOT NULL, message TEXT NOT NULL, payload_json TEXT);
CREATE TABLE paper_account (
  id INTEGER PRIMARY KEY CHECK (id = 1), capital_paise INTEGER NOT NULL, used_margin_paise INTEGER NOT NULL,
  realised_total_paise INTEGER NOT NULL, current_trading_day TEXT NOT NULL, account_epoch INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL);
CREATE TABLE paper_orders (
  order_id TEXT PRIMARY KEY, account_epoch INTEGER NOT NULL, trading_day TEXT NOT NULL, tag TEXT,
  symbol TEXT NOT NULL, exchange TEXT NOT NULL, token INTEGER NOT NULL, action TEXT NOT NULL, quantity INTEGER NOT NULL,
  filled_quantity INTEGER NOT NULL DEFAULT 0, average_price_paise INTEGER, price_type TEXT NOT NULL, product TEXT NOT NULL,
  price_paise INTEGER, trigger_paise INTEGER,
  status TEXT NOT NULL CHECK (status IN ('OPEN','TRIGGER PENDING','COMPLETE','CANCELLED','REJECTED')),
  status_message TEXT, margin_blocked_paise INTEGER NOT NULL DEFAULT 0, eligible_at_ms INTEGER NOT NULL,
  modify_count INTEGER NOT NULL DEFAULT 0, created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL);
CREATE TABLE paper_trades (
  trade_id TEXT PRIMARY KEY, order_id TEXT NOT NULL REFERENCES paper_orders(order_id), account_epoch INTEGER NOT NULL,
  trading_day TEXT NOT NULL, symbol TEXT NOT NULL, exchange TEXT NOT NULL, action TEXT NOT NULL, quantity INTEGER NOT NULL,
  price_paise INTEGER NOT NULL, product TEXT NOT NULL, filled_at_ms INTEGER NOT NULL);
CREATE TABLE paper_positions (
  account_epoch INTEGER NOT NULL, symbol TEXT NOT NULL, exchange TEXT NOT NULL, product TEXT NOT NULL, token INTEGER NOT NULL,
  multiplier INTEGER NOT NULL, buy_qty INTEGER NOT NULL, sell_qty INTEGER NOT NULL, buy_value_paise INTEGER NOT NULL,
  sell_value_paise INTEGER NOT NULL, overnight_qty INTEGER NOT NULL DEFAULT 0, realised_paise INTEGER NOT NULL,
  margin_blocked_paise INTEGER NOT NULL, last_price_paise INTEGER, trading_day TEXT NOT NULL, updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (account_epoch, exchange, symbol, product));
CREATE TABLE paper_holdings (
  account_epoch INTEGER NOT NULL, symbol TEXT NOT NULL, exchange TEXT NOT NULL, quantity INTEGER NOT NULL,
  cost_paise INTEGER NOT NULL, last_price_paise INTEGER, updated_at_ms INTEGER NOT NULL, PRIMARY KEY (account_epoch, exchange, symbol));
CREATE TABLE paper_ledger (
  id INTEGER PRIMARY KEY, account_epoch INTEGER NOT NULL, at_ms INTEGER NOT NULL, kind TEXT NOT NULL,
  amount_paise INTEGER NOT NULL, ref TEXT, note TEXT);
CREATE TABLE paper_config (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

Seed rows: `index_map` (section 5), `contract_multipliers` (section 5), `paper_config` (`capital_paise` 1000000000, `slippage_ticks` 0, `latency_ms` 250), `paper_account` row on first run. Adjust the DDL where needed (for example the staging table definition) but keep names and meanings.

## 12. IPC contract

All payloads use camelCase JSON (`#[serde(rename_all = "camelCase")]`); command arguments are camelCase from JavaScript. Errors are returned as `{ kind, message, detail? }` where `kind` is one of `notLoggedIn`, `instrumentsNotReady`, `validation`, `busy`, `kite`, `rateLimited`, `sessionDead`, `network`, `internal`, `staleExpectation`, `notFound`. `src/lib/types.ts` mirrors every type below.

### Commands

| Command | Arguments | Returns |
| --- | --- | --- |
| `get_app_snapshot` | none | `{ session, instruments, md, mode, brokerConfig, lastSeq }` |
| `get_broker_config` | none | `BrokerConfigView { apiKeyMasked?, apiKeySet, apiSecretSet, redirectUrl, defaultRedirectUrl }` |
| `save_broker_config` | `{ apiKey?, apiSecret?, redirectUrl, confirmEndSession? }` | `BrokerConfigView` |
| `start_login` | none | `{ started: true }` (outcome arrives as `session:changed` and `alert`) |
| `complete_login_from_url` | `{ url }` | `SessionView` |
| `cancel_login` | none | `SessionView` |
| `logout` | none | `SessionView` |
| `get_session` | none | `SessionView { state, userId?, userName?, userShortname?, email?, broker?, exchanges, products, orderTypes, loginTime?, expiresAtMs?, generation, message? }` |
| `get_instruments_status` | none | `InstrumentsStatus { state: never/running/ready/failed, freshness: fresh/beforeCutoffToday/previousDay/never, lastSuccessAtMs?, rows?, countsByExchange: [{exchange, count}], skipped: [{reason, count}], progress?: {phase: downloading/parsing/saving/indexing, bytes?, rows?}, error? }` |
| `download_instruments` | `{ force? }` | `{ started: true }` |
| `search_symbols` | `{ query, exchange?, limit? }` | `SymbolRow[] { symbol, exchange, brsymbol, brexchange, token, name?, expiry?, strikeText?, lotSize, tickSizePaise?, instrumentType, tradable }` |
| `get_dashboard_instrument` | none | `SymbolRow` |
| `md_subscribe` | `{ items: [{symbol, exchange}], mode: ltp/quote/full, owner }` | `SubscriptionView[]` |
| `md_unsubscribe` | `{ items, owner }` | `SubscriptionView[]` |
| `get_md_status` | none | `MdStatus { state, connectedAtMs?, reconnectAttempt, lastFrameAtMs?, subscriptionCount, message? }` |
| `get_latest_ticks` | `{ items }` | `TickView[]` (current LatestStore values, for initial render) |
| `get_quotes` | `{ items }` | `QuoteView[]` |
| `get_ltp` | `{ items }` | `[{ symbol, exchange, ltpPaise }]` |
| `get_history` | `{ symbol, exchange, interval, from, to }` (IST `YYYY-MM-DD HH:MM:SS`) | `Candle[] { t (epoch ms), oPaise, hPaise, lPaise, cPaise, v, oi? }` |
| `get_mode` | none | `"live" or "paper"` |
| `set_mode` | `{ target, expectedCurrent }` | `"live" or "paper"` |
| `get_book` | `{ mode, view: funds/orders/trades/positions/holdings }` | `BookSnapshot` |
| `refresh_books` | `{ mode, views? }` | `{ started: true }` |
| `place_order` | `{ mode, order: OrderRequest }` | `PlaceResult { outcome: accepted/rejected/notSent/unknown, orderId?, tag, message?, errorType? }` |
| `modify_order` | `{ mode, orderId, changes: { quantity?, priceType?, pricePaise?, triggerPricePaise? } }` | `PlaceResult` |
| `cancel_order` | `{ mode, orderId }` | `PlaceResult` |
| `get_paper_account` | none | `PaperAccountView` |
| `reset_paper_account` | `{ capitalPaise }` | `PaperAccountView` |
| `get_journal` | `{ limit, beforeSeq? }` | `JournalEntry[]` |

`TickView`: `{ symbol, exchange, token, mode, ltpPaise, lastQuantity?, averagePricePaise?, volume?, buyQuantity?, sellQuantity?, openPaise?, highPaise?, lowPaise?, closePaise?, changePaise?, changePct?, lastTradeTimeMs?, oi?, oiDayHigh?, oiDayLow?, exchangeTimeMs?, depth?: { buy: Level[], sell: Level[] }, receivedAtMs, stale }` with `Level { pricePaise, quantity, orders }`.

`QuoteView`: the same price fields plus `lowerCircuitPaise`, `upperCircuitPaise`, `netChangePaise`, `timestampMs`, `depth`.

`BookSnapshot`: `{ mode, view, version, asOfMs, source: "Zerodha" or "Paper engine", status: ok/unavailable, error?, ageMs?, data }` where `data` is `FundsView`, `OrderRow[]`, `TradeRow[]`, `PositionRow[]` or `HoldingRow[]` (all money in paise; LIVE rows include `symbolMapped`).

### Events (Rust to UI)

| Event | Payload | Rate |
| --- | --- | --- |
| `session:changed` | `SessionView` | on change |
| `instruments:status` | `InstrumentsStatus` | on change, progress conflated to at most 4 per second, armed by progress |
| `md:status` | `MdStatus` | on change |
| `md:ticks` | `TickView[]` | event-armed 150 ms batches |
| `mode:changed` | `{ mode }` | on change |
| `books:snapshot` | `BookSnapshot` | after each fetch or paper commit |
| `books:mtm` | `{ mode, rows: [{ key, ltpPaise, pnlPaise, unrealisedPaise }] }` | event-armed 150 ms batches |
| `order:update` | `OrderUpdateView { mode, orderId, tag?, symbol, exchange, action, quantity, filledQuantity, averagePricePaise?, status, statusMessage?, atMs }` | each order frame or paper change |
| `alert` | `{ severity: info/warning/critical, title, detail?, atMs }` | on event |
| `journal:appended` | `JournalEntry { seq, atMs, atIst, mode?, kind, severity, source, message }` | on event |
| `ui:resync` | `{}` | when a broadcast receiver lagged |

The UI subscribes to all events first, then calls `get_app_snapshot`, `get_book`, `get_latest_ticks`.

## 13. UI

- **Shell:** top bar with "RustAlgo", text chips "Kite: AB1234" or "Kite: not logged in", "Instruments: 127,375 (08:31)" or "Instruments: downloading" or "Instruments: not loaded", "Feed: live" or "Feed: reconnecting (3)" or "Feed: off", the `LIVE | PAPER` control, the `Light | Dark` control. A mode strip under the bar. A text navigation rail: Dashboard, Orders, Trades, Positions, Holdings, Funds, Instruments, Settings, Activity.
- **Gates:** when logged out every data page shows one sentence and a "Go to Settings" button; when instruments are not ready the order ticket is disabled with the reason.
- **Dashboard:** instrument header (symbol, exchange, expiry, lot size, tick size, Kite symbol, change instrument via search); quote strip (large LTP, change and percent with sign, open, high, low, previous close, volume, ATP, OI, last trade time, exchange time, freshness text); depth table (5 bids, 5 asks, quantity, orders, price, CSS quantity bars, totals); history chart (lightweight-charts candlesticks plus volume, interval choice 1m, 3m, 5m, 15m, 30m, 60m, day; range today or last 5 days); order ticket; compact funds summary for the current mode; the last 20 journal entries.
- **Books pages:** tables with mode chip, source, as-of time, Refresh button; Orders with Modify and Cancel actions; Positions with live MTM; Funds detailed panel; Holdings with P&L.
- **Instruments page:** status, freshness sentence, last success, duration, per-exchange counts, skipped reasons, Download now, search box with results table.
- **Settings page:** API key, API secret, redirect URL, Save, Login with Kite, paste redirect URL fallback, session card, Logout, paper account capital and Reset.
- **Activity page:** journal list (newest first), live updates from `journal:appended`.
- **Tokens:** our own oklch CSS variables for light (default, applied before first paint by a tiny inline script reading localStorage) and dark: background, foreground, muted, border, primary, profit (green), loss (red), buy (blue), sell (orange), warning, success, info, `mode-live`, `mode-paper`. Tabular numerals for all numbers, numbers right aligned, 12 px minimum font size.
- **Formatting:** Indian digit grouping (1,00,00,000.00); P&L with an explicit `+` or `-` sign; missing values show `--` in muted text, never 0; times `HH:MM:SS` IST.
- **Toasts:** an in-house icon-free stack (max 4 visible).
- **shadcn primitives** allowed: button, input, label, card, badge, table, tabs, separator, skeleton, dialog (close button with the text "Close"), scroll-area, tooltip. Use a styled native `select`. Remove every icon import from generated components.

## 13a. Activity journal

Journal rows and recorded order frames older than 30 days are deleted once at startup (order frames are stored without the postback `checksum`); log files keep the last 14 days. Phase 1 journals: session transitions, login outcomes, instrument loads, feed state changes, order intents and outcomes, order frames (summary), paper fills, rollovers, square-offs, mode changes, alerts. This is the base for Phase 2 realtime logs.

## 14. Security

- Capabilities: `capabilities/main.json` grants only the `main` window the core event and window permissions it needs; the `kite-login` window gets no capability (no IPC).
- CSP for the main window: `default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'` (adjust only if Tauri needs more).
- Logs (tracing to a rolling file in the app log dir) redact tokens, secrets and any URL with `access_token`.

## 15. Testing and acceptance

Automated (must pass):

- `cargo test` in `src-tauri`: checksum vector; symbol transform on the fixture (CRUDEOIL26DECFUT to CRUDEOIL18DEC26FUT; NIFTY26D1525950CE to NIFTY15DEC2625950CE; BANKEX26DEC72400CE to BANKEX31DEC2672400CE; index rows; fractional strike; skips); freshness; expiry timestamp (06:00 IST rules including 00:30 IST and exactly 06:00); MCX close time DST rule; parser for lengths 8, 28, 32, 44, 184 plus malformed input; LatestStore merge rules; paper fills (MARKET at ask, LIMIT resting then filling, SL trigger with window min and max, SL gap stays open, stale price does not fill), netting and margin release, funds identity, rollover idempotence; order validation.
- `npm run build` (TypeScript check plus Vite build) with no errors; `npm run lint` if configured.
- Static checks: no `lucide-react` dependency; no `setInterval` in `src`; no interval polling loops in Rust; no emoji, U+2013 or U+2014 in the repository.

Manual acceptance (the user, with a Kite Connect app):

1. Save API key, secret and redirect URL; the secret shows only as "set".
2. Login with Kite opens the Kite login window; after login the session card shows the user id; the master contract downloads automatically and the Instruments chip shows the count.
3. Restarting the app the same day restores the session without logging in again.
4. Dashboard shows CRUDEOIL18DEC26FUT with live LTP, depth (5 levels) and a history chart that updates with ticks.
5. Funds, Orders, Trades, Positions and Holdings load in LIVE, and in PAPER after switching (with confirmation when switching back to LIVE).
6. A PAPER LIMIT order rests as OPEN, can be modified and cancelled; a PAPER MARKET order fills at the ask or bid and appears in Trades and Positions with live MTM and in Funds as used margin.
7. A LIVE test order (for example a LIMIT BUY 1 lot far below the market) appears in the Orders page through the WebSocket order update, can be modified and cancelled; any Kite rejection is shown with its reason.
8. Logout clears the session; the feed stops.
