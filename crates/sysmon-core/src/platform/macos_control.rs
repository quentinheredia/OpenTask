//! Signals and renices one process instance, never a later owner of its PID.
//!
//! A signal goes through an audit token, which names a process by its PID and
//! a version that changes when the PID is reused. The start time is checked
//! after taking the token: if it matches, the token is the picked process's,
//! and the signal cannot reach another one. macOS has no renice by token, and
//! gives no token for some processes; there the check comes right before the
//! call, microseconds apart.

use std::ffi::c_int;
use std::io;
use std::mem::{size_of, transmute};

use anyhow::{Context, Result};

use super::macos::{find_process, mach_port_deallocate, mach_task_self_};
use super::ProcessAction;
use crate::model::ProcessKey;

const TASK_AUDIT_TOKEN: libc::task_flavor_t = 15;

/// `audit_token_t`. Opaque: only the kernel's functions look inside.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AuditToken {
    val: [u32; 8],
}

type SignalWithToken = unsafe extern "C" fn(*mut AuditToken, c_int) -> c_int;

extern "C" {
    fn task_name_for_pid(
        target: libc::mach_port_t,
        pid: c_int,
        name: *mut libc::mach_port_t,
    ) -> c_int;
}

pub fn execute_action(key: ProcessKey, action: ProcessAction) -> Result<()> {
    // 0 would signal our own process group, and a pid above i32::MAX would
    // wrap negative: neither is one process.
    let pid = c_int::try_from(key.pid)
        .ok()
        .filter(|&pid| pid > 0)
        .with_context(|| format!("{} is not a process id", key.pid))?;
    match action {
        ProcessAction::Suspend => signal(key, pid, libc::SIGSTOP),
        ProcessAction::Resume => signal(key, pid, libc::SIGCONT),
        ProcessAction::Terminate => signal(key, pid, libc::SIGTERM),
        ProcessAction::ForceKill => signal(key, pid, libc::SIGKILL),
        ProcessAction::SetPriority(nice) => {
            find_process(key).and_then(|_| Ok(set_priority(pid, nice)?))
        }
    }
    .with_context(|| format!("{action:?} on pid {pid}"))
}

fn signal(key: ProcessKey, pid: c_int, signal: c_int) -> Result<()> {
    let by_token = signal_with_token().zip(audit_token(pid));
    find_process(key)?;
    match by_token {
        Some((signal_with_token, token)) => send_with_token(signal_with_token, token, signal)?,
        // SAFETY: no pointers involved.
        None => check(unsafe { libc::kill(pid, signal) })?,
    }
    Ok(())
}

fn send_with_token(send: SignalWithToken, mut token: AuditToken, signal: c_int) -> io::Result<()> {
    // SAFETY: a valid pointer to a token. Unlike most of the C library, this
    // returns the error instead of setting `errno`.
    match unsafe { send(&mut token, signal) } {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error)),
    }
}

fn set_priority(pid: c_int, nice: c_int) -> io::Result<()> {
    // SAFETY: no pointers involved.
    check(unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, nice) })
}

fn check(status: c_int) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// `proc_signal_with_audittoken`, if this macOS has it. Its header does not say
/// since when, and promises nothing, so sysmon must start without it.
fn signal_with_token() -> Option<SignalWithToken> {
    // SAFETY: the name is a C string, and the function's type is that of
    // `libproc.h`.
    unsafe {
        let function = libc::dlsym(libc::RTLD_DEFAULT, c"proc_signal_with_audittoken".as_ptr());
        (!function.is_null()).then(|| transmute::<*mut libc::c_void, SignalWithToken>(function))
    }
}

/// `None` if the process has exited, or is one that we may not look at.
fn audit_token(pid: c_int) -> Option<AuditToken> {
    let mut token = AuditToken::default();
    let mut len = (size_of::<AuditToken>() / size_of::<libc::natural_t>()) as u32;
    // SAFETY: the out-pointers are valid, `token` has room for `len` integers,
    // and the name port is given back once.
    let status = unsafe {
        let mut name = 0;
        if task_name_for_pid(mach_task_self_, pid, &mut name) != libc::KERN_SUCCESS {
            return None;
        }
        let status = libc::task_info(
            name,
            TASK_AUDIT_TOKEN,
            std::ptr::from_mut(&mut token).cast(),
            &mut len,
        );
        mach_port_deallocate(mach_task_self_, name);
        status
    };
    (status == libc::KERN_SUCCESS).then_some(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    /// What closes the gap between the check and the signal.
    #[test]
    fn a_token_of_another_process_with_the_same_pid_signals_nobody() {
        const PID_VERSION: usize = 7;
        let send = signal_with_token().expect("this macOS has the function");
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let token = audit_token(child.id() as c_int).expect("a token for our own child");
        let mut stale = token;
        stale.val[PID_VERSION] -= 1;

        let refused = send_with_token(send, stale, libc::SIGKILL);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let still_runs = child.try_wait().unwrap().is_none();
        let sent = send_with_token(send, token, libc::SIGTERM);
        let status = child.wait().unwrap();

        assert_eq!(
            refused.unwrap_err().raw_os_error(),
            Some(libc::ESRCH),
            "a stale token was accepted"
        );
        assert!(still_runs);
        sent.unwrap();
        assert_eq!(status.signal(), Some(libc::SIGTERM));
    }
}
