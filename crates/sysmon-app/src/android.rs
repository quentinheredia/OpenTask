//! What only the Android app has: the device's own readings, and the surfaces
//! outside the app. On other systems the getters answer `null`.

use serde::{Deserialize, Serialize};
use sysmon_core::device::{read_device_overview, DeviceOverview};
use tauri::{AppHandle, Runtime};

/// Which surfaces outside the app are switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Surfaces {
    /// The lock screen card.
    pub card: bool,
    /// The floating overlay.
    pub overlay: bool,
}

/// What Android tells every app about the device, read now.
#[tauri::command]
pub async fn get_device_overview() -> Result<Option<DeviceOverview>, String> {
    tauri::async_runtime::spawn_blocking(read_device_overview)
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| format!("{err:#}"))
}

#[tauri::command]
pub async fn get_surfaces<R: Runtime>(app: AppHandle<R>) -> Result<Option<Surfaces>, String> {
    platform::get_surfaces(&app).await
}

/// Answers once the person has, when a permission is missing.
#[tauri::command]
pub async fn set_surface<R: Runtime>(
    app: AppHandle<R>,
    surface: String,
    on: bool,
) -> Result<Surfaces, String> {
    platform::set_surface(&app, surface, on).await
}

#[cfg(not(target_os = "android"))]
mod platform {
    use super::{AppHandle, Runtime, Surfaces};

    pub async fn get_surfaces<R: Runtime>(_: &AppHandle<R>) -> Result<Option<Surfaces>, String> {
        Ok(None)
    }

    pub async fn set_surface<R: Runtime>(
        _: &AppHandle<R>,
        surface: String,
        _: bool,
    ) -> Result<Surfaces, String> {
        Err(format!("only Android has the surface {surface}"))
    }
}

#[cfg(target_os = "android")]
pub use platform::init;

/// `SurfacesPlugin.kt`, which asks the person for the permissions.
#[cfg(target_os = "android")]
mod platform {
    use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
    use tauri::Manager;

    use super::{AppHandle, Runtime, Surfaces};

    struct SurfacesPlugin<R: Runtime>(PluginHandle<R>);

    pub fn init<R: Runtime>() -> TauriPlugin<R> {
        Builder::new("surfaces")
            .setup(|app, api| {
                let handle = api.register_android_plugin("dev.sysmon.app", "SurfacesPlugin")?;
                app.manage(SurfacesPlugin(handle));
                Ok(())
            })
            .build()
    }

    pub async fn get_surfaces<R: Runtime>(app: &AppHandle<R>) -> Result<Option<Surfaces>, String> {
        app.state::<SurfacesPlugin<R>>()
            .0
            .run_mobile_plugin_async("state", ())
            .await
            .map(Some)
            .map_err(|err| err.to_string())
    }

    pub async fn set_surface<R: Runtime>(
        app: &AppHandle<R>,
        surface: String,
        on: bool,
    ) -> Result<Surfaces, String> {
        #[derive(serde::Serialize)]
        struct Args {
            surface: String,
            on: bool,
        }
        app.state::<SurfacesPlugin<R>>()
            .0
            .run_mobile_plugin_async("setSurface", Args { surface, on })
            .await
            .map_err(|err| err.to_string())
    }
}
