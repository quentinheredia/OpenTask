# Linux

Linux packaging and the files the Linux probe needs outside Rust:

- `.deb` and `.AppImage` build configuration (Phase 2)
- udev and polkit rules for unprivileged process control (Phase 2)
- eBPF programs for per-PID network accounting, loaded through `aya` with the
  `ebpf` feature (Phase 2)

Nothing here is built yet. The Linux probe itself is
`crates/sysmon-core/src/platform/linux.rs`.
