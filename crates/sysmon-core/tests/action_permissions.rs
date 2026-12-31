//! An action the OS refuses is told apart from one that fails for another
//! reason, so front ends can say what to do about it.
#![cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]

use sysmon_core::platform::{
    create_native_probe, is_permission_denied, is_process_replaced, PlatformProbe, ProcessAction,
};
use sysmon_core::{ProcessKey, SystemMetrics};

/// A process nobody but the system may control: `System` on Windows, init on
/// Linux, `launchd` on macOS.
const PROTECTED_PID: u32 = if cfg!(windows) { 4 } else { 1 };

#[cfg(unix)]
fn may_control_everything() -> bool {
    // SAFETY: no arguments, cannot fail.
    unsafe { libc::geteuid() == 0 }
}

/// `System` cannot be opened even by an administrator.
#[cfg(target_os = "windows")]
fn may_control_everything() -> bool {
    false
}

#[test]
fn a_protected_process_is_a_permission_error() {
    if may_control_everything() {
        return;
    }
    let mut probe = create_native_probe().unwrap();
    let mut deltas = Vec::new();
    probe
        .poll_fast_metrics(&mut SystemMetrics::default(), &mut deltas)
        .unwrap();
    let protected = deltas
        .iter()
        .find(|d| d.key.pid == PROTECTED_PID)
        .expect("the protected process is listed")
        .key;
    // Harmless, should it ever be allowed. Not Resume: Linux lets anyone send
    // SIGCONT within a session.
    let err = probe
        .execute_action(protected, ProcessAction::SetPriority(0))
        .unwrap_err();
    assert!(is_permission_denied(&err), "{err:#}");
}

#[test]
fn a_missing_process_is_not_a_permission_error() {
    // Above Linux's largest pid; Windows PIDs are multiples of 4.
    let missing = ProcessKey {
        pid: 2_000_000_001,
        start_time_ticks: 1,
    };
    let err = create_native_probe()
        .unwrap()
        .execute_action(missing, ProcessAction::Resume)
        .unwrap_err();
    assert!(!is_permission_denied(&err), "{err:#}");
    assert!(!is_process_replaced(&err), "{err:#}");
}
