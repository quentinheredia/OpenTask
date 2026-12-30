//! Android Tier 2: the privileged helper serves the `/proc` probe over a
//! local TCP port, and `HelperClient` is a `PlatformProbe` over it.
//! Runs on Linux, where `/proc` behaves as on Android.
#![cfg(target_os = "linux")]

use std::io::{self, Cursor};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::thread;

use sysmon_core::platform::helper_protocol::{
    read_message, serve, write_message, HelperClient, Request, Response, WireAction,
};
use sysmon_core::platform::linux::LinuxProbe;
use sysmon_core::platform::{
    is_permission_denied, is_process_replaced, PlatformProbe, ProcessAction,
};
use sysmon_core::{
    PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};

fn my_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

fn start_helper() -> SocketAddr {
    start_helper_with(LinuxProbe::new().unwrap(), my_uid())
}

fn start_helper_with(probe: impl PlatformProbe + 'static, app_uid: u32) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || serve(listener, probe, app_uid));
    address
}

#[test]
fn a_request_round_trips_through_the_framing() {
    let mut wire = Vec::new();
    let mut scratch = Vec::new();
    let key = ProcessKey {
        pid: 42,
        start_time_ticks: 7,
    };
    write_message(&mut wire, &Request::StaticInfo(key), &mut scratch).unwrap();

    assert_eq!(&wire[..4], &((wire.len() - 4) as u32).to_le_bytes());
    let decoded: Request = read_message(&mut Cursor::new(wire), &mut scratch).unwrap();
    assert!(matches!(decoded, Request::StaticInfo(k) if k == key));
}

#[test]
fn an_oversized_frame_is_refused_before_it_is_read() {
    let mut wire = u32::MAX.to_le_bytes().to_vec();
    wire.extend_from_slice(b"junk");
    let result: std::io::Result<Response> = read_message(&mut Cursor::new(wire), &mut Vec::new());
    assert!(result.is_err());
}

#[test]
fn the_client_lists_processes_served_by_the_helper() {
    let helper = start_helper();
    let mut client = HelperClient::connect(helper).unwrap();

    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    client.poll_fast_metrics(&mut system, &mut deltas).unwrap();

    assert_eq!(
        client.capabilities().privilege_mode,
        PrivilegeMode::AndroidShizukuOrAdb
    );
    assert!(client.capabilities().has_system_cpu);
    assert!(system.mem_total_bytes > 0);
    assert!(
        !system.cpu_per_core_percent.is_empty(),
        "the helper can read /proc/stat"
    );
    let me = deltas
        .iter()
        .find(|d| d.key.pid == std::process::id())
        .expect("the helper sees this process");

    let info = client.fetch_static_process_info(me.key).unwrap();
    assert!(info.name.starts_with("helper_protoco"), "{}", info.name);

    let details = client.fetch_process_details(me.key).unwrap();
    assert!(!details.threads.is_empty());
    assert!(details.sockets.is_some(), "the helper runs as this user");
}

#[test]
fn helper_errors_come_back_as_errors() {
    let helper = start_helper();
    let mut client = HelperClient::connect(helper).unwrap();

    let err = client
        .execute_action(
            ProcessKey {
                pid: 0,
                start_time_ticks: 1,
            },
            ProcessAction::Terminate,
        )
        .unwrap_err();
    assert!(format!("{err:#}").contains("not a process id"), "{err:#}");
    assert!(client
        .fetch_static_process_info(ProcessKey {
            pid: 2_000_000_000,
            start_time_ticks: 1
        })
        .is_err());
}

/// A probe whose every action the OS refuses.
struct RefusingProbe(LinuxProbe);

impl PlatformProbe for RefusingProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        self.0.capabilities()
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> anyhow::Result<()> {
        self.0.poll_fast_metrics(system_out, process_deltas)
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> anyhow::Result<StaticProcessInfo> {
        self.0.fetch_static_process_info(key)
    }

    fn fetch_process_details(&mut self, key: ProcessKey) -> anyhow::Result<ProcessDetails> {
        self.0.fetch_process_details(key)
    }

    fn execute_action(&self, _key: ProcessKey, _action: ProcessAction) -> anyhow::Result<()> {
        Err(io::Error::from(io::ErrorKind::PermissionDenied).into())
    }
}

#[test]
fn a_refused_action_is_still_a_permission_error_after_the_socket() {
    let helper = start_helper_with(RefusingProbe(LinuxProbe::new().unwrap()), my_uid());
    let client = HelperClient::connect(helper).unwrap();

    let key = ProcessKey {
        pid: 1,
        start_time_ticks: 1,
    };
    let err = client
        .execute_action(key, ProcessAction::Suspend)
        .unwrap_err();
    assert!(is_permission_denied(&err), "{err:#}");
    assert!(!is_process_replaced(&err), "{err:#}");
}

#[test]
fn an_action_through_the_helper_reaches_only_the_process_the_key_names() {
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let mut client = HelperClient::connect(start_helper()).unwrap();
    let mut deltas = Vec::new();
    client
        .poll_fast_metrics(&mut SystemMetrics::default(), &mut deltas)
        .unwrap();
    let key = deltas
        .iter()
        .find(|d| d.key.pid == child.id())
        .expect("child is listed")
        .key;

    let replaced = ProcessKey {
        start_time_ticks: key.start_time_ticks + 1,
        ..key
    };
    let err = client
        .execute_action(replaced, ProcessAction::ForceKill)
        .unwrap_err();
    assert!(is_process_replaced(&err), "{err:#}");
    assert!(!is_permission_denied(&err), "{err:#}");
    assert!(child.try_wait().unwrap().is_none(), "the child still runs");

    client
        .execute_action(key, ProcessAction::ForceKill)
        .unwrap();
    assert!(!child.wait().unwrap().success());
}

/// The helper outlives an update of the app, so it can meet an app that still
/// names a process by PID alone.
#[test]
fn an_action_that_names_only_a_pid_is_refused() {
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let mut stream = TcpStream::connect(start_helper()).unwrap();
    let mut scratch = Vec::new();
    let request = Request::Action {
        pid: child.id(),
        action: WireAction::ForceKill,
    };
    write_message(&mut stream, &request, &mut scratch).unwrap();

    let response: Response = read_message(&mut stream, &mut scratch).unwrap();
    assert!(matches!(response, Response::Action(Err(_))), "{response:?}");
    assert!(child.try_wait().unwrap().is_none(), "the child still runs");
    child.kill().unwrap();
    child.wait().unwrap();
}

/// Any app on the device can reach the port.
#[test]
fn the_helper_serves_only_the_user_it_was_started_for() {
    let helper = start_helper_with(LinuxProbe::new().unwrap(), my_uid() + 1);
    let mut client = HelperClient::connect(helper).unwrap();
    assert!(client
        .poll_fast_metrics(&mut SystemMetrics::default(), &mut Vec::new())
        .is_err());
}
