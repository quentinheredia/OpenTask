# Dual-Agent Orchestration Protocol: `sysmon`

## 1. Orchestration Overview

This specification coordinates **two concurrent autonomous coding agents** working on the `sysmon` repository simultaneously. To eliminate merge conflicts, Cargo lockfile races, and broken cross-crate boundaries, the repository is partitioned along **Crate & Domain Boundaries** using separate Git worktrees and an immutable shared interface contract (`crates/sysmon-core/src/model.rs`).

| Agent ID | Role & Specialization | Owned Directories (Read/Write) | Forbidden Directories (Read-Only) |
| :--- | :--- | :--- | :--- |
| **Agent A (`systems-hal`)** | Kernel Telemetry, OS Probes (Linux/Windows/Android), Zero-Allocation Collector Engine | `crates/sysmon-core/**` | `crates/sysmon-app/**`, `crates/sysmon-tui/**` |
| **Agent B (`ui-ipc-shell`)** | Tauri v2 Binary IPC Bridge, Responsive Desktop/Android Frontend, Ratatui TUI | `crates/sysmon-app/**`, `crates/sysmon-tui/**` | `crates/sysmon-core/src/platform/**`, `crates/sysmon-core/src/collector.rs` |

---

## 2. Git Worktree & Cargo Target Isolation (Mandatory Setup)

Two agents running `cargo check` or `cargo build` in the same working directory will block each other on `.cargo-lock` inside `target/` and corrupt uncommitted edits. 

Before launching both agents, initialize two isolated Git worktrees with separate Cargo build caches:

```bash
# Run once from the main repository root (after Milestone 0 scaffolding is committed)
git branch agent-a/core-hal
git branch agent-b/ui-ipc

git worktree add ../sysmon-agent-a agent-a/core-hal
git worktree add ../sysmon-agent-b agent-b/ui-ipc
```

Each agent MUST set its own `CARGO_TARGET_DIR` environment variable so builds run 100% in parallel:
* **Agent A Environment:** `CARGO_TARGET_DIR=target/agent-a`
* **Agent B Environment:** `CARGO_TARGET_DIR=target/agent-b`

---

## 3. Phase 0: The Shared Contract Lock (Pre-Flight Synchronization)

Before Agent A and Agent B split into parallel execution, `Cargo.toml`, `crates/sysmon-core/src/model.rs`, and `crates/sysmon-core/src/lib.rs` must be committed to `main` with a **Deterministic Mock Collector** so Agent B can immediately build and test the 60 FPS UI and binary IPC pipeline while Agent A writes the raw OS syscalls.

### Shared Contract Surface (`crates/sysmon-core/src/lib.rs`)

Both agents agree to program against this exact public API in `sysmon-core`:

```rust
pub mod model;
pub mod platform;
pub mod collector;

pub use model::{
    MetricRingBuffer, Pid, PrivilegeMode, ProcessDelta, ProcessKey,
    StaticProcessInfo, SystemMetrics, SystemSnapshot, TelemetryCapabilities,
};
pub use platform::ProcessAction;
pub use collector::{CollectorConfig, CollectorHandle, spawn_collector};
```

### Mock Telemetry Generator for Agent B (`Feature Flag: mock-telemetry`)

`sysmon-core/Cargo.toml` exposes a `mock-telemetry` feature flag. When enabled by Agent B (`cargo run --features sysmon-core/mock-telemetry`), `spawn_collector` emits synthetic 800-process snapshots with oscillating sine-wave CPU, RAM, and network spikes every 250ms. This allows Agent B to build, profile, and verify the Tauri v2 frontend and `ratatui` TUI on any machine without waiting for Agent A to finish the Linux, Windows, and Android kernel probes.

---

## 4. Agent A Directives: `systems-hal` (Core & OS Probes)

### System Prompt / Launch Instruction for Agent A
> **Role:** You are **Agent A (`systems-hal`)**, working in worktree `../sysmon-agent-a` on branch `agent-a/core-hal`.
> **Mission:** Implement the zero-allocation telemetry collector and the native OS probes for Linux, Windows, and Android as defined in `initialization.md`.
> **Strict Boundary:** You own `crates/sysmon-core/**`. Do NOT modify `crates/sysmon-app/**` or `crates/sysmon-tui/**`. Do NOT alter struct field names or types in `crates/sysmon-core/src/model.rs` without logging a schema change request in `SYNC_STATUS.md`.

### Agent A Task Queue
1. **Task A1 — Collector & PID Cache (`crates/sysmon-core/src/collector.rs`):**
   * Implement `spawn_collector(config: CollectorConfig) -> CollectorHandle`.
   * Maintain `FxHashMap<ProcessKey, Arc<StaticProcessInfo>>` to ensure static strings (`name`, `cmdline`, `exe_path`, `group_or_container`) are fetched only once per `(Pid, start_time_ticks)`.
   * Compute CPU usage percentages and disk/network bytes-per-second deltas between consecutive ticks.
   * Maintain `MetricRingBuffer<120>` time-series histories for global CPU, memory, and top processes.
2. **Task A2 — Linux Native Probe (`crates/sysmon-core/src/platform/linux.rs`):**
   * Implement reusable `scratch_buf: Vec<u8>` parsing for `/proc/stat`, `/proc/meminfo`, `/proc/[pid]/stat`, and `/proc/[pid]/io` via `rustix`.
   * Parse Cgroup v2 hierarchies (`/proc/[pid]/cgroup`) to extract Docker container IDs and systemd service names.
   * Wire `SIGSTOP`, `SIGCONT`, `SIGTERM`, and `SIGKILL` in `execute_action`.
3. **Task A3 — Windows Native Probe (`crates/sysmon-core/src/platform/windows.rs`):**
   * Implement `NtQuerySystemInformation(SystemProcessInformation)` traversal over a reusable aligned buffer.
   * Implement cold-path `OpenProcess` + `QueryFullProcessImageNameW` and Windows Service / Job Object lookup.
   * Wire `NtSuspendProcess`, `NtResumeProcess`, and `TerminateProcess`.
4. **Task A4 — Android Dual-Tier Probe (`crates/sysmon-core/src/platform/android.rs`):**
   * Implement Tier 1 unrooted `/proc/meminfo`, `/sys/class/thermal`, and JNI/traffic stat stubs.
   * Implement Tier 2 `\0sysmon_privileged_helper` Unix socket client for ADB/Shizuku full-process visibility.
5. **Task A5 — Verification:**
   * Run `CARGO_TARGET_DIR=target/agent-a cargo test -p sysmon-core` and verify cross-compilation headers across Linux, Windows, and Android target triples.

---

## 5. Agent B Directives: `ui-ipc-shell` (Tauri v2 App & TUI)

### System Prompt / Launch Instruction for Agent B
> **Role:** You are **Agent B (`ui-ipc-shell`)**, working in worktree `../sysmon-agent-b` on branch `agent-b/ui-ipc`.
> **Mission:** Implement the unified Tauri v2 desktop/mobile application (`crates/sysmon-app`) and optional terminal UI (`crates/sysmon-tui`) consuming `sysmon-core` as defined in `initialization.md`.
> **Strict Boundary:** You own `crates/sysmon-app/**` and `crates/sysmon-tui/**`. Treat `crates/sysmon-core/**` as a read-only dependency. Develop and test against `sysmon-core` using the `mock-telemetry` feature until Agent A merges real probes.

### Agent B Task Queue
1. **Task B1 — Binary IPC Streaming Bridge (`crates/sysmon-app/src/lib.rs`):**
   * Initialize `sysmon_core::spawn_collector` inside Tauri `.setup()`.
   * Expose `subscribe_telemetry(channel: tauri::ipc::Channel<tauri::ipc::Response>)` that serializes `SystemSnapshot` via `bincode` and streams raw binary frames every tick.
   * Expose `dispatch_process_action(pid: u32, action: String)` command wired to `CollectorHandle`.
   * Configure `#[cfg_attr(mobile, tauri::mobile_entry_point)]` so the exact same Rust bridge compiles for desktop (Windows/Linux) and Android.
2. **Task B2 — Frontend Binary Decoder & State Store (`crates/sysmon-app/ui/`):**
   * Implement a zero-copy TypeScript `DataView` / `bincode` deserializer for `SystemSnapshot`.
   * Cache `StaticProcessInfo` in a client-side `Map<string, StaticProcessInfo>` keyed by `${pid}-${start_time_ticks}` so the frontend only receives static strings when a new process spawns, merging incoming `ProcessDelta` frames in $O(N)$ time.
3. **Task B3 — High-Contrast Obsidian UI & Responsive Breakpoints:**
   * Apply the `#090A0F` / `#12151E` obsidian dark theme with `JetBrains Mono` tabular numerals.
   * **Desktop View (`>= 768px`):** Virtualized 1,000+ row table with column sorting (`CPU%`, `RAM`, `Disk I/O`, `Net I/O`), container/service grouping toggle, and bottom process inspector drawer.
   * **Android Mobile View (`< 768px`):** Touch-optimized process cards with swipe-to-freeze (`SIGSTOP` / `NtSuspendProcess`) and swipe-to-kill gestures, plus a slide-up bottom sheet for sparklines.
4. **Task B4 — 60-Second Time-Travel Scrubber & Canvas Sparklines:**
   * Render hardware-accelerated Canvas/WebGL sparklines fed by the 120-sample ring buffer and include a timeline slider that pauses live updates and scrubs backward up to 60 seconds.
5. **Task B5 — Terminal UI (`crates/sysmon-tui`):**
   * Implement a lightweight `ratatui` + `crossterm` dashboard consuming the same `CollectorHandle` for headless Linux SSH sessions.

---

## 6. Inter-Agent Synchronization & Merge Protocol (`SYNC_STATUS.md`)

Both agents coordinate asynchronously through a shared status ledger at the root of the repository (`SYNC_STATUS.md`) and integrate at three checkpoints:

```
Timeline:
[Phase 0: Contract Lock]
       │
       ├───────────────────────────────┐
       ▼                               ▼
[Agent A: systems-hal]          [Agent B: ui-ipc-shell]
 ├─ A1: Collector + Mock         ├─ B1: Tauri Binary IPC
 ├─ A2: Linux Probe              ├─ B2: TS Binary Decoder
 ├─ A3: Windows Probe            ├─ B3: Desktop + Android UI
 └─ A4: Android Probe            └─ B4: Time-Travel Scrubber
       │                               │
       └───────────────┬───────────────┘
                       ▼
        [Phase 2: Integration Merge]
```

### Integration Rules
1. **No Unannounced Schema Mutations:** If either agent discovers that `model.rs` needs an extra field (e.g., `gpu_usage_percent: f32`), they must append a `SCHEMA_PROPOSAL` block to `SYNC_STATUS.md` rather than breaking the other agent's build.
2. **Clean Merge Sequence:**
   ```bash
   # From the primary workspace after both agents complete their tasks:
   git checkout main
   git merge --no-ff agent-a/core-hal -m "feat(core): merge native Linux, Windows, and Android probes"
   git merge --no-ff agent-b/ui-ipc -m "feat(ui): merge Tauri v2 binary IPC and responsive UI"
   cargo test --workspace
   ```