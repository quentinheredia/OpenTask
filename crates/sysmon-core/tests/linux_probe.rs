//! The Linux probe against the real `/proc` of the machine running the test.
#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use sysmon_core::platform::linux::LinuxProbe;
use sysmon_core::platform::PlatformProbe;
use sysmon_core::{ProcessDelta, SystemMetrics};

fn own(deltas: &[ProcessDelta]) -> ProcessDelta {
    let pid = std::process::id();
    *deltas
        .iter()
        .find(|d| d.key.pid == pid)
        .expect("the probe lists the test process itself")
}

#[test]
fn the_test_process_is_listed_with_its_memory_and_threads() {
    let mut probe = LinuxProbe::new().unwrap();
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();

    let me = own(&deltas);
    assert!(me.rss_bytes > 0);
    assert!(me.virtual_bytes >= me.rss_bytes);
    assert!(me.thread_count >= 1);
    assert!(me.key.start_time_ticks > 0);
    assert!(deltas.iter().any(|d| d.key.pid == 1), "init is visible");
}

#[test]
fn system_metrics_come_from_the_kernel() {
    let mut probe = LinuxProbe::new().unwrap();
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();

    assert!(system.mem_total_bytes > 0);
    assert!(system.mem_used_bytes <= system.mem_total_bytes);
    assert_eq!(
        system.mem_used_bytes + system.mem_available_bytes,
        system.mem_total_bytes
    );
    assert!(!system.cpu_per_core_percent.is_empty());
    assert!(system.uptime_secs > 0);
}

#[test]
fn a_busy_thread_shows_up_as_cpu_usage_of_this_process() {
    let mut probe = LinuxProbe::new().unwrap();
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();

    let spin_until = Instant::now() + Duration::from_millis(400);
    let mut spins = 0u64;
    while Instant::now() < spin_until {
        spins = std::hint::black_box(spins.wrapping_add(1));
    }
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();

    let cpu = own(&deltas).cpu_usage_percent;
    assert!(cpu > 30.0, "spinning for 400 ms read as {cpu}%");
}

#[test]
fn the_same_process_keeps_the_same_key() {
    let mut probe = LinuxProbe::new().unwrap();
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();
    let first = own(&deltas).key;
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();

    assert_eq!(own(&deltas).key, first);
}

#[test]
fn static_info_of_the_test_process_is_complete() {
    let mut probe = LinuxProbe::new().unwrap();
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();
    let info = probe.fetch_static_process_info(own(&deltas).key).unwrap();

    let exe = std::env::current_exe().unwrap();
    assert_eq!(info.exe_path, exe.to_string_lossy());
    assert!(
        info.cmdline.starts_with(exe.to_str().unwrap()) || info.cmdline.contains("linux_probe")
    );
    assert!(
        info.name.starts_with("linux_probe"),
        "comm was {:?}",
        info.name
    );
    assert_eq!(info.parent_pid, std::os::unix::process::parent_id());
    assert!(!info.user.is_empty());
    if rustix::process::getuid().is_root() {
        assert_eq!(info.user, "root");
    }
}
