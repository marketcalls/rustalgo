//! RustAlgo backend (Phase 1, plus the 1.0.1 charts and watchlists).
//!
//! Startup (spec section 3):
//! 1. tracing to a rolling file in the app log dir (with redaction);
//! 2. open the database, run migrations, repair interrupted loads;
//! 3. create the event bus and start the UI emitter and the journal mirror
//!    before any actor can publish;
//! 4. create the handles (session, instruments, paper, market, books, orders),
//!    manage `AppState`;
//! 5. in the background: build the instrument index from the database, then
//!    try session reuse. Mode starts as LIVE. Nothing is emitted for the UI to
//!    miss: the UI subscribes to every event, then calls `get_app_snapshot`.

pub mod books;
pub mod chart_windows;
pub mod clock;
pub mod command_names;
pub mod commands;
pub mod db;
pub mod error;
pub mod events;
pub mod kite;
pub mod logging;
pub mod market;
pub mod money;
pub mod orders;
pub mod paper;
pub mod secrets;
pub mod state;
pub mod symbols;
pub mod types;

/// Product name, used in the window title and log messages.
pub const APP_NAME: &str = "RustAlgo";

use std::sync::Arc;

use tauri::{Manager, WindowEvent};

use crate::books::{BooksDeps, BooksHandle};
use crate::chart_windows::{is_chart_label, ChartWindows};
use crate::clock::{SharedClock, SystemClock};
use crate::db::journal::Journal;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::EventBus;
use crate::kite::instruments::{InstrumentDeps, InstrumentService};
use crate::kite::session::{SessionDeps, SessionHandle};
use crate::kite::KiteClient;
use crate::market::{MarketDataHandle, MarketDeps};
use crate::orders::{OrderDeps, OrderRouter};
use crate::paper::{PaperDeps, PaperHandle};
use crate::secrets::Secrets;
use crate::state::{AppState, ModeHandle};

/// Builds every handle and starts the background tasks. Separate from `run`
/// so the wiring is readable.
fn build_state(app: &tauri::AppHandle) -> AppResult<AppState> {
    let clock: SharedClock = Arc::new(SystemClock);

    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::internal("Could not find the app data folder.").with_detail(e.to_string()))?;
    let db = Db::open_in_dir(&data_dir, &clock)?;
    tracing::info!(path = %db.path().display(), "database ready");

    let bus = EventBus::new(clock.clone());
    // Start the consumers before anything publishes.
    events::spawn_ui_emitter(app.clone(), &bus);
    let journal = Journal::new(db.clone(), bus.clone());
    journal.spawn_mirror();

    let secrets = Secrets::os();
    let kite = KiteClient::new()?;
    let mode = ModeHandle::new(bus.clone());

    let session = SessionHandle::spawn(SessionDeps {
        app: app.clone(),
        db: db.clone(),
        bus: bus.clone(),
        clock: clock.clone(),
        secrets: secrets.clone(),
        kite: kite.clone(),
    });

    let instruments = InstrumentService::new(InstrumentDeps {
        db: db.clone(),
        bus: bus.clone(),
        clock: clock.clone(),
        kite: kite.clone(),
        session: session.clone(),
    });
    instruments.spawn_listener();

    let paper = PaperHandle::spawn(PaperDeps {
        db: db.clone(),
        bus: bus.clone(),
        clock: clock.clone(),
        journal: journal.clone(),
        kite: kite.clone(),
        session: session.clone(),
        instruments: instruments.clone(),
    });

    let market = MarketDataHandle::spawn(MarketDeps {
        db: db.clone(),
        bus: bus.clone(),
        clock: clock.clone(),
        kite: kite.clone(),
        session: session.clone(),
        instruments: instruments.clone(),
    });
    paper.attach_market(market.clone());

    let books = BooksHandle::spawn(BooksDeps {
        bus: bus.clone(),
        clock: clock.clone(),
        kite: kite.clone(),
        session: session.clone(),
        instruments: instruments.clone(),
        market: market.clone(),
        paper: paper.clone(),
    });

    let orders = OrderRouter::new(OrderDeps {
        db: db.clone(),
        bus: bus.clone(),
        clock: clock.clone(),
        kite: kite.clone(),
        session: session.clone(),
        instruments: instruments.clone(),
        paper: paper.clone(),
    });
    orders.spawn_followups();

    Ok(AppState {
        clock,
        bus,
        db,
        journal,
        secrets,
        kite,
        mode,
        session,
        instruments,
        market,
        books,
        orders,
        paper,
        chart_windows: ChartWindows::new(),
    })
}

/// Background startup work that may touch the network. Errors are logged; the
/// UI learns the outcome through events and `get_app_snapshot`.
async fn startup(state: AppState) {
    match state.instruments.load_from_db().await {
        Ok(()) => {}
        Err(e) if e.is_not_implemented() => tracing::debug!("instrument index load: {}", e.message),
        Err(e) => tracing::warn!(error = %e, "instrument index load failed"),
    }
    match state.session.startup().await {
        Ok(view) => tracing::info!(state = ?view.state, "session startup finished"),
        Err(e) if e.is_not_implemented() => tracing::debug!("session startup: {}", e.message),
        Err(e) => tracing::warn!(error = %e, "session startup failed"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // First plugin: a second launch only focuses the running main window.
        // Two backends on one database would fill paper orders twice, arm two
        // square-offs and open two Kite feeds.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .setup(|app| {
            if let Ok(log_dir) = app.path().app_log_dir() {
                logging::init(&log_dir);
            }
            tracing::info!(version = env!("CARGO_PKG_VERSION"), "{} starting", APP_NAME);
            let state = build_state(app.handle()).map_err(|e| {
                tracing::error!(error = %e, "startup failed");
                Box::new(e) as Box<dyn std::error::Error>
            })?;
            app.manage(state.clone());
            events::set_main_title(app.handle(), state.mode.get());
            tauri::async_runtime::spawn(startup(state));
            Ok(())
        })
        .on_window_event(|window, event| {
            let label = window.label();
            let is_main = label == "main";
            let is_chart = is_chart_label(label);
            match event {
                // Focus of the main window or a chart window is a triggering
                // event (for example the one retry of an unverified session).
                // Not a timer.
                WindowEvent::Focused(true) if is_main || is_chart => {
                    if let Some(state) = window.try_state::<AppState>() {
                        state.session.on_trigger();
                        state.market.retry_feed();
                    }
                }
                // The app exits with its main window: close every chart
                // window, or a pop-out would keep the backend alive alone.
                WindowEvent::CloseRequested { .. } if is_main => {
                    for (l, w) in window.app_handle().webview_windows() {
                        if is_chart_label(&l) {
                            if let Err(e) = w.destroy() {
                                tracing::warn!(label = %l, error = %e, "could not close a chart window");
                            }
                        }
                    }
                }
                // A chart window is gone: forget it and release its subscriptions.
                WindowEvent::Destroyed if is_chart => {
                    if let Some(state) = window.try_state::<AppState>() {
                        state.chart_windows.remove(label);
                        state.market.release_window_owners(label);
                        tracing::info!(label, "chart window closed");
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_snapshot,
            commands::session::get_broker_config,
            commands::session::save_broker_config,
            commands::session::start_login,
            commands::session::complete_login_from_url,
            commands::session::cancel_login,
            commands::session::logout,
            commands::session::get_session,
            commands::instruments::get_instruments_status,
            commands::instruments::download_instruments,
            commands::instruments::search_symbols,
            commands::instruments::get_dashboard_instrument,
            commands::instruments::get_default_dashboard_instrument,
            commands::instruments::set_dashboard_instrument,
            commands::market::md_subscribe,
            commands::market::md_unsubscribe,
            commands::market::get_md_status,
            commands::market::get_latest_ticks,
            commands::market::get_quotes,
            commands::market::get_ltp,
            commands::market::get_history,
            commands::market::md_release_owner,
            commands::market::md_release_window_owners,
            commands::market::get_chart_bars,
            commands::charts::open_chart_window,
            commands::charts::get_chart_window_init,
            commands::charts::set_chart_window_instrument,
            commands::charts::list_chart_windows,
            commands::watchlists::list_watchlists,
            commands::watchlists::get_watchlist,
            commands::watchlists::create_watchlist,
            commands::watchlists::rename_watchlist,
            commands::watchlists::delete_watchlist,
            commands::watchlists::reorder_watchlists,
            commands::watchlists::add_watchlist_item,
            commands::watchlists::remove_watchlist_item,
            commands::watchlists::reorder_watchlist_items,
            commands::mode::get_mode,
            commands::mode::set_mode,
            commands::books::get_book,
            commands::books::refresh_books,
            commands::orders::place_order,
            commands::orders::modify_order,
            commands::orders::cancel_order,
            commands::paper::get_paper_account,
            commands::paper::reset_paper_account,
            commands::journal::get_journal,
        ])
        .run(tauri::generate_context!())
        .expect("error while running RustAlgo");
}
