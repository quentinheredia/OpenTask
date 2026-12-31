# Android

One app, two tiers:

| | Tier 1, sandboxed | Tier 2, with the helper |
|---|---|---|
| Needs | nothing | `adb`, or Shizuku's `rish` |
| Processes | sysmon's own | all |
| System CPU | not measured (Android 8+ keeps `/proc/stat` from apps) | yes |
| Control | none | what the ADB shell user may signal, which excludes other apps |
| Per-process network | no | no |

The app looks for the helper every 3 seconds, and falls back to Tier 1 when it
goes away. Neither needs a restart of the app.

## Build

Needs the Android SDK and NDK (`ANDROID_HOME`, `NDK_HOME`), a JDK 17 or later,
Node 22, and `rustup target add aarch64-linux-android x86_64-linux-android`.

```bash
npm --prefix crates/sysmon-app/ui ci
cd crates/sysmon-app
node ui/node_modules/@tauri-apps/cli/tauri.js android build --debug --apk --aab --target aarch64 x86_64
```

The universal APK and the AAB land under
`crates/sysmon-app/gen/android/app/build/outputs/`. Every CI run also attaches
debug builds as `android-debug`. The app needs Android 8.0 (API 26).

### Release signing

Without `--debug` the build is a release, and unsigned unless
`crates/sysmon-app/gen/android/keystore.properties` exists. Git ignores that
file and `*.jks`; never commit either.

```properties
storeFile=/absolute/path/to/release.jks
storePassword=...
keyAlias=...
keyPassword=...
```

## Start the helper

With USB or wireless debugging on and the app installed:

```bash
Android/scripts/start-helper.sh "$(Android/scripts/build-helper.sh aarch64)"
```

`start-helper.sh --stop` stops it, and so does a reboot. Without a computer,
copy the script and the helper to the phone and run the same script in
Shizuku's `rish` shell.

### How it is protected

The helper runs as the ADB shell user and listens on `127.0.0.1:47631`, which
every app on the device can reach. For each connection it looks up the owner
in `/proc/net/tcp` and answers only the sysmon app's user id, which the start
script looks up. Reinstalling the app can change that id: start the helper
again afterwards. After an update of sysmon, stop the old helper and start the
new one: an old one cannot freeze, kill or renice for a new app.

It is not a Unix socket because SELinux lets no app connect to one of the shell
user's.

Known limit: the app does not check who answers. While the helper is not
running, another app could take the port and show sysmon false data. It would
gain no access that way.

## Test

`Android/scripts/device-test.mjs <app.apk> <sysmon-helper>` installs a debug
build on a running emulator or device and drives it from Tier 1 to Tier 2 and
back, reading the real UI. It also suspends, resumes, renices and kills a
process it started, and checks that a reused PID is left alone. CI runs it on an
API 34 x86_64 emulator with SELinux enforcing; it has also passed on an
`aarch64` one. It has not been run on a physical device or through Shizuku.
