//! The HUD's commands, on Tauri's mock runtime. Opening it needs a real
//! window: the glass effect is applied to a native view, which mocks lack.
#![cfg(desktop)]

use sysmon_app::hud::{close_hud, set_hud_pinned, show_main};
use tauri::async_runtime::block_on;

#[test]
fn a_closed_hud_cannot_be_pinned_but_can_be_closed_again() {
    let app = tauri::test::mock_app();
    assert!(block_on(set_hud_pinned(app.handle().clone(), true)).is_err());
    block_on(close_hud(app.handle().clone())).expect("closing a closed HUD is fine");
}

#[test]
fn a_missing_main_window_is_reported() {
    let app = tauri::test::mock_app();
    let error = block_on(show_main(app.handle().clone())).unwrap_err();
    assert!(error.contains("no main window"), "{error}");
}
