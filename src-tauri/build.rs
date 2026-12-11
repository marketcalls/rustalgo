// The app manifest declares every registered command, so a window may call a
// command only when one of its capabilities allows it: the main window gets
// them all, the view-only pop-out chart windows get the few they use
// (capabilities/chart-windows.json), the kite-login window none.

include!("src/command_names.rs");

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
