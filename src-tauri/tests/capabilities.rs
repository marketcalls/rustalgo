//! The command permissions (charts spec 2.6 and 4.5): the main window may call
//! every registered command, a pop-out chart window only the view-only set,
//! so a pop-out calling place_order is refused by Tauri's ACL.

use std::collections::BTreeSet;

use rustalgo_lib::command_names::APP_COMMANDS;

const LIB_RS: &str = include_str!("../src/lib.rs");
const MAIN_CAP: &str = include_str!("../capabilities/main.json");
const CHART_CAP: &str = include_str!("../capabilities/chart-windows.json");

fn allow(name: &str) -> String {
    format!("allow-{}", name.replace('_', "-"))
}

fn permissions(json: &str) -> BTreeSet<String> {
    let v: serde_json::Value = serde_json::from_str(json).expect("capability parses");
    v["permissions"]
        .as_array()
        .expect("permissions array")
        .iter()
        .map(|p| p.as_str().expect("permission is a string").to_string())
        .collect()
}

/// The command names inside `tauri::generate_handler![...]` in lib.rs.
fn registered() -> Vec<String> {
    let start = LIB_RS.find("generate_handler![").expect("handler list") + "generate_handler![".len();
    let end = start + LIB_RS[start..].find(']').expect("handler list end");
    LIB_RS[start..end]
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.rsplit("::").next().unwrap_or(s).to_string())
        .collect()
}

#[test]
fn manifest_lists_every_registered_command() {
    let listed: Vec<String> = APP_COMMANDS.iter().map(|s| s.to_string()).collect();
    assert_eq!(registered(), listed, "command_names.rs must equal generate_handler! in lib.rs");
}

#[test]
fn main_window_may_call_every_command() {
    let perms = permissions(MAIN_CAP);
    for name in APP_COMMANDS {
        assert!(perms.contains(&allow(name)), "main-window lacks {}", allow(name));
    }
}

#[test]
fn chart_windows_are_view_only() {
    let perms = permissions(CHART_CAP);
    let expected: BTreeSet<String> = [
        "core:event:allow-listen",
        "core:event:allow-unlisten",
        "allow-get-app-snapshot",
        "allow-get-session",
        "allow-get-md-status",
        "allow-get-latest-ticks",
        "allow-search-symbols",
        "allow-md-subscribe",
        "allow-md-unsubscribe",
        "allow-md-release-owner",
        "allow-md-release-window-owners",
        "allow-get-chart-bars",
        "allow-get-chart-window-init",
        "allow-set-chart-window-instrument",
        "allow-open-chart-window",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(perms, expected);
    for refused in [
        "place_order",
        "modify_order",
        "cancel_order",
        "set_mode",
        "save_broker_config",
        "logout",
        "start_login",
        "reset_paper_account",
        "add_watchlist_item",
        "remove_watchlist_item",
        "delete_watchlist",
    ] {
        assert!(APP_COMMANDS.contains(&refused), "{refused} is a registered command");
        assert!(!perms.contains(&allow(refused)), "chart-windows must not allow {refused}");
    }
}
