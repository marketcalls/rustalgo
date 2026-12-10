# RustAlgo

RustAlgo is a desktop trading app for Zerodha Kite Connect, built with Rust, Tauri v2, React, SQLite, Tailwind CSS and shadcn/ui. It is event-driven from end to end: market data, order updates, books, funds and P&L move by events, with no polling.

> **Status: early development.** Phase 1 is being built. Do not use it for live trading yet.

## Features

### Phase 1 (in progress)

- Broker settings: API key, API secret (kept in the operating system credential store) and redirect URL
- Kite Connect login with session reuse until the daily token expiry
- Master contract download into SQLite right after login, in the OpenAlgo symbol format
- Dashboard for the current-month CRUDEOIL future: live LTP, 5-level market depth and a history chart
- Funds, Orderbook, Tradebook, Positions and Holdings in LIVE and PAPER mode
- A small LIVE / PAPER toggle (LIVE by default) and a test order ticket with modify and cancel
- A paper trading engine built into the app (it does not use the Zerodha sandbox), filling orders on live ticks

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
| Frontend | React 19, TypeScript, Vite, Tailwind CSS v4, shadcn/ui, lightweight-charts |
| Storage | SQLite (WAL) and the OS credential store |
| Broker | Zerodha Kite Connect v3 |

## Getting started

Prerequisites:

1. A Kite Connect app on the [Kite developer console](https://developers.kite.trade/) with the redirect URL `http://127.0.0.1:5000/zerodha/callback` (the same URL OpenAlgo uses; it can be changed in the app's Settings).
2. Rust stable (on Windows, the MSVC toolchain with the Visual Studio C++ build tools).
3. Node.js 20 or newer.
4. WebView2 (included with Windows 11).

Run in development mode:

```
npm install
npm run tauri dev
```

Then open Settings, enter the API key and API secret, and log in with Kite.

## Disclaimer

RustAlgo is not affiliated with, endorsed by or sponsored by Zerodha. Trading in securities and derivatives involves a risk of loss. The software is provided as is, without warranty of any kind (see LICENSE). Test in PAPER mode first; you are responsible for every order placed in LIVE mode. Under the SEBI framework for retail algorithmic trading, order placement through the API may require a static IP registered on the Kite developer console.

## Acknowledgements

The symbol format and several design ideas come from [OpenAlgo](https://github.com/marketcalls/openalgo). RustAlgo is an independent implementation and contains no OpenAlgo source code.

## License

MIT. See [LICENSE](LICENSE).
