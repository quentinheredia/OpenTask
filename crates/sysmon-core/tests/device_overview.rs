//! What the phone's own services report, and the CPU clocks from sysfs.
#![cfg(unix)]

use std::fs;
use std::path::PathBuf;

use sysmon_core::device::{read_cpu_mhz, DeviceOverview, READINGS};

const GIB: f64 = 1_073_741_824.0;
const NONE: f64 = f64::NAN;

/// As `DeviceReader.readAsArray` in Kotlin orders them.
fn readings() -> [f64; READINGS] {
    [
        8.0 * GIB,
        3.0 * GIB,
        0.0,
        128.0 * GIB,
        32.0 * GIB,
        82.0,
        1.0,
        450.5,
        31.4,
        3.0,
        0.5,
        2048.0,
        0.0,
    ]
}

#[test]
fn every_reading_lands_in_its_own_field() {
    let device = DeviceOverview::from_readings(&readings(), None).unwrap();
    assert_eq!(device.ram_total_bytes, 8 << 30);
    assert_eq!(device.ram_available_bytes, 3 << 30);
    assert!(!device.low_memory);
    assert_eq!(device.storage_total_bytes, 128 << 30);
    assert_eq!(device.storage_available_bytes, 32 << 30);
    assert_eq!(device.battery_percent, Some(82.0));
    assert_eq!(device.battery_charging, Some(true));
    assert_eq!(device.battery_milliamps, Some(450.5));
    assert_eq!(device.battery_celsius, Some(31.4));
    assert_eq!(device.thermal_status, Some(3));
    assert_eq!(device.thermal_headroom, Some(0.5));
    assert_eq!(device.net_rx_bps, Some(2048));
    assert_eq!(device.net_tx_bps, Some(0), "no traffic is a reading");
    assert_eq!(device.cpu_mhz, None);
}

/// Before Android 10 there is no thermal status, and the first look at the
/// network has nothing to compare with.
#[test]
fn what_android_does_not_report_is_absent_rather_than_zero() {
    let mut readings = readings();
    readings[5..].fill(NONE);
    let device = DeviceOverview::from_readings(&readings, None).unwrap();
    assert_eq!(device.battery_percent, None);
    assert_eq!(device.battery_charging, None);
    assert_eq!(device.battery_milliamps, None);
    assert_eq!(device.battery_celsius, None);
    assert_eq!(device.thermal_status, None);
    assert_eq!(device.thermal_headroom, None);
    assert_eq!((device.net_rx_bps, device.net_tx_bps), (None, None));
}

#[test]
fn readings_of_another_length_are_refused() {
    assert!(DeviceOverview::from_readings(&readings()[1..], None).is_err());
}

fn cpu_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("sysmon-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for cpu in 0..3 {
        fs::create_dir_all(root.join(format!("sys/devices/system/cpu/cpu{cpu}/cpufreq"))).unwrap();
    }
    fs::create_dir_all(root.join("sys/devices/system/cpu/cpufreq")).unwrap();
    root
}

#[test]
fn cpu_clocks_are_read_for_the_cores_that_allow_it() {
    let root = cpu_root("clocks");
    let cpu = root.join("sys/devices/system/cpu");
    fs::write(cpu.join("cpu0/cpufreq/scaling_cur_freq"), "1804800\n").unwrap();
    fs::write(cpu.join("cpu2/cpufreq/scaling_cur_freq"), "2841600\n").unwrap();
    assert_eq!(read_cpu_mhz(&root), Some(vec![1804, 2841]));
}

#[test]
fn without_any_readable_clock_there_is_none() {
    let root = cpu_root("noclocks");
    assert_eq!(read_cpu_mhz(&root), None);
    let emulated = root.join("sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq");
    fs::write(emulated, "2\n").unwrap();
    assert_eq!(read_cpu_mhz(&root), None);
    assert_eq!(read_cpu_mhz(&PathBuf::from("/nonexistent")), None);
}
