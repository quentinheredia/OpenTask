# Windows

- [`packaging/`](packaging): the application manifest, and the test CI runs on
  both installers

The Windows probe itself is `crates/sysmon-core/src/platform/windows.rs`.

## Build the installers

Needs the Visual Studio C++ build tools and Node 22.

```powershell
npm --prefix crates/sysmon-app/ui ci
cd crates/sysmon-app
node ui/node_modules/@tauri-apps/cli/tauri.js build
```

`target/release/bundle/` then holds an `.msi` (WiX) and a `-setup.exe` (NSIS).
Every CI run also attaches them as `windows-bundles`. They are not signed, so
SmartScreen warns about a downloaded one.

Both install for all users, into `Program Files`. That matters for the next
section: a program you run as administrator must not sit in a folder that any
other program of yours can write to.

## Run it as administrator

The manifest says `asInvoker`: sysmon starts with your ordinary rights and
never asks for more. Elevated, it also has network bytes per process, and can
control processes of other users. For that, right-click sysmon in the Start menu
and choose *Run as administrator*, or:

```powershell
Start-Process "$env:ProgramFiles\sysmon\sysmon-app.exe" -Verb RunAs
```

Processes that Windows itself protects, such as antivirus services, refuse
control even then.

## Per-process network bytes (ETW)

Run as administrator, sysmon counts the TCP and UDP bytes each process sends
and receives, over IPv4 and IPv6, from the kernel's own trace events
(`windows_net.rs`). Otherwise the network columns read "n/a".

It starts a trace session named `sysmon-net`. There is one for the whole
system, so of two elevated sysmons the one started last has the numbers. The
session ends with sysmon. After a crash it stays until the next elevated start,
or until you stop it:

```
logman stop sysmon-net -ets
```
