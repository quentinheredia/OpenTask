//! Normalized telemetry model shared by every probe and every UI.
//!
//! Locked contract: see `Implementation_phase0.md` §3.1 for the three places
//! this differs from the blueprint, and why.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub type Pid = u32;

/// Key that uniquely identifies a process instance and prevents PID-reuse collisions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessKey {
    pub pid: Pid,
    pub start_time_ticks: u64,
}

/// Capabilities detected at runtime based on OS and privilege level.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TelemetryCapabilities {
    pub can_read_all_processes: bool, // False on unrooted Android without ADB/Shizuku
    pub has_per_pid_network: bool,    // True with eBPF (Linux), ETW (Win), or NetworkStatsManager
    pub has_socket_table: bool,       // True on Linux/Windows/macOS
    pub can_suspend_resume: bool,     // SIGSTOP/SIGCONT or NtSuspendProcess
    pub has_system_cpu: bool,         // False when sandboxed away from /proc/stat (Android 8+ apps)
    pub privilege_mode: PrivilegeMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrivilegeMode {
    StandardUser,
    ElevatedAdminOrRoot,
    AndroidSandboxed,
    AndroidShizukuOrAdb,
}

/// Static process info fetched ONLY ONCE when a new ProcessKey appears.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticProcessInfo {
    pub key: ProcessKey,
    pub parent_pid: Pid,
    pub name: String,
    pub exe_path: String,
    pub cmdline: String,
    pub user: String,
    pub group_or_container: Option<String>, // Docker/cgroup v2 on Linux, Job/Service on Win, Package on Android, app on macOS
}

/// Fast-path volatile metrics polled every tick (Zero heap allocations).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ProcessDelta {
    pub key: ProcessKey,
    pub cpu_usage_percent: f32,
    pub rss_bytes: u64,
    pub virtual_bytes: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub thread_count: u32,
    pub state_code: u8, // 'R' Running, 'S' Sleeping, 'Z' Zombie, 'T' Stopped/Suspended, '?' Withheld
}

impl ProcessDelta {
    /// `state_code` of a process that the OS names but does not measure for us.
    pub const WITHHELD: u8 = b'?';

    /// A process whose CPU, memory, disk and thread readings the OS withholds,
    /// such as another user's on macOS. They are 0 and mean nothing. Network
    /// is not among them: `TelemetryCapabilities::has_per_pid_network` covers
    /// it.
    pub fn withheld(key: ProcessKey) -> Self {
        Self {
            key,
            state_code: Self::WITHHELD,
            ..Self::default()
        }
    }

    /// False when the readings are withheld rather than 0.
    #[inline]
    pub fn is_measured(&self) -> bool {
        self.state_code != Self::WITHHELD
    }

    /// `state_code` as a character: 'R', 'S', 'Z', 'T' or '?'.
    #[inline]
    pub fn state(&self) -> char {
        char::from(self.state_code)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemMetrics {
    pub uptime_secs: u64,
    pub cpu_total_percent: f32,
    pub cpu_per_core_percent: Vec<f32>,
    pub mem_total_bytes: u64,
    pub mem_used_bytes: u64,
    pub mem_available_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub temp_celsius: Option<f32>,
}

/// Fixed-size ring buffer for 60s time-travel scrubbing (120 ticks @ 500ms).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricRingBuffer<const N: usize> {
    #[serde(with = "f32_array")]
    pub samples: [f32; N],
    pub write_idx: usize,
    /// Samples held so far, up to `N`.
    pub filled: usize,
}

impl<const N: usize> Default for MetricRingBuffer<N> {
    fn default() -> Self {
        Self {
            samples: [0.0; N],
            write_idx: 0,
            filled: 0,
        }
    }
}

impl<const N: usize> MetricRingBuffer<N> {
    #[inline]
    pub fn push(&mut self, val: f32) {
        self.samples[self.write_idx] = val;
        self.write_idx = (self.write_idx + 1) % N;
        self.filled = (self.filled + 1).min(N);
    }

    /// The most recently pushed sample, or `0.0` if there is none.
    #[inline]
    pub fn latest(&self) -> f32 {
        self.samples[(self.write_idx + N - 1) % N]
    }

    /// The samples pushed so far (at most the last `N`), oldest first.
    pub fn iter_chronological(&self) -> impl Iterator<Item = f32> + '_ {
        let filled = self.filled.min(N);
        let oldest = self.write_idx + N - filled;
        (0..filled).map(move |i| self.samples[(oldest + i) % N])
    }
}

/// serde for `[f32; N]` with any `N`: written as a sequence, read back with a
/// length check. serde's own array impls stop at 32 and do not cover a
/// generic `N`.
mod f32_array {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer, const N: usize>(
        samples: &[f32; N],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(samples)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(
        deserializer: D,
    ) -> Result<[f32; N], D::Error> {
        let samples = Vec::<f32>::deserialize(deserializer)?;
        let len = samples.len();
        samples
            .try_into()
            .map_err(|_| serde::de::Error::invalid_length(len, &format!("{N} samples").as_str()))
    }
}

/// What the inspector shows for one process. Fetched on request
/// (`CollectorHandle::fetch_process_details`), never part of a frame.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessDetails {
    /// `None` when the OS will not say (another user's process on Linux
    /// without root), which is not the same as having no sockets.
    pub sockets: Option<Vec<SocketInfo>>,
    /// Most CPU time first.
    pub threads: Vec<ThreadInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocketProtocol {
    Tcp,
    Tcp6,
    Udp,
    Udp6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TcpState {
    Listen,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocketInfo {
    pub protocol: SocketProtocol,
    /// `127.0.0.1:8080` or `[::1]:8080`.
    pub local_addr: String,
    /// `None` when the socket is not connected to a peer.
    pub remote_addr: Option<String>,
    /// `None` for UDP.
    pub state: Option<TcpState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadInfo {
    pub tid: u32,
    /// As in `ProcessDelta::state_code`.
    pub state_code: u8,
    /// User plus kernel time since the thread started.
    pub cpu_time_ms: u64,
}

/// Complete payload dispatched to the UI channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub capabilities: TelemetryCapabilities,
    pub system: SystemMetrics,
    pub processes: Vec<ProcessDelta>,
    /// Newly spawned processes since the last tick so the UI only syncs static strings once.
    pub new_static_procs: Vec<Arc<StaticProcessInfo>>,
    /// PIDs that exited since the last tick.
    pub dead_keys: Vec<ProcessKey>,
}
