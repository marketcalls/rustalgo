# RustAlgo: Phase 1 manual test guide

This guide walks through the manual acceptance checks of `docs/phase1-spec.md` section 15, step by step. Do the steps in order. Each step lists what to do and what you should see. Write down anything that does not match.

Safety first: step 8 sends one real order to Zerodha. It is a LIMIT BUY placed far below the market so it cannot fill, and you cancel it a minute later. Read that step fully before you start it.

## 1. Prerequisites

1. A Kite Connect app on the Kite developer console (https://developers.kite.trade/) with:
   - Redirect URL exactly `http://127.0.0.1:5000/zerodha/callback`. This is the same URL OpenAlgo uses, so an existing OpenAlgo Kite app works as is. Nothing needs to listen on port 5000: the app catches the redirect inside its login window before any request is made.
   - The API key and API secret at hand.
   - For step 8 (LIVE order): order placement through the API needs the static IP of this machine registered on the developer console (SEBI rules for retail API trading). Without it Kite rejects the order, and the app should show that rejection with Kite's reason. That is also a valid test result.
2. Windows 11 with WebView2 (built in), Rust stable with the MSVC toolchain and the Visual Studio 2022 C++ build tools, Node.js 20 or newer with npm.
3. The MCX market must be open for the live price, depth and PAPER fill steps: Monday to Friday 09:00 to 23:30 IST (until 23:55 IST while the United States is on standard time, that is from the first Sunday of November until the second Sunday of March). Outside these hours the price shows as stale and PAPER orders are rejected with "market closed".
4. Only one copy of the app can run at a time. A second launch brings the running window to the front.

## 2. Starting the app

### Development mode (hot reload)

Open a terminal in the repository root:

```
npm install
npm run tauri dev
```

The first build takes several minutes. Later starts take seconds. The window opens titled `RustAlgo - LIVE`. Close the window, or press Ctrl+C in the terminal, to stop.

### Debug binary (no installer)

Build it once, from the repository root:

```
npm run tauri build -- --debug --no-bundle
```

Then run, from the repository root:

```
.\src-tauri\target\debug\rustalgo.exe
```

The debug binary has the frontend built in, so no dev server is needed. Development mode and the debug binary share the same database, credential store entries and log folder.

### Where data and logs live

| Item | Location |
| --- | --- |
| Database (SQLite, WAL) | `%APPDATA%\com.rustalgo.desktop\rustalgo.db` (that is, under `AppData\Roaming` in your user profile) together with the `-wal` and `-shm` files |
| Log files (daily, 14 kept) | `%LOCALAPPDATA%\com.rustalgo.desktop\logs\rustalgo.log.YYYY-MM-DD` |
| API secret and daily access token | Windows Credential Manager, generic credentials under the service name `RustAlgo` (accounts `kite_api_secret` and `kite_access_token`) |
| Theme choice | WebView local storage (key `rustalgo-theme`) |

Log lines use UTC timestamps. Secrets, tokens and any URL carrying an access token are redacted from the logs. You can check this at the end with a text search of the log file for your access token or API secret: it must not be found.

To start over from a clean state, close the app and delete the database folder `%APPDATA%\com.rustalgo.desktop`. The saved secret stays in the credential store until you replace it in Settings.

## 3. First launch checks

1. Start the app.
2. Expect:
   - Light theme. The top bar shows `RustAlgo`, the chips `Kite: not logged in`, `Instruments: ...` and `Feed: off`, the `LIVE | PAPER` control with LIVE selected, and the `Light | Dark` control.
   - A thin red strip under the top bar (LIVE colour) and the window title `RustAlgo - LIVE`.
   - A text navigation rail: Dashboard, Orders, Trades, Positions, Holdings, Funds, Instruments, Settings, Activity. No icons anywhere.
3. Open Orders, Trades, Positions, Holdings and Funds. Each data page shows one sentence and a "Go to Settings" button while you are logged out.
4. Switch to Dark and back to Light. Close and restart the app: the last theme choice is kept, the mode is LIVE again.

## 4. Settings and login (acceptance 1, 2 and 3)

1. Open Settings.
2. Enter the API key and API secret. Check that the redirect URL is `http://127.0.0.1:5000/zerodha/callback` (the default). Press Save.
3. Expect: a "Kite settings saved" toast; the API key is shown masked (first 6 characters plus `********`); the secret shows only "API secret: set." and is never displayed. Leaving the secret box blank and saving again keeps the saved secret.
4. Press "Login with Kite". A separate Kite login window opens on kite.zerodha.com. Log in with your Zerodha user id, password and TOTP.
5. Expect: the login window closes by itself after Kite redirects. The session card shows your user id, name, broker, exchanges, products, login time and the expiry time (the next 06:00 IST). The top bar chip changes to `Kite: <your user id>`.
6. Fallback check (only if the window did not close by itself): copy the full URL the login window ended on (it starts with `http://127.0.0.1:5000/zerodha/callback?`) and paste it into "Paste the redirected URL", then press "Complete login". A URL from an older login attempt is refused.
7. Master contract (acceptance 2): right after the login the download starts by itself. The Instruments chip shows `Instruments: downloading`, then a count, for example `Instruments: 127,361 (HH:MM)`.
8. Open the Instruments page and check:
   - Status Ready and the sentence "The master contract is fresh: it was downloaded today after the 08:30 IST cutoff." (a download before 08:30 IST shows a "before the cutoff" sentence instead).
   - Last success time and duration.
   - Rows per exchange: NSE, BSE, NFO, BFO, MCX, CDS, NCO, NSE_INDEX, BSE_INDEX, MCX_INDEX (about 127,000 rows in total), and the skipped rows table (a handful of unsupported exchange rows, for example GLOBAL).
   - Search for `CRUDEOIL` with exchange MCX: `CRUDEOIL18DEC26FUT` appears with Kite symbol `CRUDEOIL26DECFUT`, lot size 1. Search `NIFTY 25950 CE` or a token number and check the results look right (OpenAlgo symbols such as `NIFTY15DEC2625950CE`).
   - "Download now" starts a fresh download; pressing it again while it runs is refused with "A download is already running".
9. Session reuse (acceptance 3): close the app and start it again on the same day. Expect `Kite: <your user id>` without logging in again, and no automatic master contract download when it is already fresh.

## 5. Dashboard (acceptance 4)

1. Open Dashboard.
2. Instrument header: `CRUDEOIL18DEC26FUT` on MCX, expiry 18 Dec 2026, lot size, tick size and Kite symbol `CRUDEOIL26DECFUT`. (After 18 Dec 2026 the dashboard picks the next CRUDEOIL future automatically.)
3. The Feed chip shows `Feed: live`.
4. Quote strip: a large LTP that moves with the market, change and percent with an explicit sign, open, high, low, previous close, volume, ATP, OI, last trade time, exchange time and a freshness text. Missing values show `--`, never 0.
5. Market depth: 5 bid levels and 5 offer levels with price, quantity and orders, quantity bars and totals, changing as the market moves.
6. History chart: candles and volume load once when the page opens. Try intervals 1m, 5m, 15m and day, and the ranges Today and 5 days. The last candle keeps updating from live ticks. If your Kite plan has no historical data access, the chart shows Kite's error text and still builds candles from live ticks.
7. Use the instrument search in the header to switch to another symbol (for example an NFO future), check that it streams, then switch back to CRUDEOIL18DEC26FUT.
8. Recent activity at the bottom lists the last journal entries (login, instrument load, feed connected).
9. Optional feed check: disconnect the network for about 20 seconds. Expect `Feed: reconnecting (n)` and a stale price text; after reconnecting the chip returns to `Feed: live` and prices move again.

## 6. Funds and books in LIVE and PAPER (acceptance 5)

1. In LIVE mode open Funds, Orders, Trades, Positions and Holdings in turn. Each page shows the mode chip LIVE, "Source: Zerodha", an "as of HH:MM:SS" time and a Refresh button. Compare the figures with Kite web:
   - Funds: Available margin (net), Available cash (live balance), opening balance, collateral, debits, SPAN, exposure, option premium, realised and unrealised M2M, for both equity and commodity.
   - Orders, Trades, Positions and Holdings match Kite for today. Rows whose symbol is not in the master contract still show with Kite's trading symbol.
2. Press Refresh on a page: the "as of" time updates. There is no automatic refresh on a timer; data reloads only on events (login, reconnect, order updates, mode switch, your own orders and Refresh).
3. Switch to PAPER with the `LIVE | PAPER` control. Expect no dialog, the strip and the PAPER chip turn blue and the title becomes `RustAlgo - PAPER`.
4. Open the same five pages. They now show "Source: Paper engine". Funds shows the paper capital (default Rs 1,00,00,000.00), used margin 0 and the charges line "not calculated in Phase 1". Holdings shows "Paper holdings appear the day after a CNC buy fills." while empty.
5. Switch back to LIVE. A confirmation dialog appears ("Switch to LIVE?"); confirm with "Switch to LIVE". The pages show Zerodha data again.
6. Optional: in Settings, set a different paper capital and press "Reset paper account". The paper funds show the new capital and the earlier paper orders and trades no longer show.

## 7. PAPER orders (acceptance 6)

PAPER orders need the Kite session (each new order asks Kite for its margin requirement, without placing anything) and an open market. Switch to PAPER first.

### 7.1 LIMIT order: rests, modify, cancel

1. On the Dashboard order ticket: symbol `CRUDEOIL18DEC26FUT`, BUY, quantity 1 (lots), price type LIMIT, product NRML. Set the price well below the current best bid (for example 50 rupees below), using a multiple of the tick size.
2. The ticket footer reads "PAPER: this goes to the paper engine. Nothing is sent to Zerodha." Press the BUY button. No confirmation dialog appears.
3. Expect a toast with the order id `PAPER-YYYYMMDD-NNNNNN`. On the Orders page the order shows status OPEN.
4. Press Modify on that row, change the price to another value still below the market (and optionally the quantity), and save. The row shows the new price. The order stays OPEN.
5. Press Cancel on the row. The status becomes CANCELLED. On the Funds page the used margin returns to what it was before the order.

### 7.2 MARKET order: fills at the ask or bid

1. Make sure the dashboard price is live (not stale).
2. On the ticket: BUY 1 lot, price type MARKET, product NRML, press BUY.
3. Expect: within a second the order turns COMPLETE. The fill price equals the best ask at that moment (best bid for a SELL), or the LTP when no depth is available.
4. Trades shows one trade `PT-YYYYMMDD-NNNNNN` with that price.
5. Positions shows a net quantity of 1 on CRUDEOIL18DEC26FUT with a multiplier of 100, and the P&L changes with each price move (live MTM). P&L is (LTP minus average price) times quantity times 100.
6. Funds shows the blocked margin as used margin and a lower available amount.
7. Close the position: SELL 1 lot MARKET NRML. Positions shows net quantity 0 and a realised P&L; Funds releases the margin and adds the realised P&L.
8. Optional rule checks: a LIMIT price that is not a multiple of the tick size, an MCX MIS order after the MCX square-off time (23:45 IST while the United States is on standard time, otherwise 23:20 IST), and a PAPER order with the market closed are rejected with a readable reason on the Orders page.

## 8. LIVE test order (acceptance 7)

This sends a real order to Zerodha. Use 1 lot of CRUDEOIL18DEC26FUT (or a cheaper instrument of your choice) and a LIMIT BUY price far below the market so it cannot fill. Keep enough commodity margin for one lot, or Kite will reject it for margin (that rejection is also a valid test of the error display).

1. Switch to LIVE (confirm the dialog). The ticket footer reads "LIVE: orders from this ticket go to Zerodha after a confirmation."
2. Ticket: BUY, quantity 1, LIMIT, product NRML, price about 5 percent below the current LTP, rounded to the tick size.
3. Press BUY. The dialog "Send LIVE order?" shows "LIVE: this sends a real order to Zerodha." and the full order summary. Check every field, then press "Send LIVE order".
4. Expect one of:
   - Accepted: a toast with the Zerodha order id. Within a second or two the order appears on the Orders page with status OPEN, delivered by the WebSocket order update (no manual refresh needed). Check the same order in Kite web; its tag starts with `RAMT`.
   - Rejected: a toast with a fixed sentence explaining the cause and next action, and Kite's own message in the detail (for example the static IP rule, insufficient margin, or a price outside the circuit band). Nothing is retried automatically.
5. Modify: on the Orders page press Modify, change the price (still far below the market), review, press "Send LIVE modification". The row and Kite web show the new price.
6. Cancel: press Cancel, then "Cancel LIVE order" in the dialog. The status becomes CANCELLED in the app and in Kite web.
7. Activity page: the order intent, outcome, the order updates and the cancel are listed, newest first.

## 9. Logout (acceptance 8)

1. Settings, press Logout.
2. Expect: the session card shows logged out, the chips show `Kite: not logged in` and `Feed: off`, live prices stop updating, and the data pages show the "Go to Settings" sentence again. If Kite could not be reached, a warning says the token stays valid at Kite until 06:00 IST.
3. Restart the app: it stays logged out.

## 10. Final checks

1. Open the newest log file in `%LOCALAPPDATA%\com.rustalgo.desktop\logs` and search it for "panic" and "ERROR". Note any hits with the time they happened.
2. Search the log for your API secret and for the access token value (if you noted it): neither must appear.
3. Close the app. Check in Task Manager that no `rustalgo.exe` process is left.

## 11. Known limitations of Phase 1

- Phase 2 features are not present: no straddle manager, scheduled entries, stop loss or target management, kill switch, P&L tracker or realtime log views beyond the Activity journal.
- The paper engine does not compute brokerage, taxes or other charges ("not calculated in Phase 1"). Margin for a new paper order comes from one Kite basket margin call, so PAPER orders need an active Kite session; if that call fails, the order is rejected.
- PAPER fills come only from live ticks. With the market closed, the feed off or a stale price (older than 10 seconds) paper orders do not fill. There is no partial fill simulation and no queue position model; a fill takes the whole quantity at the touch price plus the configured slippage ticks (default 0).
- MCX paper P&L needs a contract multiplier from the built-in table (CRUDEOIL 100, CRUDEOILM 10, NATURALGAS 1250, NATGASMINI 250, GOLD 100, GOLDM 10, SILVER 30, SILVERM 5). Paper orders on other MCX contracts are refused rather than guessed.
- CNC paper buys move into paper holdings at the next trading day rollover (a T+1 simplification). There is no corporate action, dividend or settlement holiday handling.
- Only regular DAY orders (MARKET, LIMIT, SL, SL-M; MIS, NRML, CNC) are supported. No AMO, IOC, iceberg, cover, bracket or GTT orders. LIVE MARKET and SL-M orders are sent with Kite market protection set to automatic.
- Currency (CDS, BCD) and NCO rows are imported but marked not tradable, and currency ticks are skipped by the feed parser.
- History needs the Kite historical data permission; without it the chart builds candles from live ticks only, starting from when the page opened.
- A LIVE order whose reply is lost (timeout or server error) shows as "unknown" until the WebSocket order update or a single follow-up orderbook read 2 seconds later resolves it. It is never resent.
- The access token is valid until 06:00 IST the next morning; after that the app shows the session as expired and you log in again. Logging in to the same Kite app elsewhere (for example OpenAlgo) can end this session; log in again here if the app reports that the session ended.
- Only one app instance runs at a time, and the debug and dev builds share one database.
- No installer is produced in these test builds (`--no-bundle`). The NSIS installer is configured but not part of Phase 1 testing.
