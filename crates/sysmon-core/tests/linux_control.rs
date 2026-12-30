//! Freeze, thaw, terminate, kill and renice a real child process, and only the
//! one the key names.
#![cfg(target_os = "linux")]

use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use sysmon_core::platform::linux::LinuxProbe;
use sysmon_core::platform::{
    is_permission_denied, is_process_replaced, PlatformProbe, ProcessAction,
};
use sysmon_core::{ProcessKey, SystemMetrics};

fn sleeper() -> Child {
    Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("sleep is installed")
}

/// The child's key as the probe lists it, which is what a front end holds.
fn key_of(probe: &mut LinuxProbe, child: &Child) -> ProcessKey {
    let mut deltas = Vec::new();
    probe
        .poll_fast_metrics(&mut SystemMetrics::default(), &mut deltas)
        .unwrap();
    deltas
        .iter()
        .find(|d| d.key.pid == child.id())
        .expect("child is listed")
        .key
}

/// The child's state as the probe reports it, once it equals `want` (or after 2 s).
fn state_becomes(probe: &mut LinuxProbe, pid: u32, want: char) -> char {
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();
        let state = deltas
            .iter()
            .find(|d| d.key.pid == pid)
            .expect("child is listed")
            .state();
        if state == want || Instant::now() > deadline {
            return state;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn suspend_stops_the_process_and_resume_restarts_it() {
    let mut child = sleeper();
    let mut probe = LinuxProbe::new().unwrap();
    assert!(probe.capabilities().can_suspend_resume);
    let key = key_of(&mut probe, &child);

    probe.execute_action(key, ProcessAction::Suspend).unwrap();
    assert_eq!(state_becomes(&mut probe, child.id(), 'T'), 'T');

    probe.execute_action(key, ProcessAction::Resume).unwrap();
    assert_eq!(state_becomes(&mut probe, child.id(), 'S'), 'S');

    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn terminate_sends_sigterm_and_force_kill_sends_sigkill() {
    let mut probe = LinuxProbe::new().unwrap();

    let mut polite = sleeper();
    let key = key_of(&mut probe, &polite);
    probe.execute_action(key, ProcessAction::Terminate).unwrap();
    assert_eq!(polite.wait().unwrap().signal(), Some(15));

    let mut forced = sleeper();
    let key = key_of(&mut probe, &forced);
    probe.execute_action(key, ProcessAction::ForceKill).unwrap();
    assert_eq!(forced.wait().unwrap().signal(), Some(9));
}

#[test]
fn set_priority_renices_the_process() {
    let mut child = sleeper();
    let mut probe = LinuxProbe::new().unwrap();
    let key = key_of(&mut probe, &child);
    let pid = rustix::process::Pid::from_raw(child.id() as i32);

    probe
        .execute_action(key, ProcessAction::SetPriority(10))
        .unwrap();
    assert_eq!(rustix::process::getpriority_process(pid).unwrap(), 10);

    child.kill().unwrap();
    child.wait().unwrap();
}

/// The PID was reused between the click and the action.
#[test]
fn no_action_reaches_a_process_with_another_start_time() {
    let mut child = sleeper();
    let mut probe = LinuxProbe::new().unwrap();
    let key = key_of(&mut probe, &child);
    let pid = rustix::process::Pid::from_raw(child.id() as i32);
    let nice = rustix::process::getpriority_process(pid).unwrap();

    for start_time_ticks in [key.start_time_ticks - 1, key.start_time_ticks + 1] {
        let picked = ProcessKey {
            start_time_ticks,
            ..key
        };
        for action in [
            ProcessAction::Suspend,
            ProcessAction::Resume,
            ProcessAction::Terminate,
            ProcessAction::ForceKill,
            ProcessAction::SetPriority(nice + 5),
        ] {
            let err = probe.execute_action(picked, action).unwrap_err();
            assert!(is_process_replaced(&err), "{action:?}: {err:#}");
            assert!(!is_permission_denied(&err), "{action:?}: {err:#}");
            assert!(format!("{err:#}").contains("another process"), "{err:#}");
        }
    }

    assert_eq!(state_becomes(&mut probe, child.id(), 'S'), 'S');
    assert_eq!(rustix::process::getpriority_process(pid).unwrap(), nice);
    assert!(child.try_wait().unwrap().is_none(), "the child still runs");
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn an_action_on_a_pid_that_does_not_exist_is_an_error() {
    let probe = LinuxProbe::new().unwrap();
    // Above the default pid_max (4194304), so never a live process; and 0,
    // which would signal our own process group.
    for pid in [2_000_000_000, 0] {
        let key = ProcessKey {
            pid,
            start_time_ticks: 1,
        };
        let err = probe
            .execute_action(key, ProcessAction::ForceKill)
            .unwrap_err();
        assert!(!is_process_replaced(&err), "{err:#}");
    }
}
