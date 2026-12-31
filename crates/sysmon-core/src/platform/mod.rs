//! The probe every OS implements, and compile-time routing to the host's probe.

use crate::model::{
    Pid, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};
use anyhow::Result;

pub mod android_apps;
pub mod procfs;

#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod android_sandbox;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod helper_protocol;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod proc_details;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod process_control;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod unix_io;

#[derive(Debug, Clone, Copy)]
pub enum ProcessAction {
    Suspend,
    Resume,
    Terminate,
    ForceKill,
    SetPriority(i32),
}

pub trait PlatformProbe: Send {
    /// Detect current OS permissions and telemetry capabilities.
    fn capabilities(&self) -> TelemetryCapabilities;

    /// Fast path: executed every tick (250ms-500ms).
    /// Must reuse internal scratch buffers and write into `process_deltas` without allocating Strings.
    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()>;

    /// Cold path: executed ONLY when a new ProcessKey is encountered.
    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo>;

    /// Cold path: executed ONLY when a person inspects a process. An error if
    /// that process instance has exited.
    fn fetch_process_details(&mut self, key: ProcessKey) -> Result<ProcessDetails>;

    /// Dispatch OS signal / Win32 API / Android control action to the process
    /// `key` names. If its PID now belongs to a process with another start
    /// time, that one is left alone and the error is `ProcessReplaced`. A
    /// refusal by the OS carries an `io::Error` that `is_permission_denied`
    /// recognises.
    fn execute_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()>;
}

/// Whether `err` comes from the OS refusing access (`EPERM`, `EACCES`,
/// `ERROR_ACCESS_DENIED`) rather than from, say, a process that has exited.
pub fn is_permission_denied(err: &anyhow::Error) -> bool {
    err.chain()
        .filter_map(|cause| cause.downcast_ref::<std::io::Error>())
        .any(|cause| cause.kind() == std::io::ErrorKind::PermissionDenied)
}

/// The picked process has exited, and its PID was given to another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the process has exited, and PID {pid} now belongs to another process")]
pub struct ProcessReplaced {
    pub pid: Pid,
}

/// Whether an action was refused because its PID was reused.
pub fn is_process_replaced(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| cause.is::<ProcessReplaced>())
}

// ==========================================================
// Compile-Time OS Routing
// ==========================================================
// The /proc probe also runs on Android, inside the Tier 2 helper.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod linux;
#[cfg(any(target_os = "linux", target_os = "android"))]
#[cfg_attr(
    not(all(target_os = "linux", feature = "ebpf")),
    path = "net_unavailable.rs"
)]
mod linux_net;

/// Network payload bytes of one process since counting began. The layout is
/// that of `struct traffic` in `net.bpf.c`.
#[cfg(any(target_os = "linux", target_os = "android", target_os = "windows"))]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Traffic {
    rx_bytes: u64,
    tx_bytes: u64,
}

#[cfg(target_os = "linux")]
pub type NativeProbe = linux::LinuxProbe;

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
#[cfg_attr(not(feature = "etw"), path = "net_unavailable.rs")]
mod windows_net;
#[cfg(target_os = "windows")]
mod windows_sockets;
#[cfg(target_os = "windows")]
pub type NativeProbe = windows::WindowsProbe;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub type NativeProbe = android::AndroidProbe;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
mod macos_control;
#[cfg(target_os = "macos")]
mod macos_details;
#[cfg(target_os = "macos")]
pub type NativeProbe = macos::MacosProbe;

#[cfg(not(any(
    target_os = "linux",
    target_os = "windows",
    target_os = "android",
    target_os = "macos"
)))]
compile_error!("sysmon-core supports Linux, Windows, Android and macOS targets only");

/// Factory helper for the collector thread.
pub fn create_native_probe() -> Result<NativeProbe> {
    NativeProbe::new()
}
