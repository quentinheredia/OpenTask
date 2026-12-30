//! Per-process network bytes from eBPF, measured on this process's own
//! loopback traffic.
//!
//! Loading eBPF needs privileges and the host's PID namespace. Without them
//! the probe must still start and say that it does not measure the network.
//! `SYSMON_REQUIRE_EBPF=1` (`Linux/ebpf/test.sh`, CI) fails the tests instead
//! of accepting that.
#![cfg(all(target_os = "linux", feature = "ebpf"))]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sysmon_core::platform::linux::LinuxProbe;
use sysmon_core::platform::PlatformProbe;
use sysmon_core::{ProcessDelta, SystemMetrics};

/// The counters are per process, so only one test may send at a time.
static NETWORK: Mutex<()> = Mutex::new(());

struct Meter {
    probe: LinuxProbe,
    deltas: Vec<ProcessDelta>,
    sampled_at: Instant,
    _alone: MutexGuard<'static, ()>,
}

impl Meter {
    /// `None` where eBPF is not available, after checking that the probe says so.
    fn start() -> Option<Self> {
        let alone = NETWORK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut meter = Self {
            probe: LinuxProbe::new().expect("the probe starts with or without eBPF"),
            deltas: Vec::new(),
            sampled_at: Instant::now(),
            _alone: alone,
        };
        meter.sample();
        if meter.probe.capabilities().has_per_pid_network {
            return Some(meter);
        }
        assert!(
            std::env::var_os("SYSMON_REQUIRE_EBPF").is_none(),
            "eBPF is required here but did not load"
        );
        assert!(meter
            .deltas
            .iter()
            .all(|d| (d.net_rx_bps, d.net_tx_bps) == (0, 0)));
        None
    }

    /// This process's (received, sent) bytes since the previous sample.
    fn sample(&mut self) -> (f64, f64) {
        // Long enough for the clock's error not to matter.
        std::thread::sleep(Duration::from_millis(100));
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
    // The kernel passes this one through both its IPv6 and IPv4 send paths.
    udp_round(
        &mut meter,
        &v6,
        &format!("[::ffff:127.0.0.1]:{port}"),
        &receiver,
    );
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
