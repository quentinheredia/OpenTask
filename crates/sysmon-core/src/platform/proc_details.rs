//! The inspector's cold-path query over `/proc`: one process's threads and
//! open sockets. Shared by the Linux probe and both Android tiers. It runs
//! when a person inspects a process, so it allocates freely.

use std::fs;
use std::io::{self, ErrorKind};

use anyhow::{bail, Context, Result};
use rustc_hash::FxHashSet;

use super::procfs::{normalize_state, parse_net_sockets, parse_pid_stat, parse_u64};
use crate::model::{Pid, ProcessDetails, ProcessKey, SocketInfo, SocketProtocol, ThreadInfo};

const SOCKET_TABLES: [(&str, SocketProtocol); 4] = [
    ("tcp", SocketProtocol::Tcp),
    ("tcp6", SocketProtocol::Tcp6),
    ("udp", SocketProtocol::Udp),
    ("udp6", SocketProtocol::Udp6),
];

pub fn read_process_details(key: ProcessKey) -> Result<ProcessDetails> {
    let stat = fs::read(format!("/proc/{}/stat", key.pid))
        .with_context(|| format!("pid {} has exited", key.pid))?;
    if parse_pid_stat(&stat)?.starttime != key.start_time_ticks {
        bail!("pid {} has exited and been reused", key.pid);
    }
    Ok(ProcessDetails {
        threads: read_threads(key.pid)?,
        sockets: match read_sockets(key.pid) {
            Ok(sockets) => Some(sockets),
            Err(err) if err.kind() == ErrorKind::PermissionDenied => None,
            Err(err) => {
                return Err(err).with_context(|| format!("reading the sockets of pid {}", key.pid))
            }
        },
    })
}

fn read_threads(pid: Pid) -> Result<Vec<ThreadInfo>> {
    let ticks_per_second = rustix::param::clock_ticks_per_second().max(1);
    let tasks =
        fs::read_dir(format!("/proc/{pid}/task")).with_context(|| format!("pid {pid} exited"))?;
    let mut threads: Vec<ThreadInfo> = tasks
        .filter_map(|task| {
            // A thread can end between listing and reading; it is then skipped.
            let task = task.ok()?;
            let tid = task.file_name().to_str()?.parse().ok()?;
            let stat = parse_pid_stat(&fs::read(task.path().join("stat")).ok()?).ok()?;
            Some(ThreadInfo {
                tid,
                state_code: normalize_state(stat.state),
                cpu_time_ms: (stat.utime + stat.stime) * 1_000 / ticks_per_second,
            })
        })
        .collect();
    threads.sort_unstable_by_key(|thread| (std::cmp::Reverse(thread.cpu_time_ms), thread.tid));
    Ok(threads)
}

fn read_sockets(pid: Pid) -> io::Result<Vec<SocketInfo>> {
    let inodes = socket_inodes(pid)?;
    let mut sockets = Vec::new();
    if inodes.is_empty() {
        return Ok(sockets);
    }
    for (file, protocol) in SOCKET_TABLES {
        // The process's own view: a container has its own network namespace.
        let table = match fs::read(format!("/proc/{pid}/net/{file}")) {
            Err(err) if err.kind() == ErrorKind::NotFound => continue, // e.g. IPv6 is off
            table => table?,
        };
        sockets.extend(
            parse_net_sockets(&table, protocol)
                .into_iter()
                .filter(|(inode, _)| inodes.contains(inode))
                .map(|(_, socket)| socket),
        );
    }
    Ok(sockets)
}

/// Inodes of the process's open sockets, from its `/proc/[pid]/fd` links
/// (`socket:[41001]`). Another user's are readable only with privileges.
fn socket_inodes(pid: Pid) -> io::Result<FxHashSet<u64>> {
    Ok(fs::read_dir(format!("/proc/{pid}/fd"))?
        .filter_map(|fd| {
            let target = fs::read_link(fd.ok()?.path()).ok()?;
            let inode = target
                .to_str()?
                .strip_prefix("socket:[")?
                .strip_suffix(']')?;
            parse_u64(inode.as_bytes())
        })
        .collect())
}
