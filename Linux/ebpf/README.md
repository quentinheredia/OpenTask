# Per-process network bytes (eBPF)

`net.bpf.c` counts the TCP and UDP payload bytes each process sends and
receives. `sysmon-core` embeds the compiled object
(`crates/sysmon-core/src/platform/net.bpf.o`) and loads it with `aya`
(`linux_net.rs`), so building sysmon needs no BPF compiler.

| Script | What it does |
|---|---|
| `build.sh` | Recompiles the object in a Debian container (needs Docker) |
| `build.sh --check` | Checks that the committed object matches the source; CI runs it |
| `test.sh` | Runs the eBPF tests as root on this machine's kernel; CI runs it |

## When it is used

The probe tries to load it at startup when it runs as root or with `CAP_BPF`
or `CAP_SYS_ADMIN`. Loading needs all of:

- root, or `CAP_BPF` and `CAP_PERFMON`
- a kernel with BTF (`/sys/kernel/btf/vmlinux`) that can attach to functions:
  Linux 5.5 on x86_64, 6.4 on aarch64
- the host's PID namespace, because the kernel counts by host process ids. A
  container needs `--pid=host`.

Otherwise sysmon runs as before, and network columns read "n/a".

## What is counted

Payload bytes, not headers or retransmissions, for TCP and UDP over IPv4 and
IPv6, loopback included. Not counted: raw sockets, connections offloaded past
the socket layer, traffic the kernel itself sends, and `sendfile` on kernels
before 6.5.
