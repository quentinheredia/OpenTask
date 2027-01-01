# macOS

- [`packaging/`](packaging): the test CI runs on the disk image

The macOS probe itself is `crates/sysmon-core/src/platform/macos.rs`. It needs
macOS 15 or newer, on Apple Silicon or Intel.

## Build the app

Needs Xcode's command line tools (`xcode-select --install`), Rust and Node 22.

```bash
npm --prefix crates/sysmon-app/ui ci
cd crates/sysmon-app
node ui/node_modules/@tauri-apps/cli/tauri.js build
```

`target/release/bundle/` then holds `sysmon.app` and a `.dmg` for the processor
it was built on. Every CI run also attaches them, as `macos-bundles-arm64` and
`macos-bundles-x86_64`.

## Open a downloaded one

The app is signed ad hoc: the signature shows that the app is undamaged, not who
made it. macOS therefore refuses to open a downloaded copy. If you trust where
it came from:

1. Open the `.dmg` and drag sysmon onto Applications.
2. Open sysmon once, and close the warning.
3. In System Settings, under *Privacy & Security*, choose *Open Anyway* next to
   the message about sysmon.

This is Apple's protection against unknown software, so do it only for this app
and only for a copy from this repository. One that you built yourself opens
without it.

## See more, in the terminal

As an ordinary user, macOS lets sysmon read and control your own processes only.
Others are listed with their name, path and user, state `?`, and "n/a" for the
rest. As root, the terminal dashboard has them all:

```bash
cargo build --release -p sysmon-tui
sudo target/release/sysmon-tui
```

That runs the whole dashboard as root, so a mistaken kill can hit any process
that macOS does not protect. Do not start the desktop app as root: its window is
a web view.

Network bytes per process and temperature are not measured: Apple gives other
programs no interface for them.
