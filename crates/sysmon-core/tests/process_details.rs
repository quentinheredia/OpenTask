//! The inspector's cold-path query against the test process itself: its open
//! sockets and its threads.
#![cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]

use std::collections::HashSet;
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sysmon_core::platform::{create_native_probe, NativeProbe, PlatformProbe};
use sysmon_core::{ProcessKey, SocketInfo, SocketProtocol, SystemMetrics, TcpState};

fn probe_and_own_key() -> (NativeProbe, ProcessKey) {
    let mut probe = create_native_probe().unwrap();
    let mut deltas = Vec::new();
    probe
        .poll_fast_metrics(&mut SystemMetrics::default(), &mut deltas)
        .unwrap();
    let me = deltas
        .iter()
        .find(|d| d.key.pid == std::process::id())
        .expect("the probe lists the test process");
    (probe, me.key)
}

fn own_sockets() -> Vec<SocketInfo> {
    let (mut probe, key) = probe_and_own_key();
    probe
        .fetch_process_details(key)
        .unwrap()
        .sockets
        .expect("a process may always read its own sockets")
}

#[test]
fn a_listener_and_its_connection_are_listed_with_addresses_and_states() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = listener.local_addr().unwrap().to_string();
    let client = TcpStream::connect(&server).unwrap();
    let (_accepted, _) = listener.accept().unwrap();
    let client = client.local_addr().unwrap().to_string();

    let sockets = own_sockets();
    let find = |local: &str, remote: Option<&str>| {
        sockets
            .iter()
            .find(|s| s.local_addr == local && s.remote_addr.as_deref() == remote)
            .unwrap_or_else(|| panic!("no socket {local} -> {remote:?} in {sockets:#?}"))
    };

    let listening = find(&server, None);
    assert_eq!(listening.protocol, SocketProtocol::Tcp);
    assert_eq!(listening.state, Some(TcpState::Listen));
    let connected = find(&client, Some(&server));
    assert_eq!(connected.protocol, SocketProtocol::Tcp);
    assert_eq!(connected.state, Some(TcpState::Established));
}

#[test]
fn a_udp_socket_has_no_state() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let local = socket.local_addr().unwrap().to_string();

    let sockets = own_sockets();
    let udp = sockets
        .iter()
        .find(|s| s.protocol == SocketProtocol::Udp && s.local_addr == local)
        .unwrap_or_else(|| panic!("no UDP socket {local} in {sockets:#?}"));
    assert_eq!(udp.state, None);
    assert_eq!(udp.remote_addr, None);
}

#[test]
fn an_ipv6_listener_is_listed_in_brackets() {
    let Ok(listener) = TcpListener::bind("[::1]:0") else {
        return; // this machine has no IPv6
    };
    let local = listener.local_addr().unwrap().to_string();
    let sockets = own_sockets();
    assert!(
        sockets.iter().any(|s| s.protocol == SocketProtocol::Tcp6
            && s.local_addr == local
            && s.state == Some(TcpState::Listen)),
        "no TCP6 listener {local} in {sockets:#?}"
    );
}

#[test]
fn every_thread_is_listed_busiest_first() {
    let (stop, stopped) = mpsc::channel::<()>();
    let sleeper = std::thread::spawn(move || stopped.recv());
    let spin_until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < spin_until {
        std::hint::spin_loop();
    }

    let (mut probe, key) = probe_and_own_key();
    let threads = probe.fetch_process_details(key).unwrap().threads;
    let tids: HashSet<u32> = threads.iter().map(|t| t.tid).collect();
    assert!(threads.len() >= 2, "{threads:?}");
    assert_eq!(tids.len(), threads.len(), "thread ids are unique");
    assert!(threads.iter().all(|t| b"RSTZ".contains(&t.state_code)));
    assert!(
        threads[0].cpu_time_ms >= 100,
        "a thread spun for 200 ms: {threads:?}"
    );
    assert!(threads.is_sorted_by(|a, b| a.cpu_time_ms >= b.cpu_time_ms));

    drop(stop);
    let _ = sleeper.join();
}

#[test]
fn a_reused_pid_is_refused() {
    let (mut probe, mut key) = probe_and_own_key();
    key.start_time_ticks += 1;
    assert!(probe.fetch_process_details(key).is_err());
}

#[test]
fn the_probe_says_it_has_a_socket_table() {
    assert!(
        create_native_probe()
            .unwrap()
            .capabilities()
            .has_socket_table
    );
}
