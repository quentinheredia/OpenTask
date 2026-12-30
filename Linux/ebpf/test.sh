#!/bin/sh
# Runs the eBPF tests as root on this machine's kernel, and fails if eBPF
# does not load. Only the tests run under sudo, not cargo.
set -eu
cd "$(dirname "$0")/../.."
host=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
export SYSMON_REQUIRE_EBPF=1
export "CARGO_TARGET_${host}_RUNNER=sudo --preserve-env=SYSMON_REQUIRE_EBPF"
exec cargo test --locked -p sysmon-core --test net_accounting --test zero_alloc
