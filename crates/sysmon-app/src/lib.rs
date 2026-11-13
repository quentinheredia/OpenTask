//! Tauri v2 desktop and Android application shell for `sysmon`.

pub mod commands;

pub use commands::get_capabilities;

/// Attaches `sysmon-app` IPC handlers to a Tauri builder.
///
/// Exposed publicly so integration tests can verify command serialization against
/// `tauri::test::mock_builder()`.
pub fn configure_builder<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder.invoke_handler(tauri::generate_handler![commands::get_capabilities])
}

/// Desktop and Android entry point for the `sysmon` Tauri v2 shell.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    configure_builder(tauri::Builder::default())
        .run(tauri::generate_context!())
        .expect("error while running sysmon tauri application");
}
