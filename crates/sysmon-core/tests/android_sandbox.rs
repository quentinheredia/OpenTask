//! Android Tier 1 (sandboxed): system metrics from the files an untrusted app
//! can still read, and tier detection from the privileged helper's socket.
//! Runs on Linux against a fixture root, since Android's `/proc` is Linux's.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::PathBuf;

use sysmon_core::platform::android_sandbox::{detect_privilege, SandboxReader};
use sysmon_core::{PrivilegeMode, SystemMetrics};

/// A fake filesystem root: what an Android app sees, minus /proc/stat
/// (unreadable for apps since Android 8).
fn fixture_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sysmon-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("proc")).unwrap();
    fs::write(
        root.join("proc/meminfo"),
        "MemTotal: 7864320 kB\nMemFree: 512000 kB\nMemAvailable: 3145728 kB\nSwapTotal: 2097152 kB\nSwapFree: 1048576 kB\n",
    )
    .unwrap();
    fs::write(root.join("proc/uptime"), "12345.67 9999.00\n").unwrap();
    for (zone, kind, millidegrees) in [(0, "battery", "31000"), (1, "cpu-0-0-usr", "52500")] {
        let dir = root.join(format!("sys/class/thermal/thermal_zone{zone}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
        fs::write(dir.join("temp"), format!("{millidegrees}\n")).unwrap();
    }
    root
}

#[test]
fn memory_uptime_and_the_cpu_thermal_zone_are_read() {
    let root = fixture_root("tier1");
    let mut reader = SandboxReader::new(&root).unwrap();
    let mut system = SystemMetrics::default();
    reader.poll_system(&mut system).unwrap();

    assert_eq!(system.mem_total_bytes, 7_864_320 * 1024);
    assert_eq!(system.mem_available_bytes, 3_145_728 * 1024);
    assert_eq!(system.mem_used_bytes, (7_864_320 - 3_145_728) * 1024);
    assert_eq!(system.swap_used_bytes, 1_048_576 * 1024);
    assert_eq!(system.uptime_secs, 12_345);
    assert_eq!(
        system.temp_celsius,
        Some(52.5),
        "the CPU zone, not the battery"
    );
}

#[test]
fn without_proc_stat_there_is_no_per_core_cpu() {
    let root = fixture_root("nostat");
    let mut reader = SandboxReader::new(&root).unwrap();
    let mut system = SystemMetrics::default();
    reader.poll_system(&mut system).unwrap();

    assert!(!reader.has_system_cpu());
    let capabilities = reader.capabilities();
    assert!(!capabilities.has_system_cpu);
    assert_eq!(capabilities.privilege_mode, PrivilegeMode::AndroidSandboxed);
    assert!(system.cpu_per_core_percent.is_empty());
}

#[test]
fn proc_stat_is_used_when_readable() {
    let root = fixture_root("withstat");
    fs::write(
        root.join("proc/stat"),
        "cpu  100 0 100 800 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0\n",
    )
    .unwrap();
    let mut reader = SandboxReader::new(&root).unwrap();
    fs::write(
        root.join("proc/stat"),
        "cpu  150 0 150 900 0 0 0 0\ncpu0 75 0 75 450 0 0 0 0\ncpu1 75 0 75 450 0 0 0 0\n",
    )
    .unwrap();
    let mut system = SystemMetrics::default();
    reader.poll_system(&mut system).unwrap();

    assert!(reader.has_system_cpu());
    assert!(reader.capabilities().has_system_cpu);
    assert_eq!(system.cpu_total_percent, 50.0);
    assert_eq!(system.cpu_per_core_percent, vec![50.0, 50.0]);
}

#[test]
fn no_helper_socket_means_sandboxed() {
    assert_eq!(
        detect_privilege(b"sysmon_test_no_helper_here"),
        PrivilegeMode::AndroidSandboxed
    );
}

#[test]
fn a_listening_helper_socket_means_shizuku_or_adb() {
    let name = format!("sysmon_test_helper_{}", std::process::id());
    let addr = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
    let _helper = UnixListener::bind_addr(&addr).unwrap();

    assert_eq!(
        detect_privilege(name.as_bytes()),
        PrivilegeMode::AndroidShizukuOrAdb
    );
}
