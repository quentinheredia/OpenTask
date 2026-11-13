# Phase 1 — Parallel Core HAL & Unified UI

Two agents work at the same time against the contract locked in Phase 0
(`v0.01-contract-lock`, extended by `v0.02-mock-telemetry`):

- **Agent A (`systems-hal`)** makes `sysmon-core` real: delta math, and the
  Linux, Windows and Android probes.
- **Agent B (`ui-ipc-shell`)** builds everything a person sees: the Tauri v2
  app (desktop and Android), the binary IPC, the time-travel scrubber, and the
  terminal UI. All of it runs against `mock-telemetry`.

Neither waits for the other. Agent B never needs a real probe, and Agent A never
needs a UI.

Read first: [Implementation_phase0.md](Implementation_phase0.md) §0 (how
GITHUB.md maps to this repository, and why GITHUB.md wins over the protocol),
[dual_agent_orchestration_protocol.md](dual_agent_orchestration_protocol.md),
[SYNC_STATUS.md](SYNC_STATUS.md).

---

## 1. Rules for both agents

### 1.1 Branches and worktrees

- One worktree per agent, created once from `main`, with the recipe in
  `SYNC_STATUS.md`. **Each task below is its own branch**, cut inside that
  worktree from a freshly fetched `origin/main`, and merged by squash. Nothing
  named `agent-a/*` or `agent-b/*` is ever pushed.
- Every `feat`/`fix` branch's **first commit is a test that fails** for the
  reason the branch exists (GITHUB.md, *A test that fails first*). The tables
  below name that test. Paste its failure output into the pull request.
- Each agent sets its own `CARGO_TARGET_DIR` (`target/agent-a`, `target/agent-b`)
  so the two builds never block on the same `.cargo-lock`.
- Branches are tagged on merge by whoever merges, in merge order. The numbers in
  this file are not reserved; the slugs are.

### 1.2 Ownership

| Path | Agent A | Agent B |
|---|---|---|
| `crates/sysmon-core/**` | writes | reads only |
| `crates/sysmon-app/**`, `crates/sysmon-tui/**` | reads only | writes |
| `Linux/`, `Windows/`, `Android/` | writes probe-side files (eBPF objects, the Android helper) | writes app-side files (Tauri bundles, Gradle) |
| Root `Cargo.toml` `[workspace.dependencies]` | appends | appends |
| `Cargo.lock` | regenerated, never hand-merged | regenerated, never hand-merged |
| `SYNC_STATUS.md` | appends to its own sections | appends to its own sections |

**`Cargo.lock` on rebase.** If a rebase conflicts in `Cargo.lock`, take
`main`'s version (`git checkout --theirs Cargo.lock` during a rebase), then run
`cargo check --workspace` so Cargo re-adds this branch's dependencies, and
commit the result.

### 1.3 Contract changes

- **Breaking** (renaming, retyping or removing anything in `model.rs`,
  `platform/mod.rs`, or the collector's public API): a `SCHEMA_PROPOSAL` in
  `SYNC_STATUS.md` first. It merges only after the other agent has marked it
  `ACCEPTED`, in a pull request of its own whose title starts `core:`.
- **Additive** (a new method, a new field on `CollectorHistory`, a new
  `ProcessAction` variant): allowed for Agent A, announced in `SYNC_STATUS.md` in
  the same pull request.
- `mock-telemetry` must keep working after every Agent A merge. It is Agent B's
  only data source until Phase 2.

### 1.4 Checks

Every pull request runs the checks in Phase 0 §0.2. Agent B also runs the
frontend's `npm run typecheck`, `npm test` and `npm run build` inside
`crates/sysmon-app/ui`.

---

## 2. Agent A — `systems-hal`

**Owns** `crates/sysmon-core/**`. **Goal:** `spawn_collector` without
`mock-telemetry` produces true, measured frames on Linux, Windows and Android,
and the fast path allocates nothing once warmed up.

### 2.1 Cross-cutting decisions Agent A makes first

1. **Where rates are computed.** `ProcessDelta` carries rates
   (`cpu_usage_percent`, `*_bps`), and the locked model has no field for raw
   counters. Each probe therefore turns its raw counters into rates itself, using
   a shared `crates/sysmon-core/src/rates.rs`: a `RateTracker` holding an
   `FxHashMap<ProcessKey, RawCounters>` reserved to capacity at startup, which
   evicts dead keys and allocates nothing once full. The collector does not touch
   rates. If this proves wrong, the alternative (raw counters in the model) is a
   `SCHEMA_PROPOSAL`, not a quiet change.
2. **A procfs parser shared by Linux and Android.** Put the byte-slice parsers
   in `platform/procfs.rs`, compiled for
   `any(target_os = "linux", target_os = "android", test)`. The Android Tier 2
   helper reuses it (system.md §4), and the parsers' unit tests run on the
   Windows host against fixture bytes.
3. **The zero-allocation test.** `crates/sysmon-core/tests/zero_alloc.rs`
   installs a counting `#[global_allocator]` (in its own test binary, so it
   affects nothing else), warms the probe up with 3 polls, then asserts that 10
   more `poll_fast_metrics` calls make **0** allocations. Each OS probe adds
   itself to this test as it lands.

### 2.2 Task queue

Each row is one pull request. A row with several slugs ships as several pull
requests, in order.

| Task | Branch(es) | The test that fails first | Done when |
|---|---|---|---|
| **A1** Collector delta math & history | `feat/rate-tracker`, then `feat/top-process-history` | `rates.rs` unit test: two samples 500 ms apart, with 50 ms of CPU time, give 10 % on one core; a re-used PID with a new `start_time_ticks` starts from zero instead of producing a negative rate. Then: `CollectorHistory::top_processes` holds the 8 highest-CPU keys with 120-sample rings | Rates are correct across PID reuse and counter wrap; `top_processes` is announced in `SYNC_STATUS.md` as additive |
| **A2** Linux probe | `feat/linux-system-metrics`, `feat/linux-process-table`, `feat/linux-process-details`, `feat/linux-process-control` | In order: `/proc/stat` and `/proc/meminfo` fixtures parse to the expected numbers (host-runnable); `/proc/[pid]/stat` fixture gives utime, stime, starttime, rss (fields 14, 15, 22, 24) plus `/proc/[pid]/io` bytes, and `zero_alloc.rs` passes for `LinuxProbe`; a cgroup v2 line maps to `docker/<12-char id>` or `<unit>.service`, and a uid maps to a user name; suspending a spawned `sleep 30` makes `/proc/<pid>/stat` show `T` | All four merged; `capabilities()` reports `ElevatedAdminOrRoot` for euid 0 or `CAP_BPF`, and `StandardUser` otherwise; `cargo test -p sysmon-core` passes **on Linux** (WSL or CI) |
| **A3** Windows probe | `feat/windows-process-table`, `feat/windows-process-details`, `feat/windows-process-control` | In order: `poll_fast_metrics` on this host lists the test process's own PID with RSS > 0, and `zero_alloc.rs` passes for `WindowsProbe`; `fetch_static_process_info(self)` returns this test binary's `exe_path` and a non-empty user; a spawned `ping -n 30 127.0.0.1` is reported `'T'` after `Suspend` and not after `Resume` | All three merged; `cargo test -p sysmon-core` passes on Windows x86_64; `cargo check --target aarch64-pc-windows-msvc` passes |
| **A4** Android dual-tier probe | `feat/android-system-metrics`, `feat/android-helper-protocol`, `feat/android-activity-manager` | In order: Tier 1 reads meminfo and thermal-zone fixtures through `procfs.rs`, and capability detection with no helper socket reports `AndroidSandboxed`; a length-prefixed bincode frame of `Vec<ProcessDelta>` round-trips through the helper protocol, then over a real abstract socket `\0sysmon_privileged_helper` (test runs on Linux); the JNI `ActivityManager` mapping turns a `RunningAppProcessInfo` fixture into `StaticProcessInfo` with the package as `group_or_container` | Both Android targets `cargo check` clean; the helper binary (`sysmon-helper`, `[[bin]]` in `sysmon-core`, Android-only) streams frames on Linux; on-device verification is listed as Phase 2 |
| **A5** Verification | `ci/cargo-matrix` (if Actions minutes are approved, see `SYNC_STATUS.md`) | — (`ci` has no test) | A workflow runs fmt, clippy, tests on `ubuntu-latest` and `windows-latest`, and the six cross-target checks, on every pull request |

### 2.3 Windows notes Agent A will need

- `NtQuerySystemInformation` is under the `windows-sys` feature
  `Wdk_System_SystemInformation`. The documented `SYSTEM_PROCESS_INFORMATION`
  hides the I/O counters, so define a `#[repr(C)]` struct with the full
  documented-in-practice layout and walk `NextEntryOffset`.
- `NtSuspendProcess` and `NtResumeProcess` are not in `windows-sys`. Declare them
  with `windows_targets::link!("ntdll.dll" ...)` or an `extern "system"` block
  linked to `ntdll`.
- System totals: `GetSystemTimes` and `GlobalMemoryStatusEx` need
  `Win32_System_SystemInformation`. Elevation: `GetTokenInformation(TokenElevation)`.
- `start_time_ticks` = `CreateTime` (100 ns FILETIME units). State `'T'` = every
  thread `Waiting` with `WaitReason == Suspended`.

### 2.4 Out of scope for Agent A in Phase 1

eBPF (`aya`), ETW (`ferrisetw`), GPU (`nvml-wrapper`), per-PID network on any
OS, the socket table, and installers. These are Phase 2. The probes report
`has_per_pid_network: false` and network rates of `0` **only** where
`capabilities()` says so. The UI renders "n/a" for those columns, never "0 B/s".

---

## 3. Agent B — `ui-ipc-shell`

**Owns** `crates/sysmon-app/**` and `crates/sysmon-tui/**`. **Goal:** the
complete user-facing product, running on `mock-telemetry`
(`--features sysmon-core/mock-telemetry`), on desktop and on an Android emulator.

### 3.1 Stack

- **Tauri v2** (`tauri = "2"`, `tauri-build = "2"`), with the app in
  `crates/sysmon-app` and `tauri.conf.json` (lower case) beside its `Cargo.toml`.
- **Frontend in `crates/sysmon-app/ui/`:** React + TypeScript + Vite, tested with
  Vitest. The owner keeps a React component library, and their global
  instructions say to check its `CATALOG.md` before building any UI component,
  animation or mockup, and to add distinctive new components back. Agent B
  follows that.
- **Fonts:** JetBrains Mono, bundled locally (not from a CDN, so the Android app
  works offline), with `font-variant-numeric: tabular-nums` on every number.
- **Palette** (system.md §4), as CSS custom properties: `--bg #090A0F`,
  `--surface #12151E`, `--text #E2E8F0`, `--warn #F59E0B`, `--crit #EF4444`.

### 3.2 Task queue

| Task | Branch(es) | The test that fails first | Done when |
|---|---|---|---|
| **B0** Tauri v2 shell | `feat/tauri-shell` | A `tauri::test::mock_builder()` test invokes `get_capabilities` and gets `TelemetryCapabilities` back. It fails because the command and the Tauri app do not exist | `cargo tauri dev --features sysmon-core/mock-telemetry` opens a window on Windows; `#[cfg_attr(mobile, tauri::mobile_entry_point)]` is on `run()`; `cargo tauri android init` output is committed under `crates/sysmon-app/gen/android`; the placeholder `run()` is gone |
| **B1** Binary IPC bridge | `feat/binary-ipc` | Through `mock_builder`, `subscribe_telemetry(channel)` delivers a frame whose bytes `bincode::deserialize` into a `SystemSnapshot` with 800 processes; `dispatch_process_action(pid, "explode")` returns an error | `spawn_collector` starts in `.setup()` and its handle is in Tauri state; frames go out as raw bytes (`tauri::ipc::Response` / `InvokeResponseBody::Raw`; check the exact v2 type against the docs for the pinned version); `get_static_catalog` and `get_history` commands exist for late subscribers (Phase 0 §3.4.1); actions are `suspend`, `resume`, `terminate`, `kill`, `priority:<i32>` |
| **B2** TypeScript decoder & store | `feat/snapshot-decoder` | Vitest decodes `ui/src/ipc/__fixtures__/mock-tick1.bin`, a golden frame written by a Rust test in `sysmon-app` from the deterministic mock, and asserts 800 deltas and the exact `cpu_usage_percent` of slot 0. It fails because there is no decoder | A `DataView` decoder following the wire format in Phase 0 §3.1; a store holding `Map<"${pid}-${start_time_ticks}", StaticProcessInfo>` that removes `dead_keys`; merging a frame is O(N) and makes no per-row object allocation for unchanged rows; a decode benchmark for 800 rows is recorded in the pull request |
| **B3** Desktop table | `feat/process-table` | Vitest + Testing Library: 1,000 rows sorted by CPU % descending put the spike process first, and fewer than 60 row elements are in the DOM | Virtualized table (PID, Name, Group/Container, CPU %, RAM, Disk I/O, Net I/O, State) at `>= 768px`; group-by-container toggle; inspector drawer with Freeze/Thaw/Kill. Sockets and threads show "Not available yet" until the model carries them (a `SCHEMA_PROPOSAL`); screenshots in the pull request |
| **B3** Mobile cards | `feat/process-cards` | A pointer-event swipe left past the threshold on a card calls `dispatch_process_action(pid, "suspend")`, and a swipe right calls `kill` only after the confirmation step | `< 768px`: virtualized cards (Name, group badge, CPU %, RAM), swipe actions, slide-up bottom sheet with sparklines; checked on an Android emulator or at 390 px in a desktop window, with screenshots |
| **B4** Time-travel scrubber | `feat/time-travel-scrubber` | After 130 decoded frames, scrubbing to −60 s shows the values of frame 10, and frames arriving while scrubbing do not change what is shown | The frontend keeps the last 120 frames (≈ 5–6 MB for 800 rows); a slider pauses the live view and scrubs back up to 60 s; "Live" returns; canvas sparklines draw from `get_history` plus the frame ring; the scrubber stays at 60 fps on an 800-row table (measured, number in the pull request) |
| **B5** Terminal UI | `feat/terminal-dashboard` | A frame from the mock, rendered into `ratatui::backend::TestBackend` (120×40), shows "800 processes" in the header and the spike process in the first row | `ratatui` + `crossterm`; keys: arrows/`j` `k`, `s` sort, `f` freeze, `t` thaw, `K` kill (confirm), `q` quit; uses `blocking_dispatch_action`; works over SSH; numbers right-aligned |

### 3.3 Out of scope for Agent B in Phase 1

Real-probe integration (Phase 2), installers and signing (Phase 2), the socket
and thread inspector data (needs model fields; propose them in `SYNC_STATUS.md`).

---

## 4. Synchronisation

- Before starting a task, each agent reads `SYNC_STATUS.md` and
  `git log --oneline origin/main -20`.
- After merging, it updates its own row in `SYNC_STATUS.md` in the same pull
  request: task, tag, anything the other agent must know.
- **Blocked?** Write it under *Blockers* in `SYNC_STATUS.md` and take the next
  task. No task in this file depends on the other agent's queue.

## 5. Phase 1 is done when

1. A1–A4 and B0–B5 are merged and tagged. A5 is merged, or explicitly declined in
   `SYNC_STATUS.md`.
2. On `main`, without `mock-telemetry`: `cargo run -p sysmon-tui` shows this
   machine's real processes on Windows and on Linux.
3. With `mock-telemetry`: the Tauri app runs on Windows and on an Android
   emulator, with the table at `>= 768px`, cards below, and the scrubber working.
4. `zero_alloc.rs` passes for `LinuxProbe` and `WindowsProbe`.
5. Every open `SCHEMA_PROPOSAL` is `ACCEPTED`, `REJECTED` or moved to Phase 2.

## 6. Phase 2 preview (not this phase)

The UI is wired to the real probes on every target, the Android app is
verified on a device in both tiers, eBPF and ETW provide per-PID network, and
installers are built in `Linux/`, `Windows/` and `Android/`.
