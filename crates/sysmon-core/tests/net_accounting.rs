//! Per-process network bytes from eBPF on Linux and ETW on Windows, measured
//! on this process's own loopback traffic.
//!
//! Both need privileges, and eBPF the host's PID namespace. Without them the
//! probe must still start and say that it does not measure the network.
//! `SYSMON_REQUIRE_NET=1` (`Linux/ebpf/test.sh`, CI) fails the tests instead
//! of accepting that.
#![cfg(any(all(target_os = "linux", feature = "ebpf"), target_os = "windows"))]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sysmon_core::platform::{create_native_probe, NativeProbe, PlatformProbe};
use sysmon_core::{ProcessDelta, SystemMetrics};

/// Long enough for the counters to have everything sent before. ETW delivers
/// its events in batches.
const SETTLE: Duration = Duration::from_millis(if cfg!(windows) { 1_000 } else { 100 });

/// The counters are per process, so only one test may send at a time.
static NETWORK: Mutex<()> = Mutex::new(());

struct Meter {
    probe: NativeProbe,
    deltas: Vec<ProcessDelta>,
    sampled_at: Instant,
    _alone: MutexGuard<'static, ()>,
}

impl Meter {
    /// `None` where the network is not measured, after checking that the probe says so.
    fn start() -> Option<Self> {
        let alone = NETWORK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut meter = Self {
            probe: create_native_probe().expect("the probe starts with or without privileges"),
            deltas: Vec::new(),
            sampled_at: Instant::now(),
            _alone: alone,
        };
        meter.sample();
        if meter.probe.capabilities().has_per_pid_network {
            return Some(meter);
        }
        assert!(
            std::env::var_os("SYSMON_REQUIRE_NET").is_none(),
            "per-process network is required here but is not measured"
        );
        assert!(meter
            .deltas
            .iter()
            .all(|d| (d.net_rx_bps, d.net_tx_bps) == (0, 0)));
        None
    }

    /// This process's (received, sent) bytes since the previous sample.
    fn sample(&mut self) -> (f64, f64) {
        std::thread::sleep(SETTLE);
        let elapsed = self.sampled_at.elapsed().as_secs_f64();
        self.sampled_at = Instant::now();
        self.probe
            .poll_fast_metrics(&mut SystemMetrics::default(), &mut self.deltas)
            .unwrap();
        let me = self
            .deltas
            .iter()
            .find(|d| d.key.pid == std::process::id())
            .unwrap();
        (
            me.net_rx_bps as f64 * elapsed,
            me.net_tx_bps as f64 * elapsed,
        )
    }
}

fn assert_about(measured: f64, expected: usize, what: &str) {
    let ratio = measured / expected as f64;
    assert!(
        (0.8..1.2).contains(&ratio),
        "{what}: measured {measured:.0} bytes, expected about {expected}"
    );
}

#[test]
fn tcp_bytes_are_counted_in_both_directions() {
    let Some(mut meter) = Meter::start() else {
        return;
    };
    const BYTES: usize = 1 << 20;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut server, _) = listener.accept().unwrap();
    let reader = std::thread::spawn(move || {
        let mut received = vec![0u8; BYTES];
        server.read_exact(&mut received).unwrap();
    });
    client.write_all(&vec![7u8; BYTES]).unwrap();
    reader.join().unwrap();

    let (received, sent) = meter.sample();
    assert_about(received, BYTES, "TCP received");
    assert_about(sent, BYTES, "TCP sent");
}

fn udp_round(meter: &mut Meter, sender: &UdpSocket, to: &str, receiver: &UdpSocket) {
    const DATAGRAMS: usize = 200;
    const BYTES: usize = 1_000;
    let mut buf = [0u8; 2_000];
    for _ in 0..DATAGRAMS {
        assert_eq!(sender.send_to(&[7u8; BYTES], to).unwrap(), BYTES);
        // Looking without taking must not count.
        receiver.peek_from(&mut buf).unwrap();
        assert_eq!(receiver.recv_from(&mut buf).unwrap().0, BYTES);
    }
    let (received, sent) = meter.sample();
    assert_about(received, DATAGRAMS * BYTES, "UDP received");
    assert_about(sent, DATAGRAMS * BYTES, "UDP sent");
}

#[test]
fn udp_bytes_are_counted_once() {
    let Some(mut meter) = Meter::start() else {
        return;
    };
    let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = receiver.local_addr().unwrap().port();
    let v4 = UdpSocket::bind("127.0.0.1:0").unwrap();
    udp_round(&mut meter, &v4, &format!("127.0.0.1:{port}"), &receiver);

    let Ok(v6) = UdpSocket::bind("[::]:0") else {
        return; // this machine has no IPv6
    };
    // Linux passes this one through both its IPv6 and IPv4 send paths. On
    // Windows, Rust's IPv6 sockets do not send to IPv4 addresses.
    if cfg!(target_os = "linux") {
        let to = format!("[::ffff:127.0.0.1]:{port}");
        udp_round(&mut meter, &v6, &to, &receiver);
    }
    let receiver = UdpSocket::bind("[::1]:0").unwrap();
    let to = receiver.local_addr().unwrap().to_string();
    udp_round(&mut meter, &v6, &to, &receiver);
}

#[test]
fn an_idle_process_has_no_traffic() {
    let Some(mut meter) = Meter::start() else {
        return;
    };
    meter.sample();
    assert_eq!(meter.sample(), (0.0, 0.0));
}

/// Runs `test` on a thread that is not an administrator, as a program
/// started without elevation is not.
#[cfg(windows)]
fn without_administrator_rights(test: impl FnOnce() + Send + 'static) {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, ImpersonateLoggedOnUser,
        WinBuiltinAdministratorsSid, DISABLE_MAX_PRIVILEGE, SECURITY_MAX_SID_SIZE,
        SID_AND_ATTRIBUTES, TOKEN_ALL_ACCESS,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let run = move || {
        let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
        let mut sid_bytes = SECURITY_MAX_SID_SIZE;
        let (mut ours, mut restricted): (HANDLE, HANDLE) = (null_mut(), null_mut());
        // SAFETY: every pointer is to a live local of the type the call wants.
        unsafe {
            let administrators = sid.as_mut_ptr().cast();
            assert_ne!(
                CreateWellKnownSid(
                    WinBuiltinAdministratorsSid,
                    null_mut(),
                    administrators,
                    &mut sid_bytes
                ),
                0
            );
            assert_ne!(
                OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut ours),
                0
            );
            let disabled = SID_AND_ATTRIBUTES {
                Sid: administrators,
                Attributes: 0,
            };
            assert_ne!(
                CreateRestrictedToken(
                    ours,
                    DISABLE_MAX_PRIVILEGE,
                    1,
                    &disabled,
                    0,
                    null_mut(),
                    0,
                    null_mut(),
                    &mut restricted
                ),
                0
            );
            // Ends with the thread.
            assert_ne!(ImpersonateLoggedOnUser(restricted), 0);
            CloseHandle(restricted);
            CloseHandle(ours);
        }
        test();
    };
    std::thread::spawn(run).join().unwrap();
}

#[cfg(windows)]
#[test]
fn without_administrator_rights_the_probe_starts_but_does_not_measure() {
    let _alone = NETWORK.lock().unwrap_or_else(PoisonError::into_inner);
    without_administrator_rights(|| {
        let mut probe = create_native_probe().unwrap();
        assert!(!probe.capabilities().has_per_pid_network);
        let mut deltas = Vec::new();
        probe
            .poll_fast_metrics(&mut SystemMetrics::default(), &mut deltas)
            .unwrap();
        assert!(!deltas.is_empty());
        assert!(deltas
            .iter()
            .all(|d| (d.net_rx_bps, d.net_tx_bps) == (0, 0)));
    });
}

/// Windows has room for few kernel trace sessions, so there is one for all.
#[cfg(windows)]
#[test]
fn the_probe_started_last_measures_and_the_earlier_one_says_it_no_longer_does() {
    let Some(first) = Meter::start() else {
        return;
    };
    let second = create_native_probe().unwrap();
    assert!(second.capabilities().has_per_pid_network);
    std::thread::sleep(SETTLE);
    assert!(!first.probe.capabilities().has_per_pid_network);

    // Dropping the first leaves the second's session alone. Keep the lock, or
    // the next test's probe would take the session.
    let Meter { probe, _alone, .. } = first;
    drop(probe);
    std::thread::sleep(SETTLE);
    assert!(second.capabilities().has_per_pid_network);
    drop(second);
}
