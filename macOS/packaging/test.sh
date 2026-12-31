#!/bin/bash
# Installs the app from the built .dmg and checks it: the disk image, the
# signature, what the app says about itself, a window that shows live figures,
# and quitting. For CI or a throwaway machine: it puts sysmon in /Applications
# and takes pictures of the screen.
#
#   macOS/packaging/test.sh <sysmon.dmg> <screenshot.png>
set -euo pipefail
dmg=$1 screenshot=$2
app=/Applications/sysmon.app
disk=$(mktemp -d) tools=$(mktemp -d)

ok() { echo "ok: $*"; }
die() {
    echo "FAILED: $*" >&2
    exit 1
}
says() { plutil -extract "$1" raw "$app/Contents/Info.plist"; }

# Before the trap, which removes the app.
[ ! -e "$app" ] || die "$app is already there"
trap 'pkill -x sysmon-app || true; hdiutil detach -quiet "$disk" 2>/dev/null || true; rm -rf "$app" "$tools"' EXIT
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$disk" "$dmg"
[ "$(readlink "$disk/Applications")" = /Applications ] || die "nothing to drag the app onto"
ditto "$disk/sysmon.app" "$app"
hdiutil detach -quiet "$disk"
ok "the disk image holds the app and a link to /Applications"

# Ad hoc: it names no developer, but a broken one reads as "damaged".
codesign --verify --deep --strict "$app" || die "the signature is broken"
[ "$(says CFBundleIdentifier)" = dev.sysmon.app ] || die "it is $(says CFBundleIdentifier)"
[ "$(says LSMinimumSystemVersion)" = 15.0 ] || die "it claims macOS $(says LSMinimumSystemVersion)"
[ "$(lipo -archs "$app/Contents/MacOS/sysmon-app")" = "$(uname -m)" ] || die "it is for another processor"
ok "it is signed ad hoc, for macOS 15 on $(uname -m)"

swiftc -O -o "$tools/read-text" "$(dirname "$0")/read-text.swift"
open "$app"
shown=
for second in {1..60}; do
    sleep 1
    pid=$(pgrep -x sysmon-app) || continue
    screencapture -x "$screenshot"
    text=$("$tools/read-text" "$screenshot")
    # Without a frame from the probe, the page says "0 processes".
    if grep -qE '(^| )[1-9][0-9]+ processes' <<<"$text"; then
        shown=$second
        break
    fi
done
[ -n "$shown" ] || die "no live figures on the screen, which says: ${text:-nothing}"
[ "$(ps -o user= -p "$pid" | tr -d ' ')" = "$(id -un)" ] || die "it does not run as $(id -un)"
ok "the window shows live figures after $shown s"

osascript -e 'tell application id "dev.sysmon.app" to quit'
for _ in {1..50}; do
    pgrep -x sysmon-app >/dev/null || break
    sleep 0.2
done
pgrep -x sysmon-app >/dev/null && die "it did not quit"
ok "it quits"
