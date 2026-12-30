//! The Windows probe against the machine running the test.
#![cfg(target_os = "windows")]

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use sysmon_core::platform::windows::WindowsProbe;
use sysmon_core::platform::{
    is_permission_denied, is_process_replaced, PlatformProbe, ProcessAction,
};
use sysmon_core::{ProcessDelta, ProcessKey, SystemMetrics};

fn poll(probe: &mut WindowsProbe) -> (SystemMetrics, Vec<ProcessDelta>) {
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();
    (system, deltas)
}

fn find(deltas: &[ProcessDelta], pid: u32) -> Option<ProcessDelta> {
    deltas.iter().find(|d| d.key.pid == pid).copied()
}

/// The child's key as the probe lists it, which is what a front end holds.
fn key_of(probe: &mut WindowsProbe, child: &Child) -> ProcessKey {
    find(&poll(probe).1, child.id())
        .expect("child is listed")
        .key
}

fn pinger() -> Child {
    Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("ping is installed")
}

#[test]
fn the_test_process_is_listed_with_memory_and_threads() {
    let mut probe = WindowsProbe::new().unwrap();
    let (system, deltas) = poll(&mut probe);

    let me = find(&deltas, std::process::id()).expect("the test process is listed");
    assert!(me.rss_bytes > 0);
    assert!(me.thread_count >= 1);
    assert!(me.key.start_time_ticks > 0);
    assert!(find(&deltas, 4).is_some(), "the System process is listed");
    assert!(system.mem_total_bytes > 0);
    assert_eq!(
        system.mem_used_bytes + system.mem_available_bytes,
        system.mem_total_bytes
    );
    assert!(!system.cpu_per_core_percent.is_empty());
    assert!(system.uptime_secs > 0);
}

#[test]
fn a_busy_thread_shows_up_as_cpu_usage_of_this_process() {
    let mut probe = WindowsProbe::new().unwrap();
    poll(&mut probe);
    let spin_until = Instant::now() + Duration::from_millis(400);
    let mut spins = 0u64;
    while Instant::now() < spin_until {
        spins = std::hint::black_box(spins.wrapping_add(1));
    }
    let (_, deltas) = poll(&mut probe);

    let cpu = find(&deltas, std::process::id()).unwrap().cpu_usage_percent;
    assert!(cpu > 30.0, "spinning for 400 ms read as {cpu}%");
}

#[test]
fn static_info_of_the_test_process_is_complete() {
    let mut probe = WindowsProbe::new().unwrap();
    let (_, deltas) = poll(&mut probe);
    let me = find(&deltas, std::process::id()).unwrap();
    let info = probe.fetch_static_process_info(me.key).unwrap();

    let exe = std::env::current_exe().unwrap();
    assert!(info.exe_path.eq_ignore_ascii_case(&exe.to_string_lossy()));
    assert!(info.name.starts_with("windows_probe"), "{}", info.name);
    assert!(
        info.user.contains('\\'),
        "DOMAIN\\name, got {:?}",
        info.user
    );
}

#[test]
fn suspend_and_resume_change_the_reported_state() {
    let mut child = pinger();
    let mut probe = WindowsProbe::new().unwrap();
    let key = key_of(&mut probe, &child);
    let state = |probe: &mut WindowsProbe, want: char| {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let state = find(&poll(probe).1, child.id()).unwrap().state();
            if state == want || Instant::now() > deadline {
                return state;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    probe.execute_action(key, ProcessAction::Suspend).unwrap();
    assert_eq!(state(&mut probe, 'T'), 'T');
    probe.execute_action(key, ProcessAction::Resume).unwrap();
    assert_ne!(state(&mut probe, 'S'), 'T');

    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn terminate_ends_the_process() {
    let mut child = pinger();
    let mut probe = WindowsProbe::new().unwrap();
    let key = key_of(&mut probe, &child);
    probe.execute_action(key, ProcessAction::Terminate).unwrap();
    assert!(!child.wait().unwrap().success());
}

/// The PID was reused between the click and the action. One FILETIME unit
/// (100 ns) apart is another process.
#[test]
fn no_action_reaches_a_process_with_another_start_time() {
    let mut child = pinger();
    let mut probe = WindowsProbe::new().unwrap();
    let key = key_of(&mut probe, &child);

    for start_time_ticks in [key.start_time_ticks - 1, key.start_time_ticks + 1] {
        let picked = ProcessKey {
            start_time_ticks,
            ..key
        };
        for action in [
            ProcessAction::Suspend,
            ProcessAction::Resume,
            ProcessAction::SetPriority(19),
            ProcessAction::Terminate,
            ProcessAction::ForceKill,
        ] {
            let err = probe.execute_action(picked, action).unwrap_err();
            assert!(is_process_replaced(&err), "{action:?}: {err:#}");
            assert!(!is_permission_denied(&err), "{action:?}: {err:#}");
            assert!(format!("{err:#}").contains("another process"), "{err:#}");
        }
    }

    assert_ne!(find(&poll(&mut probe).1, child.id()).unwrap().state(), 'T');
    assert!(child.try_wait().unwrap().is_none(), "the child still runs");
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn an_action_on_a_pid_that_does_not_exist_is_an_error() {
    let probe = WindowsProbe::new().unwrap();
    // Windows PIDs are multiples of 4; this one is not.
    let key = ProcessKey {
        pid: 3,
        start_time_ticks: 1,
    };
    let err = probe
        .execute_action(key, ProcessAction::Terminate)
        .unwrap_err();
    assert!(!is_process_replaced(&err), "{err:#}");
}
