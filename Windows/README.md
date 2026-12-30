# Windows

Windows packaging and resources:

- `.msi` installer configuration (Phase 2)
- application manifest (requested execution level) and Win32 resource files

Nothing here is built yet. The Windows probe itself is
`crates/sysmon-core/src/platform/windows.rs`.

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
