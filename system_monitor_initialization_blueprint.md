# Project Initialization & Architecture Blueprint: `sysmon`

## 1. Mission & Agent Directives
You are an autonomous software engineering agent tasked with scaffolding and implementing **`sysmon`**, a high-performance, zero-allocation cross-platform system process and resource monitor targeting **Linux**, **Windows**, and **Android** (`x86_64` and `aarch64`).

### Core Engineering Constraints
1. **Zero-Allocation Fast Path:** The telemetry collector thread MUST NOT allocate heap strings (`String`, `Vec<String>`) during its 250ms–500ms polling loop. Static process metadata (`name`, `cmdline`, `exe_path`, `uid`, `parent_pid`) must be queried once upon PID discovery and cached in an arena/hash map keyed by `(Pid, start_time_ticks)`.
2. **Strict OS Isolation (`#[cfg(target_os)]`):** Platform-specific syscalls, `/proc` parsers, Win32 NT APIs, and Android JNI/Shizuku bridges must remain strictly isolated inside `crates/sysmon-core/src/platform/{linux,windows,android}.rs`. They must never leak into the shared data model or UI crates.
3. **Identical Visual Identity Across Targets:** Use **Tauri v2** (with raw binary IPC payloads via `bytemuck`/`bincode`) + a responsive UI frontend so desktop multi-column tables (Windows/Linux) and mobile touch cards (Android) share the exact same dark-mode theme, typography, and WebGL/Canvas sparklines.
4. **Graceful Privilege Degradation:** Never crash or fail to start when run without elevated permissions (`root`/`CAP_BPF` on Linux, `Administrator` on Windows, or `Shizuku`/`ADB` on Android). Detect current privilege tier on boot and expose a `TelemetryCapabilities` struct to the UI.

---

## 2. Target Matrix & Build Artifacts

All targets compile from this single workspace. Do not create separate repositories per OS or CPU architecture.

| Operating System | CPU Architecture | Rust Target Triple | Packaging Format |
| :--- | :--- | :--- | :--- |
| **Linux** | x86_64 | `x86_64-unknown-linux-gnu` | ELF binary / `.deb` / `.AppImage` |
| **Linux** | ARM64 | `aarch64-unknown-linux-gnu` | ELF binary / `.deb` |
| **Windows** | x86_64 | `x86_64-pc-windows-msvc` | PE `.exe` / `.msi` |
| **Windows** | ARM64 | `aarch64-pc-windows-msvc` | PE `.exe` / `.msi` |
| **Android** | ARM64 (Phones/Tablets) | `aarch64-linux-android` | `.so` bundled inside universal `.apk` / `.aab` |
| **Android** | x86_64 (Emulators/ChromeOS) | `x86_64-linux-android` | `.so` bundled inside universal `.apk` / `.aab` |

---

## 3. Repository & Cargo Workspace Layout

Scaffold the repository with the following exact directory hierarchy:

```text
sysmon/
├── Cargo.toml                  # Workspace root & shared dependencies
├── initialization.md           # This agent specification
├── crates/
│   ├── sysmon-core/            # Cross-platform HAL, ring buffers, PID cache
│   │   ├── Cargo.toml          # Target-gated OS dependencies
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── model.rs        # Normalized snapshots, ring buffers, capability flags
│   │       ├── collector.rs    # Background actor loop & (Pid, start_time) cache
│   │       └── platform/
│   │           ├── mod.rs      # PlatformProbe trait & #[cfg(target_os)] routing
│   │           ├── linux.rs    # rustix /proc reader, cgroups v2, netlink/eBPF
│   │           ├── windows.rs  # windows-sys NtQuerySystemInformation, IP Helper, ETW
│   │           └── android.rs  # Tiered probe: JNI ActivityManager + ADB/Shizuku socket
│   ├── sysmon-tui/             # Optional headless/SSH TUI (ratatui + crossterm)
│   │   ├── Cargo.toml
│   │   └── src/main.rs
│   └── sysmon-app/             # Unified Desktop (Win/Linux) & Mobile (Android) Tauri v2 app
│       ├── Cargo.toml
│       ├── Tauri.conf.json
│       ├── src/
│       │   ├── lib.rs          # Mobile entry point #[cfg_attr(mobile, tauri::mobile_entry_point)]
│       │   └── main.rs         # Desktop entry point
│       └── ui/                 # Responsive UI (shared across Windows, Linux, Android)
```

---

## 4. Conditional Compilation Setup (`Cargo.toml`)

### 4.1 Workspace Root (`sysmon/Cargo.toml`)

```toml
[workspace]
members = [
    "crates/sysmon-core",
    "crates/sysmon-tui",
    "crates/sysmon-app",
]
resolver = "2"

[workspace.package]
version = "0.1.0"
edition = "2021"
license = "MIT OR Apache-2.0"

[workspace.dependencies]
anyhow = "1.0"
thiserror = "2.0"
serde = { version = "1.0", features = ["derive"] }
bincode = "1.3"
bytemuck = { version = "1.18", features = ["derive"] }
rustc-hash = "2.0"
tokio = { version = "1.40", features = ["sync", "time", "rt-multi-thread", "macros", "net"] }
tracing = "0.1"
```

### 4.2 Target-Gated Dependencies (`crates/sysmon-core/Cargo.toml`)

Notice how `target_os = "linux"`, `target_os = "windows"`, and `target_os = "android"` are explicitly separated so Android builds never pull desktop Linux crates (like `nvml-wrapper`) and Windows builds never pull POSIX crates:

```toml
[package]
name = "sysmon-core"
version.workspace = true
edition.workspace = true

[dependencies]
anyhow.workspace = true
thiserror.workspace = true
serde.workspace = true
bincode.workspace = true
bytemuck.workspace = true
rustc-hash.workspace = true
tokio.workspace = true
tracing.workspace = true

# ==========================================================
# 1. LINUX ONLY (Excludes Android automatically in Cargo)
# ==========================================================
[target.'cfg(target_os = "linux")'.dependencies]
rustix = { version = "0.38", features = ["fs", "process", "system", "net"] }
libc = "0.2"
nvml-wrapper = { version = "0.10", optional = true }
aya = { version = "0.13", optional = true }

# ==========================================================
# 2. WINDOWS ONLY (x86_64 and aarch64)
# ==========================================================
[target.'cfg(target_os = "windows")'.dependencies]
windows-sys = { version = "0.59", features = [
    "Win32_Foundation",
    "Win32_System_Threading",
    "Win32_System_ProcessStatus",
    "Win32_System_WindowsProgramming",
    "Win32_NetworkManagement_IpHelper",
    "Win32_Networking_WinSock",
    "Win32_Security",
] }
ferrisetw = { version = "1.2", optional = true }
nvml-wrapper = { version = "0.10", optional = true }

# ==========================================================
# 3. ANDROID ONLY (ARM64 and x86_64)
# ==========================================================
[target.'cfg(target_os = "android")'.dependencies]
rustix = { version = "0.38", features = ["fs", "process", "system"] }
libc = "0.2"
jni = "0.21"
ndk-context = "0.1"

[features]
default = []
ebpf = ["dep:aya"]
etw = ["dep:ferrisetw"]
gpu = ["dep:nvml-wrapper"]
```

---

## 5. Core Data Model & `#[cfg]` Module Routing

### 5.1 Normalized Telemetry Model (`crates/sysmon-core/src/model.rs`)

```rust
use serde::{Deserialize, Serialize};
use std:: sync::Arc;

pub type Pid = u32;

/// Key that uniquely identifies a process instance and prevents PID-reuse collisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessKey {
    pub pid: Pid,
    pub start_time_ticks: u64,
}

/// Capabilities detected at runtime based on OS and privilege level.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TelemetryCapabilities {
    pub can_read_all_processes: bool,      // False on unrooted Android without ADB/Shizuku
    pub has_per_pid_network: bool,         // True with eBPF (Linux), ETW (Win), or NetworkStatsManager
    pub has_socket_table: bool,            // True on Linux/Windows
    pub can_suspend_resume: bool,          // SIGSTOP/SIGCONT or NtSuspendProcess
    pub privilege_mode: PrivilegeMode,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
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
    pub group_or_container: Option<String>, // Docker/cgroup v2 on Linux, Job/Service on Win, Package on Android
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
    pub state_code: u8, // 'R' Running, 'S' Sleeping, 'Z' Zombie, 'T' Stopped/Suspended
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
    pub samples: [f32; N],
    pub write_idx: usize,
}

impl<const N: usize> Default for MetricRingBuffer<N> {
    fn default() -> Self {
        Self {
            samples: [0.0; N],
            write_idx: 0,
        }
    }
}

impl<const N: usize> MetricRingBuffer<N> {
    #[inline]
    pub fn push(&mut self, val: f32) {
        self.samples[self.write_idx] = val;
        self.write_idx = (self.write_idx + 1) % N;
    }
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
```

### 5.2 Platform Routing & Unified Trait (`crates/sysmon-core/src/platform/mod.rs`)

```rust
use crate::model::{
    Pid, ProcessDelta, ProcessKey, StaticProcessInfo, SystemMetrics, TelemetryCapabilities,
};
use anyhow::Result;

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

    /// Dispatch OS signal / Win32 API / Android control action.
    fn execute_action(&self, pid: Pid, action: ProcessAction) -> Result<()>;
}

// ==========================================================
// Compile-Time OS Routing
// ==========================================================
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub type NativeProbe = linux::LinuxProbe;

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub type NativeProbe = windows::WindowsProbe;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub type NativeProbe = android::AndroidProbe;

/// Factory helper for the collector thread.
pub fn create_native_probe() -> Result<NativeProbe> {
    NativeProbe::new()
}
```

---

## 6. OS-Specific Implementation Specifications

### 6.1 Linux Backend (`platform/linux.rs`)
* **Scratch Buffer Architecture:** Allocate `scratch_buf: Vec<u8>` with `with_capacity(8192)` inside `LinuxProbe::new()`.
* **Fast Path (`/proc` Iteration):**
  1. Read `/proc/stat` and `/proc/meminfo` into `scratch_buf` using `rustix::fs::openat` + `rustix::io::read` (or `pread` at offset `0` on kept-open file descriptors for global stats).
  2. Iterate numeric entries in `/proc`. For each `[pid]`, read `/proc/[pid]/stat` and `/proc/[pid]/io` into `scratch_buf`.
  3. Parse `utime` (field 14), `stime` (field 15), `starttime` (field 22), and `rss` (field 24) directly from byte slices (`&[u8]`) using fast ASCII-to-integer math without UTF-8 `String` allocation.
* **Cold Path:** Read `/proc/[pid]/cmdline`, `/proc/[pid]/cgroup` (extract Docker container ID or systemd unit slice), and `/proc/[pid]/exe` (`readlinkat`).
* **Process Control:** Map `Suspend` $\rightarrow$ `libc::kill(pid, libc::SIGSTOP)`, `Resume` $\rightarrow$ `libc::kill(pid, libc::SIGCONT)`, `Terminate` $\rightarrow$ `SIGTERM`, `ForceKill` $\rightarrow$ `SIGKILL`.

### 6.2 Windows Backend (`platform/windows.rs`)
* **Scratch Buffer Architecture:** Allocate `nt_buf: Vec<u8>` with `with_capacity(512 * 1024)` (512 KB, dynamically growing only if `STATUS_INFO_LENGTH_MISMATCH` is returned).
* **Fast Path (`NtQuerySystemInformation`):**
  1. Call `NtQuerySystemInformation(SystemProcessInformation, nt_buf.as_mut_ptr(), ...)` from `windows-sys`. This single syscall retrieves all running processes, threads, CPU kernel/user time (`LARGE_INTEGER`), working set size (`WorkingSetSize`), and I/O byte counters (`ReadTransferCount`, `WriteTransferCount`) in under 1 millisecond.
  2. Compute `start_time_ticks` from `CreateTime`.
* **Cold Path:** Open process with `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, ...)` and query full image path via `QueryFullProcessImageNameW`. Check if the process belongs to a Windows Service or Job Object.
* **Process Control:** Use `NtSuspendProcess` / `NtResumeProcess` from `ntdll.dll` for instant process freezing/thawing, and `TerminateProcess` for termination.

### 6.3 Android Backend (`platform/android.rs`)
Because Android 10+ mounts `/proc` with `hidepid=2` and enforces `untrusted_app` SELinux isolation, `AndroidProbe` must implement a **Dual-Tier Strategy**:
* **Tier 1: Unrooted / Sandboxed Mode (`PrivilegeMode::AndroidSandboxed`):**
  1. Read global memory and thermal zones that remain world-readable (`/proc/meminfo`, `/sys/class/thermal/thermal_zone*/temp`).
  2. Query Android's `ActivityManager` and `UsageStatsManager` via JNI (`jni` crate) or a lightweight Tauri Kotlin plugin command to retrieve foreground/background app packages, memory PSS, and `TrafficStats.getUidRxBytes(uid)`.
  3. Include `sysmon`'s own process hierarchy via `/proc/self/stat`.
* **Tier 2: Shizuku / ADB Companion Mode (`PrivilegeMode::AndroidShizukuOrAdb`):**
  1. Check if a local Unix domain socket (`\0sysmon_privileged_helper`) is active or can be spawned via Shizuku (`moe.shizuku.api`) / wireless ADB (`shell` UID 2000).
  2. Because UID 2000 (`shell`) has broader `/proc` visibility, run the exact same zero-allocation byte-slice `/proc` parser used in `linux.rs` inside the helper daemon and stream binary `ProcessDelta` frames over the Unix socket to the main app.

---

## 7. Unified UI & Binary IPC Strategy (`crates/sysmon-app`)

1. **Avoid JSON Serialization Bottlenecks:** Do not serialize 800 `ProcessDelta` structs to JSON every 250ms. Expose a Tauri v2 command or `tauri::ipc::Channel` that sends raw binary bytes (`tauri::ipc::Response::new(bincode::serialize(&snapshot)?)`).
2. **Responsive Breakpoints (Same Look, Adaptive Layout):**
   * **Design System:** Obsidian dark palette (`#090A0F` background, `#12151E` surface cards, `#E2E8F0` primary text, `#F59E0B` amber warnings, `#EF4444` critical spikes) with monospace numeric columns (`JetBrains Mono`) so rapidly ticking digits never jitter horizontally.
   * **Desktop (`>= 768px` on Windows & Linux):** Render a virtualized multi-column sortable table (`PID`, `Name`, `Group/Container`, `CPU%`, `RAM`, `Disk I/O`, `Net I/O`, `State`) with an inline sparkline canvas and bottom inspector drawer (Open Sockets, Thread Breakdown, Freeze/Kill controls).
   * **Mobile (`< 768px` on Android):** Automatically collapse the table into a virtualized list of touch-friendly compact process rows showing `Name`, `Package/Group badge`, `CPU%`, and `RAM` with swipe-to-suspend/kill actions and a slide-up bottom sheet for detailed per-process telemetry graphs.

---

## 8. Step-by-Step Execution Plan for the Agent

Execute the build in the following strict milestones, verifying compilation after each phase:

- [ ] **Milestone 1: Workspace & Core Scaffolding**
  - Generate root `Cargo.toml` and `crates/sysmon-core`, `crates/sysmon-tui`, and `crates/sysmon-app`.
  - Implement `model.rs`, `platform/mod.rs`, and `collector.rs` (including the `FxHashMap<ProcessKey, Arc<StaticProcessInfo>>` cache and delta math).
  - Run `cargo check --workspace` on the host OS.
- [ ] **Milestone 2: Linux Native Probe (`platform/linux.rs`)**
  - Implement reusable scratch-buffer parsing for `/proc/stat`, `/proc/meminfo`, and `/proc/[pid]/stat`.
  - Add Cgroup v2 container/service name extraction in `fetch_static_process_info`.
  - Add `SIGSTOP`, `SIGCONT`, `SIGTERM`, and `SIGKILL` handlers.
  - Write unit tests verifying zero heap allocations during `poll_fast_metrics`.
- [ ] **Milestone 3: Windows Native Probe (`platform/windows.rs`)**
  - Implement `NtQuerySystemInformation(SystemProcessInformation)` buffer traversal.
  - Implement `OpenProcess` + `QueryFullProcessImageNameW` in `fetch_static_process_info`.
  - Wire `NtSuspendProcess`, `NtResumeProcess`, and `TerminateProcess`.
  - Verify cross-check compilation using `cargo check --target x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`.
- [ ] **Milestone 4: Android Native Probe (`platform/android.rs`)**
  - Implement `/proc/meminfo` + thermal reader and the tiered capability detector.
  - Implement the Unix domain socket client for the ADB/Shizuku `/proc` helper fallback and JNI bridge stubs.
  - Verify compilation using `cargo check --target aarch64-linux-android` and `x86_64-linux-android`.
- [ ] **Milestone 5: Tauri v2 Unified Frontend & Binary IPC (`crates/sysmon-app`)**
  - Wire the `tokio` background collector actor into Tauri state.
  - Implement the binary IPC streaming channel (`tauri::ipc::Channel`) and responsive frontend (virtualized process table + time-travel ring-buffer scrubber).