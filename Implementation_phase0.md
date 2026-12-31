# Phase 0 — Foundation & Contract Lock

Phase 0 leaves `main` in a state where two agents can start Phase 1 at the same
time and never wait for each other:

- a Cargo workspace that builds for all six target triples,
- a locked shared contract (`model.rs`, `platform/mod.rs`, `lib.rs`),
- a deterministic `mock-telemetry` collector, so the UI can be built before any
  real OS probe exists,
- a `SYNC_STATUS.md` ledger, so the agents can coordinate without talking.

Read with: [system_architecture_and_project_scope.md](system_architecture_and_project_scope.md)
(called `system.md` in the other documents),
[system_monitor_initialization_blueprint.md](system_monitor_initialization_blueprint.md),
[dual_agent_orchestration_protocol.md](dual_agent_orchestration_protocol.md),
[GITHUB.md](GITHUB.md).

---

## 0. How GITHUB.md applies to this repository

GITHUB.md was written for a Next.js project. Its **process** applies here
unchanged: one branch per change, named `<kind>/<slug>`; a test that fails as the
branch's first commit; a draft pull request; a squash merge; a tag on every
merge of a `feat`, `content` or `fix` branch; no merge commits. Its
**project-specific details** map to this repository as follows.

### 0.1 Commit areas

| Area | What is in it |
|---|---|
| `workspace` | Root `Cargo.toml`, `Cargo.lock`, `.gitignore`, toolchain files |
| `core` | `crates/sysmon-core/src/{lib,model}.rs`, `crates/sysmon-core/Cargo.toml` |
| `platform` | `crates/sysmon-core/src/platform/**` |
| `collector` | `crates/sysmon-core/src/{collector,mock}.rs` |
| `app` | `crates/sysmon-app/**`, the Tauri shell and its `ui/` |
| `tui` | `crates/sysmon-tui/**` |
| `packaging` | `Linux/`, `Windows/`, `Android/` |
| `docs` | Every root `*.md`, including `SYNC_STATUS.md` |
| `ci` | `.github/workflows/**` |

### 0.2 Checks before a pull request is ready

These replace GITHUB.md's `npm run typecheck`, `npm test` and `next build`:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p sysmon-core --features mock-telemetry
# Cross-target compile checks (no linker needed: check does not link)
cargo check -p sysmon-core --target x86_64-unknown-linux-gnu
cargo check -p sysmon-core --target aarch64-unknown-linux-gnu
cargo check -p sysmon-core --target x86_64-pc-windows-msvc
cargo check -p sysmon-core --target aarch64-pc-windows-msvc
cargo check -p sysmon-core --target aarch64-linux-android
cargo check -p sysmon-core --target x86_64-linux-android
```

Install the cross targets once with
`rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-linux-android x86_64-linux-android`
(plus whichever of the two Windows targets the host lacks).

On a Windows host without MSVC Build Tools nothing links, `cargo check`
included. Phase 0 was verified in Docker (`rust:1`); `SYNC_STATUS.md`,
*Building on the owner's machine*, has the command.

### 0.3 Which rule wins

Where `dual_agent_orchestration_protocol.md` contradicts GITHUB.md, **GITHUB.md
wins**:

| Protocol says | What happens instead |
|---|---|
| Long-lived branches `agent-a/core-hal`, `agent-b/ui-ipc` | One short `feat/<slug>` branch per task (Phase 1 lists the slugs). Each agent keeps one **worktree** and switches branches inside it |
| `git merge --no-ff ...` integration merges | A squash merge per pull request; `main` stays a straight line |
| `feat(core): ...` commit subjects | `<area>: <what is now true>` |

The protocol's isolation rules still hold: separate worktrees, separate
`CARGO_TARGET_DIR`s, directory ownership, and `SCHEMA_PROPOSAL`s in
`SYNC_STATUS.md`.

### 0.4 What is not enforced yet

- **`test:fails-first`.** CI (`.github/workflows/ci.yml`) runs every check in 0.2
  on each pull request, but nothing yet checks that a branch's first commit
  fails. The author pastes that failure into the pull request.
- **Repository merge settings** (`gh repo edit ...` in GITHUB.md, *GitHub
  settings*) are a person's to apply. Until they are, merge with
  `gh pr merge --squash --delete-branch`.

---

## 1. Pull requests in Phase 0

Each pull request is merged before the next one is cut, so none is stacked.

| # | Branch | Kind | Tag on merge | Contents |
|---|---|---|---|---|
| 1 | `docs/sysmon-specs` | docs | — | The four specification files, `.gitignore`, this file, `Implementation_phase1.md` |
| 2 | `feat/contract-lock` | feat | `v0.01-contract-lock` | Workspace, `model.rs`, `platform/mod.rs`, three stub probes, placeholder `sysmon-tui` and `sysmon-app`, `Linux/` `Windows/` `Android/` READMEs |
| 3 | `feat/mock-telemetry` | feat | `v0.02-mock-telemetry` | `collector.rs`, `mock.rs`, the `mock-telemetry` feature, example `mock_stream` |
| 4 | `docs/sync-status` | docs | — | `SYNC_STATUS.md`, this checklist ticked |

---

## 2. Checklist

### 2.1 `docs/sysmon-specs`
- [x] Commit the existing specification documents unchanged.
- [x] `.gitignore`: `/target`, `**/node_modules/`, `**/dist/`, `.env`.
- [x] Write `Implementation_phase0.md` (this file) and `Implementation_phase1.md`.

### 2.2 `feat/contract-lock`
- [x] **First commit, on its own:** `crates/sysmon-core/tests/contract.rs`, which
      fails because there is no workspace or `sysmon-core` crate yet.
- [x] Root `Cargo.toml` as in the blueprint §4.1, plus serde's `rc` feature (§3.1).
- [x] `crates/sysmon-core/Cargo.toml` as in the blueprint §4.2, plus
      `mock-telemetry = []` and `tracing`.
- [x] `model.rs`: the blueprint §5.1, with only the changes in §3.1.
- [x] `platform/mod.rs`: the blueprint §5.2, plus a `compile_error!` for any
      other OS.
- [x] `platform/{linux,windows,android}.rs`: stub probes (§3.3).
- [x] `crates/sysmon-tui`, `crates/sysmon-app`: placeholder binaries that depend
      on `sysmon-core`, so the crate graph is checked from day one (§3.5).
- [x] `Linux/README.md`, `Windows/README.md`, `Android/README.md`: what each
      folder will hold, and that nothing in it is built yet.
- [x] All checks in §0.2 pass. `contract.rs` passes.

### 2.3 `feat/mock-telemetry`
- [x] **First commit, on its own:** `crates/sysmon-core/tests/mock_telemetry.rs`,
      which fails because `spawn_collector` and the `mock-telemetry` feature do
      not exist.
- [x] `collector.rs`: `CollectorConfig`, `CollectorHandle`, `spawn_collector`, a
      static-info cache keyed by `ProcessKey`, `dead_keys`, global history rings (§3.4).
- [x] `mock.rs`: `MockProbe`, which implements `PlatformProbe` (§3.4.3).
- [x] `lib.rs` re-exports the full contract surface from the protocol §3.
- [x] `cargo run -p sysmon-core --example mock_stream --features mock-telemetry`
      prints frames of 800 processes.
- [x] All checks in §0.2 pass.

### 2.4 `docs/sync-status`
- [x] `SYNC_STATUS.md`: ownership table, contract version, the worktree recipe,
      `SCHEMA_PROPOSAL` template, open proposals.
- [x] Tick this checklist.

---

## 3. Technical specification

### 3.1 The locked model (`crates/sysmon-core/src/model.rs`)

The blueprint's §5.1 is followed field for field. It does not compile exactly as
written, so these are the only changes. None changes a field name or type:

| Blueprint as written | Problem | Change |
|---|---|---|
| `ProcessDelta` derives `Default` | `ProcessKey` has no `Default` | `ProcessKey` also derives `Default` |
| `MetricRingBuffer<const N>` derives serde over `[f32; N]` | serde implements arrays only up to length 32, and not for a generic `N` | `samples` takes `#[serde(with = "f32_array")]`, a hand-written module that writes the array as a sequence and reads it back with a length check |
| `SystemSnapshot.new_static_procs: Vec<Arc<StaticProcessInfo>>` | serde needs its `rc` feature to serialize `Arc` | the workspace's `serde` dependency adds `"rc"` |

The changes add these methods (no new fields):

- `MetricRingBuffer::iter_chronological()`: oldest to newest, for scrubbing.
- `MetricRingBuffer::latest()`.
- `ProcessDelta::state()`: the `state_code` byte as a `char`.

`v0.20-contract-v2` later added two fields, `MetricRingBuffer::filled` and
`TelemetryCapabilities::has_system_cpu` (`SYNC_STATUS.md`, *Contract*).

`model.rs` is **locked** once `feat/contract-lock` merges. Changing a field name
or type requires a `SCHEMA_PROPOSAL` in `SYNC_STATUS.md` that both agents accept
(protocol §6).

#### Wire format (what Agent B's decoder reads)

`bincode` 1.x with `bincode::serialize` defaults: little-endian, fixed-width
integers, `usize`/sequence lengths as `u64`, `String` as `u64` length + UTF-8
bytes, `Option` as a `u8` tag (0/1) followed by the value, enum variant indices as
`u32`, `Arc<T>` written as `T`, `f32` as IEEE-754 LE. `ProcessDelta` is
`4 + 8 + 4 + 8*6 + 4 + 1 = 69` bytes on the wire. `#[repr(C)]` padding is not
serialized.

### 3.2 Platform routing (`crates/sysmon-core/src/platform/mod.rs`)

The blueprint's §5.2, verbatim: `ProcessAction`, the `PlatformProbe: Send` trait,
`NativeProbe` type aliases behind `#[cfg(target_os = ...)]`, and
`create_native_probe()`. Added: `compile_error!` when the target OS is not
Linux, Windows or Android, so an unsupported host fails with a sentence rather
than "cannot find type `NativeProbe`".

`target_os = "linux"` does **not** match Android (Android is
`target_os = "android"`), so the three modules never compile together.

### 3.3 Stub probes (`linux.rs`, `windows.rs`, `android.rs`)

Each defines its probe struct (`LinuxProbe`, `WindowsProbe`, `AndroidProbe`)
with `pub fn new() -> anyhow::Result<Self>` and a `PlatformProbe` impl that:

- `capabilities()`: reports everything `false`, with `PrivilegeMode::StandardUser`
  (Linux, Windows) or `PrivilegeMode::AndroidSandboxed` (Android). Privilege
  detection is Phase 1.
- `poll_fast_metrics`, `fetch_static_process_info`, `execute_action`: return
  `Err` naming the Phase 1 task that implements them. **A stub never returns
  zeros as if they were measurements.** The collector logs the error and sends
  no frame, so a UI on a stub shows "no data" and never "0 % CPU".

The stubs pull no OS crates into scope beyond what is needed to compile, but
`Cargo.toml` already declares the target-gated dependencies, so Phase 1 adds no
`[target.*]` sections.

### 3.4 Collector (`crates/sysmon-core/src/collector.rs`)

#### 3.4.1 Public API (locked with the model)

```rust
pub struct CollectorConfig {
    pub tick_interval: Duration,   // default 500 ms: 120 samples = 60 s of history
    pub channel_capacity: usize,   // broadcast buffer, default 16 frames
}

#[derive(Clone)]
pub struct CollectorHandle { /* … */ }

impl CollectorHandle {
    /// A receiver for every frame produced from now on.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Arc<SystemSnapshot>>;
    /// Static info for every process the collector currently knows about.
    pub fn static_catalog(&self) -> Vec<Arc<StaticProcessInfo>>;
    /// Global time series, oldest sample first via `iter_chronological()`.
    pub fn history(&self) -> CollectorHistory;
    /// Ask the probe to act on a process; resolves after the collector thread ran it.
    pub async fn dispatch_action(&self, pid: Pid, action: ProcessAction) -> anyhow::Result<()>;
    /// The same, for callers outside an async runtime (the TUI).
    pub fn blocking_dispatch_action(&self, pid: Pid, action: ProcessAction) -> anyhow::Result<()>;
}

#[derive(Debug, Clone, Default)]
pub struct CollectorHistory {
    pub cpu_total_percent: MetricRingBuffer<HISTORY_LEN>,
    pub mem_used_percent: MetricRingBuffer<HISTORY_LEN>,
}

pub const HISTORY_LEN: usize = 120;

pub fn spawn_collector(config: CollectorConfig) -> CollectorHandle;
```

`spawn_collector` uses `MockProbe` when the `mock-telemetry` feature is on, and
`platform::create_native_probe()` otherwise.

**Subscribing.** A frame carries static info only for processes that are new
since the previous frame. A late subscriber therefore calls `subscribe()`
first, then `static_catalog()`, and merges both. Inserting the same key twice is
harmless; subscribing second could miss a process.

#### 3.4.2 The loop

- Runs on a dedicated `std::thread` (`sysmon-collector`), so neither the TUI nor
  the app needs a tokio runtime for the collector itself. `broadcast::Sender::send`
  is synchronous.
- Waits for each tick with `recv_timeout` on its command channel, so actions run
  between ticks without waiting for one. The first frame comes one interval
  after `spawn_collector`.
- Each tick: clear the reused `deltas` buffer → `probe.poll_fast_metrics` → for
  each key not in the `FxHashMap<ProcessKey, Arc<StaticProcessInfo>>` cache, call
  `fetch_static_process_info` once and add it to `new_static_procs` → compute
  `dead_keys` from two swapped `FxHashSet<ProcessKey>`s → evict dead keys from
  the cache → push global CPU and memory into the history rings → broadcast an
  `Arc<SystemSnapshot>`.
- If `poll_fast_metrics` fails, the tick produces no frame and logs at `warn`.
  If `fetch_static_process_info` fails (a process that died between the two
  calls), the delta is still sent, without static info, and the fetch is retried
  next tick.
- The thread exits when every `CollectorHandle` has been dropped.
- Delta math (CPU % from raw ticks, bytes per second) is **Phase 1, task A1**.
  In Phase 0 the probe reports rates directly, which is what the mock does.

#### 3.4.3 `mock-telemetry` (`crates/sysmon-core/src/mock.rs`)

`MockProbe` implements `PlatformProbe`, so the mock exercises the real collector
loop (cache, `new_static_procs`, `dead_keys`, history, actions) and not a
parallel copy of it.

- **800 processes** in fixed slots. Slot `s` has PID `1000 + 4·s`.
- **Deterministic.** All values derive from the tick number and the slot index.
  There is no RNG and no clock, so two mocks produce byte-identical frames, and
  tests can assert exact values.
- **Visibly synthetic.** Names are `mock-<role>-<slot>` and groups `mock/<group>`,
  so a screenshot of mock data cannot be taken for a real machine.
- **Waves.** Each slot's CPU % is a sine wave with its own period (40–160
  ticks) and phase. Every 40 ticks one slot (rotating) spikes to 95 % for 6
  ticks. RSS, disk and network rates follow their own waves. There are 8 cores,
  16 GiB of RAM, and a temperature of `Some(…)` °C.
- **Withheld readings.** Every tenth slot (9, 19, 29, …) is another user's
  process as macOS shows it: state `'?'`, a name and network rates, and no
  other readings. Its details and every action on it are refused with
  "permission denied" (SCHEMA_PROPOSAL-5).
- **Churn and PID reuse.** Every 20 ticks one slot (rotating) exits and is
  respawned at once with the **same PID** and a new `start_time_ticks`. The next
  frame carries the old key in `dead_keys` and the new one in
  `new_static_procs`, which is exactly the PID-reuse case `ProcessKey` exists
  for.
- **Actions.** `Suspend` sets state `'T'` and CPU to 0; `Resume` restores `'S'`
  or `'R'`; `Terminate` and `ForceKill` remove the process (it appears in
  `dead_keys`), and its slot respawns 10 ticks later with a new key.
  `SetPriority` is accepted and has no effect. An unknown PID is an `Err`.

### 3.5 Placeholder crates

- `sysmon-tui`: `main.rs` prints one line naming Phase 1 task B5. Feature
  `mock-telemetry` forwards to `sysmon-core/mock-telemetry`.
- `sysmon-app`: `lib.rs` with `pub fn run()`, and `main.rs` that calls it. **No
  Tauri dependency yet.** `tauri-build` needs `tauri.conf.json`, icons and a
  frontend `dist`, all owned by Agent B. Converting the placeholder into a Tauri
  v2 app is Phase 1, task B0. The blueprint's `Tauri.conf.json` must be named
  `tauri.conf.json` (lower case), or Tauri does not find it.

### 3.6 OS folders

`Linux/`, `Windows/` and `Android/` each get a `README.md` stating what the
folder will hold (packaging, rules, manifests, the Android helper) and that
nothing in it is built in Phase 0. Git does not track empty directories, so
without the README the folders would not exist in a clone.

---

## 4. Acceptance — Phase 0 is done when

1. `main` holds all four pull requests, and `v0.01-contract-lock` and
   `v0.02-mock-telemetry` are tagged with releases.
2. Every check in §0.2 passes on `main`.
3. `cargo test -p sysmon-core --features mock-telemetry` shows: 800 processes in
   the first frame, each with static info; no static info repeated in a later
   frame; a PID reused with a new key; suspend and kill reflected in the next
   frame; two mocks producing byte-identical frames.
4. `SYNC_STATUS.md` exists and shows contract version `v0.01-contract-lock`.

## 5. Handoff to Phase 1

See [Implementation_phase1.md](Implementation_phase1.md). Each agent creates its
worktree from `main` with the recipe in `SYNC_STATUS.md`.

## 6. Deferred from Phase 0

| Item | Why deferred | Where |
|---|---|---|
| `ci/cargo-matrix` GitHub Actions workflow (fmt, clippy, test, the six cross-checks) | Needed a decision on Actions minutes for a private repository; the repository is now public | Done: `.github/workflows/ci.yml` |
| `test:fails-first` checker (GITHUB.md) | Needed CI first | Open |
| Repository merge settings | A person's to apply | GITHUB.md, *GitHub settings* |
| Real tests for `linux.rs` on a Linux host | Phase 1, task A2: WSL or CI | Phase 1 |
