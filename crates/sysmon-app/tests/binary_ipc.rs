use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;
use sysmon_core::{ProcessDetails, StaticProcessInfo, SystemSnapshot};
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

    let mut app = sysmon_app::configure_builder_with_config(
        builder,
        sysmon_core::CollectorConfig {
            tick_interval: Duration::from_millis(50),
            channel_capacity: 16,
        },
    )
    .build(tauri::test::mock_context(tauri::test::noop_assets()))
    .expect("mock tauri app should build");

    #[allow(deprecated)]
    app.run_iteration(|_, _| {});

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
        json!({ "pid": 1000u32, "startTimeTicks": "1", "action": "explode" }),
    );
    let err = invalid_action.expect_err("unknown process action must fail");
    assert!(
        err.to_string().contains("unsupported process action"),
        "unexpected error payload: {err}"
    );
    assert_eq!(err["kind"], "Failed");

    let catalog_resp = invoke_json(&webview, "get_static_catalog", json!({}))
        .expect("get_static_catalog should succeed");
    let catalog: Vec<StaticProcessInfo> = match catalog_resp {
        InvokeResponseBody::Raw(bytes) => {
            bincode::deserialize(&bytes).expect("raw catalog bytes should deserialize")
        }
        other => panic!("expected raw bincode catalog payload, got {other:?}"),
    };
    assert!(!catalog.is_empty());

    let history_resp =
        invoke_json(&webview, "get_history", json!({})).expect("get_history should succeed");
    let history: sysmon_app::HistoryDto = history_resp
        .deserialize()
        .expect("history dto should deserialize");
    // 50 ms ticks: only a few frames exist yet, and only those are sent.
    let samples = history.cpu_total_percent.len();
    assert!((1..120).contains(&samples), "{samples} samples");

    // Live, the test process is the one whose details are always readable.
    let first_key = snapshot
        .processes
        .iter()
        .find(|p| p.key.pid == std::process::id())
        .unwrap_or(&snapshot.processes[0])
        .key;
    // Start times go over JSON as strings: a Windows FILETIME exceeds 2^53.
    let start_time = first_key.start_time_ticks.to_string();
    let proc_hist_resp = invoke_json(
        &webview,
        "get_process_history",
        json!({ "pid": first_key.pid, "startTimeTicks": start_time }),
    )
    .expect("get_process_history should succeed");
    let proc_hist: Option<sysmon_app::ProcessHistoryDto> = proc_hist_resp
        .deserialize()
        .expect("process history should deserialize");
    let proc_hist = proc_hist.expect("a live process has a history");
    assert_eq!(proc_hist.key.start_time_ticks, start_time);

    let details: ProcessDetails = invoke_json(
        &webview,
        "get_process_details",
        json!({ "pid": first_key.pid, "startTimeTicks": start_time }),
    )
    .expect("get_process_details should succeed")
    .deserialize()
    .expect("process details should deserialize");
    assert!(!details.threads.is_empty());
    if cfg!(feature = "mock-telemetry") {
        assert!(!details.sockets.expect("the mock has sockets").is_empty());
    }

    let exited = invoke_json(
        &webview,
        "get_process_details",
        json!({ "pid": first_key.pid, "startTimeTicks": "1" }),
    );
    assert!(exited.is_err(), "another start time is another process");

    // One off, which a JSON number would round away on Windows. Harmless,
    // should it ever get through: live, this is the test process.
    let replaced = invoke_json(
        &webview,
        "dispatch_process_action",
        json!({
            "pid": first_key.pid,
            "startTimeTicks": (first_key.start_time_ticks + 1).to_string(),
            "action": "resume",
        }),
    )
    .expect_err("the PID belongs to another process");
    assert_eq!(replaced["kind"], "ProcessReplaced", "{replaced}");
    invoke_json(
        &webview,
        "dispatch_process_action",
        json!({ "pid": first_key.pid, "startTimeTicks": start_time, "action": "resume" }),
    )
    .expect("the process the key names is resumed");

    let unreadable = invoke_json(
        &webview,
        "dispatch_process_action",
        json!({ "pid": first_key.pid, "startTimeTicks": "soon", "action": "resume" }),
    )
    .expect_err("a start time is a number");
    assert_eq!(unreadable["kind"], "Failed", "{unreadable}");
}

/// The default build runs the host's own probe; the mock is opt-in.
#[cfg(not(feature = "mock-telemetry"))]
mod live {
    use super::*;
    use sysmon_core::platform::{create_native_probe, PlatformProbe};
    use sysmon_core::{spawn_collector, CollectorConfig, ProcessDelta, SystemMetrics};

    #[test]
    fn frames_come_from_the_native_probe_and_hold_only_sane_numbers() {
        let collector = spawn_collector(CollectorConfig {
            tick_interval: Duration::from_millis(50),
            channel_capacity: 16,
        });
        let mut rx = collector.subscribe();
        let expected = create_native_probe().unwrap().capabilities();

        for _ in 0..5 {
            let bytes = bincode::serialize(&*rx.blocking_recv().unwrap()).unwrap();
            let frame: SystemSnapshot = bincode::deserialize(&bytes).unwrap();
            assert_eq!(frame.capabilities.privilege_mode, expected.privilege_mode);
            assert!(frame
                .processes
                .iter()
                .any(|p| p.key.pid == std::process::id()));

            let system = &frame.system;
            assert!((0.0..=100.0).contains(&system.cpu_total_percent));
            assert!(system
                .cpu_per_core_percent
                .iter()
                .all(|core| (0.0..=100.0).contains(core)));
            assert!(system.temp_celsius.is_none_or(f32::is_finite));
            for process in &frame.processes {
                assert!(
                    process.cpu_usage_percent.is_finite() && process.cpu_usage_percent >= 0.0,
                    "{process:?}"
                );
                // Only macOS withholds readings, and then all of them.
                if cfg!(target_os = "macos") && !process.is_measured() {
                    let bytes = |delta: &ProcessDelta| bincode::serialize(delta).unwrap();
                    assert_eq!(bytes(process), bytes(&ProcessDelta::withheld(process.key)));
                    continue;
                }
                assert!(b"RSTZ".contains(&process.state_code), "{process:?}");
                if !frame.capabilities.has_per_pid_network {
                    assert_eq!((process.net_rx_bps, process.net_tx_bps), (0, 0));
                }
            }
        }
    }

    #[test]
    fn a_refused_action_tells_the_ui_it_was_permissions() {
        // `System` on Windows, init on Linux, where root may signal it.
        let protected = if cfg!(windows) { 4 } else { 1 };
        #[cfg(target_os = "linux")]
        if std::fs::metadata("/proc/self").is_ok_and(|me| {
            use std::os::unix::fs::MetadataExt;
            me.uid() == 0
        }) {
            return;
        }
        let mut deltas = Vec::new();
        create_native_probe()
            .unwrap()
            .poll_fast_metrics(&mut SystemMetrics::default(), &mut deltas)
            .unwrap();
        let key = deltas
            .iter()
            .find(|d| d.key.pid == protected)
            .expect("the protected process is listed")
            .key;
        let mut app = sysmon_app::configure_builder(tauri::test::mock_builder())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        #[allow(deprecated)]
        app.run_iteration(|_, _| {});
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();

        let err = invoke_json(
            &webview,
            "dispatch_process_action",
            json!({
                "pid": key.pid,
                "startTimeTicks": key.start_time_ticks.to_string(),
                "action": "priority:0",
            }),
        )
        .unwrap_err();
        assert_eq!(err["kind"], "PermissionDenied", "{err}");
    }
}

#[cfg(feature = "mock-telemetry")]
#[test]
fn golden_mock_tick1_fixture_matches_deterministic_collector() {
    let collector = sysmon_core::spawn_collector(sysmon_core::CollectorConfig {
        tick_interval: Duration::from_millis(50),
        channel_capacity: 16,
    });
    let mut rx = collector.subscribe();
    let frame = rx.blocking_recv().expect("collector emits first frame");
    assert_eq!(frame.processes.len(), 800);
    assert_eq!(frame.new_static_procs.len(), 800);

    let expected_bytes = bincode::serialize(&*frame).expect("frame serializes cleanly");
    let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("ui/src/ipc/__fixtures__/mock-tick1.bin");

    if fixture_path.exists() {
        let on_disk = std::fs::read(&fixture_path).expect("fixture should be readable");
        assert_eq!(
            on_disk, expected_bytes,
            "golden mock-tick1.bin fixture drifted from sysmon-core mock tick 1"
        );
    } else {
        std::fs::create_dir_all(fixture_path.parent().expect("fixture parent"))
            .expect("create fixture directory");
        std::fs::write(&fixture_path, &expected_bytes).expect("write golden fixture");
    }
}
