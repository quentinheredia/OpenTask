#!/bin/sh
# Starts sysmon's privileged helper on an Android device as the ADB shell
# user, so that the app can see every process:
#
#   start-helper.sh <path to sysmon-helper>
#   start-helper.sh --stop
#
# Run it on a computer connected with adb, over USB or wireless debugging
# (set ANDROID_SERIAL to choose among devices), or on the device itself in
# Shizuku's `rish` shell. The helper runs until --stop or a reboot.
set -eu
app=dev.sysmon.app
remote=/data/local/tmp/sysmon-helper
log=/data/local/tmp/sysmon-helper.log

die() {
    echo "start-helper: $*" >&2
    exit 1
}

# Under `rish` we already are the shell user on the device.
if [ -x /system/bin/app_process ]; then
    [ "$(id -u)" = 2000 ] || [ "$(id -u)" = 0 ] || die "run this in Shizuku's rish shell"
    on_device() { sh -c "$1"; }
    install_helper() { cat "$1" >"$remote.new"; }
else
    command -v adb >/dev/null || die "adb is not installed"
    on_device() { adb shell "$1" </dev/null; }
    install_helper() { adb push "$1" "$remote.new" >/dev/null; }
fi

stop='pkill -f "^/data/local/tmp/sysmon-helper"'
case ${1:-} in
--stop)
    on_device "$stop" || die "it was not running"
    echo "sysmon-helper stopped"
    exit
    ;;
"" | -*) die "usage: start-helper.sh <path to sysmon-helper> | --stop" ;;
esac
[ -f "$1" ] || die "no such file: $1"

# The helper serves this app only.
uid=$(on_device "pm list packages -U $app" | tr -d '\r' | sed -n "s/^package:$app uid:\([0-9]*\).*/\1/p")
[ -n "$uid" ] || die "$app is not installed on the device"

install_helper "$1"
on_device "$stop" || true
on_device "mv $remote.new $remote && chmod 755 $remote"
on_device "setsid $remote --app-uid $uid </dev/null >$log 2>&1 &"
sleep 1
on_device "pgrep -f '^$remote' >/dev/null" || {
    on_device "cat $log" >&2
    die "the helper did not start"
}
on_device "cat $log"
