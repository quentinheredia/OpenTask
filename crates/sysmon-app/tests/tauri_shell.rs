use sysmon_core::{PrivilegeMode, TelemetryCapabilities};

#[test]
fn get_capabilities_command_returns_telemetry_capabilities() {
    // The collector's probe answers: a second one would load eBPF twice.
    let mut app = sysmon_app::configure_builder(tauri::test::mock_builder())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock tauri app should build");
    #[allow(deprecated)]
    app.run_iteration(|_, _| {});

    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("mock webview window should build");

    let local_url = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };

    let response = tauri::test::get_ipc_response(
        &webview,
        tauri::webview::InvokeRequest {
            cmd: "get_capabilities".into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: local_url.parse().expect("valid local tauri url"),
            body: tauri::ipc::InvokeBody::default(),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        },
    )
    .expect("get_capabilities command should succeed");

    let caps: TelemetryCapabilities = response
        .deserialize()
        .expect("response should deserialize into TelemetryCapabilities");
    assert!(matches!(
        caps.privilege_mode,
        PrivilegeMode::StandardUser
            | PrivilegeMode::ElevatedAdminOrRoot
            | PrivilegeMode::AndroidSandboxed
            | PrivilegeMode::AndroidShizukuOrAdb
    ));
}

/// Without this Tauri falls back to `postMessage`, which sends each binary
/// frame as a JSON array of numbers.
#[test]
fn the_content_security_policy_allows_binary_ipc() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let csp = config["app"]["security"]["csp"].as_str().unwrap();
    let connect = csp
        .split(';')
        .find(|directive| directive.trim().starts_with("connect-src"))
        .expect("a connect-src directive");
    assert!(connect.contains("ipc:"), "Linux: {connect}");
    assert!(
        connect.contains("http://ipc.localhost"),
        "Windows: {connect}"
    );
}

/// Only Android has them, so a front end elsewhere shows nothing of the kind.
#[cfg(not(target_os = "android"))]
#[test]
fn there_is_no_device_overview_or_surface_off_android() {
    assert_eq!(answer_to("get_device_overview"), serde_json::Value::Null);
    assert_eq!(answer_to("get_surfaces"), serde_json::Value::Null);
}

fn answer_to(command: &str) -> serde_json::Value {
    let mut app = sysmon_app::configure_builder(tauri::test::mock_builder())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock tauri app should build");
    #[allow(deprecated)]
    app.run_iteration(|_, _| {});
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("mock webview window should build");
    let url = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    tauri::test::get_ipc_response(
        &webview,
        tauri::webview::InvokeRequest {
            cmd: command.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: url.parse().expect("valid local tauri url"),
            body: tauri::ipc::InvokeBody::default(),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        },
    )
    .expect("the command should succeed")
    .deserialize()
    .expect("JSON")
}
