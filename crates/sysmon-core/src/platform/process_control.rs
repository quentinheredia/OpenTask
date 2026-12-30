//! Signals and renices one process instance, never a later owner of its PID.
//!
//! A signal goes through a pidfd, which stays with the process it was opened
//! for. The start time is checked after opening it: if it matches, the pidfd
//! is the picked process's, and the signal cannot reach another one. Kernels
//! before 5.3 have no pidfds, and Linux has no renice by pidfd; there the
//! check comes right before the call, microseconds apart.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use anyhow::{Context, Result};
use rustix::fs::CWD;
use rustix::process::{kill_process, setpriority_process, Signal};

use super::procfs::parse_pid_stat;
use super::unix_io::read_file;
use super::{ProcessAction, ProcessReplaced};
use crate::model::ProcessKey;

/// `/proc/[pid]/stat` is one line of about 50 numbers.
const STAT_BUF_BYTES: usize = 4 * 1024;

pub fn execute_action(key: ProcessKey, action: ProcessAction) -> Result<()> {
    // 0 would signal our own process group, and a pid above i32::MAX would
    // wrap negative: neither is one process.
    let pid = i32::try_from(key.pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
        .with_context(|| format!("{} is not a process id", key.pid))?;
    match action {
        ProcessAction::Suspend => signal(key, pid, Signal::Stop),
        ProcessAction::Resume => signal(key, pid, Signal::Cont),
        ProcessAction::Terminate => signal(key, pid, Signal::Term),
        ProcessAction::ForceKill => signal(key, pid, Signal::Kill),
        ProcessAction::SetPriority(nice) => check_start_time(key)
            .and_then(|()| Ok(setpriority_process(Some(pid), nice).map_err(io::Error::from)?)),
    }
    .with_context(|| format!("{action:?} on pid {}", key.pid))
}

fn signal(key: ProcessKey, pid: rustix::process::Pid, signal: Signal) -> Result<()> {
    let pidfd = open_pidfd(pid)?;
    check_start_time(key)?;
    match pidfd {
        Some(pidfd) => send_signal(&pidfd, signal)?,
        None => kill_process(pid, signal).map_err(io::Error::from)?,
    }
    Ok(())
}

fn check_start_time(key: ProcessKey) -> Result<()> {
    let path = std::ffi::CString::new(format!("/proc/{}/stat", key.pid))?;
    let mut buf = [0; STAT_BUF_BYTES];
    let len = read_file(CWD, &path, &mut buf)
        .map_err(io::Error::from)
        .context("it has exited")?;
    if parse_pid_stat(&buf[..len])?.starttime != key.start_time_ticks {
        return Err(ProcessReplaced { pid: key.pid }.into());
    }
    Ok(())
}

/// `None` where pidfds do not exist, or a container's seccomp filter forbids
/// them (`EPERM`, which the kernel itself never answers here).
///
/// Raw system calls: `rustix` has these on Linux, but not on Android.
fn open_pidfd(pid: rustix::process::Pid) -> io::Result<Option<OwnedFd>> {
    let no_flags: libc::c_uint = 0;
    // SAFETY: `pidfd_open(pid_t, unsigned int)` touches none of our memory.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid.as_raw_nonzero().get(), no_flags) };
    if fd >= 0 {
        // SAFETY: the kernel just gave us this descriptor, and nobody else has it.
        return Ok(Some(unsafe { OwnedFd::from_raw_fd(fd as i32) }));
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::ENOSYS | libc::EPERM) => Ok(None),
        _ => Err(err),
    }
}

fn send_signal(pidfd: &OwnedFd, signal: Signal) -> io::Result<()> {
    let no_info = std::ptr::null::<libc::siginfo_t>();
    let no_flags: libc::c_uint = 0;
    // SAFETY: the descriptor is open, and a null `siginfo` means the same
    // information as `kill`.
    let sent = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            pidfd.as_raw_fd(),
            signal as i32,
            no_info,
            no_flags,
        )
    };
    if sent == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
