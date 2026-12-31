//! The inspector's cold-path query on macOS: one process's threads and open
//! sockets, through `libproc`. It runs when a person inspects a process, so it
//! allocates freely.

use std::cmp::Reverse;
use std::ffi::c_int;
use std::io;
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::{Context, Result};
use rustc_hash::FxHashSet;

use super::macos::{find_process, STATE_STOPPED, STATE_ZOMBIE};
use crate::model::{ProcessDetails, ProcessKey, SocketInfo, SocketProtocol, TcpState, ThreadInfo};

/// Not in the SDK's header, which offers only the address of each thread
/// instead of its number.
const PROC_PIDLISTTHREADIDS: c_int = 28;
const PROC_PIDTHREADID64INFO: c_int = 15;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKINFO_IN: c_int = 1;
const SOCKINFO_TCP: c_int = 2;
const INI_IPV4: u8 = 1;
const INI_IPV6: u8 = 2;
const NANOS_PER_MILLI: u64 = 1_000_000;

/// The fields we use of `struct socket_fdinfo`, which `libc` does not declare.
/// A test compares their places with the SDK's.
#[repr(C)]
#[derive(Clone, Copy)]
struct SocketFdInfo {
    _file: [u8; 160],
    /// Identifies the socket, however many descriptors it has.
    soi_so: u64,
    _pcb_and_type: [u8; 12],
    soi_protocol: c_int,
    soi_family: c_int,
    _buffers: [u8; 68],
    soi_kind: c_int,
    _reserved: u32,
    /// Ports are 16 bits in network order, in an `int`.
    insi_fport: c_int,
    insi_lport: c_int,
    _generation_and_flags: [u8; 16],
    insi_vflag: u8,
    _ttl: [u8; 7],
    insi_faddr: [u8; 16],
    insi_laddr: [u8; 16],
    _options: [u8; 16],
    /// Only when `soi_kind` is `SOCKINFO_TCP`.
    tcpsi_state: c_int,
    _rest: [u8; 444],
}

pub fn read_process_details(key: ProcessKey) -> Result<ProcessDetails> {
    let process = find_process(key)?;
    if process.p_stat == STATE_ZOMBIE {
        return Ok(ProcessDetails {
            sockets: Some(Vec::new()),
            threads: Vec::new(),
        });
    }
    let pid = process.p_pid;
    let mut threads =
        read_threads(pid).with_context(|| format!("reading the threads of pid {pid}"))?;
    if process.p_stat == STATE_STOPPED {
        // The kernel stops the process and calls its threads waiting.
        threads
            .iter_mut()
            .for_each(|thread| thread.state_code = b'T');
    }
    let sockets = read_sockets(pid).with_context(|| format!("reading the sockets of pid {pid}"))?;
    Ok(ProcessDetails {
        sockets: Some(sockets),
        threads,
    })
}

fn read_threads(pid: c_int) -> io::Result<Vec<ThreadInfo>> {
    let mut threads: Vec<ThreadInfo> = list::<u64>(pid, PROC_PIDLISTTHREADIDS)?
        .into_iter()
        .filter_map(|id| {
            // A thread can end between listing and reading; it is then skipped.
            let thread = read_thread(pid, id)?;
            Some(ThreadInfo {
                // Counted up from boot; 32 bits last for years.
                tid: id as u32,
                state_code: match thread.pth_run_state {
                    libc::TH_STATE_RUNNING => b'R',
                    libc::TH_STATE_STOPPED => b'T',
                    _ => b'S',
                },
                // In nanoseconds, unlike the CPU time of a process.
                cpu_time_ms: (thread.pth_user_time + thread.pth_system_time) / NANOS_PER_MILLI,
            })
        })
        .collect();
    threads.sort_unstable_by_key(|thread| (Reverse(thread.cpu_time_ms), thread.tid));
    Ok(threads)
}

fn read_thread(pid: c_int, id: u64) -> Option<libc::proc_threadinfo> {
    // SAFETY: all zeros is a valid `proc_threadinfo`.
    let mut thread: libc::proc_threadinfo = unsafe { zeroed() };
    let size = size_of::<libc::proc_threadinfo>() as c_int;
    // SAFETY: the buffer is `size` bytes long.
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            PROC_PIDTHREADID64INFO,
            id,
            std::ptr::from_mut(&mut thread).cast(),
            size,
        )
    };
    (read == size).then_some(thread)
}

fn read_sockets(pid: c_int) -> io::Result<Vec<SocketInfo>> {
    let mut seen = FxHashSet::default();
    Ok(list::<libc::proc_fdinfo>(pid, libc::PROC_PIDLISTFDS)?
        .into_iter()
        .filter(|fd| fd.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
        // A descriptor can close between listing and reading; it is then skipped.
        .filter_map(|fd| read_socket(pid, fd.proc_fd))
        .filter(|socket| seen.insert(socket.soi_so))
        .filter_map(|socket| describe(&socket))
        .collect())
}

fn read_socket(pid: c_int, fd: c_int) -> Option<SocketFdInfo> {
    // SAFETY: all zeros is a valid `SocketFdInfo`.
    let mut socket: SocketFdInfo = unsafe { zeroed() };
    let size = size_of::<SocketFdInfo>() as c_int;
    // SAFETY: the buffer is `size` bytes long.
    let read = unsafe {
        libc::proc_pidfdinfo(
            pid,
            fd,
            PROC_PIDFDSOCKETINFO,
            std::ptr::from_mut(&mut socket).cast(),
            size,
        )
    };
    (read == size).then_some(socket)
}

/// `None` for anything but a TCP or UDP socket that has a port.
fn describe(socket: &SocketFdInfo) -> Option<SocketInfo> {
    let v6 = socket.soi_family == libc::AF_INET6;
    let (protocol, state) = match (socket.soi_kind, socket.soi_protocol) {
        (SOCKINFO_TCP, _) if v6 => (SocketProtocol::Tcp6, Some(tcp_state(socket.tcpsi_state))),
        (SOCKINFO_TCP, _) => (SocketProtocol::Tcp, Some(tcp_state(socket.tcpsi_state))),
        (SOCKINFO_IN, libc::IPPROTO_UDP) if v6 => (SocketProtocol::Udp6, None),
        (SOCKINFO_IN, libc::IPPROTO_UDP) => (SocketProtocol::Udp, None),
        _ => return None,
    };
    let address = |ip: [u8; 16], port: c_int| {
        let port = u16::from_be(port as u16);
        (port != 0).then(|| SocketAddr::new(ip_address(ip, socket.insi_vflag, v6), port))
    };
    Some(SocketInfo {
        protocol,
        local_addr: address(socket.insi_laddr, socket.insi_lport)?.to_string(),
        remote_addr: address(socket.insi_faddr, socket.insi_fport).map(|addr| addr.to_string()),
        state,
    })
}

/// An IPv4 address is in the last 4 bytes. An IPv6 socket that talks to an
/// IPv4 peer has one too, shown as on Linux: `::ffff:127.0.0.1`.
fn ip_address(bytes: [u8; 16], vflag: u8, v6_socket: bool) -> IpAddr {
    if vflag & INI_IPV6 != 0 || vflag & INI_IPV4 == 0 {
        return Ipv6Addr::from(bytes).into();
    }
    let v4 = Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15]);
    if v6_socket {
        v4.to_ipv6_mapped().into()
    } else {
        v4.into()
    }
}

/// `TSI_S_*` of `sys/proc_info.h`.
fn tcp_state(state: c_int) -> TcpState {
    match state {
        1 => TcpState::Listen,
        2 => TcpState::SynSent,
        3 => TcpState::SynReceived,
        4 => TcpState::Established,
        5 => TcpState::CloseWait,
        6 => TcpState::FinWait1,
        7 => TcpState::Closing,
        8 => TcpState::LastAck,
        9 => TcpState::FinWait2,
        10 => TcpState::TimeWait,
        _ => TcpState::Closed,
    }
}

/// Everything `flavor` lists of a process. `T` must be valid for any bytes.
fn list<T: Copy>(pid: c_int, flavor: c_int) -> io::Result<Vec<T>> {
    let mut capacity = 256;
    loop {
        // SAFETY: all zeros is a valid `T`.
        let mut items: Vec<T> = vec![unsafe { zeroed() }; capacity];
        let bytes = capacity * size_of::<T>();
        // SAFETY: the buffer is `bytes` long. An empty list and an error both
        // return 0, so `errno` tells them apart and is cleared first.
        let read = unsafe {
            *libc::__error() = 0;
            libc::proc_pidinfo(pid, flavor, 0, items.as_mut_ptr().cast(), bytes as c_int)
        };
        if read <= 0 {
            let err = io::Error::last_os_error();
            return match err.raw_os_error() {
                Some(0) => Ok(Vec::new()),
                _ => Err(err),
            };
        }
        if (read as usize) < bytes {
            items.truncate(read as usize / size_of::<T>());
            return Ok(items);
        }
        capacity *= 2; // full, so there may be more
    }
}

#[cfg(test)]
mod tests {
    use super::super::macos::tests::sdk_says;
    use super::*;
    use std::mem::offset_of;

    /// `SocketFdInfo` is written by hand; the SDK's compiler knows the truth.
    #[test]
    fn the_socket_structure_matches_the_sdk() {
        let ours = [
            size_of::<SocketFdInfo>(),
            offset_of!(SocketFdInfo, soi_so),
            offset_of!(SocketFdInfo, soi_protocol),
            offset_of!(SocketFdInfo, soi_family),
            offset_of!(SocketFdInfo, soi_kind),
            offset_of!(SocketFdInfo, insi_fport),
            offset_of!(SocketFdInfo, insi_lport),
            offset_of!(SocketFdInfo, insi_vflag),
            offset_of!(SocketFdInfo, insi_faddr),
            offset_of!(SocketFdInfo, insi_laddr),
            offset_of!(SocketFdInfo, tcpsi_state),
        ];
        let sdk = sdk_says(
            "socket",
            r#"
            #include <libproc.h>
            #include <stddef.h>
            #include <stdio.h>
            #define AT(field) offsetof(struct socket_fdinfo, psi.field)
            #define IN(field) AT(soi_proto.pri_in.field)
            int main(void) {
                printf("%zu %zu %zu %zu %zu %zu %zu %zu %zu %zu %zu",
                       sizeof(struct socket_fdinfo), AT(soi_so), AT(soi_protocol),
                       AT(soi_family), AT(soi_kind), IN(insi_fport), IN(insi_lport),
                       IN(insi_vflag), IN(insi_faddr), IN(insi_laddr),
                       AT(soi_proto.pri_tcp.tcpsi_state));
            }"#,
        );
        assert_eq!(sdk, ours);
    }
}
