# Android

One app, two tiers:

| | Tier 1, sandboxed | Tier 2, with the helper |
|---|---|---|
| Needs | nothing | `adb`, or Shizuku's `rish` |
| Device | RAM, storage, battery, thermal state, network rate, CPU clocks | the same |
| Processes | sysmon's own | all |
| System CPU | not measured (Android 8+ keeps `/proc/stat` from apps) | yes |
| Control | none | what the ADB shell user may signal, which excludes other apps |
| Per-process network | no | no |

The app looks for the helper every 3 seconds, and falls back to Tier 1 when it
goes away. Neither needs a restart of the app.

## Without the helper

The app opens on **Overview**, with what Android tells every app. What a device
does not report is "n/a", never 0:

| Card | From | Missing when |
|---|---|---|
| RAM | `ActivityManager.getMemoryInfo` | |
| Storage | `StatFs`, for the data partition | |
| Battery | `BatteryManager`: level, temperature, current | the maker does not report the current |
| Thermal | `PowerManager`: status, and how near severe throttling is | before Android 10, and 11 for the second |
| Network | `TrafficStats`, all networks together | for the first 2 seconds |
| CPU | the percentage needs the helper; clocks from `scaling_cur_freq` | SELinux or the kernel keeps the clocks from apps |

Some makers report the battery current in other units than Android asks for, so
it can be wrong by a factor of 1000.

### Outside the app

| | Turn on | Permission | Updates |
|---|---|---|---|
| Home screen widget | the launcher's widget list | none | every 30 minutes, the shortest Android allows, or with its ↻; every 30 seconds while one of the others is on |
| Lock screen card | *Overview*, off at first | notifications (Android 13+) | every 2 seconds |
| Floating overlay | *Overview*, off at first | *Display over other apps* | every 2 seconds |

- **Overlay permission:** sysmon opens Android's *Display over other apps* page
  only when the switch is turned on. Taking the permission back removes the
  overlay within 2 seconds and turns the switch off.
- **Lock screen:** anyone who sees the locked phone can read the card. It is a
  notification without sound; swiping it away turns it off. Android's own
  settings can still hide notifications on the lock screen.
- **What runs:** one foreground service, in a process of its own, only while the
  card or the overlay is on. It stays when the app is swiped away, and stops
  updating while the screen is off. With both off, nothing of sysmon runs after
  the app is closed, except for a moment when the widget updates. It registers no battery, thermal or network listener.
- **After a restart** of the phone, both come back once sysmon is opened.
- **Temperature** is the battery's. Android does not give apps the CPU's.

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
back, reading the real UI. It checks the overview's cards, and that the lock
screen card and the overlay leave nothing behind when they are turned off. It
also suspends, resumes, renices and kills a process it started, and checks that a
reused PID is left alone. CI runs it on an API 34 x86_64 emulator with SELinux
enforcing; it has also passed on an `aarch64` one. It has not been run on a physical device or through Shizuku.
