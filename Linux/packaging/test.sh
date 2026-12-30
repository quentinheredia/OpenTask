#!/bin/bash
# Installs the built .deb on this machine and checks it: the package's files,
# the app with and without the extra privileges, and removal. Then starts the
# AppImage. For CI or a throwaway machine; needs sudo and Xvfb.
#
#   Linux/packaging/test.sh <sysmon.deb> <sysmon.AppImage>
set -euo pipefail
deb=$(realpath "$1") appimage=$(realpath "$2")
tool=/usr/libexec/sysmon/sysmon-privileges
started=()
trap 'kill "${started[@]}" 2>/dev/null || true; sudo apt-get remove -y sysmon >/dev/null 2>&1 || true' EXIT

ok() { echo "ok: $*"; }
die() {
    echo "FAILED: $*" >&2
    exit 1
}

# start <program>: runs it until it measures, which holds /proc open, and
# leaves its pid in $pid. The collector starts after the web view has.
start() {
    "$@" >/tmp/sysmon-test.log 2>&1 &
    started+=($!)
    for second in {1..60}; do
        sleep 1
        pid=$(pgrep -n -x sysmon-app) || continue
        if [[ $(sudo ls -l "/proc/$pid/fd") == *"-> /proc"$'\n'* ]]; then
            echo "    measuring after $second s"
            sleep 2
            return
        fi
    done
    cat /tmp/sysmon-test.log >&2
    die "$1 does not measure anything"
}
stop() {
    kill "$pid"
    while pgrep -x sysmon-app >/dev/null; do sleep 0.2; done
}
# Whether process $pid holds eBPF programs, which only root can see.
counts_network() { [[ $(sudo ls -l "/proc/$pid/fd") == *bpf-prog* ]]; }

Xvfb :99 -screen 0 1280x900x24 >/dev/null 2>&1 &
started+=($!)
export DISPLAY=:99
sleep 1

sudo apt-get install -y "$deb" >/dev/null
[ "$(stat -c '%U %a' "$tool")" = "root 755" ] || die "$tool is $(stat -c '%U %a' "$tool")"
desktop-file-validate /usr/share/applications/sysmon.desktop
pkaction --verbose --action-id dev.sysmon.app.privileges | grep -q 'implicit active: *auth_admin$' ||
    die "polkit does not know the action"
[ -z "$(getcap /usr/bin/sysmon-app)" ] || die "installing gave the app privileges"
ok "the package installs, without privileges"

start /usr/bin/sysmon-app
counts_network && die "eBPF loaded without privileges"
stop
ok "it runs as $(id -un), without eBPF"

"$tool" grant 2>/dev/null && die "$tool grants without root"
sudo "$tool" grant
"$tool" status | grep -q cap_bpf || die "nothing was granted"
start /usr/bin/sysmon-app
[ "$(ps -o user= -p "$pid")" = "$(id -un)" ] || die "it does not run as $(id -un)"
counts_network || die "eBPF did not load with the privileges"
# What the web page runs in gets none of them.
for child in $(pgrep -P "$pid"); do
    grep -q '^CapEff:\s*0*$' "/proc/$child/status" || die "$(cat "/proc/$child/comm") inherited privileges"
done
[ -n "$(pgrep -P "$pid" -f WebKit)" ] || die "no web view is running"
stop
ok "after grant, eBPF loads in the app only, still as $(id -un)"

sudo "$tool" revoke
[ -z "$(getcap /usr/bin/sysmon-app)" ] || die "revoke left privileges"
sudo apt-get remove -y sysmon >/dev/null
[ ! -e "$tool" ] || die "removal left $tool"
ok "revoke and removal leave nothing behind"

chmod +x "$appimage"
export APPIMAGE_EXTRACT_AND_RUN=1
start "$appimage"
stop
ok "the AppImage runs"
