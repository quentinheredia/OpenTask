#!/bin/sh
# Compiles net.bpf.c into the object file sysmon embeds. With --check, only
# verifies that the committed object is what the source compiles to.
#
# It runs in Debian stable, so that everyone gets the same compiler and the
# same bytes. The object is the same for x86_64 and aarch64.
set -eu
cd "$(dirname "$0")"
object=../../crates/sysmon-core/src/platform/net.bpf.o

built=$(mktemp)
trap 'rm -f "$built"' EXIT
docker run --rm -i debian:trixie-slim sh -euc '
    { apt-get update && apt-get install -y --no-install-recommends clang; } >/dev/null 2>&1
    cat >net.bpf.c
    clang --target=bpf -mcpu=v2 -O2 -fno-addrsig -Wall -Wextra -Werror -c net.bpf.c -o net.bpf.o
    cat net.bpf.o
' <net.bpf.c >"$built"

if [ "${1:-}" = --check ]; then
    cmp "$built" "$object" && echo "net.bpf.o matches net.bpf.c"
else
    cat "$built" >"$object"
fi
