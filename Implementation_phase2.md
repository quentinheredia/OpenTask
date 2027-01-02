# Phase 2: from Phase 1 to v1

What was merged, in order. `ci`, `docs` and `packaging` branches get no tag
(GITHUB.md). Numbers are the plan's.

| Done | Task | Branch | PR | Tag | What is now true |
|---|---|---|---|---|---|
| [x] | 1.1 | `core/contract-v2` | [#23](https://github.com/quentinheredia/OpenTask/pull/23) | `v0.20-contract-v2` | rings know how full they are, and probes say when CPU is not measured |
| [x] | 1.3 | `ci/cargo-matrix` | [#24](https://github.com/quentinheredia/OpenTask/pull/24) | — | every pull request runs the full check matrix |
| [x] | 1.2 | `feat/process-inspector` | [#25](https://github.com/quentinheredia/OpenTask/pull/25) | `v0.21-process-inspector` | the inspector lists a process's sockets and threads |
| [x] | 2.1 | `feat/live-probe-integration` | [#26](https://github.com/quentinheredia/OpenTask/pull/26) | `v0.22-live-probe-integration` | the front ends run on live probes, and say why an action was refused |
| [x] | 2.2 | `feat/linux-ebpf-net` | [#27](https://github.com/quentinheredia/OpenTask/pull/27) | `v0.23-linux-ebpf-net` | network bytes per process on Linux, with eBPF |
| [x] | 2.2 | `feat/windows-etw-net` | [#28](https://github.com/quentinheredia/OpenTask/pull/28) | `v0.24-windows-etw-net` | network bytes per process on Windows, with ETW |
| [x] | 2.3 | `feat/android-packaging` | [#29](https://github.com/quentinheredia/OpenTask/pull/29) | `v0.25-android-packaging` | the Android app builds, and both tiers work |
| [x] | 2.4 | `packaging/desktop-bundles` | [#30](https://github.com/quentinheredia/OpenTask/pull/30) | — | `.deb`, AppImage, `.msi` and NSIS setup |
| [x] | 2.5 | `docs/v1-release` | this one | — | this checklist, the README, and the full check matrix |

## Where it differs from the plan

| Planned | Built | Why |
|---|---|---|
| eBPF program in Rust | C, built with clang and committed as an object | the Rust toolchain for it needs nightly |
| `ferrisetw` | `windows-sys` directly | less code between us and the trace session |
| Android helper on the socket `\0sysmon_privileged_helper` | TCP on `127.0.0.1:47631`, for sysmon's user id only | SELinux keeps apps from the shell user's sockets, and the helper answered anyone |
| `cap_net_admin` | `cap_perfmon` | our eBPF programs need the second and never the first |

The older documents still describe the plan. Where they disagree with this
table or the READMEs, these are right.

## Not verified

- Android on a physical device, or through Shizuku's `rish`. CI's emulator is
  x86_64, API 34; an `aarch64` one was tried by hand.
- The Android overview, widget, lock screen card and overlay on anything but
  an API 34 emulator. Lint checks the calls against Android 8.0 (API 26).
- Windows on ARM64, beyond compiling.
- Linux on `aarch64` beyond the tests, and kernels older than the CI runner's.
- The polkit password dialog.
- Signed packages: there are no signing keys yet.
- Opening a downloaded, unsigned `.dmg` on a Mac through *Open Anyway*.
- macOS other than 15 (CI) and 26.5 (tried by hand, Apple Silicon only).

## Known gaps

- Without a graphical session, as over `ssh -X` or on CI, the Linux app can take
  30 seconds to open: GTK waits for a desktop portal that cannot start. With a
  working session bus it takes half a second. Use `sysmon-tui` there.
- Another user's disk I/O on Linux reads `0 B/s` when it cannot be read. The
  model has no way to say "not measured" for one process.
