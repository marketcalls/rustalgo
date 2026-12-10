# RustAlgo: Product Requirements Document

> Status note: this is the first draft (v0.1) of the PRD, written before Phase 1 was scoped. Phase 1 is specified in [phase1-spec.md](phase1-spec.md). This PRD will be rewritten for Phase 2 (straddle manager, live P&L tracker, realtime logs).

## 1. Document control

| Field | Value |
| --- | --- |
| Title | RustAlgo: Straddle Entry and Exit Manager for Zerodha Kite Connect |
| Document | Product Requirements Document (PRD) |
| Version | 0.1 |
| Date | 2026-12-10 |
| Status | Draft |
| App folder | The repository root |
| Docs folder | `docs/` (relative to the repository root) |
| Related documents | `design.md` (technical design, same folder) |
| API reference | The Kite Connect v3 documentation (https://kite.trade/docs/connect/v3/) |
| Audience | The engineer(s) who will build v1, and the owner-user who will operate it |

### 1.1 Change log

| Version | Date | Author | Change |
| --- | --- | --- | --- |
| 0.1 | 2026-12-10 | Product | First complete draft from the owner's two requests and the fixed decisions D1 to D22 |

### 1.2 Conventions used in this document

- "MUST", "SHOULD" and "MAY" carry their usual requirement meanings.
- All times are Indian Standard Time (IST, Asia/Kolkata, UTC+05:30) unless stated otherwise.
- Prices are shown in rupees with two decimals for readability. Internally every money and price value is an integer number of paise (see FR-PNL-01 and the NFR on data integrity).
- Requirement IDs have the form FR-AREA-NN (functional) and NFR-AREA-NN (non-functional). Priority is P0 (MVP, must ship in v1.0), P1 (should ship in v1.x) or P2 (later).
- "The app" means the desktop application described here. "Kite" means Zerodha Kite Connect v3. "The engine" means the single in-process engine actor that owns all strategy run state.
- Plain text only: the product, this document and all code follow the owner's rule of no icons, no emoji and no em or en dashes.

## 2. Summary and problem statement

### 2.1 Summary

RustAlgo is a single-user Windows 11 desktop application (Tauri v2 shell, Rust backend, React and TypeScript frontend, SQLite storage) that automates intraday option straddles on Indian index options through the owner's Zerodha account via Kite Connect v3. The user saves one or more straddle configurations (underlying, expiry selector, strike offset, side, lots, product, entry time, exit rules). At the configured time of day the app selects the ATM strike from live spot data and the locally stored master contract, places both legs, places broker-resident stop loss orders for each leg, and then manages the position with per-leg stop loss, per-leg target, combined stop loss, combined target, a time exit, manual exits and a global kill switch. The same engine runs in LIVE mode (real orders at Zerodha) or PAPER mode (our own simulated broker that uses real Kite market data). A small segmented control in the top bar switches between the modes; the app always starts in LIVE.

### 2.2 Problem statement

The owner trades index option straddles by hand in Kite web. Doing this manually has recurring problems:

1. Timing: entering both legs at an exact time (for example 09:20:00) by hand is slow and error prone; the two legs are often filled seconds apart at different spot levels.
2. Strike selection: identifying the ATM strike, the correct expiry and the correct tradingsymbol under time pressure leads to wrong-contract mistakes.
3. Exit discipline: combined stop loss and combined target on the total straddle premium are not natively supported by the broker. The trader must watch the screen and compute combined MTM mentally.
4. Protection: if the trader's attention or machine fails, a short straddle without resting stop orders carries unbounded risk.
5. Practice: Zerodha's own sandbox has limited features (owner's words), so there is no realistic way to rehearse a configuration with live prices before risking capital.

### 2.3 Product vision

A reliable, event-driven, auditable straddle manager that behaves identically in LIVE and PAPER, that protects every live short leg with a resting broker stop loss order, and that makes its state (session, market data, master contract, mode, open risk) visible at a glance.

## 3. Goals, success metrics and non-goals

### 3.1 Goals

| ID | Goal |
| --- | --- |
| G1 | Enter a straddle automatically at a user-set time with both legs sent concurrently and correct contracts resolved from the master contract database. |
| G2 | Enforce per-leg stop loss, per-leg target, combined stop loss, combined target, time exit, manual exit and kill switch, exactly as configured, in both modes. |
| G3 | Keep live short legs protected by broker-resident SL orders so that protection survives an app crash, a network loss or a session expiry. |
| G4 | Provide a paper trading mode that uses real market data and the same engine code path as live, so a configuration behaves the same in both modes. |
| G5 | Make authentication, credential storage and the daily master contract download automatic and safe. |
| G6 | Record every decision and order event in an append-only journal for audit, history and crash recovery. |

### 3.2 Success metrics (measurable)

| ID | Metric | Target | How measured |
| --- | --- | --- | --- |
| M1 | Scheduled entry punctuality: time from scheduled timestamp to both entry orders sent, when preflight passed | p95 at most 500 ms, p99 at most 1,000 ms | Journal: `TimerFired` to `EntryOrderSent` per leg |
| M2 | Leg send skew: time between the CE and PE entry order HTTP requests being sent | p95 at most 50 ms | Journal timestamps |
| M3 | Tick to decision latency inside the engine | p99 at most 5 ms | Engine metrics histogram |
| M4 | Protective coverage: LIVE short legs that have a resting broker SL order within 3 s of the entry fill | 100 percent when per-leg SL is enabled | Journal: `LegFilled` to `StopOrderAccepted` |
| M5 | Orphan positions: app-created positions left open after the configured time exit with no user override | 0 per month | Daily reconciliation report |
| M6 | Master contract availability: today's master contract loaded within 60 s of a successful login | 99 percent of trading days | `instrument_loads` metadata table |
| M7 | Instrument import time for the full dump on the reference machine (4 cores, SSD, 16 GB RAM) | at most 10 s from first byte to committed swap, excluding download time | Import metrics |
| M8 | Crash recovery: time from app start to reconciled state with open runs restored | at most 10 s after successful session validation | Journal |
| M9 | Paper and live parity: the same recorded event stream replayed into the engine produces the same decisions regardless of the Broker implementation | 100 percent of replay tests pass | CI replay test suite |
| M10 | Rate-limit compliance: HTTP 429 responses received | 0 per trading day under normal use | Error counters |

### 3.3 Non-goals for v1

- Supporting brokers other than Zerodha (the Broker trait allows it later).
- Any cloud backend, remote server, web or mobile client, or multi-user support.
- Strategy types other than a two-leg same-strike straddle.
- Backtesting on historical data.
- Re-entry after exit, trailing stop loss, moving the stop loss to cost.
- External notifications (Telegram, email, SMS).
- Using the Zerodha sandbox environment in any form.
- Guaranteeing profitability or providing investment advice.

## 4. User persona and operating prerequisites

### 4.1 Persona

| Attribute | Description |
| --- | --- |
| Who | One individual retail F&O trader who owns the Zerodha account and the Kite Connect developer app, and who is technically comfortable (can create a Kite Connect app and paste keys). |
| Trading style | Intraday index option straddles (mostly short, occasionally long) on NIFTY, BANKNIFTY, FINNIFTY, MIDCPNIFTY, SENSEX and BANKEX, typically 1 to 20 lots per leg, one to a few configurations per day. |
| Environment | A Windows 11 desktop or laptop that is switched on during market hours, with a stable internet connection. |
| Needs | Exact-time entry, disciplined exits, visible risk, protection that survives failures, and a realistic paper mode to rehearse. |
| Frustrations | Manual timing, mental MTM arithmetic, missing exits while away from the screen, sandbox limitations. |

### 4.2 Operating prerequisites

The app MUST show a first-run checklist (FR-UI-03) covering each item below.

| ID | Prerequisite | Notes |
| --- | --- | --- |
| PRE-1 | Active Zerodha trading account with 2FA TOTP enabled | The [Kite Connect introduction](https://kite.trade/docs/connect/v3/) lists TOTP 2FA as an account requirement. |
| PRE-2 | F&O segment enabled for NFO, and for BFO if SENSEX or BANKEX are used | Verified after login from the `exchanges` list returned by `/session/token` and `/user/profile`. |
| PRE-3 | A Kite Connect app created on the developer console (developers.kite.trade), giving an `api_key` and `api_secret` | Kite Connect is a paid subscription; the owner is responsible for it. |
| PRE-4 | The redirect URL registered on the developer console is exactly the redirect URL configured in the app's Settings | The default suggested value is `http://127.0.0.1:47800/kite/callback`. Nothing needs to listen on it because the app intercepts navigation to it (FR-AUTH-03). |
| PRE-5 | Static IP registration, if required | Under the SEBI retail algo framework, placing orders through the API may require a static IP registered on the Kite developer console. This is a point for the owner to verify with Zerodha; the app does not assume either way and surfaces order rejections that mention IP restrictions clearly (FR-OMS-10). |
| PRE-6 | Windows 11 machine with the system clock synchronised (Windows Time service on) | The app checks drift against exchange timestamps (NFR-TIME-02). |
| PRE-7 | Sufficient funds for the configured lots in LIVE mode | Checked during preflight (FR-SCH-04). |
| PRE-8 | Machine power settings that do not sleep during market hours | The app shows a warning if the OS reports an imminent sleep while a run is open (FR-NOT-05). |

## 5. Glossary

| Term | Definition |
| --- | --- |
| Straddle | A two-leg option position: one call (CE) and one put (PE) on the same underlying, same expiry and same strike, both bought (long straddle) or both sold (short straddle). |
| Leg | One of the two option positions in a straddle: the CE leg or the PE leg. Each leg has its own orders, fills, stop and target. |
| Underlying | The index on which the options are written: NIFTY, BANKNIFTY, FINNIFTY, MIDCPNIFTY (options on NFO), SENSEX, BANKEX (options on BFO). |
| Spot | The live index value, taken from the index instrument on NSE or BSE (for example `NSE:NIFTY 50`), streamed over the WebSocket. |
| ATM (at the money) | The strike nearest to the spot LTP at the moment of entry, among strikes for the chosen expiry that have both a CE and a PE in the master contract. Ties resolve to the higher strike (FR-STR-05). |
| Strike step | The regular difference between adjacent strikes for an underlying and expiry, derived from the strikes present in the master contract (FR-INS-07). |
| Strike offset | An integer number of strikes added to ATM. +1 means one strike above ATM, -1 one strike below. Both legs always use the same strike. |
| LTP | Last traded price of an instrument. |
| MTM (mark to market) | For a run: realized P&L of closed legs plus unrealized P&L of open legs, valued at each open leg's latest LTP. |
| Realized P&L | P&L locked in by exit fills: for a short leg (entry average minus exit average) times filled quantity; for a long leg (exit average minus entry average) times filled quantity. |
| Unrealized P&L | P&L of the open quantity of a leg valued at its latest LTP. |
| Per-leg SL | A stop loss on one leg, set in points or percent of the leg's average entry price. |
| Per-leg target | A profit target on one leg, set in points or percent of the leg's average entry price. |
| Combined SL | A stop loss on the run's MTM, set in rupees or as a percent of the combined entry premium. |
| Combined target | A profit target on the run's MTM, in the same units as the combined SL. |
| Combined entry premium | (CE average entry price plus PE average entry price) times the leg quantity, fixed when both legs are filled. It is the base for percent-based combined rules. |
| Resting SL order | In LIVE mode, an SL (stop-limit) order placed at Zerodha immediately after a leg's entry fill, with a trigger price and a limit price, so the leg is protected even if the app stops. PAPER simulates the same order. |
| Virtual exit | An exit decided by the app (per-leg target, combined SL, combined target, time exit, manual, kill switch) rather than by a resting broker order. It cancels the leg's resting SL order, then places an exit order. |
| Escalation | The engine's response when a triggered SL order does not fill within a configured time: modify the order to MARKET with market protection, or cancel it and place a MARKET exit with protection. |
| Master contract | The daily instrument list downloaded from `GET /instruments` (gzipped CSV, all exchanges) and stored in the local SQLite database. It is the only source of tradingsymbol, lot size, tick size, expiry, strike and instrument token. |
| Run | One execution of a straddle configuration on one trading day, in one mode. A run has a state machine (Scheduled, Preflight, Entering, Open, Exiting, Closed, and terminal failure states). At most one run per configuration per trading day. |
| LIVE | Mode in which orders go to Zerodha through Kite Connect and real money is at risk. |
| PAPER | Mode in which orders go to the app's own paper broker, which simulates fills from real Kite market data. No order reaches Zerodha. |
| Kill switch | A single global action that exits all open runs, cancels all open orders created by the app and disables all schedules for the rest of the trading day. |
| Freeze quantity | The exchange-defined maximum quantity per single order for a contract. Orders above it must be split. |
| Autoslice | The Kite order parameter `autoslice=true` that makes Kite split an order above freeze limits into up to 10 slices, each with its own order id. |
| Market protection | The Kite parameter `market_protection` for MARKET and SL-M orders: a value greater than 0 and up to 100 sets a custom percentage limit on deviation from the market price; -1 applies automatic protection. Kite converts such orders into limit orders subject to exchange limit price protection. |
| Tag | The Kite order field `tag` (alphanumeric, max 20 chars). The app encodes run, leg and purpose in it for reconciliation (FR-OMS-02). |
| Preflight | The readiness check run at T minus 60 s before a scheduled entry (FR-SCH-04). |
| Grace window | The period after the scheduled time during which a delayed entry may still fire (default 30 s). |
| Journal | The append-only SQLite table of domain events. |
| Session | The Kite API session represented by the daily `access_token`. |

## 6. Scope

### 6.1 P0: MVP (v1.0)

- Settings: API key, API secret (stored in the OS credential store), redirect URL, defaults, theme.
- Kite login in an in-app window with automatic request token capture and a paste-URL fallback; token exchange in Rust; same-day token reuse; session expiry handling.
- Automatic master contract download after every login, atomic import, metadata, gating of trading features.
- WebSocket market data for spot indices and option legs, conflated tick flow, reconnect.
- Straddle configurations: underlying, expiry selector, strike offset, side, lots, product, entry order style, exit rules, schedule.
- Scheduler with weekday selection, preflight at T minus 60 s, grace window, Missed and Skipped outcomes, manual Enter Now.
- Concurrent leg entry with MARKET plus protection or LIMIT plus buffer and timeout, autoslice, tagging, one-leg-failure handling, partial fills.
- Exit rules: per-leg SL (resting broker SL in LIVE), per-leg target, combined SL, combined target, time exit, manual leg exit, manual run exit, kill switch, SL escalation.
- LIVE/PAPER segmented control, default LIVE at every launch, confirmation to switch to LIVE, switching blocked while runs are active.
- Paper broker with the fill model in FR-PAP.
- Order tracking from WebSocket order messages, REST fallback, reconciliation on startup and reconnect.
- P&L per leg and per run, run history.
- App shell, light theme by default, dark theme, all screens in FR-UI, no icons.
- In-app alerts and an activity log.
- SQLite persistence (WAL), event journal, crash recovery with resume or square-off choice.

### 6.2 P1 (v1.1 to v1.x)

- Daily max loss guard across all runs that triggers the kill switch (default disabled).
- OS-native desktop notifications (local only, through the Tauri notification plugin).
- Paper virtual capital and paper margin estimate.
- CSV export of run history and orders.
- Circuit limit clamping of SL limit prices using `GET /quote`.
- Trading holiday calendar import from a user-supplied CSV.
- Per-configuration override of global defaults for buffers, timeouts and slippage.

### 6.3 P2 (later in v1 line or v2)

- Charges estimate per run (Kite provides `POST /charges/orders`; not used in v1).
- Depth-aware partial fills in the paper engine.
- Downloading per-exchange instrument dumps (`GET /instruments/:exchange`) to reduce size.
- Optional sound alerts.
- Optional verification of the checksum included in order update payloads.

### 6.4 Explicitly out of scope for v1 (later candidates)

| Item | Reason |
| --- | --- |
| Other brokers | v1 is Zerodha only; the Broker trait keeps the door open. |
| Re-entry after exit | Adds strategy state complexity; open question Q2. |
| Trailing stop loss | Requires repeated SL modifications (25 modifications per order limit); open question Q3. |
| Move SL to cost after one leg exits | Later strategy feature. |
| Strangles, iron condors and other multi-leg strategies | v1 is straddles only. |
| Backtesting | Needs historical option data and a separate simulator. |
| External notifications (Telegram, email) | No cloud component in v1. |
| Multi-account | Single user, single account (D21). |
| Mobile app | Desktop only. |
| Zerodha sandbox | Not used; PAPER is our own engine (R13). |

## 7. Functional requirements

Each requirement has an ID, a priority, a statement, defaults, validation rules and acceptance criteria (AC). Acceptance criteria are written so that they can be turned directly into automated or manual tests. Where an AC needs Kite, it can be exercised against a recorded fixture or the paper broker unless it says "LIVE".

### 7.1 SET: Settings and credentials

#### FR-SET-01 API key entry (P0)
- Statement: The Settings screen MUST provide a text field for the Kite Connect `api_key`. The value is stored in the SQLite `settings` table.
- Defaults: empty.
- Validation: trimmed; 1 to 64 characters; letters and digits only. Saving an invalid value shows an inline error and does not persist.
- AC1: Entering `abc123xyz` and saving persists it; reopening Settings shows the same value.
- AC2: Entering a value with a space or symbol shows "API key must contain only letters and digits" and nothing is saved.
- AC3: Changing the API key while a session is active logs out the current session (FR-AUTH-09) after a confirmation dialog.

#### FR-SET-02 API secret entry and storage (P0)
- Statement: The Settings screen MUST provide a write-only field for the `api_secret`. On save, the Rust backend stores it in the OS credential store (Windows Credential Manager through the `keyring` crate) under service `RustAlgo` and account `kite_api_secret:<api_key>`. The secret is never written to SQLite, logs, the journal or crash dumps, and is never returned to the frontend.
- Defaults: not set.
- Validation: trimmed; 1 to 128 characters; letters and digits only.
- UI: after saving, the field is replaced by a status line "API secret: set" with a "Replace" button. When not set it reads "API secret: not set". There is no "show" action.
- AC1: After saving, Windows Credential Manager contains a generic credential for `RustAlgo` and SQLite contains no copy of the secret (search the DB file bytes for the secret string: zero matches).
- AC2: No Tauri command returns the secret; the frontend `get_settings` payload contains only `api_secret_set: true|false`.
- AC3: If the credential store is unavailable, saving fails with the message "Could not store the API secret in the Windows Credential Manager" and the app does not fall back to plaintext storage.

#### FR-SET-03 Redirect URL (P0)
- Statement: The redirect URL used to detect the end of the Kite login flow MUST be configurable and MUST match the URL registered for the app on the Kite developer console.
- Defaults: `http://127.0.0.1:47800/kite/callback`.
- Validation: absolute `http` or `https` URL, at most 512 characters, no fragment. Help text: "This must exactly match the redirect URL registered on the Kite developer console."
- AC1: A value of `ftp://x` is rejected with an inline error.
- AC2: The login window detects navigation to any URL whose scheme, host, port and path equal the configured value, regardless of query string.

#### FR-SET-04 Trading defaults (P0)
- Statement: Settings MUST expose the global defaults listed in section 8 (entry order style, market protection, buffers, timeouts, square-off time, stale threshold, grace window, preflight lead, paper fill parameters, safety caps). New straddle configurations are created with these defaults; each configuration stores its own copy at creation.
- Validation: each value is range-checked per section 8; out-of-range input shows the allowed range and is not saved.
- AC1: Changing the default square-off time to 15:10:00 affects new configurations only; existing configurations keep their stored value.

#### FR-SET-05 Underlying mapping table (P0)
- Statement: Settings MUST show the editable underlying mapping seed data: underlying code, option exchange, option `name` value in the instruments dump, tradingsymbol prefix, spot exchange, spot tradingsymbol, optional freeze quantity, enabled flag.
- Defaults (seed rows):

| Underlying | Option exchange | Spot exchange | Spot tradingsymbol | Enabled |
| --- | --- | --- | --- | --- |
| NIFTY | NFO | NSE | NIFTY 50 | yes |
| BANKNIFTY | NFO | NSE | NIFTY BANK | yes |
| FINNIFTY | NFO | NSE | NIFTY FIN SERVICE | yes |
| MIDCPNIFTY | NFO | NSE | NIFTY MID SELECT | yes |
| SENSEX | BFO | BSE | SENSEX | yes |
| BANKEX | BFO | BSE | BANKEX | yes |

  The option `name` value and tradingsymbol prefix default to the underlying code. Freeze quantity defaults to empty (unknown).
- Validation: spot tradingsymbol must resolve to an instrument in today's master contract on the given exchange; otherwise the row shows "Spot instrument not found in master contract" and configurations using it cannot be armed.
- AC1: Editing the BANKNIFTY spot tradingsymbol to a value absent from the DB marks the row invalid after the next master contract load and disarms dependent schedules with an alert.

#### FR-SET-06 Theme preference (P0)
- Statement: The theme is Light by default on first run, switchable to Dark from the top bar (FR-UI-06) and from Settings; the choice is persisted.
- AC1: On a fresh install the app renders in Light. After switching to Dark and restarting, it renders in Dark.

#### FR-SET-07 Safety caps (P0)
- Statement: Settings MUST provide hard safety caps that the engine enforces on every order: maximum lots per leg (default 10, range 1 to 500) and maximum concurrently open runs (default 3, range 1 to 10).
- AC1: A configuration with 12 lots cannot be saved while the cap is 10; the error names the cap.
- AC2: If a scheduled run would exceed the open runs cap, it is marked Skipped with reason "open runs cap reached".

#### FR-SET-08 Data locations (P0)
- Statement: The database, logs and backups MUST live under the per-user app data directory resolved by Tauri (on Windows `%APPDATA%/com.rustalgo.desktop`), shown read-only in Settings with an "Open folder" button.
- AC1: Settings shows the absolute paths of `algo.db`, the logs folder and the backups folder.

#### FR-SET-09 Settings changes during active runs (P0)
- Statement: Global defaults may be edited at any time but never change a run that has already been created; runs snapshot their configuration at creation (FR-STR-09). API key and redirect URL cannot be changed while any run is active (Entering, Open or Exiting).
- AC1: With an open run, the API key field is disabled with the hint "Close all active runs to change credentials".

#### FR-SET-10 Clear credentials (P1)
- Statement: A "Remove credentials" action deletes the API secret and the stored access token from the credential store and clears the API key, after confirmation. Blocked while any run is active.
- AC1: After removal, Credential Manager has no `RustAlgo` entries and the app is in the LoggedOut state with the first-run checklist visible.

### 7.2 AUTH: Broker authentication and session lifecycle

Session states: `NoCredentials`, `LoggedOut`, `LoggingIn`, `Exchanging`, `Validating`, `Active`, `SessionExpired`. The state is shown in the top bar (FR-UI-04).

#### FR-AUTH-01 Login preconditions (P0)
- Statement: The Login action is enabled only when the API key is set, the API secret is set and the redirect URL is valid. Otherwise the state is `NoCredentials` and the top bar shows "Set up credentials" linking to Settings.
- AC1: With the secret not set, the Login button is disabled and its tooltip text reads "API secret not set".

#### FR-AUTH-02 In-app login window (P0)
- Statement: Login opens a separate Tauri webview window (title "Kite login") at `https://kite.zerodha.com/connect/login?v=3&api_key=<API_KEY>`. The user completes Zerodha login and TOTP inside this window. The main window shows "Waiting for Kite login" with a "Cancel" button and a "Paste redirect URL instead" link.
- Defaults: login window timeout 300 s; on timeout the window closes and the state returns to `LoggedOut` with the alert "Login timed out".
- AC1: Clicking Login opens a window whose initial URL contains `v=3` and the configured `api_key`.
- AC2: Closing the login window manually returns the state to `LoggedOut` without an error alert.

#### FR-AUTH-03 Request token capture (P0)
- Statement: The Rust side intercepts every navigation in the login window. When the target URL matches the configured redirect URL (FR-SET-03), the navigation is cancelled, the window is closed, and the query parameters are read. If `status=success` and a non-empty `request_token` is present, the flow continues with FR-AUTH-04. Any other combination results in `LoggedOut` with the alert "Kite login did not succeed" and the received `status` value.
- AC1: A simulated navigation to `<redirect>?action=login&status=success&request_token=abc` triggers the exchange with `request_token=abc` and the login window closes within 500 ms.
- AC2: A navigation to the redirect URL without `request_token` produces the failure alert and no exchange call.

#### FR-AUTH-04 Token exchange in Rust (P0)
- Statement: The backend calls `POST https://api.kite.trade/session/token` with header `X-Kite-Version: 3` and form fields `api_key`, `request_token`, `checksum`, where `checksum` is the lowercase hex SHA-256 of the string `api_key + request_token + api_secret` ([Kite user](https://kite.trade/docs/connect/v3/user/)). The secret is read from the credential store only for this computation and dropped immediately after.
- Validation: the request token is exchanged at most once; the request token lifetime is only a few minutes ([Kite user](https://kite.trade/docs/connect/v3/user/)), so the exchange starts immediately.
- AC1: Unit test: for api_key `k`, request_token `r`, secret `s`, the checksum equals SHA-256 hex of `krs`.
- AC2: On success the response `access_token`, `user_id`, `user_name`, `exchanges`, `products`, `order_types` and `login_time` are captured; the access token is written to the credential store (account `kite_access_token:<api_key>`) together with the IST login date; only the non-secret profile fields go to SQLite.
- AC3: On an error response, the state becomes `LoggedOut` and the alert shows the Kite `error_type` and `message`.

#### FR-AUTH-05 Paste URL fallback (P0)
- Statement: The user can paste the full redirected URL (copied from any browser) into a dialog. The backend parses it, applies the same checks as FR-AUTH-03 and continues with FR-AUTH-04.
- Validation: the pasted URL must start with the configured redirect URL; otherwise "This URL does not match your configured redirect URL".
- AC1: Pasting `<redirect>?status=success&request_token=xyz` completes login exactly as the in-app capture does.

#### FR-AUTH-06 Post-login validation and segment check (P0)
- Statement: After a successful exchange the app calls `GET /user/profile`, stores the profile, and checks that `NFO` is in `exchanges` (and `BFO` if any enabled configuration uses SENSEX or BANKEX). Missing segments produce a persistent warning and disarm the affected schedules.
- AC1: A profile fixture without `BFO` disarms a SENSEX configuration with the reason "BFO not enabled on the account".

#### FR-AUTH-07 Token expiry and same-day reuse (P0)
- Statement: The access token is considered valid until 06:00:00 IST on the day after the login date ([Kite user](https://kite.trade/docs/connect/v3/user/): it expires at 6 AM the next day unless invalidated earlier by logout or master logout). On app start, if a stored token exists and is not past that time, the app calls `GET /user/profile` with it; success moves to `Active` without a new login, failure (TokenException or HTTP 403) moves to `LoggedOut` and deletes the stored token.
- AC1: Restarting the app at 11:00 on the login day with a valid token reaches `Active` without opening the login window.
- AC2: Starting the app at 06:05 the next day does not call the API with the old token; the state is `LoggedOut` and the token is removed from the credential store.
- AC3: While running, the app schedules a timer event at 06:00:00 IST that transitions `Active` to `LoggedOut` if the app is still open.

#### FR-AUTH-08 Session expiry during the day (P0)
- Statement: Any REST response with HTTP 403 or `error_type` `TokenException`, or a WebSocket close attributed to authentication, moves the session to `SessionExpired`. In this state: scheduled entries pause (they will be Missed if the grace window passes), Enter Now is disabled, no new orders are sent, a blocking red banner reads "Kite session expired. Log in again. Open positions are shown with degraded protection: resting SL orders at Zerodha still protect your legs; targets, combined rules and time exit cannot act until you log in." Open runs stay visible with a "Protection degraded" badge.
- AC1: A 403 on any call during an open run produces the banner within 1 s and the run card shows "Protection degraded".
- AC2: After re-login, the engine reconciles orders and positions (FR-OMS-08) before re-enabling virtual exits.
- AC3: In PAPER mode a session expiry also stops market data; paper runs show "Market data unavailable" and no paper fills occur until the session is restored.

#### FR-AUTH-09 Logout (P0)
- Statement: A Logout action calls `DELETE /session/token` ([Kite user](https://kite.trade/docs/connect/v3/user/)), deletes the stored access token and moves to `LoggedOut`. Logout is blocked while any LIVE run is Entering, Open or Exiting; the dialog explains why.
- AC1: Logout with no active runs invalidates the token and a subsequent `GET /user/profile` with it returns 403 (LIVE test).

#### FR-AUTH-10 Request signing (P0)
- Statement: Every Kite REST request carries `X-Kite-Version: 3`; authenticated requests carry `Authorization: token <api_key>:<access_token>`. GET and DELETE parameters go in the query string; POST and PUT bodies are form-encoded, except the margin calculation endpoints, which take a JSON body with `Content-Type: application/json` ([Kite margins](https://kite.trade/docs/connect/v3/margins/)).
- AC1: A captured request for `POST /orders/regular` has both headers and a form-encoded body; a captured `POST /margins/basket` has a JSON array body.

#### FR-AUTH-11 Secret handling in memory (P0)
- Statement: The API secret and access token MUST be held in memory in a type that redacts itself in `Debug` and `Display` output and is zeroed on drop. Log lines containing request URLs or headers MUST redact the access token.
- AC1: Forcing a debug log of the HTTP client configuration prints `token <api_key>:***`.

#### FR-AUTH-12 Desktop secret guidance notice (P0)
- Statement: The [Kite Connect introduction](https://kite.trade/docs/connect/v3/) advises that for desktop applications the `api_secret` should not be embedded in the app and that a remote backend should perform the handshake. RustAlgo is a personal tool where the owner enters their own secret, which is kept only in the OS credential store on their machine (D4, D21). Settings MUST show a one-line notice: "Your API secret is stored only in Windows Credential Manager on this computer. Do not share this machine account."
- AC1: The notice is visible next to the API secret field.

### 7.3 INS: Master contract download and use

#### FR-INS-01 Automatic download after login (P0)
- Statement: Immediately after every successful login (FR-AUTH-04), and after token reuse on restart (FR-AUTH-07) when today's master contract is missing, the app downloads `GET /instruments` (full dump, all exchanges, gzipped CSV per [Kite market-quotes](https://kite.trade/docs/connect/v3/market-quotes/)). The top bar shows "Master contract: downloading" with progress in rows parsed.
- Definition of "today's master contract": a load with status `success` that finished on the current IST date at or after the freshness cutoff (default 08:30:00 IST; [Kite market-quotes](https://kite.trade/docs/connect/v3/market-quotes/) recommends fetching once a day at around 08:30).
- Early login rule: if the login happens before the cutoff, the download still runs immediately (so the user can browse contracts), but trading stays disabled and a timer event at cutoff plus 5 minutes (08:35:00 by default) triggers an automatic re-download.
- AC1: Logging in at 09:00 with no load today starts the download within 1 s of the `Active` state.
- AC2: Logging in at 08:10 loads data, shows "Master contract: stale (before 08:30)", keeps trading disabled, and at 08:35:00 a new download starts automatically.

#### FR-INS-02 Parsing off the async runtime (P0)
- Statement: Decompression and CSV parsing MUST run on a blocking thread (`spawn_blocking` or a dedicated thread), never on a tokio worker. Columns: `instrument_token, exchange_token, tradingsymbol, name, last_price, expiry, strike, tick_size, lot_size, instrument_type, segment, exchange` ([Kite market-quotes](https://kite.trade/docs/connect/v3/market-quotes/)). The parser locates columns by header name, not position, and trims whitespace in header names.
- Validation per row: `exchange` and `tradingsymbol` non-empty; `tick_size` greater than 0; `lot_size` at least 1; `strike` and `expiry` parsed when present. Rows failing validation are counted and skipped, not fatal.
- AC1: A fixture with columns in a shuffled order imports correctly.
- AC2: During import of a 200,000-row fixture the UI keeps receiving tick updates without visible stalls (no UI frame gap above 100 ms attributable to the backend).

#### FR-INS-03 Staging and atomic swap (P0)
- Statement: Parsed rows are inserted into `instruments_staging` inside one transaction, then, in a single transaction, `instruments` is replaced by the staging contents (for example delete plus insert-select, or table rename). Readers never see a partially loaded table.
- Sanity checks before swap: total rows at least 50,000; at least one `CE` and one `PE` with expiry on or after today for every enabled underlying; every enabled underlying's spot instrument present. Failing any check marks the load `failed` with the reason and leaves the previous `instruments` table untouched.
- AC1: Killing the process during the staging insert leaves `instruments` identical to before.
- AC2: A fixture with no NIFTY options fails with reason "No NIFTY options with expiry on or after today" and the previous data remain.

#### FR-INS-04 Load metadata (P0)
- Statement: Every load attempt writes a row to `instrument_loads`: id, trigger (login, restart, scheduled re-download, manual), started_at, finished_at, http_status, bytes_downloaded, row_count, rows_skipped, status (`running`, `success`, `failed`), error text.
- AC1: Settings and the top bar tooltip show the last successful load time and row count.

#### FR-INS-05 Trading gate (P0)
- Statement: Scheduled entries, Enter Now and arming of schedules are disabled until today's master contract is loaded with status `success`. A failed download keeps the previous data for browsing but trading stays disabled. Retries: automatic at 5 s, 15 s and 45 s after a failure, then manual "Retry download" only.
- Note: exits are never gated by the master contract: an open run can always be exited using its stored leg contract details.
- AC1: With yesterday's data only, the Enter Now button is disabled with the hint "Today's master contract is not loaded".
- AC2: After three failed automatic retries, the alert "Master contract download failed 4 times" is raised at Critical severity and a Retry button is shown.

#### FR-INS-06 Single source of contract data (P0)
- Statement: Every order parameter derived from a contract (tradingsymbol, exchange, lot_size, tick_size, instrument_token, expiry, strike) MUST come from the `instruments` table at the time the run resolves its legs; the resolved values are copied into the run's leg records. No contract data is hardcoded anywhere in the code base.
- Key: `exchange` plus `tradingsymbol` is the unique key; `instrument_token` is not unique over time because exchanges may reuse tokens after expiry ([Kite market-quotes](https://kite.trade/docs/connect/v3/market-quotes/)).
- AC1: A code search for literal lot sizes or tradingsymbol patterns in the order path finds none (review checklist item).
- AC2: Changing a lot size in a fixture dump changes the quantity sent for a 2-lot run accordingly.

#### FR-INS-07 Option chain queries (P0)
- Statement: The INS module MUST provide: list of expiries (sorted ascending, on or after today) for an underlying; list of strikes for an underlying and expiry that have both CE and PE; derived strike step; lookup of the CE and PE contract for (underlying, expiry, strike).
- Option contract selection: rows where `exchange` equals the mapping's option exchange, `instrument_type` is `CE` or `PE`, and `name` equals the mapping's option name. If no rows match by `name`, fall back to rows whose `tradingsymbol` starts with the mapping's tradingsymbol prefix followed by a digit (the docs' sample row shows an empty `name` for an option, so the fallback is required).
- Strike step: the most frequent difference between consecutive strikes within 15 strikes of the median strike; ties resolve to the smaller difference.
- AC1: For a fixture with NIFTY strikes every 50 near the money and every 100 far away, the derived step is 50.
- AC2: A strike that has a CE but no PE is excluded from the strike list.

#### FR-INS-08 Expiry selector resolution (P0)
- Statement: Given the sorted list of expiries on or after today for the underlying: `nearest` is the first; `next` is the second; `monthly` is the latest expiry date in the calendar month of the nearest expiry. The app never assumes that a weekly expiry exists for an index.
- Validation: if `next` is selected and only one expiry exists, the run fails preflight with "No next expiry available".
- AC1: Expiries [2026-12-15, 2026-12-22, 2026-12-29, 2027-01-05] give nearest 2026-12-15, next 2026-12-22, monthly 2026-12-29.
- AC2: Expiries [2026-12-29, 2027-01-26] give nearest 2026-12-29, next 2027-01-26, monthly 2026-12-29.

#### FR-INS-09 Contract browser (P1)
- Statement: A read-only screen lets the user search instruments by exchange and tradingsymbol prefix and view the option chain (expiries, strikes, lot size, tick size) for an underlying.
- AC1: Typing `NIFTY` with exchange NFO lists matching options within 200 ms on the reference machine.

#### FR-INS-10 Manual re-download (P0)
- Statement: Settings and the master contract status popover offer "Download now". It is allowed while runs are open (existing legs keep their copied contract data), but the swap is deferred while the engine is resolving a run's legs (Preflight or Entering).
- AC1: Triggering a download while a run is Open completes and does not change the open run's leg data.

### 7.4 MD: Market data

#### FR-MD-01 WebSocket connection (P0)
- Statement: When the session becomes `Active`, the app connects one WebSocket to `wss://ws.kite.trade?api_key=<key>&access_token=<token>` ([Kite websocket](https://kite.trade/docs/connect/v3/websocket/)). One connection is sufficient for v1 (limits: 3000 instruments per connection, 3 connections per API key).
- AC1: The top bar shows "Data: connected" within 3 s of `Active` on a normal network.

#### FR-MD-02 Subscriptions (P0)
- Statement: The app subscribes with `{"a":"subscribe","v":[tokens]}` and sets modes with `{"a":"mode","v":[mode,[tokens]]}`. Subscriptions:
  - spot index of every underlying used by an armed configuration, in `full` mode (index packets then include the exchange timestamp);
  - at preflight (T minus 60 s), the CE and PE of the 5 strikes centred on the current ATM for the resolved expiry, in `full` mode (depth for paper fills and LIMIT pricing);
  - the two legs of every non-terminal run, in `full` mode.
  Unsubscribe instruments that are no longer needed 60 s after the run or preflight that needed them ends.
- AC1: Arming a NIFTY configuration subscribes the token of `NSE:NIFTY 50` resolved from the DB.
- AC2: The subscription set never exceeds 3000 tokens; attempting more raises an Error alert and refuses the new subscription.

#### FR-MD-03 Binary parsing (P0)
- Statement: Binary frames are parsed per [Kite websocket](https://kite.trade/docs/connect/v3/websocket/): 2-byte packet count, then for each packet a 2-byte length followed by the packet. Packets are dispatched by length: 8 (ltp), 28 (index quote), 32 (index full), 44 (quote), 184 (full). Prices are integers in paise for these segments (divide by 100 only for display). Unknown lengths are logged once per length and skipped. 1-byte frames are heartbeats and update the "last data" timestamp only.
- AC1: Fixture frames for each packet length decode to the expected fields, including the 5 bid and 5 offer depth levels of a full packet (each entry: quantity int32, price int32, orders int16, 2 bytes padding).

#### FR-MD-04 Text messages (P0)
- Statement: Text frames are JSON with `type` and `data`. `order` messages carry the order postback payload and are forwarded as `OrderUpdate` events (FR-OMS-03); `error` messages raise an Error alert with the string; `message` messages show as Info alerts.
- AC1: A fixture `{"type":"order","data":{...}}` produces exactly one `OrderUpdate` event.

#### FR-MD-05 Conflated tick flow (P0)
- Statement: Market data reaches the engine through a conflating store: the latest value per instrument token replaces the previous unconsumed value; the engine is notified that "token X has a new value". There is no unbounded queue of ticks. Order updates, timer events and user commands use separate lossless channels and are never dropped or conflated.
- AC1: Injecting 10,000 ticks for one token while the engine is paused results in the engine processing at most one pending value for that token after resume, and it is the latest.
- AC2: Injecting 1,000 order updates while the engine is paused results in all 1,000 being processed in order.

#### FR-MD-06 Freshness tracking (P0)
- Statement: For each instrument the app stores the local receive time of the last tick (monotonic clock) and, when available, the exchange timestamp. "Fresh" means received within the freshness threshold: spot threshold 5 s for preflight and entry, leg threshold 10 s (stale threshold) for exit decisions.
- AC1: An instrument with no tick for 11 s is shown with a "Stale" badge on the run card.

#### FR-MD-07 Reconnect (P0)
- Statement: On disconnect the app reconnects with backoff 1 s, 2 s, 4 s, 8 s, 16 s, then every 30 s, resubscribes the full subscription set with modes, and emits `MarketDataReconnected`. After any reconnect the app fetches `GET /orders` to catch up on order updates missed while disconnected (FR-OMS-07). A disconnect caused by an invalid token goes to FR-AUTH-08 instead of retrying forever: after 3 consecutive handshake failures the app validates the session with `GET /user/profile`.
- AC1: Dropping the connection during an open run shows "Data: reconnecting" and, after reconnection, prices resume and an order reconciliation runs.

#### FR-MD-08 REST quote refresh for stale prices (P0)
- Statement: When an exit decision needs the price of a leg that is stale (FR-MD-06), the engine requests a refresh; the MD module batches all stale instruments into one `GET /quote/ltp` call (up to 1000 instruments, quote rate limit 1 request per second) and injects the result as `QuoteRefreshed` events. No more than one quote request per second is made across the whole app.
- AC1: Two runs with stale legs in the same second produce a single `GET /quote/ltp` request with all stale keys.

#### FR-MD-09 Clock drift detection (P0)
- Statement: The app compares the local system clock (converted to IST) with the exchange timestamp in full-mode packets of the spot indices, using the median of the last 20 samples. A drift above 2 s raises a Warning alert "System clock differs from exchange time by N s" and a top bar badge. The exchange timestamp field is an int32; the app interprets it as Unix epoch seconds (to be confirmed against live packets during M3).
- AC1: Fixture packets 3 s ahead of the injected clock raise the drift warning.

### 7.5 STR: Straddle configuration

#### FR-STR-01 Manage configurations (P0)
- Statement: The user can create, edit, duplicate, enable or disable, and delete straddle configurations. Each has a unique name (1 to 40 characters: letters, digits, spaces, hyphens and underscores). Deleting a configuration with a non-terminal run today is blocked; deleting otherwise is a soft delete (history keeps the reference).
- AC1: Creating two configurations named "NIFTY 0920" fails on the second with "Name already in use".
- AC2: Duplicating creates "NIFTY 0920 copy" with all fields copied and the schedule disarmed.

#### FR-STR-02 Underlying (P0)
- Statement: The underlying is chosen from enabled rows of the mapping table (FR-SET-05): NIFTY, BANKNIFTY, FINNIFTY, MIDCPNIFTY, SENSEX, BANKEX.
- Default: NIFTY.
- AC1: Disabling BANKEX in the mapping table removes it from the selector for new configurations and shows existing BANKEX configurations as invalid.

#### FR-STR-03 Expiry selector (P0)
- Statement: `nearest`, `next` or `monthly`, resolved per FR-INS-08 at the time the run resolves legs. A checkbox "Skip if the selected expiry is today" (default off) makes the run use the following expiry instead of a same-day expiry.
- Default: `nearest`.
- AC1: With "Skip if today" on and the nearest expiry equal to today, `nearest` resolves to the second expiry.

#### FR-STR-04 Side (P0)
- Statement: `SELL` (short straddle) or `BUY` (long straddle). Both legs use the same side.
- Default: `SELL`.
- AC1: A BUY configuration sends `transaction_type=BUY` for both entry orders and SELL for their exits.

#### FR-STR-05 Strike selection (P0)
- Statement: Strike = ATM plus offset. ATM is the strike in the strike list (FR-INS-07: strikes with both CE and PE for the resolved expiry) with the minimum absolute difference to the spot LTP at the moment of resolution. If two strikes are equally distant (spot exactly midway), the higher strike is chosen. The offset moves N positions up (positive) or down (negative) in that sorted strike list.
- Default offset: 0. Range: -10 to +10.
- Validation: if the offset moves outside the strike list, resolution fails with "Strike offset out of range".
- AC1: Strikes [24900, 24950, 25000, 25050], spot 24987.35: ATM 25000. Spot 24975.00: ATM 25000 (tie, higher wins). Offset -1 from 25000: 24950.

#### FR-STR-06 Quantity (P0)
- Statement: The user enters lots (integer). Order quantity per leg = lots times `lot_size` from the DB at resolution time. The UI shows the resulting quantity using today's lot size as a preview.
- Default: 1 lot. Range: 1 to the safety cap (FR-SET-07).
- AC1: 3 lots with a DB lot size of 65 sends quantity 195 per leg.

#### FR-STR-07 Product (P0)
- Statement: `MIS` (intraday, default) or `NRML`. A run in either product is managed intraday by the app: the time exit applies to both (open question Q7 covers carrying NRML overnight).
- Default: `MIS`.
- AC1: The product chosen is sent unchanged on entry, SL and exit orders of the run.

#### FR-STR-08 Entry and exit parameters per configuration (P0)
- Statement: Each configuration stores: entry order style (MARKET with protection, or LIMIT with buffer and timeout), exit order style, per-leg SL (off, points, percent), per-leg target (off, points, percent), combined SL (off, rupees, percent), combined target (off, rupees, percent), square-off time and one-leg-failure policy. Defaults come from section 8.
- Validation:
  - Per-leg SL points: 0.05 to 10,000.00; percent: 1 to 500 for SELL, 1 to 95 for BUY.
  - Per-leg target points: 0.05 to 10,000.00; percent: 1 to 95 for SELL (a short leg cannot gain more than 100 percent), 1 to 1,000 for BUY.
  - Combined SL rupees: 1 to 1,00,00,000; percent: 1 to 500.
  - Combined target rupees: 1 to 1,00,00,000; percent: 1 to 100 for SELL, 1 to 1,000 for BUY.
  - Square-off time between 09:16:00 and 15:25:00 and at least 120 s after the entry time.
- AC1: A SELL configuration with per-leg target 120 percent cannot be saved; the error names the allowed range.

#### FR-STR-09 Run snapshot (P0)
- Statement: When a run is created, the full configuration is copied into the run as an immutable JSON snapshot with a schema version. Later edits to the configuration never change existing runs.
- AC1: Editing the per-leg SL of a configuration while its run is Open does not change the open run's SL trigger or resting order.

#### FR-STR-10 Live resolution preview (P0)
- Statement: The configuration editor shows a live preview when the session is Active and today's master contract is loaded: spot LTP, resolved expiry, ATM strike, offset strike, CE and PE tradingsymbols, lot size, quantity, current CE and PE LTP and the indicative combined premium. The preview updates at most 2 times per second.
- AC1: With spot moving across a strike midpoint, the preview switches strike and tradingsymbols within 1 s.

### 7.6 SCH: Scheduling and automatic entry

Run states: `Preflight`, `Entering`, `Open`, `Exiting`, `Closed` (normal end), and terminal non-trading or failure outcomes `Missed`, `Skipped`, `Failed`, `Cancelled`. "Active" in this document means Preflight, Entering, Open or Exiting.

#### FR-SCH-01 Schedule definition (P0)
- Statement: Each configuration has a schedule: entry time `HH:MM:SS` IST, weekdays (Mon to Fri selectable, plus Sat and Sun for special exchange sessions), and an `armed` flag. Only armed schedules fire. A configuration can also be entered manually (FR-SCH-08).
- Defaults: entry time 09:20:00; weekdays Mon to Fri; armed off for a new configuration.
- Validation: entry time between 09:15:00 and 15:15:00 and at least 120 s before the square-off time.
- AC1: Arming requires the session to be Active and today's master contract to be loaded; otherwise the toggle shows why it cannot be armed.

#### FR-SCH-02 Scheduler actor and timer events (P0)
- Statement: A scheduler actor emits timer events into the engine's lossless channel: `PreflightDue(config)` at T minus preflight lead, `EntryDue(config)` at T, `GraceExpired(config)` at T plus grace window, `SquareOffDue(run)` at the run's square-off time, `SessionExpiryDue` at 06:00:00, and `InstrumentRefreshDue` at the freshness cutoff plus 5 minutes. Times are computed in Asia/Kolkata regardless of the OS timezone. The scheduler re-plans all timers when the day changes, when a schedule changes, after the machine resumes from sleep, and when the wall clock jumps by more than 2 s.
- No polling loop makes trading decisions; the engine reacts only to events.
- AC1: With the OS timezone set to UTC, a 09:20:00 schedule fires at 09:20:00 IST (03:50:00 UTC).
- AC2: After a simulated sleep from 09:10 to 09:20:10, the scheduler emits the overdue events immediately on resume and the entry fires within the grace window instead of being silently skipped.

#### FR-SCH-03 Run creation (P0)
- Statement: At `PreflightDue`, the engine creates a run with state `Preflight`, recording the current global mode (LIVE or PAPER), the configuration snapshot, the trading date and the scheduled time. At most one run per configuration per trading day is allowed; a second trigger the same day is ignored and logged. Until the run is created, the dashboard shows the schedule as "Upcoming" without a run record.
- AC1: Two `PreflightDue` events for the same configuration on the same day create exactly one run.

#### FR-SCH-04 Preflight checks (P0)
- Statement: The run is ready to enter when all checks pass:
  1. Session `Active`.
  2. Today's master contract loaded (FR-INS-05).
  3. WebSocket connected.
  4. Spot tick fresh: last spot tick received under 5 s ago.
  5. Market open: weekday enabled for the schedule, date not in the holiday table, and time within 09:15:00 to 15:30:00.
  6. LIVE only, funds check: `GET /user/margins/equity` gives available funds (`net`); `POST /margins/basket?consider_positions=true` with both legs (using the current ATM contracts) gives the required margin (`final.total`). The check passes when `net` is at least the required margin times (1 plus headroom). If the basket call fails, the app falls back to: SELL straddle, check fails with "Margin estimate unavailable"; BUY straddle, required = (CE LTP plus PE LTP) times quantity.
  7. Open runs cap not exceeded (FR-SET-07).
  8. Kill switch not engaged today.
  Checks are re-evaluated on every relevant event (session change, WebSocket state change, spot tick, master contract loaded, margins response) until entry. The funds check is requested once at T minus 60 s and once more at T minus 10 s. The preflight panel shows each check as Pass, Fail or Pending with a reason.
- Defaults: preflight lead 60 s; funds headroom 10 percent; funds check enabled (disabling it in Settings shows a permanent warning).
- AC1: With the WebSocket down at T minus 60 s and up at T minus 20 s, the run enters at T.
- AC2: In LIVE with `net` 1,00,000 and basket `final.total` 95,000, the funds check fails (95,000 times 1.10 = 1,04,500) and the panel shows both numbers.
- AC3: In PAPER the funds check is skipped (or uses virtual capital when FR-PAP-09 is enabled).

#### FR-SCH-05 Firing at T and the grace window (P0)
- Statement: At `EntryDue`, if all checks pass, the run moves to `Entering` (FR-ENT). If not, the run waits; the first event after T that makes all checks pass triggers entry, provided the current time is within the grace window. At `GraceExpired`, a run still in `Preflight` is marked `Missed` with the list of failing checks; no order is sent.
- Default grace window: 30 s. Range 0 to 120 s.
- AC1: With the spot tick stale until T plus 12 s, entry happens at about T plus 12 s and the journal records an entry delay of about 12,000 ms.
- AC2: With the session expired from T minus 30 s to T plus 45 s, the run is `Missed` at T plus 30 s.

#### FR-SCH-06 App not running at the scheduled time (P0)
- Statement: When the app starts (or logs in) after T plus grace for a schedule that was armed for today, a run row is written with state `Missed` and reason "App was not ready at the scheduled time", so the history is complete. If the app becomes ready between T and T plus grace, the entry fires.
- AC1: Starting the app at 09:40 with a 09:20:00 armed schedule shows a Missed run for today in history and places no orders.

#### FR-SCH-07 Skipped runs (P0)
- Statement: A run is `Skipped` (not Missed) when the day itself is not eligible: date in the holiday table, kill switch engaged today, configuration disabled or invalid, open runs cap reached, or required exchange not enabled on the account. Skipped runs never place orders.
- AC1: Adding today to the holiday table before 09:19 results in a Skipped run with reason "Trading holiday".

#### FR-SCH-08 Manual Enter Now (P0)
- Statement: Each configuration has an "Enter now" action. It creates a run (if none exists today for the configuration) in the current global mode, runs preflight immediately (no 60 s lead), and enters as soon as all checks pass, or fails after 10 s with the failing checks listed (run state `Failed`). In LIVE it requires a confirmation dialog showing mode, underlying, side, lots, quantity and the preview contracts.
- AC1: Enter now on a configuration that already has a run today is disabled with "Already ran today (one run per configuration per day)".

#### FR-SCH-09 Holiday table (P0)
- Statement: Settings contains a user-editable list of trading holidays (date and description). The app ships with an empty list and does not fetch a holiday calendar from Kite (the local API docs describe none). The absence of spot ticks also makes preflight fail on unlisted holidays.
- AC1: An unlisted holiday results in a Missed run with failing check "Spot tick fresh", and no order.

#### FR-SCH-10 Schedule overview (P0)
- Statement: The dashboard shows "Today" with every armed configuration, its entry time, the mode that would apply now, a countdown and the current preflight status. When the global mode is LIVE the panel states "Schedules will enter in LIVE" in the LIVE warning color.
- AC1: Arming a 09:20:00 schedule at 09:00:00 shows a countdown of 00:20:00 that updates every second.

### 7.7 ENT: Entry execution

#### FR-ENT-01 Leg resolution at entry (P0)
- Statement: At the moment of entry the engine takes the latest fresh spot LTP, resolves expiry (FR-INS-08), ATM and offset strike (FR-STR-05), the CE and PE contracts (FR-INS-07) and quantity (FR-STR-06), and stores them in two leg records (exchange, tradingsymbol, instrument_token, lot_size, tick_size, expiry, strike, side, quantity) together with the spot value used.
- AC1: The journal event `LegsResolved` contains the spot LTP, strike, both tradingsymbols and quantity.

#### FR-ENT-02 Concurrent placement (P0)
- Statement: The engine emits two `PlaceOrder` commands in the same event-handling step; the order executor sends both HTTP requests concurrently. The order rate limiter reserves capacity for both together, so one leg is never sent while the other waits for a token.
- AC1: The two `POST /orders/regular` requests start within 50 ms of each other in 95 percent of test runs.

#### FR-ENT-03 MARKET entry with market protection (P0)
- Statement: Default entry order: `POST /orders/regular` with `exchange`, `tradingsymbol` (from the DB), `transaction_type` per side, `order_type=MARKET`, `quantity`, `product`, `validity=DAY`, `market_protection` (default -1, automatic), `autoslice=true`, `tag` (FR-OMS-02).
- Validation: `market_protection` is -1 or a value greater than 0 and at most 100 ([Kite orders](https://kite.trade/docs/connect/v3/orders/)).
- AC1: A captured entry request contains exactly these fields.

#### FR-ENT-04 LIMIT entry with buffer and timeout (P0)
- Statement: Alternative entry style: `order_type=LIMIT`, price = leg LTP minus buffer for SELL, plus buffer for BUY, rounded to the leg tick size (SELL rounds down, BUY rounds up), floor of one tick. If the leg is not fully filled within the timeout, the engine applies the timeout action: `chase` (default: modify the order to `order_type=MARKET` with market protection; [Kite orders](https://kite.trade/docs/connect/v3/orders/) shows `order_type` and `market_protection` as modifiable) or `cancel` (cancel the remainder and apply the one-leg-failure policy FR-ENT-08 if a leg ends unfilled).
- Defaults: buffer 1.0 percent of LTP with a minimum of 2 ticks; timeout 10 s (range 2 to 120 s); timeout action chase.
- AC1: SELL leg LTP 120.00, buffer 1 percent, tick 0.05: limit 118.80.
- AC2: With no fill after 10 s, a `PUT /orders/regular/<id>` with `order_type=MARKET` and `market_protection=-1` is sent.

#### FR-ENT-05 Autoslice handling (P0)
- Statement: Orders are sent with `autoslice=true`. [Kite orders](https://kite.trade/docs/connect/v3/orders/) describes the response in prose as `data` being an array with one entry per slice, while its example shows `data.order_id` plus a `children` array. The parser MUST accept both shapes. Every successful slice order id is recorded against the leg immediately. A slice entry with an `error` object (`code`, `error_type`, `message`, `data`) is recorded as a failed slice and raises a Warning. Because error entries do not state their quantity, the leg's expected quantity is corrected from the order book (`GET /orders`) right after a response containing errors.
- Large orders: Kite generates at most 10 slices per autoslice order. If the mapping table has a freeze quantity for the underlying and the leg quantity exceeds 10 times the freeze quantity, the app splits the leg into ceil(quantity / (10 times freeze quantity)) parent orders sent back to back. Without a freeze quantity, one order is sent and any error is handled as a leg failure.
- AC1: A fixture response with two successful children and one MarginException child produces a leg with the known order ids, a Warning alert naming the slice error and an order book reconciliation.
- AC2: A fixture response in array form is parsed to the same internal result as the object form.

#### FR-ENT-06 Leg fill accounting (P0)
- Statement: A leg is filled when the sum of `filled_quantity` across all its entry orders (all slices) equals its expected quantity. The leg's average entry price is the quantity-weighted average of `average_price` across those orders, kept in paise with half-up rounding to the nearest paisa. A leg whose entry orders are all terminal with some filled quantity is partially filled: its quantity becomes the filled quantity.
- AC1: Slices filled 1,800 at 120.00 and 600 at 121.00 give an average entry of 120.25 for 2,400.

#### FR-ENT-07 Entry completion (P0)
- Statement: When both legs are filled (or partially filled with quantity greater than zero), the run moves to `Open`, the combined entry premium is fixed (CE average times CE quantity plus PE average times PE quantity), protective SL orders are placed (FR-EXIT-03) and exit rules start (FR-EXIT-01). Each leg's SL is placed as soon as that leg is filled, without waiting for the other leg.
- AC1: The journal shows `RunOpened` with both averages and the combined premium.

#### FR-ENT-08 One leg fails (P0)
- Statement: If one leg ends with zero filled quantity (REJECTED, CANCELLED or placement error) while the other leg has a fill, the one-leg-failure policy applies:
  - `exit_filled_leg` (default): exit the filled leg at once with the exit order style and mark the run `Failed` with reason "Leg <CE|PE> rejected: <status_message>".
  - `keep_single_leg`: keep the filled leg open under its own per-leg rules and the combined rules (computed on that leg alone); the run continues as `Open` with a warning badge.
  If both legs fail, the run is `Failed` and no orders remain.
- AC1: Fixture: PE rejected with an insufficient funds message, CE filled. With the default policy the CE leg is bought back within 1 s and the run is Failed with a Critical alert naming the reason.

#### FR-ENT-09 Ambiguous placement outcome (P0)
- Statement: If an order placement request times out (HTTP timeout 5 s) or fails with a network error or HTTP 5xx, the outcome is unknown. The app MUST NOT blindly resend. It calls `GET /orders`, searches for the order by tag (and the `tags` array), and adopts it if found. If not found, it checks again after 1 s; if still absent, it resends once with the same tag. Each check is journaled.
- AC1: Fixture: placement times out but the order exists in `GET /orders`; no second placement is sent and the leg tracks the found order id.

#### FR-ENT-10 Entry rejection reasons (P0)
- Statement: Placement errors are mapped by `error_type` ([Kite exceptions](https://kite.trade/docs/connect/v3/exceptions/)): `MarginException` (insufficient funds), `InputException` (bad parameters), `OrderException` (placement failure), `NetworkException` (OMS unreachable), `TokenException` (session, FR-AUTH-08), HTTP 429 (rate limit). The alert shows the Kite `message` verbatim plus a plain-language hint.
- AC1: A 429 response on entry pauses the order queue for 1 s and resends once, only after the FR-ENT-09 check confirms the order does not exist.

#### FR-ENT-11 Entry slippage record (P0)
- Statement: For each leg the app records the leg LTP at decision time and the average fill price; slippage = fill minus decision LTP, signed so that positive means adverse.
- AC1: SELL leg decided at LTP 120.00 and filled at 119.60 shows slippage 0.40 adverse.

#### FR-ENT-12 Entry cut-off (P0)
- Statement: No new entry order is sent after 15:15:00 or after the run's square-off time minus 60 s, whichever is earlier, even for Enter now.
- AC1: Enter now at 15:16 is refused with "Entry window closed".

### 7.8 EXIT: Exit rules and execution

#### FR-EXIT-01 Event-driven rule evaluation (P0)
- Statement: Exit rules are evaluated by the engine on every event relevant to a run: a new tick for either leg, a quote refresh, an order update for any of the run's orders, a timer event (square-off) and user commands. Each evaluation uses the engine's current snapshot of prices and fills. Decisions and their inputs are journaled as `ExitTriggered` with rule, threshold, observed value and price timestamps.
- AC1: Replaying a recorded event stream twice produces identical `ExitTriggered` events (determinism).

#### FR-EXIT-02 Per-leg SL thresholds (P0)
- Statement: For a leg with average entry price E:
  - SELL leg (short): trigger = E plus P (points) or E times (1 plus p/100) (percent).
  - BUY leg (long): trigger = E minus P or E times (1 minus p/100).
  The trigger is rounded to the leg tick size: nearest tick, exact halves toward E. For a BUY leg the trigger must be at least one tick; otherwise the SL is disabled for that leg with a Warning.
- AC1: SELL E 120.00, 30 percent: trigger 156.00. BUY E 120.00, 40 percent: trigger 72.00.

#### FR-EXIT-03 Resting broker SL order in LIVE (P0)
- Statement: In LIVE, immediately after a leg is filled, the app places an `SL` order for the full filled quantity: opposite transaction type, `order_type=SL`, `trigger_price` per FR-EXIT-02, `price` (limit) = trigger plus buffer for a short leg's BUY stop (rounded up to tick), or trigger minus buffer for a long leg's SELL stop (rounded down to tick, minimum one tick), same product, `validity=DAY`, `autoslice=true`, tag with purpose S. SL-M is not used for options.
- Defaults: SL limit buffer 5 percent of trigger with a minimum of 20 ticks.
- P1 extension: clamp the limit price inside the circuit limits from `GET /quote` (`lower_circuit_limit`, `upper_circuit_limit`); if clamping puts the limit on the wrong side of the trigger, raise a Warning and use a virtual SL (FR-EXIT-04).
- AC1: SELL leg trigger 156.00, buffer 5 percent: limit 163.80, BUY SL order with trigger 156.00.
- AC2: The SL order request is sent within 1 s of the leg fill event (metric M4 requires acceptance within 3 s).
- AC3: If a leg receives more fills after its SL was placed (a late slice fill), the SL quantity is increased by modifying the SL order or adding an SL order for the extra quantity.

#### FR-EXIT-04 SL order rejected (P0)
- Statement: If the SL order is rejected, the app retries once after re-rounding to tick size. If it is rejected again, the leg falls back to a virtual SL (the app monitors the trigger and sends a MARKET exit with protection when the LTP crosses it) and raises a Critical alert "Leg <CE|PE> has no resting SL at Zerodha; the app is protecting it virtually".
- AC1: A fixture rejection twice leads to virtual SL state shown on the leg as "SL: virtual" in the warning color.

#### FR-EXIT-05 SL fill handling (P0)
- Statement: When the SL order (all its slices) reaches COMPLETE, the leg is Closed with reason `per_leg_sl` and an exit average from the fills. Partial SL fills reduce the leg's open quantity; the remaining open quantity stays protected by the remaining SL quantity.
- AC1: An SL fill event closes the leg, and the combined MTM from then on uses that leg's realized P&L.

#### FR-EXIT-06 SL escalation (P0)
- Statement: An SL is "triggered but unfilled" when either an order update shows it left `TRIGGER PENDING` with pending quantity, or the leg LTP has crossed the trigger, and the SL is still not fully filled N seconds later. Escalation step 1: modify the SL order to `order_type=MARKET` with `market_protection` (default -1). If the modify is rejected or the order is still not filled 3 s later, step 2: cancel the order and place a MARKET exit with protection for the open quantity. Each step is journaled and raises a Warning alert.
- Defaults: N = 3 s (range 1 to 30 s).
- Modification budget: the app never sends more than 20 modifications for one order (Kite allows at most 25 modifications per order, [Kite exceptions](https://kite.trade/docs/connect/v3/exceptions/)); at the budget it cancels and re-places instead.
- AC1: Paper fixture: LTP gaps from 150.00 to 170.00 past trigger 156.00 and limit 163.80; after 3 s the SL is modified to MARKET and fills.

#### FR-EXIT-07 Per-leg target (P0)
- Statement: Target thresholds: SELL leg: E minus P or E times (1 minus p/100); BUY leg: E plus P or E times (1 plus p/100), rounded to tick size (nearest, halves toward E). Targets are virtual: when the leg LTP reaches the threshold (SELL: LTP at or below; BUY: LTP at or above), the app performs a virtual exit of that leg (FR-EXIT-14).
- AC1: SELL E 110.00, target 50 percent: threshold 55.00. LTP 55.00 triggers; 55.05 does not.

#### FR-EXIT-08 Combined MTM (P0)
- Statement: Run MTM = sum over legs of realized P&L of closed quantity plus unrealized P&L of open quantity at the latest LTP. Computed in paise with integer arithmetic, recomputed on every relevant event and shown on the run card.
- AC1: SELL CE closed with realized -2,730.00 and PE open with unrealized +1,350.00 gives MTM -1,380.00.

#### FR-EXIT-09 Combined SL (P0)
- Statement: Units: rupees (fires when MTM is at or below minus R) or percent of the combined entry premium (fires when MTM is at or below minus p/100 times the combined entry premium). When it fires, all open legs of the run are exited (virtual exit per leg) with reason `combined_sl`.
- AC1: Combined SL 3,000 rupees: MTM -3,000.00 fires; MTM -2,999.25 does not.

#### FR-EXIT-10 Combined target (P0)
- Statement: Same units as FR-EXIT-09: fires when MTM is at or above R, or at or above p/100 times the combined entry premium. Exits all open legs with reason `combined_target`.
- AC1: Combined target 30 percent of a combined premium of 17,250.00 fires at MTM 5,175.00 or more.

#### FR-EXIT-11 Time exit (P0)
- Statement: At the run's square-off time (default 15:15:00) the engine exits all open legs with reason `time_exit` and cancels pending entry orders. The time exit cannot be disabled in v1.
- AC1: An Open run at 15:15:00 has both exit orders sent by 15:15:01.

#### FR-EXIT-12 Manual exit of one leg (P0)
- Statement: Each open leg has an "Exit leg" action. It performs a virtual exit of that leg with reason `manual_leg`. In LIVE a confirmation is required (a confirm button inside a small popover); in PAPER no confirmation is needed.
- AC1: Exiting the CE leg leaves the PE leg open with its own rules and the combined rules active.

#### FR-EXIT-13 Manual exit of a run (P0)
- Statement: Each run has an "Exit run" action that cancels pending entry orders and exits all open legs with reason `manual_run`. Confirmation in LIVE.
- AC1: Exit run during Entering cancels the unfilled entry orders and exits the filled quantity.

#### FR-EXIT-14 Virtual exit procedure (P0)
- Statement: To exit a leg virtually the app: (1) cancels the leg's resting SL orders (`DELETE /orders/regular/<id>`) if any are open; (2) on confirmation of cancellation (an order update with CANCELLED, or `GET /orders/<id>` history showing CANCELLED if no update arrives within 1 s), places the exit order for the open quantity. Race rule: if the SL order reports COMPLETE or a partial fill while being cancelled, the filled quantity counts as the exit for that quantity and only the remainder (if any) is exited by the new order. The app never sends an exit for more than the leg's current open quantity.
- The leg state is `Exiting` from step 1 until the leg's open quantity is zero; while Exiting no other rule can trigger a second exit for the same leg.
- AC1: Fixture: cancel requested, then an order update shows the SL COMPLETE. No exit order is placed; the leg closes with reason `per_leg_sl` and the virtual rule is recorded as superseded.
- AC2: Fixture: SL partially filled 600 of 2,400 during the cancel; an exit order for 1,800 is placed.

#### FR-EXIT-15 Exit order style and failures (P0)
- Statement: Default exit order: MARKET with `market_protection` -1, `autoslice=true`, tag with purpose X (or K for kill switch). Alternative per configuration: LIMIT at LTP plus buffer (closing a short, BUY) or minus buffer (closing a long, SELL), with a fill timeout (default 5 s) after which the order is modified to MARKET with protection. A rejected exit order is retried up to 3 times at 1 s intervals; after that a Critical alert "Exit failed for leg <CE|PE>: act manually in Kite" is shown and stays until acknowledged.
- AC1: Three consecutive exit rejections in a fixture produce exactly 4 placement attempts and one sticky Critical alert.

#### FR-EXIT-16 Rule priority on the same event (P0)
- Statement: When several rules are true in one evaluation: (1) kill switch and manual commands are processed in arrival order as their own events; (2) run-level rules (combined SL, time exit, combined target) exit all open legs, and the recorded reason is the first true one in the order combined SL, time exit, combined target; (3) only if no run-level rule fired, per-leg rules are applied independently per leg, per-leg SL before per-leg target (one leg cannot satisfy both). A broker SL fill already received always takes precedence over a later virtual decision for the same quantity.
- AC1: On one tick, combined target and the CE per-leg target are both true: both legs exit with reason `combined_target`.

#### FR-EXIT-17 Stale price handling (P0)
- Statement: A leg price older than the stale threshold (default 10 s) is stale. Virtual rules that depend on a stale price are not evaluated on it; the engine requests a quote refresh (FR-MD-08) and evaluates when the `QuoteRefreshed` event arrives. If any leg of an open run stays stale for more than 30 s, the run card shows "Price stale" and a Warning alert is raised. Time exit, manual exits and the kill switch do not depend on prices and always proceed. Resting SL orders at the broker are unaffected by app-side staleness.
- AC1: With the PE price stale for 12 s, a combined SL that would fire on the stale value waits for `QuoteRefreshed` and fires only if the refreshed value still satisfies it.

#### FR-EXIT-18 One leg already closed (P0)
- Statement: After one leg closes (for any reason), the other leg continues with its own per-leg SL and target and with the combined rules. The combined percent base stays the original combined entry premium. The closed leg's realized P&L stays in MTM. The run closes when both legs are closed.
- AC1: Covered by the worked examples in section 10 (examples A3 and B2).

#### FR-EXIT-19 Kill switch (P0)
- Statement: A "Kill switch" button is always visible in the top bar (red outline, text label). Activation requires confirmation in a dialog with a confirm button labelled "Exit everything"; the shortcut Ctrl+Shift+K opens the same dialog. On confirm the engine, in this order: disables all schedules for the rest of the trading day; cancels pending entry orders of all runs; performs virtual exits of all open legs of all runs (both modes) with reason `kill_switch`; cancels any other open order whose tag carries the app prefix (FR-OMS-02). The top bar shows "Kill switch engaged" until the next trading day or until the user clicks "Re-enable schedules" (which re-arms nothing by itself; the user re-arms each schedule).
- Scope: only orders and positions created by the app are touched; other positions in the Zerodha account are not.
- AC1: With two open runs and one pending schedule, activating the kill switch exits all four legs, cancels their SL orders, and the pending schedule produces a Skipped run with reason "Kill switch engaged".
- AC2: If the session is expired, the dialog states that broker actions are impossible and advises exiting in Kite directly; schedules are still disabled.

#### FR-EXIT-20 Exits outside market hours (P0)
- Statement: Exit orders are not sent after 15:30:00 or before 09:15:00. A leg that is still open then stays Open with a Critical alert, and NRML legs left open are presented as recovery items on the next start (FR-REC-03).
- AC1: A manual exit at 15:31 is refused with "Market closed".

### 7.9 MODE: LIVE and PAPER toggle

#### FR-MODE-01 Global mode control (P0)
- Statement: The top bar contains a small two-segment control with the text labels "LIVE" and "PAPER". Exactly one is selected. The selected segment is filled: LIVE in the strong warning color (red family), PAPER in the neutral info color (blue family). The unselected segment is outlined.
- AC1: The control is visible on every screen and is reachable by keyboard (Tab, then Left and Right arrows, Enter to request a change).

#### FR-MODE-02 Default LIVE on every launch (P0)
- Statement: The global mode is LIVE every time the app starts, regardless of the mode used in the previous session (the owner's explicit request; open question Q1 asks whether to remember the last mode instead).
- AC1: Quit in PAPER, start again: the control shows LIVE selected and the window title contains "LIVE".

#### FR-MODE-03 Confirmation when switching to LIVE (P0)
- Statement: Switching from PAPER to LIVE opens a dialog: "Switch to LIVE? Scheduled and manual entries will place real orders at Zerodha." with buttons "Stay in PAPER" (default focus) and "Switch to LIVE". Switching from LIVE to PAPER needs no confirmation.
- AC1: Pressing Enter in the dialog keeps PAPER (default focus is the safe choice).

#### FR-MODE-04 Switching blocked while runs are active (P0)
- Statement: The mode cannot change while any run is active (Preflight, Entering, Open or Exiting). The control is disabled with the tooltip text "Mode is locked while N runs are active".
- AC1: With one Open PAPER run, clicking LIVE does nothing except show the tooltip text; after the run closes the control is enabled again.

#### FR-MODE-05 Mode recorded per run (P0)
- Statement: A run's mode is fixed at creation (FR-SCH-03) and shown as a badge on every run card, order row and history row. Orders route to the Kite broker for LIVE runs and to the paper broker for PAPER runs, regardless of later global mode changes.
- AC1: History lists LIVE and PAPER runs with distinct badges and a mode filter.

#### FR-MODE-06 Prominent mode indication (P0)
- Statement: In addition to the control, the window title is "RustAlgo - LIVE" or "RustAlgo - PAPER", and a thin full-width strip under the top bar uses the mode color. Mode is never conveyed by color alone (the text is always present).
- AC1: Screenshot review: mode is identifiable in grayscale.

#### FR-MODE-07 Market data and login in both modes (P0)
- Statement: Both modes use real Kite market data, so a valid session is required in both. PAPER never calls order placement, modification or cancellation endpoints at Kite.
- AC1: An HTTP capture of a full PAPER session shows zero requests to `/orders` endpoints with POST, PUT or DELETE.

#### FR-MODE-08 Mode change audit (P0)
- Statement: Every mode change is journaled with old mode, new mode and timestamp.
- AC1: The activity log shows "Mode changed from PAPER to LIVE at 09:05:12".

### 7.10 PAP: Paper trading engine

#### FR-PAP-01 Same interface as live (P0)
- Statement: The paper broker implements the same Broker trait as the Kite broker (place, modify, cancel, order book, positions) and emits the same `OrderUpdate` events with the same status vocabulary. The engine contains no mode-specific branches for order handling. It is our own implementation; the Zerodha sandbox is not used.
- AC1: The same engine test suite runs against both the paper broker and a Kite broker fake and passes.

#### FR-PAP-02 Paper order ids and persistence (P0)
- Statement: Paper order ids have the form `PAPER-<YYYYMMDD>-<6-digit sequence>`. Paper orders, fills and positions are stored in SQLite with `mode = paper` and survive restarts.
- AC1: Restarting the app during an open PAPER run restores its resting paper SL orders with the same ids.

#### FR-PAP-03 Latency model (P0)
- Statement: Each paper order is accepted (status OPEN or TRIGGER PENDING) after the configured latency (default 250 ms, range 0 to 5,000 ms) and becomes eligible to fill only after that latency, measured on the engine's injectable clock.
- AC1: With latency 250 ms, a MARKET order placed at t fills on the first eligible price at or after t plus 250 ms.

#### FR-PAP-04 MARKET fills (P0)
- Statement: A MARKET BUY fills at the best offer (depth sell level 1) when the instrument has full-mode depth with a positive price, otherwise at LTP; a MARKET SELL fills at the best bid, otherwise LTP. Slippage of K ticks (default 1, range 0 to 50) is applied adversely (BUY plus, SELL minus, floor one tick). The full quantity fills at one price in v1 (depth-aware partial fills are P2). With no price available, the order is REJECTED with "No market data for <tradingsymbol>".
- AC1: Best offer 120.00, slippage 1 tick of 0.05: BUY fills at 120.05.

#### FR-PAP-05 LIMIT fills (P0)
- Statement: A LIMIT BUY fills when marketable: best offer (or LTP if no depth) at or below the limit; fill price = that price plus slippage, capped at the limit. LIMIT SELL symmetric. A non-marketable LIMIT rests OPEN and is re-checked on every tick of the instrument.
- AC1: BUY LIMIT 118.80 rests while the offer is 119.00 and fills at 118.80 when the offer drops to 118.75 (fill at 118.75 plus 1 tick = 118.80, capped at the limit).

#### FR-PAP-06 SL order simulation (P0)
- Statement: A paper SL order rests as TRIGGER PENDING. It triggers when the LTP crosses the trigger (BUY SL: LTP at or above trigger; SELL SL: LTP at or below trigger), then behaves as a LIMIT order at its limit price (status OPEN), filling only when marketable. A gap past the limit therefore leaves it OPEN and unfilled, which exercises the escalation path (FR-EXIT-06). Modifying it to MARKET fills it per FR-PAP-04.
- AC1: Trigger 156.00, limit 163.80; LTP jumps from 150.00 to 170.00: status goes to OPEN, no fill; modify to MARKET fills at the current offer plus slippage.

#### FR-PAP-07 Validation (P0)
- Statement: The paper broker rejects with a reason when: the instrument is not in the master contract or is expired; quantity is not a positive multiple of `lot_size`; a price or trigger is not a multiple of `tick_size`; time is outside 09:15:00 to 15:30:00; `product` is not MIS or NRML; an SL BUY has a limit below its trigger or an SL SELL has a limit above its trigger; quantity exceeds the safety cap.
- AC1: Quantity 70 with lot size 65 is REJECTED with "Quantity 70 is not a multiple of lot size 65".

#### FR-PAP-08 Status sequence (P0)
- Statement: The paper broker emits, per order: OPEN (or TRIGGER PENDING for SL) after latency; then COMPLETE with `filled_quantity` and `average_price`, or CANCELLED on cancel, or REJECTED on validation failure. Modifications emit an UPDATE-equivalent status change on the same order id. All emitted updates go through the same lossless order update channel as live updates.
- AC1: A cancelled paper SL emits exactly one CANCELLED update.

#### FR-PAP-09 Virtual capital (P1)
- Statement: Optional virtual capital (default 10,00,000 rupees) with a simple premium-based check for BUY straddles and a basket-margin-based check (using the real `POST /margins/basket`, a read-only calculation) for SELL straddles.
- AC1: With virtual capital 50,000 rupees and a required margin of 1,20,000, a PAPER entry fails preflight with the funds reason.

#### FR-PAP-10 Paper autoslice (P0)
- Statement: When a freeze quantity is configured for the underlying, the paper broker splits orders above it into slices (at most 10 per order) and reports them like the live autoslice response; without a freeze quantity, it fills as one order.
- AC1: Freeze quantity 1,800 and quantity 2,400 produce two paper slices of 1,800 and 600.

### 7.11 OMS: Order and position tracking, reconciliation

#### FR-OMS-01 Order records (P0)
- Statement: Every order the app intends to send is first written to the `orders` table with a local id, run id, leg, purpose (entry, stop, exit, kill), mode, all request parameters and state `Intent`. After the broker responds, the broker order id(s) and state are recorded. Every subsequent update writes the new status, filled quantity, pending quantity, average price, status message and the raw payload.
- AC1: For every `POST /orders` request in a test session, a matching `orders` row exists with state `Intent` written before the request was sent.

#### FR-OMS-02 Tag scheme (P0)
- Statement: Every app order carries a `tag` that is alphanumeric and at most 20 characters ([Kite orders](https://kite.trade/docs/connect/v3/orders/)). Format: `AA` (app prefix, configurable 2 letters) + run number in base 36, zero-padded to 6 characters + leg (`C` or `P`) + purpose (`E` entry, `S` stop, `X` exit, `K` kill switch) + attempt as 2 digits. Example: `AA00002LCE01` is run 93 (base 36 `00002L`, since 2 times 36 plus 21 is 93), CE leg, entry, first attempt. Length 12.
- AC1: Unit test: generated tags match `^[A-Z0-9]{12}$` for run numbers up to 36 to the power 6 minus 1.

#### FR-OMS-03 Order update processing (P0)
- Statement: Order updates arrive primarily as WebSocket text messages of type `order` with the postback payload ([Kite websocket](https://kite.trade/docs/connect/v3/websocket/), [Kite postbacks](https://kite.trade/docs/connect/v3/postbacks/)). Each update is matched to an app order by: (1) known broker `order_id`; else (2) `tag`; else (3) a `tags` entry of the form `autoslice:<parent order id>` where the parent is known ([Kite orders](https://kite.trade/docs/connect/v3/orders/) shows autoslice slices with `tag` null and such a `tags` entry). Updates for orders that match nothing are buffered for 5 s (the update can arrive before the placement response) and then discarded as external with a debug log.
- Ordering rules: terminal statuses (COMPLETE, CANCELLED, REJECTED) are sticky; `filled_quantity` never decreases for an order; an update older than the stored one (by `exchange_update_timestamp`, then `order_timestamp`) is ignored except for fields not yet known.
- AC1: Receiving COMPLETE then a delayed OPEN for the same order leaves the order COMPLETE.
- AC2: An update arriving 200 ms before the placement response is applied once the response maps the order id.

#### FR-OMS-04 Status mapping (P0)
- Statement: Broker statuses map to internal states: `PUT ORDER REQ RECEIVED`, `VALIDATION PENDING`, `OPEN PENDING`, `MODIFY VALIDATION PENDING`, `MODIFY PENDING`, `CANCEL PENDING`, `AMO REQ RECEIVED` to Pending; `OPEN` to Open; `TRIGGER PENDING` to TriggerPending; `COMPLETE` to Complete; `CANCELLED` to Cancelled; `REJECTED` to Rejected; the postback status `UPDATE` (modification or partial fill, [Kite postbacks](https://kite.trade/docs/connect/v3/postbacks/)) to "no state change, apply quantities". Any other value maps to Pending and is logged once.
- AC1: A fixture with an unknown status string does not crash the engine and appears in the log.

#### FR-OMS-05 REST fallback for pending orders (P0)
- Statement: If an order has had no update for 2 s after placement, modification or cancellation, the app fetches `GET /orders/<order_id>` (order history) and applies the latest entry. It repeats at 2 s, 4 s and 8 s, then every 10 s while the order is in a non-terminal state that the engine is waiting on (entry orders, exit orders, cancels). Resting SL orders in TRIGGER PENDING are not polled.
- AC1: With WebSocket order messages suppressed, an entry order is still recognized as COMPLETE within 3 s of the fill.

#### FR-OMS-06 Trades (P1)
- Statement: For audit, after an order is COMPLETE the app fetches `GET /orders/<order_id>/trades` and stores each trade (trade id, fill quantity, price, fill timestamp).
- AC1: The run detail lists individual trades under each order.

#### FR-OMS-07 Reconciliation after reconnect (P0)
- Statement: After a WebSocket reconnect or a re-login, the app fetches `GET /orders` and applies the latest state of every app order (matched per FR-OMS-03), producing synthetic `OrderUpdate` events for any changes missed.
- AC1: An SL fill that happened during a 20 s disconnect is reflected within 2 s of reconnecting.

#### FR-OMS-08 Startup and re-login reconciliation (P0)
- Statement: For LIVE runs that are not terminal, the app fetches `GET /orders` and `GET /portfolio/positions` and compares, per tradingsymbol and product, the app's expected open quantity (sum of app legs) with the broker's net quantity. Results: Match (resume), Broker flat but app open (mark legs closed from order data if found, else Needs attention), Broker larger or smaller than app (Needs attention). Needs attention raises a Critical alert with a comparison table and blocks automatic actions on that run until the user chooses resume or square off.
- AC1: Fixture: app thinks CE open 75, broker net position 0 with a COMPLETE app SL order: the leg is closed from the SL order data and the run continues with the PE leg.

#### FR-OMS-09 Rate limiting (P0)
- Statement: All Kite REST calls pass through token buckets per endpoint class ([Kite exceptions](https://kite.trade/docs/connect/v3/exceptions/)): order placement, modification and cancellation at most 10 per second and 400 per minute; quotes 1 per second; all other endpoints 10 per second. The app configures the buckets at 80 percent of these limits by default (8 per second, 320 per minute, quote 1 per second) and keeps a daily order counter with a hard stop at 4,800 placements (Kite limit 5,000 per day) and a Warning at 4,000. HTTP 429 responses back off for 1 s for the class.
- AC1: A burst of 30 order requests is spread so that no 1 s window contains more than 8.

#### FR-OMS-10 Rejection surfacing (P0)
- Statement: Every REJECTED order shows its `status_message` (and `status_message_raw` in details) in an Error alert linked to the run. Rejections or errors that mention IP addresses or algo registration are additionally shown with the hint "Zerodha may require a static IP registered on the developer console for API orders. Check your Kite Connect app settings." (see PRE-5; the exact message text is not documented locally, so matching uses the case-insensitive words "IP" or "static").
- AC1: A fixture rejection message "Order placement not allowed from this IP" shows the static IP hint.

#### FR-OMS-11 External changes to app orders (P0)
- Statement: If an app SL order is cancelled or modified by something other than the app (an update for that order not preceded by an app command), the leg is flagged "SL changed outside the app", the engine switches the leg to a virtual SL at the original trigger, and a Critical alert is raised.
- AC1: Fixture: CANCELLED update for a resting SL without an app cancel command leads to the flag and the alert within 1 s.

#### FR-OMS-12 Orders screen (P0)
- Statement: A screen lists today's app orders (both modes) with time, mode, run, leg, purpose, tradingsymbol, side, type, quantity, filled, price, trigger, average, status and message, filterable by mode, run and status.
- AC1: Filtering by "Rejected" shows only rejected orders.

#### FR-OMS-13 Reconcile now (P0)
- Statement: The run detail and the Orders screen offer "Reconcile now", which runs FR-OMS-07 and FR-OMS-08 on demand (subject to rate limits).
- AC1: Clicking it twice within a second issues one set of requests.

### 7.12 PNL: P&L and run history

#### FR-PNL-01 Money representation (P0)
- Statement: All prices and money values are stored and computed as integer paise (i64). Conversion from Kite floats (REST JSON) to paise happens at the broker boundary by rounding half away from zero to the nearest paisa; conversion to rupee strings happens only in the UI. WebSocket prices are already integers in paise for these segments ([Kite websocket](https://kite.trade/docs/connect/v3/websocket/)). Tick sizes are also stored in paise (0.05 is 5 paise).
- AC1: A float `average_price` of 120.25 converts to 12,025 paise; 0.1 plus 0.2 style float errors never appear in stored values.

#### FR-PNL-02 Leg P&L (P0)
- Statement: For a SELL leg: realized = (entry average minus exit average) times closed quantity; unrealized = (entry average minus LTP) times open quantity. For a BUY leg the signs are reversed. Partial exits use the quantity-weighted exit average.
- AC1: SELL entry 110.00, exit 55.10, quantity 75: realized 4,117.50.

#### FR-PNL-03 Run metrics (P0)
- Statement: Each run shows: MTM, realized, unrealized, combined entry premium, MTM as percent of combined premium, peak MTM and trough MTM during the run (with times), and the exit reason per leg. Peak and trough are updated on every MTM recomputation.
- AC1: After a run closes, history shows its final MTM, peak and trough.

#### FR-PNL-04 Day summary (P0)
- Statement: The dashboard shows today's totals separately for LIVE and PAPER: number of runs by state, realized P&L, open MTM.
- AC1: LIVE and PAPER totals are never added together on any screen.

#### FR-PNL-05 History (P0)
- Statement: A History screen lists all runs (newest first) with date, configuration, mode, underlying, expiry, strike, side, lots, entry time, exit time, exit reasons, final P&L and state; filters by date range, mode, configuration and state.
- AC1: Filtering to PAPER and the last 7 days shows only matching runs, loaded in under 300 ms for 2,000 runs.

#### FR-PNL-06 Run detail timeline (P0)
- Statement: The run detail shows a chronological timeline from the journal: preflight checks, legs resolved, orders sent, updates, fills, SL placed, rules triggered, exits, alerts, with timestamps to milliseconds.
- AC1: Every journal event of the run appears exactly once in the timeline.

#### FR-PNL-07 CSV export (P1)
- Statement: History and Orders can be exported to CSV (UTF-8, comma separated, rupee values with two decimals).
- AC1: The exported file opens in a spreadsheet with one row per run.

#### FR-PNL-08 Charges estimate (P2)
- Statement: Estimated charges per run using `POST /charges/orders` ([Kite margins](https://kite.trade/docs/connect/v3/margins/), virtual contract note), shown separately from gross P&L.
- AC1: Out of v1.0; listed for completeness.

### 7.13 UI: App shell, theme and screens

#### FR-UI-01 Shell layout (P0)
- Statement: Main window with a top bar (fixed, 48 px high), a mode strip (4 px), a left navigation rail with text labels (Dashboard, Strategies, Orders, History, Alerts, Settings), and the content area. Minimum window size 1024 by 640; designed for 1366 by 768 and larger.
- AC1: At 1024 by 640 no control in the top bar is clipped.

#### FR-UI-02 Top bar contents (P0)
- Statement: Left to right: app name "RustAlgo"; the LIVE/PAPER control (FR-MODE-01); session badge; data badge; master contract badge; clock drift badge (only when drifting); IST clock `HH:MM:SS` updated every second; theme control; Kill switch button. Badges are small rounded rectangles with a text label and a colored dot drawn with CSS.
- AC1: Every badge has a tooltip text with details (for example session user id and expiry time).

#### FR-UI-03 First-run checklist (P0)
- Statement: When credentials are missing or the app has never logged in, the Dashboard shows a checklist with PRE-1 to PRE-8 (section 4.2), each with a Done or To do text status where the app can verify it (API key set, secret set, redirect URL set, logged in once, NFO enabled, BFO enabled, clock drift OK) and a short instruction where it cannot.
- AC1: After entering credentials and logging in, the verifiable items show Done.

#### FR-UI-04 Status badges (P0)
- Statement: Session badge texts: "Not set up", "Logged out", "Logging in", "Session active", "Session expired". Data badge: "Data: connected", "Data: reconnecting", "Data: down". Master contract badge: "Contract: today", "Contract: downloading N rows", "Contract: stale", "Contract: failed". Colors: success (green family) for healthy, warning (amber) for transitional, danger (red) for failure.
- AC1: Each state is reachable in a UI test with a mocked backend and renders the exact text.

#### FR-UI-05 Dashboard (P0)
- Statement: Sections: Today (schedules with countdowns and preflight status, FR-SCH-10); Active runs (cards with mode badge, configuration name, underlying, strike, expiry, side, lots, per-leg rows with LTP, entry, SL trigger and its state, target, P&L, and run MTM, combined SL and target levels with distance, Exit leg and Exit run buttons); Day summary (FR-PNL-04); Recent alerts (last 5).
- AC1: A run card updates its LTP and MTM at most 5 times per second and at least once per second while ticks arrive.

#### FR-UI-06 Theme (P0)
- Statement: Light theme by default; Dark theme available. The top bar theme control is a two-segment text control "Light | Dark". Theme tokens are shadcn/ui CSS variables used through Tailwind CSS v4; the dark theme is applied by a `dark` class on the root element. The choice is persisted (FR-SET-06). Both themes meet WCAG 2.1 AA contrast for text.
- AC1: Toggling theme changes all surfaces without a reload and without a flash of the wrong theme on next start.

#### FR-UI-07 Strategies screen (P0)
- Statement: A list of configurations (name, underlying, side, lots, entry time, weekdays, armed state, enabled state, last run result) and an editor form grouped as: Instrument (underlying, expiry selector, skip-if-today, strike offset), Position (side, lots with quantity preview, product), Entry (time, weekdays, order style and its parameters), Exits (per-leg SL, per-leg target, combined SL, combined target, square-off time, exit order style, one-leg-failure policy), Preview (FR-STR-10). Save, Cancel, Duplicate, Delete, Arm, Enter now.
- AC1: Invalid fields are marked with text errors next to the field and Save is disabled until all are valid.

#### FR-UI-08 Run detail screen (P0)
- Statement: Header with run state, mode, configuration snapshot summary and MTM; legs table; orders table for the run; rule status table (each enabled rule with threshold, current value, distance); timeline (FR-PNL-06); actions (Exit leg, Exit run, Reconcile now).
- AC1: For a closed run all actions are hidden and the snapshot is read-only.

#### FR-UI-09 Orders, History, Alerts and Settings screens (P0)
- Statement: As specified in FR-OMS-12, FR-PNL-05, FR-NOT-04 and section 7.1. Settings is split into sections: Broker credentials, Login, Trading defaults, Underlyings, Holidays, Paper trading, Safety, Appearance, Data and logs.
- AC1: Each Settings section saves independently and shows "Saved" text feedback.

#### FR-UI-10 No icons and no emoji (P0)
- Statement: The UI uses text labels, badges, color and simple CSS shapes only. No icon fonts, no SVG icon sets, no lucide-react, no emoji. Where shadcn/ui primitives ship with icons, the build uses replacements:
  - Select trigger chevron: a small CSS-drawn triangle (CSS border technique).
  - Checkbox check: a filled inner square drawn with CSS when checked.
  - Radio indicator: a filled inner circle drawn with CSS.
  - Dialog and sheet close: a text button "Close".
  - Toast close: text button "Dismiss".
  - Accordion or collapsible indicator: text "Show" and "Hide".
  - Sort indicators in tables: text "asc" and "desc" next to the header.
  - Spinners: a CSS animated bar or the text "Loading".
- AC1: The production bundle contains no dependency on any icon package (checked by a dependency audit script) and a text search of the source finds no emoji code points.

#### FR-UI-11 Number and time formatting (P0)
- Statement: Rupee amounts use Indian digit grouping (1,00,000.00) with an explicit sign for P&L (+1,350.00, -2,730.00) and P&L color (green for positive, red for negative) in addition to the sign. Prices show two decimals. Times are IST `HH:MM:SS`; dates `YYYY-MM-DD`.
- AC1: -273000 paise renders as "-2,730.00".

#### FR-UI-12 Confirmations for risky actions (P0)
- Statement: In LIVE, the following need confirmation: switch to LIVE, Enter now, Exit leg, Exit run, Kill switch, Logout with runs active (blocked), Remove credentials. Confirmation dialogs state the mode and the exact effect, and the safe option has default focus.
- AC1: Each listed action opens a dialog in a UI test; pressing Escape cancels.

#### FR-UI-13 Keyboard shortcuts (P0)
- Statement: Ctrl+Shift+K kill switch dialog; Ctrl+1 to Ctrl+6 navigate the rail; Ctrl+, opens Settings. All interactive elements are reachable with Tab and show a visible focus ring.
- AC1: Keyboard-only walkthrough of creating and arming a configuration succeeds.

#### FR-UI-14 Backend to UI update rate (P0)
- Statement: The backend pushes UI state snapshots (run cards, badges) to the frontend through Tauri events at most every 200 ms per run (coalesced), and immediately for state transitions (run state, leg state, alerts, session, mode).
- AC1: With 50 ticks per second per leg, the frontend receives at most 5 run updates per second per run.

### 7.14 NOT: In-app alerts and logs

#### FR-NOT-01 Alert model (P0)
- Statement: An alert has id, time, severity (Info, Warning, Error, Critical), source (auth, instruments, market data, scheduler, engine, orders, paper, system), message, optional run id and order id, and acknowledged flag. All alerts are persisted.
- AC1: Alerts survive restart and are listed in the Alerts screen.

#### FR-NOT-02 Toasts (P0)
- Statement: New alerts show as toasts at the bottom right: Info disappears after 4 s, Warning after 8 s, Error and Critical stay until dismissed. At most 4 toasts are visible; older ones collapse into "N more alerts".
- AC1: Ten Info alerts in one second show 4 toasts and "6 more alerts".

#### FR-NOT-03 Banners for ongoing critical conditions (P0)
- Statement: A banner under the top bar shows while a condition persists: session expired with open runs; data down with open runs; leg without resting SL in LIVE; reconciliation needs attention; exit failed; clock drift above 2 s. Banners cannot be dismissed while the condition holds.
- AC1: The "data down" banner appears within 2 s of a disconnect during an open run and disappears after reconnection.

#### FR-NOT-04 Alerts screen (P0)
- Statement: Lists all alerts with filters by severity, source, run and date, plus "Acknowledge" and "Acknowledge all".
- AC1: Acknowledged Critical alerts no longer count in the top bar alert counter.

#### FR-NOT-05 Power and sleep warning (P0)
- Statement: If the OS signals suspend while a run is active, the app raises a Critical alert and, on resume, triggers reconciliation (FR-OMS-07, FR-OMS-08) before any new decision. While runs are active the app requests that Windows keep the system awake (display may sleep).
- AC1: Simulated suspend and resume during an Open run produces the alert and a reconciliation.

#### FR-NOT-06 Log files (P0)
- Statement: Structured logs (JSON lines) go to daily rotating files in the logs folder, kept 30 days. Levels: error, warn, info, debug (debug off by default). Secrets and tokens are redacted (FR-AUTH-11).
- AC1: A day's log file contains no access token or secret strings (automated scan).

#### FR-NOT-07 OS notifications (P1)
- Statement: Error and Critical alerts are also shown as local Windows notifications through the Tauri notification plugin when the window is not focused. Text only.
- AC1: With the window minimized, an exit failure shows a Windows notification.

#### FR-NOT-08 Sound (P2)
- Statement: Optional short sound for Critical alerts, off by default.
- AC1: Out of v1.0.

### 7.15 REC: Persistence and crash recovery

#### FR-REC-01 SQLite storage (P0)
- Statement: One SQLite database `algo.db` opened with WAL journal mode, `synchronous=NORMAL` (FULL for the journal write path if measured cost allows), foreign keys on, and embedded sqlx migrations applied at startup. A failed migration stops startup with a clear error and leaves the DB untouched (migrations run in a transaction).
- AC1: Starting a new build on an old DB applies pending migrations once and records them.

#### FR-REC-02 Event journal (P0)
- Statement: Every domain event (run created, preflight results, legs resolved, order intent, order sent, order update applied, fill, SL placed, rule triggered, leg closed, run closed, mode changed, kill switch, session changes, master contract loads, alerts) is appended to the `journal` table with a monotonically increasing sequence, timestamp (UTC and IST), run id when applicable, event type and JSON payload. The journal is append-only (no updates or deletes in application code). An order intent is journaled before the HTTP request is sent.
- AC1: After a scripted LIVE-fixture session, the journal sequence has no gaps and every order request is preceded by its intent event.

#### FR-REC-03 Startup recovery (P0)
- Statement: On startup the app loads all non-terminal runs. For each it shows a Recovery dialog after the session is Active: LIVE runs are first reconciled (FR-OMS-08); PAPER runs are restored from persisted paper state (paper orders, resting paper SLs, fills). The dialog lists each run with its legs, quantities, broker state and current MTM and offers per run: "Resume monitoring" or "Square off now". Until the user chooses, resting SL orders keep protecting LIVE legs and no virtual exit fires, except the time exit, which still applies when its time is reached (the dialog states this).
- AC1: Kill the process with one LIVE run Open, restart and log in: the dialog shows the run with both legs and their SL orders as found at Zerodha.

#### FR-REC-04 Resume semantics (P0)
- Statement: Resume re-subscribes leg instruments, restores rule state (thresholds, peak and trough, Exiting legs) from the journal and run tables, re-evaluates rules on the next tick, and continues. Legs found Exiting resume their exit procedure from the recorded step.
- AC1: A run that crashed mid virtual exit (SL cancel sent, exit not sent) resumes by checking the SL status and then placing the exit for the remaining quantity.

#### FR-REC-05 Recovery without a session (P0)
- Statement: If the app restarts and cannot log in, non-terminal LIVE runs are shown with "Protection degraded: resting SL orders only" and the banner advises logging in or managing positions in Kite.
- AC1: Startup without network shows the runs and the banner, and no orders are attempted.

#### FR-REC-06 Stale runs from previous days (P0)
- Statement: A non-terminal run from a previous trading date is shown in the Recovery dialog with the options "Reconcile and close record" (LIVE: reconcile against today's positions; MIS positions are normally squared off by the broker) and "Mark as closed manually" (requires entering a note). The app never sends orders for a previous-day run without explicit user action.
- AC1: A PAPER run left Open yesterday can be closed as "Closed (manual)" with the note recorded.

#### FR-REC-07 Backups (P0)
- Statement: On the first start of each day, before migrations, the app copies `algo.db` to the backups folder using the SQLite online backup API, keeping the last 7 copies.
- AC1: After 8 daily starts, exactly 7 backup files exist.

#### FR-REC-08 Single instance (P0)
- Statement: Only one instance of the app may run per user. A second launch focuses the existing window and exits.
- AC1: Launching the app twice results in one process and one main window.

#### FR-REC-09 Integrity check (P0)
- Statement: At startup the app runs `PRAGMA quick_check`. On failure it refuses to trade, shows a Critical alert, and offers to restore the latest backup.
- AC1: A corrupted test DB triggers the alert and trading stays disabled.

#### FR-REC-10 Replay for tests and diagnostics (P0)
- Statement: The engine can be driven from a journal (or a recorded event file) with an injectable clock, producing the same commands and domain events. Used by the test suite and by a developer-only diagnostic command.
- AC1: Replaying the journal of a recorded PAPER day reproduces the same exit decisions and P&L.

