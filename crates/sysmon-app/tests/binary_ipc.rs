use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;
use sysmon_core::{StaticProcessInfo, SystemSnapshot};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};

fn local_url() -> tauri::Url {
    if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    }
    .parse()
    .expect("valid local tauri url")
}

fn invoke_json<W: AsRef<tauri::Webview<tauri::test::MockRuntime>>>(
    webview: &W,
    cmd: &str,
    payload: serde_json::Value,
) -> Result<tauri::ipc::InvokeResponseBody, serde_json::Value> {
    tauri::test::get_ipc_response(
        webview,
        tauri::webview::InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: local_url(),
            body: InvokeBody::Json(payload),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        },
    )
}

#[test]
fn subscribe_telemetry_streams_bincode_snapshot_and_validates_actions() {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let channel_id = CallbackFn(42);

    let builder = tauri::test::mock_builder().channel_interceptor(move |_wv, cb, _idx, body| {
        if cb == channel_id {
            if let InvokeResponseBody::Raw(bytes) = body {
                let _ = tx.send(bytes.clone());
            }
            return true;
        }
        false
    });

    let app = sysmon_app::configure_builder(builder)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock tauri app should build");

    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("mock webview window should build");

    invoke_json(
        &webview,
        "subscribe_telemetry",
        json!({ "channel": "__CHANNEL__:42" }),
    )
    .expect("subscribe_telemetry command should succeed");

    let bytes = rx
        .recv_timeout(Duration::from_secs(3))
        .expect("should receive at least one binary telemetry frame");

    let snapshot: SystemSnapshot =
        bincode::deserialize(&bytes).expect("frame bytes should deserialize as SystemSnapshot");

    if cfg!(feature = "mock-telemetry") {
        assert_eq!(snapshot.processes.len(), 800);
        assert_eq!(snapshot.new_static_procs.len(), 800);
    } else {
        assert!(!snapshot.processes.is_empty());
    }

    let invalid_action = invoke_json(
        &webview,
        "dispatch_process_action",
        json!({ "pid": 1000u32, "action": "explode" }),
    );
    let err = invalid_action.expect_err("unknown process action must fail");
    assert!(
        err.to_string().contains("unsupported process action"),
        "unexpected error payload: {err}"
    );

    let catalog_resp = invoke_json(&webview, "get_static_catalog", json!({}))
        .expect("get_static_catalog should succeed");
    let catalog: Vec<StaticProcessInfo> = catalog_resp
        .deserialize()
        .expect("catalog should deserialize");
    assert!(!catalog.is_empty());

    let history_resp =
        invoke_json(&webview, "get_history", json!({})).expect("get_history should succeed");
    let history: sysmon_app::HistoryDto = history_resp
        .deserialize()
        .expect("history dto should deserialize");
    assert_eq!(history.cpu_total_percent.len(), 120);
}
