//! What a phone says about itself to every app: RAM, storage, battery,
//! thermal state, network rate and CPU clocks.
//!
//! Kept apart from `SystemSnapshot` on purpose. The wire format stays as it
//! is, and nothing here runs on the collector's tick: a front end asks for it
//! while it shows it.

use std::fs;
use std::path::Path;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// How many values `DeviceReader.readAsArray` in Kotlin returns.
pub const READINGS: usize = 13;

/// `None` is what the device does not report, which is not the same as 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceOverview {
    pub ram_total_bytes: u64,
    pub ram_available_bytes: u64,
    /// Android has started to close apps to free memory.
    pub low_memory: bool,
    pub storage_total_bytes: u64,
    pub storage_available_bytes: u64,
    pub battery_percent: Option<f32>,
    pub battery_charging: Option<bool>,
    /// Into or out of the battery, always positive: makers disagree on the sign.
    pub battery_milliamps: Option<f32>,
    pub battery_celsius: Option<f32>,
    /// `PowerManager.THERMAL_STATUS_*`, 0 (none) to 6 (shutdown). Android 10+.
    pub thermal_status: Option<u8>,
    /// 1.0 is where severe throttling starts. Android 11+.
    pub thermal_headroom: Option<f32>,
    pub net_rx_bps: Option<u64>,
    pub net_tx_bps: Option<u64>,
    /// One clock per core that may be read.
    pub cpu_mhz: Option<Vec<u32>>,
}

impl DeviceOverview {
    /// From the values `DeviceReader.readAsArray` returns, in its order. NaN
    /// stands for a reading the device does not have.
    pub fn from_readings(readings: &[f64], cpu_mhz: Option<Vec<u32>>) -> Result<Self> {
        ensure!(
            readings.len() == READINGS,
            "{} device readings instead of {READINGS}",
            readings.len()
        );
        let reported = |index: usize| Some(readings[index]).filter(|value| value.is_finite());
        Ok(Self {
            // `as` turns NaN into 0 here; Android always reports these.
            ram_total_bytes: readings[0] as u64,
            ram_available_bytes: readings[1] as u64,
            low_memory: readings[2] == 1.0,
            storage_total_bytes: readings[3] as u64,
            storage_available_bytes: readings[4] as u64,
            battery_percent: reported(5).map(|value| value as f32),
            battery_charging: reported(6).map(|value| value == 1.0),
            battery_milliamps: reported(7).map(|value| value as f32),
            battery_celsius: reported(8).map(|value| value as f32),
            thermal_status: reported(9).map(|value| value as u8),
            thermal_headroom: reported(10).map(|value| value as f32),
            net_rx_bps: reported(11).map(|value| value as u64),
            net_tx_bps: reported(12).map(|value| value as u64),
            cpu_mhz,
        })
    }
}

/// The current clock of every core under `root` (`/` on a device), lowest
/// core first. Cores that are offline are left out. `None` when SELinux, or
/// the kernel, keeps them all from the app.
pub fn read_cpu_mhz(root: &Path) -> Option<Vec<u32>> {
    let mut clocks: Vec<(u32, u32)> = fs::read_dir(root.join("sys/devices/system/cpu"))
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let core = entry.file_name().to_str()?.strip_prefix("cpu")?.parse();
            let khz = fs::read_to_string(entry.path().join("cpufreq/scaling_cur_freq")).ok()?;
            Some((core.ok()?, khz.trim().parse::<u32>().ok()? / 1000))
        })
        // An emulator says 0 or 2 kHz, which no running core has.
        .filter(|(_, mhz)| *mhz > 0)
        .collect();
    clocks.sort_unstable();
    (!clocks.is_empty()).then(|| clocks.into_iter().map(|(_, mhz)| mhz).collect())
}

/// This phone's readings, or `None` on anything but Android.
pub fn read_device_overview() -> Result<Option<DeviceOverview>> {
    #[cfg(target_os = "android")]
    return crate::platform::android::read_device_readings().and_then(|readings| {
        DeviceOverview::from_readings(&readings, read_cpu_mhz(Path::new("/"))).map(Some)
    });
    #[cfg(not(target_os = "android"))]
    Ok(None)
}
