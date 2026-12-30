#!/bin/sh
# Builds sysmon-helper for a device, by default a 64-bit ARM one:
#
#   Android/scripts/build-helper.sh [aarch64|x86_64]
#
# Needs ANDROID_NDK_HOME (or NDK_HOME) and the Rust target
# <arch>-linux-android. Prints the path of the helper.
set -eu
cd "$(dirname "$0")/../.."
arch=${1:-aarch64}
target=$arch-linux-android
ndk=${ANDROID_NDK_HOME:-${NDK_HOME:?set ANDROID_NDK_HOME to the Android NDK}}
# The app's minSdk.
linker=$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin/"$target"26-clang)
[ -x "$linker" ] || { echo "no NDK compiler at $linker" >&2; exit 1; }

export "CARGO_TARGET_$(echo "$target" | tr a-z- A-Z_)_LINKER=$linker"
# Devices with 16 KB memory pages cannot load anything aligned to less.
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
cargo build --locked --release -p sysmon-core --bin sysmon-helper --target "$target" >&2
echo "target/$target/release/sysmon-helper"
