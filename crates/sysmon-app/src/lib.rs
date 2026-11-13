//! Placeholder for the Tauri v2 desktop and Android app (Phase 1, task B0).
//! The mobile entry point (`#[cfg_attr(mobile, tauri::mobile_entry_point)]`)
//! goes on `run` once Tauri is a dependency.

pub fn run() {
    let mode = sysmon_core::PrivilegeMode::StandardUser;
    println!(
        "sysmon-app {}: the Tauri v2 shell lands in Phase 1, task B0 (starting as {mode:?})",
        env!("CARGO_PKG_VERSION")
    );
}
