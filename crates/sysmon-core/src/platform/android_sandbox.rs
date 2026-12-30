//! Android Tier 1 (`PrivilegeMode::AndroidSandboxed`): what an untrusted app
//! can still read, and detection of Tier 2 (the privileged helper).
//!
//! Since Android 8 an app cannot read `/proc/stat`, and `hidepid=2` hides
//! other apps' `/proc/[pid]`. `/proc/meminfo`, `/proc/uptime` and the thermal
//! zones stay readable. Compiled for Linux too: Android's `/proc` is Linux's,
//! so the tests run against a fixture root on any Linux machine.

use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use anyhow::{Context, Result};
use rustix::fs::CWD;

use super::procfs::{
    fill_memory, parse_meminfo, parse_thermal_millidegrees, parse_uptime, CpuSampler,
};
use super::unix_io::read_file;
use crate::model::{PrivilegeMode, SystemMetrics, TelemetryCapabilities};

/// The privileged helper's abstract socket (`\0sysmon_privileged_helper`).
pub const HELPER_SOCKET_NAME: &[u8] = b"sysmon_privileged_helper";

/// The socket's name as people write it, `\0sysmon_privileged_helper`, with
/// a backslash and a zero rather than the NUL byte the kernel sees.
pub fn helper_socket_display() -> String {
    format!("\\0{}", String::from_utf8_lossy(HELPER_SOCKET_NAME))
}

const BUF_BYTES: usize = 16 * 1024;
/// Thermal zone types that measure the CPU or SoC, in order of preference.
const CPU_ZONE_TYPES: [&str; 4] = ["cpu", "soc", "tsens", "apc"];

/// Reads Tier 1 system metrics. Paths are resolved once, at construction,
/// so polling allocates nothing.
pub struct SandboxReader {
    meminfo: CString,
    uptime: CString,
    stat: CString,
    thermal: Option<CString>,
    buf: Vec<u8>,
    /// `Some` while `/proc/stat` is readable (not for apps on Android 8+).
    cpu: Option<CpuSampler>,
}

impl SandboxReader {
    /// `root` is `/` on a device, or a fixture directory in tests.
    pub fn new(root: &Path) -> Result<Self> {
        let mut reader = Self {
            meminfo: c_path(&root.join("proc/meminfo"))?,
            uptime: c_path(&root.join("proc/uptime"))?,
            stat: c_path(&root.join("proc/stat"))?,
            thermal: cpu_thermal_zone(root)
                .map(|temp| c_path(&temp))
                .transpose()?,
            buf: vec![0; BUF_BYTES],
            cpu: None,
        };
        reader.cpu = read_file(CWD, &reader.stat, &mut reader.buf)
            .ok()
            .and_then(|len| {
                let mut sampler = CpuSampler::default();
                sampler.baseline(&reader.buf[..len]).ok().map(|()| sampler)
            });
        Ok(reader)
    }

    /// Whether system CPU % is measured. When it is not, `cpu_total_percent`
    /// is 0 and `cpu_per_core_percent` empty: there is no reading, not idleness.
    pub fn has_system_cpu(&self) -> bool {
        self.cpu.is_some()
    }

    /// What Tier 1 can do: its own process only, and system CPU only on the
    /// devices that still let apps read `/proc/stat`.
    pub fn capabilities(&self) -> TelemetryCapabilities {
        TelemetryCapabilities {
            can_read_all_processes: false,
            has_per_pid_network: false,
            has_socket_table: false,
            can_suspend_resume: false,
            has_system_cpu: self.has_system_cpu(),
            privilege_mode: PrivilegeMode::AndroidSandboxed,
        }
    }

    pub fn poll_system(&mut self, system: &mut SystemMetrics) -> Result<()> {
        let len = read_file(CWD, &self.meminfo, &mut self.buf).context("reading meminfo")?;
        fill_memory(&parse_meminfo(&self.buf[..len])?, system);

        let len = read_file(CWD, &self.uptime, &mut self.buf).context("reading uptime")?;
        system.uptime_secs = parse_uptime(&self.buf[..len])?;

        system.temp_celsius = self.thermal.as_ref().and_then(|path| {
            let len = read_file(CWD, path, &mut self.buf).ok()?;
            parse_thermal_millidegrees(&self.buf[..len])
        });

        let sampled = match &mut self.cpu {
            Some(sampler) => read_file(CWD, &self.stat, &mut self.buf)
                .ok()
                .and_then(|len| sampler.sample(&self.buf[..len], system).ok())
                .is_some(),
            None => false,
        };
        if !sampled {
            self.cpu = None;
            system.cpu_total_percent = 0.0;
            system.cpu_per_core_percent.clear();
        }
        Ok(())
    }
}

/// `AndroidShizukuOrAdb` if the privileged helper answers on its socket,
/// otherwise `AndroidSandboxed`.
pub fn detect_privilege(helper_socket_name: &[u8]) -> PrivilegeMode {
    if connect_helper(helper_socket_name).is_ok() {
        PrivilegeMode::AndroidShizukuOrAdb
    } else {
        PrivilegeMode::AndroidSandboxed
    }
}

/// Connects to an abstract Unix socket.
pub fn connect_helper(name: &[u8]) -> std::io::Result<std::os::unix::net::UnixStream> {
    #[cfg(target_os = "android")]
    use std::os::android::net::SocketAddrExt;
    #[cfg(target_os = "linux")]
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixStream};

    UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?)
}

fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).context("path contains a NUL byte")
}

/// The `temp` file of the lowest-numbered thermal zone whose `type` names
/// the CPU or SoC, else of zone 0, else `None`.
fn cpu_thermal_zone(root: &Path) -> Option<std::path::PathBuf> {
    let thermal = root.join("sys/class/thermal");
    let mut zones: Vec<(u32, String)> = fs::read_dir(&thermal)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let index = entry
                .file_name()
                .to_str()?
                .strip_prefix("thermal_zone")?
                .parse()
                .ok()?;
            let kind = fs::read_to_string(entry.path().join("type")).ok()?;
            Some((index, kind.trim().to_ascii_lowercase()))
        })
        .collect();
    zones.sort_unstable_by_key(|(index, _)| *index);

    let zone = CPU_ZONE_TYPES
        .iter()
        .find_map(|want| zones.iter().find(|(_, kind)| kind.contains(want)))
        .or_else(|| zones.first())?;
    Some(thermal.join(format!("thermal_zone{}/temp", zone.0)))
}
