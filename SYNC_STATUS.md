# SYNC_STATUS

The shared ledger for Agent A (`systems-hal`) and Agent B (`ui-ipc-shell`).
Read it before starting a task. Update your own section in the same pull
request that changes what it says. Rules:
[dual_agent_orchestration_protocol.md](dual_agent_orchestration_protocol.md) §6
and [Implementation_phase1.md](Implementation_phase1.md) §1.

**Phase 1 and Phase 2 are complete** ([Implementation_phase2.md](Implementation_phase2.md)).
Open schema proposals: 0. Blockers: 0.

---

## Contract

| | |
|---|---|
| Locked at | `v0.20-contract-v2` (model), `v0.01-contract-lock` (platform trait), `v0.02-mock-telemetry` (collector API) |
| Files | `crates/sysmon-core/src/model.rs`, `crates/sysmon-core/src/platform/mod.rs`, the public items of `crates/sysmon-core/src/collector.rs` |
| Wire format | bincode 1.x defaults; `ProcessDelta` = 69 bytes ([Implementation_phase0.md](Implementation_phase0.md) §3.1) |
| Mock | `--features sysmon-core/mock-telemetry`; 800 processes, deterministic ([Implementation_phase0.md](Implementation_phase0.md) §3.4.3) |

Changes in `v0.20-contract-v2`, both breaking on the wire:

- `MetricRingBuffer` gains `filled: usize` after `write_idx` (SCHEMA_PROPOSAL-1).
- `TelemetryCapabilities` gains `has_system_cpu: bool` between
  `can_suspend_resume` and `privilege_mode` (SCHEMA_PROPOSAL-3).

Changed by `fix/pid-reuse-guard`, breaking for the Rust API but not on the
wire: actions take a `ProcessKey` (SCHEMA_PROPOSAL-4).

Added by `feat/withheld-readings`, with no change to the wire format:
`ProcessDelta::state_code` may be `?` (SCHEMA_PROPOSAL-5). Every front end must
check `ProcessDelta::is_measured` before it shows a reading.

Other changes since lock: additive only (below).

---

## Agents

| Agent | Owns | Worktree | Current task | Last merged |
|---|---|---|---|---|
| A `systems-hal` | `crates/sysmon-core/**` | `../OpenTask-agent-a` | none: Phases 1 and 2 done | `feat/android-packaging` |
| B `ui-ipc-shell` | `crates/sysmon-app/**`, `crates/sysmon-tui/**` | `../OpenTask-agent-b` | none: Phases 1 and 2 done | `packaging/desktop-bundles` |

### Worktree recipe

Run once from the main checkout. Each worktree starts on its agent's first
task branch, cut from `origin/main`. Nothing long-lived is created
(Implementation_phase0.md §0.3):

```bash
git fetch origin
git worktree add -b feat/rate-tracker ../OpenTask-agent-a origin/main
git worktree add -b feat/tauri-shell  ../OpenTask-agent-b origin/main
```

In each agent's environment, set:

```bash
export CARGO_TARGET_DIR=target/agent-a   # Agent A
export CARGO_TARGET_DIR=target/agent-b   # Agent B
```

After a task's pull request merges, the next task starts from fresh `main`
inside the same worktree:

```bash
git fetch origin
git switch -c feat/<next-slug> origin/main
```

### Building on the owner's machine

The owner's Windows ARM64 machine now has **Visual Studio 2022 Build
Tools**: the C++ ARM64 and x64 tools and the Windows 11 SDK. Windows builds
and tests run natively (`cargo test -p sysmon-core`). Run them from
PowerShell, not Git Bash, where `link` is coreutils' and shadows MSVC's
`link.exe`. Linux and Android checks still run in Docker:

```bash
docker run --rm -v "$PWD:/work" -w /work -e CARGO_TARGET_DIR=/work/target/docker \
  -v sysmon-cargo-registry:/usr/local/cargo/registry rust:1 \
  sh -c 'cargo test --workspace && cargo test -p sysmon-core --features mock-telemetry'
```

The container is linux/arm64. It covers Linux tests and the six cross-target
`cargo check`s for Linux, Windows and Android. Building `sysmon-app` there
also needs Tauri's Linux libraries (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`,
`libsoup-3.0-dev`, `libjavascriptcoregtk-4.1-dev`, `librsvg2-dev`,
`libayatana-appindicator3-dev`).

On a Mac, `cargo test -p sysmon-core -p sysmon-tui` runs natively.

---

## Schema proposals

Template: append below, and never edit someone else's proposal except its
**Status** line.

```markdown
### SCHEMA_PROPOSAL-<n>: <short title>
- **From:** Agent A | Agent B, <date>
- **Change:** <exact field / type / signature diff>
- **Why:** <what cannot be done without it>
- **Breaking:** yes | no
- **Status:** OPEN | ACCEPTED by <agent> | REJECTED (<reason>) | MOVED TO PHASE 2
```

### SCHEMA_PROPOSAL-1: a ring buffer that knows how many samples it holds
- **From:** Phase 0, 2026-11-13
- **Change:** `MetricRingBuffer<N>` gains `pub filled: usize` (saturating at
  `N`), and `iter_chronological` yields only filled samples.
- **Why:** a ring that has run for 10 seconds reads as 50 seconds of `0.0`,
  so the scrubber would show "0 % CPU" for time that was never measured.
- **Breaking:** yes (wire format of `MetricRingBuffer`).
- **Status:** ACCEPTED by the owner, 2026-12-30 (`core/contract-v2`)

### SCHEMA_PROPOSAL-2: data for the inspector drawer
- **From:** Phase 0, 2026-11-13
- **Change:** to be specified by Agent A in Phase 1. Per-process open sockets
  and a thread breakdown, delivered on request (a cold-path query) rather than
  in every frame.
- **Why:** the desktop inspector drawer (B3) has Open Sockets and Thread
  Breakdown panels with nothing to show. Until then they read "Not available
  yet".
- **Breaking:** no, if added as a new probe method plus a new collector query.
- **Status:** ACCEPTED by the owner, 2026-12-30 (`feat/process-inspector`); see
  *Additive changes*.

### SCHEMA_PROPOSAL-3: say when system CPU is not measured
- **From:** Agent A, 2026-11-13
- **Change:** `TelemetryCapabilities` gains `has_system_cpu: bool`.
- **Why:** an unrooted Android app (Tier 1) cannot read `/proc/stat`
  (Android 8+). It then sends `cpu_total_percent: 0.0` and an empty
  `cpu_per_core_percent`, which a UI would draw as an idle CPU. The probe
  knows the reading is missing (`SandboxReader::has_system_cpu`), but the
  model cannot say so.
- **Breaking:** yes (wire format of `TelemetryCapabilities`).
- **Status:** ACCEPTED by the owner, 2026-12-30 (`core/contract-v2`). When it is
  `false`, front ends show "n/a", and no CPU sample enters any history.

### SCHEMA_PROPOSAL-4: an action names a process, not a PID
- **From:** `fix/pid-reuse-guard`, 2026-12-30
- **Change:**
  - `PlatformProbe::execute_action(&self, pid: Pid, action)` becomes
    `execute_action(&self, key: ProcessKey, action)`.
  - `CollectorHandle::dispatch_action` and `blocking_dispatch_action` take
    `key: ProcessKey` in place of `pid: Pid`.
  - New in `platform`: the error `ProcessReplaced { pid }`, and
    `is_process_replaced(&err)` beside `is_permission_denied`. A probe returns
    it when the PID now belongs to a process with another start time.
  - Outside the locked files: `dispatch_process_action` also takes
    `startTimeTicks`, a string, and rejects with the new kind
    `ProcessReplaced`. The helper protocol gains `Request::ActionOn { key,
    action }` and `Response::ProcessReplaced`, both as last variants. The old
    `Request::Action { pid, action }` stays in its place and is always
    refused: a helper can outlive an update of the app, and must not read one
    message as the other.
- **Why:** a process can exit and its PID be reused between the click and the
  action, which then hits the wrong process. Only the probe can check the
  start time right before it acts.
- **What each probe can promise:**
  - Linux and the Android helper: signals go through a pidfd, checked after it
    is opened, so they cannot reach another process. Without pidfds (before
    Linux 5.3), the check comes right before `kill`. Renice always works that
    way, because Linux has no renice by pidfd; a gap of microseconds remains.
  - Windows: the creation time is read from the handle the action uses, so
    there is no gap.
- **Breaking:** yes for the Rust API and `dispatch_process_action`. The wire
  format of frames and the golden fixture do not change.
- **Status:** ACCEPTED by the owner, 2026-12-30 (`fix/pid-reuse-guard`)

### SCHEMA_PROPOSAL-5: a process whose readings the OS withholds
- **From:** [macos_support_proposal.md](macos_support_proposal.md), 2026-12-30
- **Change:**
  - `ProcessDelta::state_code` may be `?`: the OS confirms that the process
    exists and withholds its CPU, memory, disk and thread readings, which are
    then 0. Network is separate: `has_per_pid_network` covers it.
  - New: `ProcessDelta::WITHHELD`, `ProcessDelta::withheld(key)` and
    `ProcessDelta::is_measured()`.
  - Front ends show "n/a" for the missing readings and sort them last. The
    collector records no history for such a process, so `process_history`
    returns `None`.
  - A probe refuses details of such a process with an error that
    `is_permission_denied` recognises.
- **Why:** on macOS an ordinary user cannot read other users' processes, about a
  third of the list. Showing them as `0.0 %` would say they are idle. The
  readings are refused together, so one marker is enough.
- **Breaking:** no on the wire: `ProcessDelta` stays 69 bytes, and the Android
  helper is not affected. No existing probe sends `?`; the mock does.
- **Status:** ACCEPTED by the owner, 2026-12-30 (`feat/withheld-readings`)

---

## Additive changes (announced, not proposed)

- **Agent A, `v0.03-rate-tracker`:** new public module `sysmon_core::rates`
  (`RateTracker`, `RawCounters`, `Rates`). It is used by probes only; nothing
  for Agent B to do.
- **Agent A, `feat/top-process-history`:**
  - `CollectorHistory` gains `top_processes: Vec<ProcessHistory>`: the 8
    busiest processes in the latest frame, busiest first.
  - New `CollectorHandle::process_history(key) -> Option<ProcessHistory>`.
  - `ProcessHistory { key, cpu_percent, rss_mib }` holds two
    `MetricRingBuffer<120>`s, and `TOP_PROCESSES = 8`.
  - A process's rings start when it is first seen, and hold only the samples
    taken since.
  - For B4: sparklines and the scrubber can now draw per-process series.
- **Agent A, `feat/android-system-metrics`:** `PrivilegeMode` derives
  `PartialEq` and `Eq`. This changes no fields and does not change the wire
  format.
- **`feat/process-inspector` (SCHEMA_PROPOSAL-2):**
  - `PlatformProbe::fetch_process_details(key)` and
    `CollectorHandle::fetch_process_details(key)` (with a `blocking_` twin)
    return `ProcessDetails { sockets, threads }`. It is a cold-path query and
    never part of a frame.
  - `sockets: Option<Vec<SocketInfo>>` is `None` when the OS will not say:
    another user's process on Linux without root. `[]` means it has none.
  - `ThreadInfo::cpu_time_ms` is in milliseconds on every OS, not in the
    OS's own ticks.
  - `has_socket_table` is now true on Linux, on Windows and in the mock.
  - Over JSON, start times are strings (`get_process_details`,
    `get_process_history`, `get_history`): a Windows FILETIME exceeds 2^53.

- **`feat/live-probe-integration`:**
  - `platform::is_permission_denied(&err)` says whether the OS refused an
    action. Probes keep the `io::Error` in the chain for it, and the helper
    protocol carries it as a new last variant, `Response::ActionRefused`.
  - `dispatch_process_action` rejects with `{ kind, message }`, where `kind`
    is `PermissionDenied` or `Failed`, instead of a string.
  - `has_socket_table` is now true for `HelperClient`, which has answered
    `Details` since `v0.21-process-inspector`.
  - Known gap: the model cannot say that one process's disk I/O is unreadable
    (`/proc/[pid]/io` of another user, without root), so it reads as 0 B/s.

- **`feat/linux-ebpf-net`:**
  - `has_per_pid_network` is true on Linux when the eBPF counters load: as
    root or with `CAP_BPF` and `CAP_PERFMON`, on a kernel with BTF, in the
    host's PID namespace ([Linux/ebpf/README.md](Linux/ebpf/README.md)). It is
    false otherwise, and nothing else changes.
  - The `ebpf` feature of `sysmon-core` is now on by default. It adds `aya` to
    Linux builds only.
  - `CollectorHandle::capabilities()`, with a `blocking_` twin. The app's
    `get_capabilities` uses it instead of creating a second probe.

- **`feat/windows-etw-net`:**
  - `has_per_pid_network` is true on Windows when sysmon runs elevated and has
    the ETW session ([Windows/README.md](Windows/README.md)). It can turn false
    while running, when another elevated sysmon starts, so read it from each
    frame.
  - The `etw` feature of `sysmon-core` is now on by default. It uses
    `windows-sys`; `ferrisetw` is no longer a dependency.
  - `CollectorHandle::shutdown()`: call it before the program exits.

- **`feat/android-packaging`:**
  - The privileged helper listens on TCP `127.0.0.1:47631`
    (`helper_protocol::HELPER_ADDRESS`), not on the abstract socket
    `\0sysmon_privileged_helper`. SELinux does not let an app connect to a
    Unix socket of the shell user (`avc: denied { connectto }`).
  - `serve(listener, probe, app_uid)` answers only processes of user
    `app_uid`. `HelperClient::connect` takes an address.
    `HELPER_SOCKET_NAME`, `helper_socket_display`, `connect_helper` and
    `detect_privilege` are gone.
  - The app moves between tiers while it runs, so read the capabilities from
    each frame.
  - Messages of the helper protocol and the wire format are unchanged.

- **`feat/macos-probe`:**
  - `NativeProbe` is `macos::MacosProbe` on macOS. It is the first real probe to
    send `?` (SCHEMA_PROPOSAL-5): for other users' processes, unless root.
  - `has_per_pid_network` is always false there.
  - `group_or_container` is the outermost app bundle, such as `Safari.app`.

- **`feat/macos-control`:**
  - `fetch_process_details` and `execute_action` work on macOS. Another user's
    process gives "permission denied", unless root.

- **`feat/android-device-overview`:** `sysmon_core::device` has what a phone
  reports about itself (RAM, storage, battery, thermal state, network rate, CPU
  clocks). It is not part of `SystemSnapshot` and the wire format is unchanged:
  the app asks for it with the command `get_device_overview`, outside the
  collector's tick. Tier 1 no longer tries `/proc/stat`.

- **`feat/macos-bundles`:** `tauri.macos.conf.json` makes `.app` and `.dmg`, for
  macOS 15 and newer ([macOS/README.md](macOS/README.md)).

---

## Blockers

None.

For the owner, blocking nothing: merge commits are still allowed on GitHub. The
`gh repo edit` command in GITHUB.md, *GitHub settings*, turns them off.
