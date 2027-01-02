//! The mini HUD: a small translucent window that floats above other apps.
//! Only desktops have it; Android has its own overlay (`android`).

use tauri::{AppHandle, Runtime};

/// Opens the HUD, or brings it forward when it is already open.
///
/// `async` because building a window from a synchronous command deadlocks on
/// Windows.
#[tauri::command]
pub async fn open_hud<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    platform::open(&app)
}

#[tauri::command]
pub async fn close_hud<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    platform::close(&app)
}

/// Keeps the HUD above other windows, or lets them cover it.
#[tauri::command]
pub async fn set_hud_pinned<R: Runtime>(app: AppHandle<R>, pinned: bool) -> Result<(), String> {
    platform::set_pinned(&app, pinned)
}

/// Brings the main window forward, and reopens it when it was closed.
#[tauri::command]
pub async fn show_main<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    platform::show_main(&app)
}

#[cfg(desktop)]
mod platform {
    use super::{AppHandle, Runtime};
    use tauri::window::{Effect, EffectState, EffectsBuilder};
    use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

    /// The front end shows the HUD in the window with this label.
    const HUD: &str = "hud";
    const MAIN: &str = "main";
    const WIDTH: f64 = 432.0;
    const HEIGHT: f64 = 498.0;
    const CORNER_RADIUS: f64 = 16.0;

    pub fn open<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        if let Some(window) = app.get_webview_window(HUD) {
            return bring_forward(&window);
        }
        let glass = EffectsBuilder::new()
            .effects([Effect::HudWindow, Effect::Acrylic])
            .state(EffectState::Active)
            .radius(CORNER_RADIUS)
            .build();
        WebviewWindowBuilder::new(app, HUD, WebviewUrl::default())
            .title("sysmon HUD")
            .inner_size(WIDTH, HEIGHT)
            .resizable(false)
            .maximizable(false)
            .decorations(false)
            .transparent(true)
            .effects(glass)
            .always_on_top(true)
            .build()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    pub fn close<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        match app.get_webview_window(HUD) {
            Some(window) => window.close().map_err(|err| err.to_string()),
            None => Ok(()),
        }
    }

    pub fn set_pinned<R: Runtime>(app: &AppHandle<R>, pinned: bool) -> Result<(), String> {
        app.get_webview_window(HUD)
            .ok_or("the HUD is not open")?
            .set_always_on_top(pinned)
            .map_err(|err| err.to_string())
    }

    pub fn show_main<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        if let Some(window) = app.get_webview_window(MAIN) {
            return bring_forward(&window);
        }
        let config = app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == MAIN)
            .ok_or("there is no main window in tauri.conf.json")?;
        WebviewWindowBuilder::from_config(app, config)
            .and_then(|builder| builder.build())
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    fn bring_forward<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        window
            .unminimize()
            .and_then(|()| window.show())
            .and_then(|()| window.set_focus())
            .map_err(|err| err.to_string())
    }
}

#[cfg(not(desktop))]
mod platform {
    use super::{AppHandle, Runtime};

    const DESKTOP_ONLY: &str = "only desktops have the HUD window";

    pub fn open<R: Runtime>(_: &AppHandle<R>) -> Result<(), String> {
        Err(DESKTOP_ONLY.into())
    }

    pub fn close<R: Runtime>(_: &AppHandle<R>) -> Result<(), String> {
        Err(DESKTOP_ONLY.into())
    }

    pub fn set_pinned<R: Runtime>(_: &AppHandle<R>, _: bool) -> Result<(), String> {
        Err(DESKTOP_ONLY.into())
    }

    pub fn show_main<R: Runtime>(_: &AppHandle<R>) -> Result<(), String> {
        Err(DESKTOP_ONLY.into())
    }
}
