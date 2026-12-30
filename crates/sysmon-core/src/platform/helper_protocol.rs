//! Android Tier 2: the privileged helper and its client.
//!
//! Run as the `shell` user (UID 2000) through Shizuku or wireless ADB, the
//! helper can read every process's `/proc`. It serves the same `/proc` probe
//! the Linux build uses over the abstract socket `\0sysmon_privileged_helper`,
//! and the app talks to it through `HelperClient`, itself a `PlatformProbe`.
//!
//! Wire: each message is a `u32` little-endian length, then that many bytes
//! of bincode. One request, one response, in order.
//!
//! Allocation: each poll decodes a `Vec<ProcessDelta>` from bincode, so the
//! Tier 2 client allocates per tick. The helper's own `/proc` reads do not.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

use anyhow::{anyhow, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::{is_permission_denied, PlatformProbe, ProcessAction};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};

/// Far above a poll of thousands of processes (~70 bytes each).
const MAX_MESSAGE_BYTES: u32 = 16 << 20;

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Poll,
    StaticInfo(ProcessKey),
    Action { pid: Pid, action: WireAction },
    Details(ProcessKey),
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

/// Serves `probe` to each client in turn, until accepting fails.
pub fn serve(listener: UnixListener, mut probe: impl PlatformProbe) -> io::Result<()> {
    loop {
        let (stream, _) = listener.accept()?;
        if let Err(err) = serve_connection(stream, &mut probe) {
            tracing::debug!("helper client disconnected: {err}");
        }
    }
}

fn serve_connection(mut stream: UnixStream, probe: &mut impl PlatformProbe) -> io::Result<()> {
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
            Request::Action { pid, action } => match probe.execute_action(pid, action.into()) {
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
    stream: std::cell::RefCell<UnixStream>,
    scratch: std::cell::RefCell<Vec<u8>>,
}

impl HelperClient {
    /// Connects to the helper's abstract socket `name`.
    pub fn connect(name: &[u8]) -> io::Result<Self> {
        Ok(Self {
            stream: std::cell::RefCell::new(super::android_sandbox::connect_helper(name)?),
            scratch: std::cell::RefCell::new(Vec::with_capacity(64 * 1024)),
        })
    }

    fn call(&self, request: &Request) -> Result<Response> {
        let mut stream = self.stream.borrow_mut();
        let mut scratch = self.scratch.borrow_mut();
        write_message(&mut *stream, request, &mut scratch)?;
        Ok(read_message(&mut *stream, &mut scratch)?)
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

    fn execute_action(&self, pid: Pid, action: ProcessAction) -> Result<()> {
        let request = Request::Action {
            pid,
            action: action.into(),
        };
        match self.call(&request)? {
            Response::Action(result) => result.map_err(|reason| anyhow!("helper: {reason}")),
            Response::ActionRefused(reason) => {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, reason)).context("helper")
            }
            other => Err(unexpected(other)),
        }
    }
}
