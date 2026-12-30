# OpenTask (`sysmon`)

A fast, cross-platform process and resource monitor in Rust, aiming to replace `htop`, `btop` and Windows Task Manager with one codebase for Linux, Windows and Android (x86_64 and aarch64).

> **Status:** Phase 1 in progress. The shared data contract, mock telemetry, rate tracking and the Windows probe (list, name, suspend, resume and terminate every process) are merged, along with the Tauri desktop shell and the terminal dashboard. CI runs every check on each pull request. Linux and Android packaging and eBPF network accounting are Phase 2 and not built yet.

## What it does

- **Low-overhead polling:** static process metadata is read once per PID and cached by `(pid, start_time)`, so the 250–500 ms refresh path avoids string allocations.
- **Native probes per OS:** Win32/NT APIs on Windows (no WMI), buffered `/proc` on Linux, and a sandboxed or Shizuku/ADB-privileged tier on Android.
- **Process control:** freeze, thaw and kill processes through one interface (`SIGSTOP`/`SIGCONT` on Unix, `NtSuspendProcess`/`NtResumeProcess` on Windows).
- **History:** 60-second ring buffers for scrubbing back through CPU, memory and network spikes.
- **Two front ends:** a Tauri v2 desktop and mobile app that receives binary frames over IPC, and a `ratatui` terminal UI for SSH sessions.

## Layout

```
crates/
  sysmon-core/   cross-platform probes, PID cache, rate tracking, ring buffers, mock telemetry
  sysmon-app/    Tauri v2 desktop (Windows, Linux) and Android app
  sysmon-tui/    terminal dashboard (ratatui + crossterm)
Linux/ Windows/ Android/   per-OS packaging and helper files (mostly Phase 2)
```

Design docs: [system architecture and scope](system_architecture_and_project_scope.md), [initialization blueprint](system_monitor_initialization_blueprint.md), [phase 0](Implementation_phase0.md), [phase 1](Implementation_phase1.md).

## How it's built

Development runs as two AI coding agents working in parallel git worktrees: one owns `sysmon-core`, the other the app and terminal UI. They are coordinated by a written protocol ([dual_agent_orchestration_protocol.md](dual_agent_orchestration_protocol.md)) with a locked data contract, schema proposals and a shared status ledger ([SYNC_STATUS.md](SYNC_STATUS.md)). Branching and PR rules are in [GITHUB.md](GITHUB.md).

## Build

Rust stable. Windows builds need Visual Studio 2022 Build Tools (C++ and the Windows 11 SDK); run them from PowerShell.

```bash
cargo test --workspace
cargo test -p sysmon-core --features mock-telemetry   # 800 deterministic mock processes
cargo run -p sysmon-tui                               # terminal dashboard
```

The Tauri app also needs Node for its front end (`crates/sysmon-app/ui`) and, on Linux, the WebKitGTK development libraries listed in [SYNC_STATUS.md](SYNC_STATUS.md).
