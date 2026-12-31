# Proposal: macOS support

**Status: ACCEPTED by the owner, 2026-12-30**, with the four recommendations at
the end. Steps 1 (`feat/withheld-readings`), 2 (`feat/macos-probe`) and 3
(`feat/macos-control`) are built: the terminal dashboard shows and controls a
Mac's own processes. The desktop app is not packaged yet.

`sysmon` would run on a Mac and show that Mac's own processes, in the terminal
dashboard and in a desktop app. Before step 2, `sysmon-core` refused to compile
for macOS because it had no probe there.

The interface itself already works: on 2026-12-30 a scratch build with mock
data ran as a native window on an Apple Silicon Mac. Filtering, grouping, the
inspector, the time scrubber and Freeze worked.

---

## Scope

| Feature | First version | From |
|---|---|---|
| Process list: name, parent, user, start time | Yes, every process | `sysctl` `KERN_PROC_ALL` |
| System CPU, total and per core | Yes | `host_processor_info` |
| Memory and swap | Yes | `host_statistics64`, `vm.swapusage` |
| CPU, memory, thread count per process | Your own processes; see *Permissions* | `proc_pidinfo` |
| Disk I/O per process | The same | `proc_pid_rusage` |
| Path | Yes, nearly every process | `proc_pidpath` |
| Command line | Your own processes | `sysctl` `KERN_PROCARGS2` |
| Sockets and threads in the inspector | Your own processes | `proc_pidfdinfo`, `proc_pidinfo` |
| Freeze, thaw, terminate, kill | Your own processes | `proc_signal_with_audittoken` |
| Renice | Your own processes; lowering a nice value needs root | `setpriority` |
| Grouping | By app bundle, such as `Safari.app` | the path |
| Terminal dashboard | Yes | the same probe |
| Desktop app | Yes: `.app` and `.dmg`, arm64 and x86_64 | Tauri |

**Not in it:**

- **Network per process.** Apple's counters are behind a private entitlement.
  See decision 2.
- **Temperature.** There is no public API. The model already allows "none".
- **GPU use.**
- **The Mac App Store.** Its sandbox would hide other processes from the app.
- **A privileged background helper** that would let the desktop app see other
  users' processes. It needs a Developer ID signature first, and it is a
  security-sensitive change that deserves a proposal of its own.

---

## Permissions

Measured with a small read-only C program on macOS 26.5.2, Apple M2 Pro, System
Integrity Protection on, as an ordinary user. There were 545 processes: 380 of
that user's, 165 of others, mostly root's.

| Reading | Own | Others |
|---|---|---|
| Name, parent, user, start time | 380 of 380 | 165 of 165 |
| Path | 379 | 164 |
| CPU, memory, thread count | 380 | **0**, not permitted |
| Disk I/O | 380 | **0**, not permitted |
| Open files and sockets | 380 | **0**, not permitted |
| Thread list | 380 | **0**, not permitted |
| Command line | 380 | **0** |

- **About a third of the list would have a name and no numbers** without root.
  Linux and Windows are more generous: there an ordinary user can read the CPU
  use of others' processes. `ps` and `top` manage it on macOS because
  Apple installs them as setuid root. `sysmon` should not do that.
- **System-wide CPU, memory and swap need no privilege.**
- **As root**, through `sudo sysmon-tui`, the rest is readable. Step 2 measured
  it on CI's runners: root reads `launchd`'s memory and threads, and an
  ordinary user does not.
- **The desktop app should not run as root.** It stays an ordinary user's app
  and says what it cannot see.
- **Even root may be refused** when acting on processes that macOS protects.
  That is reported as "permission denied", as on the other systems.

### An action cannot hit the wrong process

`proc_signal_with_audittoken` names a process by its PID and a version number
that changes when the PID is reused. Tried on a child process:

- With a wrong version it was refused (`ESRCH`), and the child was untouched.
- With the right one it stopped and killed the child.

The probe would take the token, check the start time, then signal, which leaves
no gap. The function is declared in the SDK, but its header does not say which
macOS version introduced it. It is therefore looked up when the program
runs; without it, the probe checks the start time right before `kill`, a gap of
microseconds. Renice always has that gap, as on Linux.

---

## Design

A new `crates/sysmon-core/src/platform/macos.rs` implements `PlatformProbe`,
chosen at compile time like the others. It uses the `libc` crate and declares
by hand the few structures that crate lacks; no other dependency is planned.

- **Key:** the start time in microseconds is `start_time_ticks`.
- **CPU time units:** on Apple Silicon, per-process CPU time is in units of
  125/3 ns, not nanoseconds. Reading it as nanoseconds would show about 1/42 of
  the real use. Thread times *are* in nanoseconds. Both were measured.
- **State:** `KERN_PROC_ALL` reports nearly everything as running. `R` or `S`
  must come from the number of running threads instead.
- **Cost:** listing the 545 processes and reading the 380 readable ones took
  0.8 ms, against a 250–500 ms refresh.
- **Memory** is resident size, as on the other systems. Activity Monitor shows
  a different figure (the "footprint"), so the two will not agree.

### Contract change

The model cannot say that one process's numbers are unknown, so a third of the
list would read "0.0 %" and look idle. SCHEMA_PROPOSAL-5 in
[SYNC_STATUS.md](SYNC_STATUS.md) adds the state `?` for them: "n/a" in the front
ends, last when sorting, and no history. The wire format stays the same.

The alternative was a new field with one flag per reading. It would also have
fixed the known gap where Linux shows another user's disk I/O as `0 B/s`. It
cost more: the Android helper sends the same structure, so an old helper's
frames would be misread after an app update unless its protocol gained a new
message as well.

---

## Steps

Each is its own pull request and leaves `main` working.

1. **Contract:** `?` in the model, the mock, the terminal dashboard and the app.
   Built.
2. **Probe:** processes and system metrics, the terminal dashboard, and a macOS
   CI job. Includes measuring what root can read. Built.
3. **Inspector and actions:** sockets, threads, signals, renice. Built.
4. **Desktop app:** `.app`, `.dmg`, docs. Also turns off autocorrect in the
   filter box, where macOS changed `database` to `Database`.

---

## Testing

| What | How | Where |
|---|---|---|
| CPU use | A child that keeps one core busy reads about one core; catches the 125/3 error | CI, arm64 |
| Memory, disk | A child that allocates, or writes, a known amount | CI |
| Hidden processes | As an ordinary user, `launchd` reads `?`; own processes never do | CI |
| Root | The same check under `sudo` | CI, if the runner allows it |
| Sockets, threads | A test process with known ports and threads | CI |
| Actions | Freeze, thaw, renice and kill a child, each result read back | CI |
| PID reuse | A key with the wrong start time is refused, and the child is untouched | CI |
| No allocation per refresh | The existing `zero_alloc` test, on macOS too | CI |
| Hand-written structures | Sizes compared with the SDK's | CI |
| Front ends | `?` shows "n/a" and sorts last | Vitest and the terminal render test |
| Packages | Install the `.app` from the `.dmg`, start it, wait for the first frame | CI |
| Whole app | Clicked through by hand next to Activity Monitor | This Mac |
| x86_64 | The same tests on an Intel runner | CI |

Each feature starts with a test that fails first, as [GITHUB.md](GITHUB.md)
requires.

**What this cannot prove:** behaviour on macOS versions older than the CI
runner's.

---

## Risks

- **Apple does not promise to keep `libproc`.** It ships in the SDK, but its
  header calls these interfaces private and subject to change. Every
  per-process number and the safe signals come from it, and there is no public
  replacement. The structure-size test would catch a change at build time, not
  on a user's Mac after an update. The list of thread numbers goes further: its
  request number (28) is not in the SDK's header at all.
- **Unsigned downloads are blocked.** macOS stops a downloaded app that is not
  signed and notarized, and the user must allow it in System Settings. Signing
  needs the owner's paid Apple Developer account.
- **One more system to maintain:** another CI job, and another case for every
  later feature.

---

## Decisions

The owner accepted all four recommendations on 2026-12-30.

1. **Mark unreadable processes with `?`, or add a field with flags?**
   Recommended: `?`. It is smaller and does not affect the Android helper.
2. **Leave network per process out?** Recommended: yes, shown as not measured,
   as on Linux without privileges. Apple's `nettop` does print it without root,
   but `sysmon` would have to run it continuously and parse output that Apple
   does not promise to keep.
3. **Oldest macOS supported?** Recommended: the oldest version CI can run.
   Claiming an older one would be untested. That is macOS 15, on arm64 and
   x86_64.
4. **Ship unsigned at first?** Recommended: yes, like the current Linux and
   Windows packages, with the steps to open it in the README.
