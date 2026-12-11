# RustAlgo

RustAlgo is a desktop trading app for Zerodha Kite Connect, built with Rust, Tauri v2, React, SQLite, Tailwind CSS and shadcn/ui. It is event-driven from end to end: market data, order updates, books, funds and P&L move by events, with no polling.

> **Status: version 1.0.1.** It covers Phase 1 (broker settings, Kite login, master contract, a realtime dashboard, books, the paper engine and test orders) and adds a charting platform and a Watchlist. Phase 2 (the straddle manager) is planned. Test in PAPER mode before trading LIVE.

## Features

### Phase 1 (released in 1.0.0)

- Broker settings: API key, API secret (kept in the operating system credential store) and redirect URL
- Kite Connect login with session reuse until the daily token expiry
- Master contract download into SQLite right after login, in the OpenAlgo symbol format
- Dashboard for the current-month CRUDEOIL future: live LTP, 5-level market depth and a history chart
- Funds, Orderbook, Tradebook, Positions and Holdings in LIVE and PAPER mode
- A small LIVE / PAPER toggle (LIVE by default) and a test order ticket with modify and cancel
- A paper trading engine built into the app (it does not use the Zerodha sandbox), filling orders on live ticks

### Charts and Watchlist (released in 1.0.1)

- A Charts page built on [openalgo-charts](https://github.com/marketcalls/openalgo-charts) 2.7.5, with history from the Kite historical API and live candles from the Kite WebSocket (no polling)
- Built-in indicators (113, including RSI, MACD and Supertrend), 90 drawing tools (trend lines, horizontal lines, Fibonacci tools, Elliott wave counts and more, with undo and redo), drawings kept per instrument, and chart types including Heikin Ashi, Renko, range bars, line break, point and figure and Kagi
- 16 intervals: the native Kite intervals (1m, 3m, 5m, 10m, 15m, 30m, 1h, 1d) plus 2m, 4m, 45m, 2h, 3h, 4h, weekly and monthly, built from whole Kite candles on exchange sessions (NSE from 09:15, MCX from 09:00) in IST; custom intervals through the interval dialog
- Scroll back for older history, preset ranges, Go to date, market status and an IST clock in the bottom bar, and screenshot and CSV export
- Bar replay with our own transport bar: play, pause, step back and forward, speed from 0.5x to 16x, jump to a date or a bar number, and exit back to live (Alt+R)
- A multi-chart grid of 1 to 16 charts with splitters, maximize and a linked crosshair; the layout, indicators and drawings are restored after a restart
- Pop-out chart windows (up to 8) for a second monitor, each with its own live data (Alt+P)
- A Watchlist page: several named watchlists stored in SQLite, symbols added through the instrument search, remove and reorder, and live LTP, change and change % from WebSocket ticks
- Launch a chart from Watchlist, Positions and Orders rows (the "Chart" action, a click on the symbol or a double-click on the row); Watchlist rows can also open in a pop-out window
- View only: there is no order entry or order management from a chart
- The chart theme follows the app theme (light by default, dark supported)
- Needs the Kite historical data add-on for history; without it, charts build candles from live ticks only

### Phase 2 (planned)

- Straddle manager: entry at a scheduled time, per-leg stop loss and target, combined stop loss and target, time exit, manual exits and a kill switch
- Live P&L tracker and realtime logs for both LIVE and PAPER mode

## Design principles

- **Event-driven, no polling.** Prices come only from the Kite WebSocket, order status only from WebSocket order updates, and books refresh only when an event asks for it.
- **Money as integer paise.** No floating point arithmetic for prices or P&L.
- **Secrets stay local.** The API secret and the daily access token live in the operating system credential store and never reach the UI or the logs.
- **OpenAlgo symbol format.** For example `NIFTY15DEC2625950CE`, `BANKNIFTY29DEC26FUT`, `CRUDEOIL18DEC26FUT`, with exchanges such as `NFO`, `BFO`, `MCX`, `NSE_INDEX` and `BSE_INDEX`.

## Tech stack

| Layer | Choice |
| --- | --- |
| Desktop shell | Tauri v2 |
| Backend | Rust, tokio, reqwest, tokio-tungstenite, rusqlite |
| Frontend | React 19, TypeScript, Vite, Tailwind CSS v4, shadcn/ui, openalgo-charts, lightweight-charts |
| Storage | SQLite (WAL) and the OS credential store |
| Broker | Zerodha Kite Connect v3 |

## Download

Installers for Windows (x64), macOS (separate Apple silicon and Intel builds, plus a universal build that runs on both) and Linux (x64 and ARM64; AppImage, deb and rpm) are built by GitHub Actions and attached to each release on the [Releases page](https://github.com/marketcalls/rustalgo/releases). The builds are not signed by a trusted certificate yet:

- Windows: if SmartScreen says "Windows protected your PC", choose More info, then Run anyway.
- macOS: after the first launch is blocked, open System Settings, Privacy and Security, and choose Open Anyway.
- Linux: a Secret Service keyring (GNOME Keyring or KWallet) is needed to save the API secret.

## Build from source

Prerequisites:

1. A Kite Connect app on the [Kite developer console](https://developers.kite.trade/) with the redirect URL `http://127.0.0.1:5000/zerodha/callback` (the same URL OpenAlgo uses; it can be changed in the app's Settings).
2. Rust stable (on Windows, the MSVC toolchain with the Visual Studio C++ build tools).
3. Node.js 22 or newer.
4. Platform libraries: WebView2 on Windows (included with Windows 11), nothing extra on macOS, and on Linux the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) plus `libdbus-1-dev`.

Run in development mode:

```
npm install
npm run tauri dev
```

Then open Settings, enter the API key and API secret, and log in with Kite. The step-by-step test plans are in [docs/phase1-testing.md](docs/phase1-testing.md) and, for charts and the Watchlist, [docs/charts-testing.md](docs/charts-testing.md).

Run the tests:

```
npm test
cd src-tauri
cargo test
```

## Documentation

- [docs/phase1-spec.md](docs/phase1-spec.md): the Phase 1 specification
- [docs/phase1-interfaces.md](docs/phase1-interfaces.md): module interfaces, IPC commands and events
- [docs/phase1-testing.md](docs/phase1-testing.md): manual test guide
- [docs/charts-spec.md](docs/charts-spec.md): the 1.0.1 Charts and Watchlist specification
- [docs/charts-interfaces.md](docs/charts-interfaces.md): the 1.0.1 commands, events, types and subscription owners
- [docs/charts-testing.md](docs/charts-testing.md): manual test guide for Charts and Watchlist (1.0.1)
- [docs/PRD.md](docs/PRD.md): first product requirements draft, to be rewritten for Phase 2
- [docs/releasing.md](docs/releasing.md): how the installers are built and how to make a release

## Disclaimer

RustAlgo is not affiliated with, endorsed by or sponsored by Zerodha. Trading in securities and derivatives involves a risk of loss. The software is provided as is, without warranty of any kind (see LICENSE). Test in PAPER mode first; you are responsible for every order placed in LIVE mode. Under the SEBI framework for retail algorithmic trading, order placement through the API may require a static IP registered on the Kite developer console.

## Acknowledgements

The symbol format and several design ideas come from [OpenAlgo](https://github.com/marketcalls/openalgo). RustAlgo is an independent implementation and contains no OpenAlgo source code.

Charts are drawn by [openalgo-charts](https://github.com/marketcalls/openalgo-charts) by OpenAlgo, used as an npm dependency under the Apache License 2.0. The Dashboard history chart uses [lightweight-charts](https://github.com/tradingview/lightweight-charts) by TradingView, also under the Apache License 2.0. Their notices are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), and the app shows the full license texts under Settings, Third-party licenses.

## License

MIT. See [LICENSE](LICENSE).
