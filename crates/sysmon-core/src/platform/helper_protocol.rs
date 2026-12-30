//! Android Tier 2: the privileged helper and its client.
//!
//! Run as the `shell` user (UID 2000) through Shizuku or wireless ADB, the
//! helper can read every process's `/proc`. It serves the same `/proc` probe
//! the Linux build uses on a local TCP port, and the app talks to it through
//! `HelperClient`, itself a `PlatformProbe`.
//!
//! Not on a Unix socket: SELinux forbids apps to connect to one of the shell
//! user's. Every app on the device can reach a TCP port, so the helper asks
//! the kernel which user a connection belongs to and serves only sysmon's.
//!
//! Wire: each message is a `u32` little-endian length, then that many bytes
//! of bincode. One request, one response, in order.
//!
//! Allocation: each poll decodes a `Vec<ProcessDelta>` from bincode, so the
//! Tier 2 client allocates per tick. The helper's own `/proc` reads do not.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::procfs::parse_net_tcp_uid;
use super::{
    is_permission_denied, is_process_replaced, PlatformProbe, ProcessAction, ProcessReplaced,
};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};

/// Where the helper listens.
pub const HELPER_ADDRESS: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 47_631);

/// The collector waits for the helper, so not for long.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(3);

/// Far above a poll of thousands of processes (~70 bytes each).
const MAX_MESSAGE_BYTES: u32 = 16 << 20;

/// A helper can outlive an update of the app, so variants keep their places
/// and new ones go last.
#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Poll,
    StaticInfo(ProcessKey),
    /// From an older app. Always refused: a PID alone can name the wrong
    /// process.
    Action {
        pid: Pid,
        action: WireAction,
    },
    Details(ProcessKey),
    ActionOn {
        key: ProcessKey,
        action: WireAction,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Response {
    Poll {
        system: SystemMetrics,
        processes: Vec<ProcessDelta>,
    },
    StaticInfo(Result<StaticProcessInfo, String>),
    Action(Result<(), String>),
    /// The helper could not poll; the message says why.
    Failed(String),
    Details(Result<ProcessDetails, String>),
    /// The OS refused the action, even to the helper.
    ActionRefused(String),
    /// The PID belongs to another process than the one the key names.
    ProcessReplaced,
}

/// `ProcessAction` on the wire. The contract type is not serde, and the
/// protocol should not change when it does.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum WireAction {
    Suspend,
    Resume,
    Terminate,
    ForceKill,
    SetPriority(i32),
}

impl From<ProcessAction> for WireAction {
    fn from(action: ProcessAction) -> Self {
        match action {
            ProcessAction::Suspend => Self::Suspend,
            ProcessAction::Resume => Self::Resume,
            ProcessAction::Terminate => Self::Terminate,
            ProcessAction::ForceKill => Self::ForceKill,
            ProcessAction::SetPriority(nice) => Self::SetPriority(nice),
        }
    }
}

impl From<WireAction> for ProcessAction {
    fn from(action: WireAction) -> Self {
        match action {
            WireAction::Suspend => Self::Suspend,
            WireAction::Resume => Self::Resume,
            WireAction::Terminate => Self::Terminate,
            WireAction::ForceKill => Self::ForceKill,
            WireAction::SetPriority(nice) => Self::SetPriority(nice),
        }
    }
}

/// Writes one framed message. `scratch` is reused for the encoded bytes.
pub fn write_message<T: Serialize>(
    writer: &mut impl Write,
    message: &T,
    scratch: &mut Vec<u8>,
) -> io::Result<()> {
    scratch.clear();
    bincode::serialize_into(&mut *scratch, message).map_err(io::Error::other)?;
    let len = u32::try_from(scratch.len())
        .ok()
        .filter(|&len| len <= MAX_MESSAGE_BYTES)
        .ok_or_else(|| io::Error::other("message too large"))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(scratch)?;
    writer.flush()
}

/// Reads one framed message. A length above the limit is refused before
/// anything is allocated for it.
pub fn read_message<T: DeserializeOwned>(
    reader: &mut impl Read,
    scratch: &mut Vec<u8>,
) -> io::Result<T> {
    let mut len = [0u8; 4];
    reader.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len);
    if len > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame of {len} bytes exceeds the {MAX_MESSAGE_BYTES}-byte limit"),
        ));
    }
    scratch.resize(len as usize, 0);
    reader.read_exact(scratch)?;
    bincode::deserialize(scratch).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

/// Serves `probe` to the processes of user `app_uid`, one connection at a
/// time, until accepting fails. Anyone else is hung up on.
pub fn serve(listener: TcpListener, mut probe: impl PlatformProbe, app_uid: u32) -> io::Result<()> {
    loop {
        let (stream, _) = listener.accept()?;
        match peer_uid(&stream) {
            Ok(Some(uid)) if uid == app_uid => {
                if let Err(err) = serve_connection(stream, &mut probe) {
                    tracing::debug!("helper client disconnected: {err}");
                }
            }
            Ok(uid) => tracing::warn!("refused a connection from uid {uid:?}"),
            Err(err) => tracing::warn!("refused a connection from an unknown user: {err}"),
        }
    }
}

/// The user at the other end of a connection within this device.
fn peer_uid(stream: &TcpStream) -> io::Result<Option<u32>> {
    let connections = std::fs::read("/proc/net/tcp")?;
    // The kernel lists the connection from each end; the client's is the one
    // that starts at our peer.
    Ok(parse_net_tcp_uid(
        &connections,
        stream.peer_addr()?,
        stream.local_addr()?,
    ))
}

fn serve_connection(mut stream: TcpStream, probe: &mut impl PlatformProbe) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let mut scratch = Vec::new();
    let mut system = SystemMetrics::default();
    let mut processes = Vec::new();
    loop {
        let request: Request = match read_message(&mut stream, &mut scratch) {
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            other => other?,
        };
        let response = match request {
            Request::Poll => match probe.poll_fast_metrics(&mut system, &mut processes) {
                Ok(()) => Response::Poll {
                    system: system.clone(),
                    processes: processes.clone(),
                },
                Err(err) => Response::Failed(format!("{err:#}")),
            },
            Request::StaticInfo(key) => Response::StaticInfo(
                probe
                    .fetch_static_process_info(key)
                    .map_err(|err| format!("{err:#}")),
            ),
            Request::Details(key) => Response::Details(
                probe
                    .fetch_process_details(key)
                    .map_err(|err| format!("{err:#}")),
            ),
            Request::Action { pid, .. } => Response::Action(Err(format!(
                "sysmon is older than its helper and names pid {pid} without its start time; \
                 update sysmon"
            ))),
            Request::ActionOn { key, action } => match probe.execute_action(key, action.into()) {
                Err(err) if is_process_replaced(&err) => Response::ProcessReplaced,
                Err(err) if is_permission_denied(&err) => {
                    Response::ActionRefused(format!("{err:#}"))
                }
                result => Response::Action(result.map_err(|err| format!("{err:#}"))),
            },
        };
        write_message(&mut stream, &response, &mut scratch)?;
    }
}

/// The app's side of Tier 2: a `PlatformProbe` that asks the helper.
pub struct HelperClient {
    // `execute_action` takes `&self`; the client is only used from the
    // collector thread, so a RefCell is enough.
    stream: std::cell::RefCell<TcpStream>,
    scratch: std::cell::RefCell<Vec<u8>>,
}

impl HelperClient {
    pub fn connect(address: SocketAddr) -> io::Result<Self> {
        let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
        stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
        Ok(Self {
            stream: std::cell::RefCell::new(stream),
            scratch: std::cell::RefCell::new(Vec::with_capacity(64 * 1024)),
        })
    }

    fn call(&self, request: &Request) -> Result<Response> {
        let mut stream = self.stream.borrow_mut();
        let mut scratch = self.scratch.borrow_mut();
        let answer = write_message(&mut *stream, request, &mut scratch)
            .and_then(|()| read_message(&mut *stream, &mut scratch));
        if answer.is_err() {
            // A late answer would pass for the next one's: be done with it.
            let _ = stream.shutdown(Shutdown::Both);
        }
        Ok(answer?)
    }
}

fn unexpected(response: Response) -> anyhow::Error {
    match response {
        Response::Failed(reason) => anyhow!("helper: {reason}"),
        other => anyhow!("helper answered out of order: {other:?}"),
    }
}

impl PlatformProbe for HelperClient {
    fn capabilities(&self) -> TelemetryCapabilities {
        TelemetryCapabilities {
            can_read_all_processes: true,
            has_per_pid_network: false,
            // The shell user's own processes; others' need root.
            has_socket_table: true,
            can_suspend_resume: true,
            has_system_cpu: true,
            privilege_mode: PrivilegeMode::AndroidShizukuOrAdb,
        }
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        match self.call(&Request::Poll)? {
            Response::Poll { system, processes } => {
                *system_out = system;
                process_deltas.clear();
                process_deltas.extend_from_slice(&processes);
                Ok(())
            }
            other => Err(unexpected(other)),
        }
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        match self.call(&Request::StaticInfo(key))? {
            Response::StaticInfo(result) => result.map_err(|reason| anyhow!("helper: {reason}")),
            other => Err(unexpected(other)),
        }
    }

    fn fetch_process_details(&mut self, key: ProcessKey) -> Result<ProcessDetails> {
        match self.call(&Request::Details(key))? {
            Response::Details(result) => result.map_err(|reason| anyhow!("helper: {reason}")),
            other => Err(unexpected(other)),
        }
    }

    fn execute_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()> {
        let request = Request::ActionOn {
            key,
            action: action.into(),
        };
        // A helper from before `ActionOn` hangs up on it.
        let response = self
            .call(&request)
            .context("no answer from the helper; if sysmon was updated, restart the helper")?;
        match response {
            Response::Action(result) => result.map_err(|reason| anyhow!("helper: {reason}")),
            Response::ProcessReplaced => Err(ProcessReplaced { pid: key.pid }).context("helper"),
            Response::ActionRefused(reason) => {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, reason)).context("helper")
            }
            other => Err(unexpected(other)),
        }
    }
}
