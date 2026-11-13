# System Architecture & Project Scope (`system.md`)

## 1. Project Vision & Purpose

**`sysmon`** is a next-generation, high-performance system process and hardware resource monitor written in Rust, designed to outperform legacy tools (`htop`, `btop`, and Windows Task Manager) across **Linux**, **Windows**, and **Android** (`x86_64` and `aarch64`).

### Core Project Goals
1. **Sub-Millisecond, Zero-Allocation Telemetry:** Eliminate heap string allocations (`String`, `Vec<String>`) on the fast-polling path (250ms–500ms). Static process metadata (`name`, `cmdline`, `exe_path`, `user`, `group_or_container`) is queried once upon PID discovery and cached in an arena/hash map keyed by `(Pid, start_time_ticks)`.
2. **Single Codebase, Native Execution:** Compile from a unified Rust workspace into platform-native binaries across 6 target triples without relying on slow higher-level abstractions (e.g., WMI on Windows or unbuffered `/proc` string allocations on Linux).
3. **Identical Visual Identity Across Desktop & Mobile:** Deliver a unified **Obsidian Dark** interface using **Tauri v2** (streaming raw binary `bincode`/`bytemuck` frames over IPC) and an optional headless **Ratatui** terminal UI. Multi-column sortable desktop tables automatically adapt into touch-friendly process cards on Android.
4. **Actionable System Control & Time-Travel:** Provide 60-second historical ring buffers (`[f32; 120]`) for scrubbing backward through CPU, RAM, and network spikes, alongside unified process freezing (`SIGSTOP` / `NtSuspendProcess`), thawing (`SIGCONT` / `NtResumeProcess`), and termination.
5. **Graceful Privilege Degradation:** Detect runtime permissions on startup and adapt cleanly—operating in standard unprivileged mode or unlocking deep kernel features (eBPF on Linux, ETW on Windows, ADB/Shizuku on Android) when elevated.

---

## 2. Repository Layout & Document Hierarchy

All autonomous agents working in this repository must respect the root document hierarchy and OS-specific artifact directories:

```text
.
├── Android/                                    # Android APK/AAB packaging configs, JNI/Kotlin bridges, Shizuku scripts
├── Linux/                                      # Linux packaging (.deb, AppImage), udev/polkit rules, eBPF programs
├── Windows/                                    # Windows packaging (.msi, manifests), Win32 resource files
├── crates/                                     # Unified Rust Cargo Workspace
│   ├── sysmon-core/                            # Cross-platform HAL, ring buffers, PID cache, OS probes
│   ├── sysmon-tui/                             # Headless/SSH terminal interface (ratatui + crossterm)
│   └── sysmon-app/                             # Unified Tauri v2 Desktop (Win/Linux) & Mobile (Android) app
├── GITHUB.md                                   # MANDATORY Git workflow, branching, PR, and commit conventions
├── system.md                                   # THIS FILE: Master architecture, scope, and design invariants
├── system_monitor_initialization_blueprint.md  # Detailed Rust trait signatures, Cargo.toml specs, and data models
├── dual_agent_orchestration_protocol.md        # Multi-agent worktree isolation, ownership boundaries, and sync rules
├── Implementation_phase0.md                    # Phase 0: Workspace scaffolding, shared contract lock, mock telemetry
└── Implementation_phase1.md                    # Phase 1: Parallel native probe & UI/IPC implementation
```

---

## 3. Target Matrix (1 Codebase $\rightarrow$ 6 Build Targets)

| Operating System | CPU Architecture | Rust Target Triple | Native Kernel Telemetry Backend | Output Artifact |
| :--- | :--- | :--- | :--- | :--- |
| **Linux** | `x86_64` | `x86_64-unknown-linux-gnu` | `/proc` via `rustix` + Cgroups v2 + Netlink/eBPF (`aya`) | ELF / `.deb` / `.AppImage` |
| **Linux** | `aarch64` | `aarch64-unknown-linux-gnu` | `/proc` via `rustix` + Cgroups v2 + Netlink/eBPF (`aya`) | ELF / `.deb` |
| **Windows** | `x86_64` | `x86_64-pc-windows-msvc` | `NtQuerySystemInformation` (`windows-sys`) + IP Helper + ETW | `.exe` / `.msi` |
| **Windows** | `aarch64` | `aarch64-pc-windows-msvc` | `NtQuerySystemInformation` (`windows-sys`) + IP Helper + ETW | `.exe` / `.msi` |
| **Android** | `aarch64` | `aarch64-linux-android` | Tier 1: JNI `ActivityManager` + `/proc/meminfo`<br>Tier 2: ADB/Shizuku Unix socket `/proc` helper | Universal `.apk` / `.aab` |
| **Android** | `x86_64` | `x86_64-linux-android` | Tier 1: JNI `ActivityManager` + `/proc/meminfo`<br>Tier 2: ADB/Shizuku Unix socket `/proc` helper | Universal `.apk` / `.aab` |

---

## 4. End-to-End System Architecture

### Layer 1: Kernel Hardware Abstraction Layer (`crates/sysmon-core/src/platform`)
* **Compile-Time OS Routing:** Controlled strictly via `#[cfg(target_os = "linux")]`, `#[cfg(target_os = "windows")]`, and `#[cfg(target_os = "android")]`.
* **Scratch-Buffer I/O:**
  * **Linux (`platform/linux.rs`):** Reuses a single pre-allocated `Vec<u8>` buffer with `rustix::fs::openat` and `read` to parse `/proc/stat`, `/proc/meminfo`, and `/proc/[pid]/stat` directly from byte slices (`&[u8]`). Extracts container/service slices from Cgroup v2 (`/proc/[pid]/cgroup`).
  * **Windows (`platform/windows.rs`):** Reuses an aligned 512 KB byte buffer with `NtQuerySystemInformation(SystemProcessInformation)` to capture all running processes, kernel/user CPU ticks, working set RAM, and I/O counters in a single system call ($< 1\text{ ms}$).
  * **Android (`platform/android.rs`):** Bypasses Android 10+ `hidepid=2` restrictions using a dual-tier probe. In standard sandboxed mode, queries world-readable kernel nodes (`/proc/meminfo`, `/sys/class/thermal`) and JNI services. When Shizuku or wireless ADB (`shell` UID 2000) is active, connects to a privileged companion socket (`\0sysmon_privileged_helper`) running the zero-allocation `/proc` byte-slice scanner.

### Layer 2: Collector Actor & Ring-Buffer Engine (`crates/sysmon-core/src/collector.rs`)
* **PID Reuse Protection:** Keys every process by `ProcessKey { pid: u32, start_time_ticks: u64 }`.
* **Cold Path vs. Fast Path Split:**
  * **Fast Path (Every 250ms–500ms):** Polls only numeric counters (`ProcessDelta`: CPU%, RSS, Virtual RAM, Disk R/W bps, Net RX/TX bps, thread count, state).
  * **Cold Path (On New `ProcessKey` Only):** Queries `fetch_static_process_info()` once, stores `Arc<StaticProcessInfo>` inside `FxHashMap<ProcessKey, Arc<StaticProcessInfo>>`, and emits only newly discovered static records in `SystemSnapshot.new_static_procs`.
* **Historical Time-Series Store:** Pushes global and top-process metrics into fixed-size circular buffers (`MetricRingBuffer<120>`) on every tick to power 60-second historical scrubbing.

### Layer 3: Binary IPC & Unified UI (`crates/sysmon-app` & `crates/sysmon-tui`)
* **Raw Binary IPC (`tauri::ipc::Channel`):** Avoids JSON serialization overhead by streaming `bincode`-serialized `SystemSnapshot` frames directly to the frontend WebView, where a TypeScript `DataView` decoder updates the UI in $O(N)$ time.
* **Visual & Ergonomic Standards:**
  * **Palette:** Obsidian background (`#090A0F`), elevated surface (`#12151E`), primary text (`#E2E8F0`), warning amber (`#F59E0B`), spike crimson (`#EF4444`).
  * **Typography:** `JetBrains Mono` (`font-variant-numeric: tabular-nums`) on all numeric columns so rapidly updating metrics never jitter horizontally.
  * **Responsive Breakpoint (`768px`):** Desktop views (`>= 768px`) display virtualized multi-column tables and a bottom socket/thread inspector drawer; Android/mobile views (`< 768px`) display touch-friendly cards with swipe-to-suspend and swipe-to-kill gestures.

---

## 5. Phased Implementation Roadmap

All development is broken into deterministic phases tracked in `Implementation_phase*.md` and executed according to `GITHUB.md`:

* **Phase 0 (`Implementation_phase0.md` — Foundation & Contract Lock):**
  * Scaffold the Cargo workspace (`sysmon-core`, `sysmon-tui`, `sysmon-app`) and link OS packaging folders (`Linux/`, `Windows/`, `Android/`).
  * Lock `crates/sysmon-core/src/model.rs` and `platform/mod.rs`.
  * Implement the `mock-telemetry` feature in `collector.rs` so UI and backend agents can work in 100% parallel.
  * Initialize isolated Git worktrees for Agent A (`systems-hal`) and Agent B (`ui-ipc-shell`) per `dual_agent_orchestration_protocol.md`.
* **Phase 1 (`Implementation_phase1.md` — Parallel Core HAL & Unified UI Execution):**
  * **Agent A (`systems-hal`):** Implement production `collector.rs` delta math, `platform/linux.rs`, `platform/windows.rs`, and `platform/android.rs` with zero-allocation unit tests.
  * **Agent B (`ui-ipc-shell`):** Implement Tauri v2 binary IPC streaming, TypeScript binary decoder, virtualized desktop table + Android card layout, 60-second time-travel scrubber, and `ratatui` TUI.
* **Phase 2 (Integration, Deep Telemetry & Packaging):**
  * Merge Agent A and Agent B branches following `GITHUB.md` PR & CI rules, wire optional eBPF (`aya`) / ETW (`ferrisetw`) per-PID network probes, and build installers inside `Linux/`, `Windows/`, and `Android/`.