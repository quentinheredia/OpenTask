# Linux

- [`ebpf/`](ebpf/README.md): the eBPF program for per-process network bytes
- [`packaging/`](packaging): what the `.deb` installs besides the app, and the
  test CI runs on both bundles

The Linux probe itself is `crates/sysmon-core/src/platform/linux.rs`.

## Build the `.deb` and the AppImage

Needs Tauri's Linux libraries (listed in `.github/workflows/ci.yml`) and Node 22.

```bash
npm --prefix crates/sysmon-app/ui ci
cd crates/sysmon-app
node ui/node_modules/@tauri-apps/cli/tauri.js build
```

They land in `target/release/bundle/`. Every CI run also attaches them as
`linux-bundles`.

## See more, without running the app as root

sysmon starts without privileges, and never needs to run as root. To opt in to
more, with the `.deb` installed:

```bash
pkexec /usr/libexec/sysmon/sysmon-privileges grant
```

Restart sysmon afterwards. `status` shows what it has, and `revoke` takes it
back. An update of the package takes it back too.

This puts file capabilities on `/usr/bin/sysmon-app`:

| Capability | Gives sysmon |
|---|---|
| `CAP_BPF`, `CAP_PERFMON` | network bytes per process, through eBPF |
| `CAP_SYS_PTRACE` | the program path of other users' processes |

Think before granting on a shared computer. It holds for **every user who can
start sysmon**, and `CAP_SYS_PTRACE` lets a program take over any process: a
flaw in sysmon would then be worth as much as root. The web view that draws
the UI runs in separate processes, which get none of these.

Other users' disk I/O and open sockets still need root. Reading them takes
`CAP_DAC_READ_SEARCH`, which opens every file on the computer, so the script
does not grant it. Nor does it grant control over other users' processes.

The AppImage cannot be granted anything: it runs from a temporary mount that
ignores file capabilities.
