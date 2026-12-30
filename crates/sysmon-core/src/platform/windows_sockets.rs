//! One process's TCP and UDP sockets, from the IP Helper's owner-PID tables.
//! Cold path: it runs when a person inspects a process, so it allocates.

use std::ffi::c_void;
use std::mem::size_of;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

use crate::model::{Pid, SocketInfo, SocketProtocol, TcpState};

/// The table can grow between asking for its size and reading it.
const MAX_ATTEMPTS: usize = 8;

pub fn sockets_of(pid: Pid) -> Result<Vec<SocketInfo>> {
    let mut sockets = Vec::new();
    for row in tcp_rows::<MIB_TCPROW_OWNER_PID>(AF_INET)? {
        if row.dwOwningPid == pid {
            sockets.push(tcp_socket(
                SocketProtocol::Tcp,
                v4(row.dwLocalAddr, row.dwLocalPort),
                v4(row.dwRemoteAddr, row.dwRemotePort),
                row.dwState,
            ));
        }
    }
    for row in tcp_rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)? {
        if row.dwOwningPid == pid {
            sockets.push(tcp_socket(
                SocketProtocol::Tcp6,
                v6(row.ucLocalAddr, row.dwLocalPort, row.dwLocalScopeId),
                v6(row.ucRemoteAddr, row.dwRemotePort, row.dwRemoteScopeId),
                row.dwState,
            ));
        }
    }
    for row in udp_rows::<MIB_UDPROW_OWNER_PID>(AF_INET)? {
        if row.dwOwningPid == pid {
            let local = v4(row.dwLocalAddr, row.dwLocalPort);
            sockets.push(udp_socket(SocketProtocol::Udp, local));
        }
    }
    for row in udp_rows::<MIB_UDP6ROW_OWNER_PID>(AF_INET6)? {
        if row.dwOwningPid == pid {
            let local = v6(row.ucLocalAddr, row.dwLocalPort, row.dwLocalScopeId);
            sockets.push(udp_socket(SocketProtocol::Udp6, local));
        }
    }
    Ok(sockets)
}

fn tcp_socket(
    protocol: SocketProtocol,
    local: SocketAddr,
    remote: SocketAddr,
    state: u32,
) -> SocketInfo {
    let state = tcp_state(state);
    // A listener's remote port is unspecified, not always zero.
    let connected = state != TcpState::Listen && !remote.ip().is_unspecified();
    SocketInfo {
        protocol,
        local_addr: local.to_string(),
        remote_addr: connected.then(|| remote.to_string()),
        state: Some(state),
    }
}

/// Windows does not report a UDP socket's peer.
fn udp_socket(protocol: SocketProtocol, local: SocketAddr) -> SocketInfo {
    SocketInfo {
        protocol,
        local_addr: local.to_string(),
        remote_addr: None,
        state: None,
    }
}

/// Addresses are in network byte order, as are the low 16 bits of a port.
fn v4(addr: u32, port: u32) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::from(addr.to_ne_bytes()), host_port(port)))
}

fn v6(addr: [u8; 16], port: u32, scope_id: u32) -> SocketAddr {
    SocketAddrV6::new(Ipv6Addr::from(addr), host_port(port), 0, scope_id).into()
}

fn host_port(port: u32) -> u16 {
    u16::from_be(port as u16)
}

/// `MIB_TCP_STATE_*`.
fn tcp_state(state: u32) -> TcpState {
    match state {
        2 => TcpState::Listen,
        3 => TcpState::SynSent,
        4 => TcpState::SynReceived,
        5 => TcpState::Established,
        6 => TcpState::FinWait1,
        7 => TcpState::FinWait2,
        8 => TcpState::CloseWait,
        9 => TcpState::Closing,
        10 => TcpState::LastAck,
        11 => TcpState::TimeWait,
        _ => TcpState::Closed,
    }
}

/// `Row` must be the owner-PID row type of `family`.
fn tcp_rows<Row: Copy>(family: u16) -> Result<Vec<Row>> {
    table_rows(|buffer, bytes| {
        // SAFETY: `buffer` holds `*bytes` bytes; the call writes no more.
        unsafe {
            GetExtendedTcpTable(
                buffer,
                bytes,
                0,
                u32::from(family),
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        }
    })
}

/// `Row` must be the owner-PID row type of `family`.
fn udp_rows<Row: Copy>(family: u16) -> Result<Vec<Row>> {
    table_rows(|buffer, bytes| {
        // SAFETY: as in `tcp_rows`.
        unsafe { GetExtendedUdpTable(buffer, bytes, 0, u32::from(family), UDP_TABLE_OWNER_PID, 0) }
    })
}

/// Reads a `{ dwNumEntries: u32, table: [Row] }` table, growing the buffer
/// until it fits. Every row type here is made of `u32`s and bytes, so the
/// rows start right after the count.
fn table_rows<Row: Copy>(query: impl Fn(*mut c_void, *mut u32) -> u32) -> Result<Vec<Row>> {
    let mut buffer = vec![0u32; 4 * 1024];
    for _ in 0..MAX_ATTEMPTS {
        let mut bytes = (buffer.len() * size_of::<u32>()) as u32;
        match query(buffer.as_mut_ptr().cast(), &mut bytes) {
            NO_ERROR => {
                let room = (buffer.len() - 1) * size_of::<u32>() / size_of::<Row>();
                let count = (buffer[0] as usize).min(room);
                let rows = buffer[1..].as_ptr().cast::<Row>();
                // SAFETY: the call wrote `count` rows after the count, and
                // `count` is bounded by the buffer.
                return Ok((0..count)
                    .map(|index| unsafe { rows.add(index).read_unaligned() })
                    .collect());
            }
            ERROR_INSUFFICIENT_BUFFER => {
                let needed = (bytes as usize).div_ceil(size_of::<u32>());
                buffer.resize(needed.max(buffer.len()) + 1024, 0);
            }
            code => bail!(
                "reading the socket table: {}",
                std::io::Error::from_raw_os_error(code as i32)
            ),
        }
    }
    bail!("the socket table kept growing while it was read")
}
