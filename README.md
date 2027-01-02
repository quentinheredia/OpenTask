# OpenTask (`sysmon`)

A fast, cross-platform process and resource monitor in Rust, aiming to replace `htop`, `btop` and Windows Task Manager with one codebase for Linux, Windows, macOS and Android (x86_64 and aarch64).

> **Status:** ready for v1. Everything below is built and merged for Linux, Windows, macOS and Android, and CI builds, installs and runs each package on every pull request. The packages are not signed yet, and some things have not been tried on real hardware: see [what is not verified](Implementation_phase2.md#not-verified).

## What it does

- **Low-overhead polling:** static process metadata is read once per PID and cached by `(pid, start_time)`, so the 250–500 ms refresh path avoids string allocations.
- **Native probes per OS:** Win32/NT APIs on Windows (no WMI), buffered `/proc` on Linux, `sysctl` and `libproc` on macOS, and a sandboxed or Shizuku/ADB-privileged tier on Android.
- **Process control:** freeze, thaw and kill processes through one interface (`SIGSTOP`/`SIGCONT` on Unix, `NtSuspendProcess`/`NtResumeProcess` on Windows).
- **Network per process:** bytes in and out of every process, from eBPF on Linux and ETW on Windows, when it runs with the privileges for it.
- **Inspector:** the open sockets and threads of a process, read only when asked for.
- **History:** 60-second ring buffers for scrubbing back through CPU, memory and network spikes.
- **Two front ends:** a Tauri v2 desktop and mobile app that receives binary frames over IPC, and a `ratatui` terminal UI for SSH sessions.

## Layout

```
crates/
  sysmon-core/   cross-platform probes, PID cache, rate tracking, ring buffers, mock telemetry
  sysmon-app/    Tauri v2 desktop (Windows, Linux, macOS) and Android app
  sysmon-tui/    terminal dashboard (ratatui + crossterm)
Linux/ Windows/ macOS/ Android/   per-OS packaging, scripts and notes
```

Design docs: [system architecture and scope](system_architecture_and_project_scope.md), [initialization blueprint](system_monitor_initialization_blueprint.md), [phase 0](Implementation_phase0.md), [phase 1](Implementation_phase1.md), [phase 2](Implementation_phase2.md).

## How it's built

Development runs as two AI coding agents working in parallel git worktrees: one owns `sysmon-core`, the other the app and terminal UI. They are coordinated by a written protocol ([dual_agent_orchestration_protocol.md](dual_agent_orchestration_protocol.md)) with a locked data contract, schema proposals and a shared status ledger ([SYNC_STATUS.md](SYNC_STATUS.md)). Branching and PR rules are in [GITHUB.md](GITHUB.md).

## Run it

Rust stable. Windows also needs Visual Studio 2022 Build Tools (C++ and the Windows 11 SDK); use PowerShell there.

```bash
cargo run --release -p sysmon-tui
```

In the terminal dashboard: `j`/`k` or the arrows move, `s` changes the sort order, `f` freezes, `t` thaws, `K` kills, `q` quits.

The Tauri app also needs Node 22 and, on Linux, the WebKitGTK libraries listed in [SYNC_STATUS.md](SYNC_STATUS.md):

```bash
npm --prefix crates/sysmon-app/ui ci
cd crates/sysmon-app
node ui/node_modules/@tauri-apps/cli/tauri.js dev
```

## Package it

From `crates/sysmon-app`, after the `npm ci` above:

| For | Command | Makes |
|---|---|---|
| Linux, on Linux | `node ui/node_modules/@tauri-apps/cli/tauri.js build` | `.deb`, `.AppImage` |
| Windows, on Windows | the same | `.msi`, `-setup.exe` |
| macOS, on macOS | the same | `.app`, `.dmg` |
| Android, with its SDK and NDK | `node ui/node_modules/@tauri-apps/cli/tauri.js android build --apk --aab --target aarch64 x86_64` | universal `.apk`, `.aab` |

Every CI run attaches them too, as `linux-bundles`, `windows-bundles`, `macos-bundles-*` and `android-debug`. Signing and the rest: [Linux](Linux/README.md), [Windows](Windows/README.md), [macOS](macOS/README.md), [Android](Android/README.md).

## What it can see

sysmon starts with ordinary rights and says "n/a" or "Not measured" for what those do not reach. More is always your choice:

| | By default | With more rights | How |
|---|---|---|---|
| Linux | every process; disk I/O and sockets of your own only | network per process, other users' program paths | [`sysmon-privileges grant`](Linux/README.md#see-more-without-running-the-app-as-root), not root |
| Windows | every process | network per process, control of other users' processes | [*Run as administrator*](Windows/README.md#run-it-as-administrator) |
| Android | RAM, storage, battery, thermal state, network rate, and sysmon itself | every process, system CPU | [the helper](Android/README.md#start-the-helper), over `adb` or Shizuku |
| macOS 15 or newer | every process's name, path and user; readings and control of your own only | readings and control of every process that macOS does not protect | [`sudo`](macOS/README.md#see-more-in-the-terminal), terminal dashboard only |

Read the linked section before granting: it says what you give away.

## Test it

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p sysmon-core --features mock-telemetry   # 800 deterministic mock processes
```

In `crates/sysmon-app/ui`: `npm run typecheck`, `npm test` and `npm run build`. CI adds eight cross-target checks, native Windows and macOS tests, eBPF as root, and the packages ([ci.yml](.github/workflows/ci.yml)).
