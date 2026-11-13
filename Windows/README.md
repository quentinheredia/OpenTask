# Windows

Windows packaging and resources:

- `.msi` installer configuration (Phase 2)
- application manifest (requested execution level) and Win32 resource files
- ETW session configuration for per-PID network accounting, used through
  `ferrisetw` with the `etw` feature (Phase 2)

Nothing here is built yet. The Windows probe itself is
`crates/sysmon-core/src/platform/windows.rs`.
