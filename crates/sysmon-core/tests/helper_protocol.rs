//! Android Tier 2: the privileged helper serves the `/proc` probe over an
//! abstract Unix socket, and `HelperClient` is a `PlatformProbe` over it.
//! Runs on Linux, where abstract sockets and `/proc` behave as on Android.
#![cfg(target_os = "linux")]

use std::io::Cursor;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::thread;

use sysmon_core::platform::helper_protocol::{
    read_message, serve, write_message, HelperClient, Request, Response,
};
use sysmon_core::platform::linux::LinuxProbe;
use sysmon_core::platform::{PlatformProbe, ProcessAction};
use sysmon_core::{PrivilegeMode, ProcessKey, SystemMetrics};

fn start_helper(name: &str) {
    let addr = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
    let listener = UnixListener::bind_addr(&addr).unwrap();
    thread::spawn(move || serve(listener, LinuxProbe::new().unwrap()));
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
    let name = format!("sysmon_test_helper_poll_{}", std::process::id());
    start_helper(&name);
    let mut client = HelperClient::connect(name.as_bytes()).unwrap();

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
    let name = format!("sysmon_test_helper_err_{}", std::process::id());
    start_helper(&name);
    let mut client = HelperClient::connect(name.as_bytes()).unwrap();

    let err = client
        .execute_action(0, ProcessAction::Terminate)
        .unwrap_err();
    assert!(format!("{err:#}").contains("not a process id"), "{err:#}");
    assert!(client
        .fetch_static_process_info(ProcessKey {
            pid: 2_000_000_000,
            start_time_ticks: 1
        })
        .is_err());
}
