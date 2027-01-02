//! Tauri v2 desktop and Android application shell for `sysmon`.

pub mod android;
pub mod commands;
pub mod export;
pub mod hud;

pub use commands::{
    dispatch_process_action, get_capabilities, get_history, get_process_details,
    get_process_history, get_static_catalog, parse_process_action, subscribe_telemetry,
    ActionErrorDto, ActionErrorKind, AppState, HistoryDto, ProcessHistoryDto, ProcessKeyDto,
};

use sysmon_core::{spawn_collector, CollectorConfig};
use tauri::Manager;

/// Attaches the telemetry collector in `.setup()` and registers `sysmon-app` IPC handlers.
pub fn configure_builder<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    configure_builder_with_config(builder, CollectorConfig::default())
}

/// Configurable version of [`configure_builder`] for custom tick intervals in tests or CLI wrappers.
pub fn configure_builder_with_config<R: tauri::Runtime>(
    builder: tauri::Builder<R>,
    config: CollectorConfig,
) -> tauri::Builder<R> {
    builder
        .setup(move |app| {
            let collector = spawn_collector(config.clone());
            app.manage(AppState { collector });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_capabilities,
            commands::subscribe_telemetry,
            commands::get_static_catalog,
            commands::get_history,
            commands::get_process_history,
            commands::get_process_details,
            commands::dispatch_process_action,
            android::get_device_overview,
            android::get_surfaces,
            android::set_surface,
            export::save_export,
            hud::open_hud,
            hud::close_hud,
            hud::set_hud_pinned,
            hud::show_main,
        ])
}

/// Desktop and Android entry point for the `sysmon` Tauri v2 shell.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = configure_builder(tauri::Builder::default());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android::init());
    builder
        .build(tauri::generate_context!())
        .expect("error while building sysmon tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app.try_state::<AppState>() {
                    state.collector.shutdown();
                }
            }
        });
}
