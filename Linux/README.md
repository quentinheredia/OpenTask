# Linux

Linux packaging and the files the Linux probe needs outside Rust:

- [`ebpf/`](ebpf/README.md): the eBPF program for per-process network bytes
- `.deb` and `.AppImage` build configuration (Phase 2, not built yet)
- udev and polkit rules for unprivileged process control (Phase 2, not built
  yet)

The Linux probe itself is `crates/sysmon-core/src/platform/linux.rs`.
