# SYNC_STATUS

The shared ledger for Agent A (`systems-hal`) and Agent B (`ui-ipc-shell`).
Read it before starting a task. Update your own section in the same pull
request that changes what it says. Rules:
[dual_agent_orchestration_protocol.md](dual_agent_orchestration_protocol.md) §6
and [Implementation_phase1.md](Implementation_phase1.md) §1.

---

## Contract

| | |
|---|---|
| Locked at | `v0.01-contract-lock` (model, platform trait), `v0.02-mock-telemetry` (collector API) |
| Files | `crates/sysmon-core/src/model.rs`, `crates/sysmon-core/src/platform/mod.rs`, the public items of `crates/sysmon-core/src/collector.rs` |
| Wire format | bincode 1.x defaults; `ProcessDelta` = 69 bytes ([Implementation_phase0.md](Implementation_phase0.md) §3.1) |
| Mock | `--features sysmon-core/mock-telemetry`; 800 processes, deterministic ([Implementation_phase0.md](Implementation_phase0.md) §3.4.3) |

Changes since lock: none.

---

## Agents

| Agent | Owns | Worktree | Current task | Last merged |
|---|---|---|---|---|
| A `systems-hal` | `crates/sysmon-core/**` | `../OpenTask-agent-a` | A3 `feat/windows-probe`: draft #15, written and compile-checked, waiting for `cargo test -p sysmon-core` on Windows (see *Blockers*). A1, A2, A4 done | `fix/helper-banner` |
| B `ui-ipc-shell` | `crates/sysmon-app/**`, `crates/sysmon-tui/**` | `../OpenTask-agent-b` | next: B5 `feat/terminal-dashboard` | `feat/time-travel-scrubber` (tag in `git tag`) |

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

The owner's Windows ARM64 machine has **no MSVC Build Tools**, so no Rust
crate can link there. That includes `cargo check`, because build scripts
link. Until Build Tools are installed, run every check in Docker. Docker
Desktop is installed. The Phase 0 checks are:

```bash
docker run --rm -v "$PWD:/work" -w /work -e CARGO_TARGET_DIR=/work/target/docker \
  -v sysmon-cargo-registry:/usr/local/cargo/registry rust:1 \
  sh -c 'cargo test --workspace && cargo test -p sysmon-core --features mock-telemetry'
```

The container is linux/arm64. It covers Linux tests and all six cross-target
`cargo check`s. It cannot run Windows tests (A3) or the Tauri desktop app
(B0); see *Blockers*.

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
- **Status:** OPEN

### SCHEMA_PROPOSAL-2: data for the inspector drawer
- **From:** Phase 0, 2026-11-13
- **Change:** to be specified by Agent A in Phase 1. Per-process open sockets
  and a thread breakdown, delivered on request (a cold-path query) rather than
  in every frame.
- **Why:** the desktop inspector drawer (B3) has Open Sockets and Thread
  Breakdown panels with nothing to show. Until then they read "Not available
  yet".
- **Breaking:** no, if added as a new probe method plus a new collector query.
- **Status:** OPEN

### SCHEMA_PROPOSAL-3: say when system CPU is not measured
- **From:** Agent A, 2026-11-13
- **Change:** `TelemetryCapabilities` gains `has_system_cpu: bool`.
- **Why:** an unrooted Android app (Tier 1) cannot read `/proc/stat`
  (Android 8+). It then sends `cpu_total_percent: 0.0` and an empty
  `cpu_per_core_percent`, which a UI would draw as an idle CPU. The probe
  knows the reading is missing (`SandboxReader::has_system_cpu`), but the
  model cannot say so.
- **Breaking:** yes (wire format of `TelemetryCapabilities`).
- **Until accepted:** Agent B can treat an empty `cpu_per_core_percent` as
  "not measured". Every probe that measures CPU sends at least one core.
- **Status:** OPEN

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
  - A process's rings start when it is first seen. Until SCHEMA_PROPOSAL-1
    lands, unfilled slots read `0.0`.
  - For B4: sparklines and the scrubber can now draw per-process series.
- **Agent A, `feat/android-system-metrics`:** `PrivilegeMode` derives
  `PartialEq` and `Eq`. This changes no fields and does not change the wire
  format.

---

## Blockers

| Blocker | Blocks | Owner |
|---|---|---|
| No MSVC Build Tools on the owner's machine (`link.exe` not found) | A3 Windows tests; B0 `cargo tauri dev` on Windows; any native Windows build | Owner: install "Build Tools for Visual Studio" with the C++ workload for ARM64, and the Windows SDK |
| No CI | Every check is run by hand; "CI green against current `main`" cannot be shown | Owner: approve Actions minutes for `ci/cargo-matrix` (Phase 1, A5) |
| Repository merge settings not applied | Merge commits are still allowed on GitHub | Owner: the `gh repo edit` command in GITHUB.md, *GitHub settings* |
