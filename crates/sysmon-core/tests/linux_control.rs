//! Freeze, thaw, terminate, kill and renice a real child process.
#![cfg(target_os = "linux")]

use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use sysmon_core::platform::linux::LinuxProbe;
use sysmon_core::platform::{PlatformProbe, ProcessAction};
use sysmon_core::SystemMetrics;

fn sleeper() -> Child {
    Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("sleep is installed")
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

    probe
        .execute_action(child.id(), ProcessAction::Suspend)
        .unwrap();
    assert_eq!(state_becomes(&mut probe, child.id(), 'T'), 'T');

    probe
        .execute_action(child.id(), ProcessAction::Resume)
        .unwrap();
    assert_eq!(state_becomes(&mut probe, child.id(), 'S'), 'S');

    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn terminate_sends_sigterm_and_force_kill_sends_sigkill() {
    let probe = LinuxProbe::new().unwrap();

    let mut polite = sleeper();
    probe
        .execute_action(polite.id(), ProcessAction::Terminate)
        .unwrap();
    assert_eq!(polite.wait().unwrap().signal(), Some(15));

    let mut forced = sleeper();
    probe
        .execute_action(forced.id(), ProcessAction::ForceKill)
        .unwrap();
    assert_eq!(forced.wait().unwrap().signal(), Some(9));
}

#[test]
fn set_priority_renices_the_process() {
    let mut child = sleeper();
    let probe = LinuxProbe::new().unwrap();
    let pid = rustix::process::Pid::from_raw(child.id() as i32);

    probe
        .execute_action(child.id(), ProcessAction::SetPriority(10))
        .unwrap();
    assert_eq!(rustix::process::getpriority_process(pid).unwrap(), 10);

    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn an_action_on_a_pid_that_does_not_exist_is_an_error() {
    let probe = LinuxProbe::new().unwrap();
    // Above the default pid_max (4194304), so never a live process.
    assert!(probe
        .execute_action(2_000_000_000, ProcessAction::Terminate)
        .is_err());
    assert!(probe.execute_action(0, ProcessAction::ForceKill).is_err());
}
