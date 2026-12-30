use serde::{Deserialize, Serialize};
use sysmon_core::collector::ProcessHistory;
use sysmon_core::platform::is_permission_denied;
use sysmon_core::{
    CollectorHandle, Pid, ProcessAction, ProcessDetails, ProcessKey, TelemetryCapabilities,
};
use tauri::ipc::{Channel, InvokeResponseBody, Response};
use tokio::sync::broadcast::error::RecvError;

/// Shared collector state managed inside Tauri's application registry.
pub struct AppState {
    pub collector: CollectorHandle,
}

/// A `ProcessKey` for JSON. The start time is a string because a JavaScript
/// number is exact only to 2^53, and a Windows start time is larger.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessKeyDto {
    pub pid: Pid,
    pub start_time_ticks: String,
}

impl From<ProcessKey> for ProcessKeyDto {
    fn from(key: ProcessKey) -> Self {
        Self {
            pid: key.pid,
            start_time_ticks: key.start_time_ticks.to_string(),
        }
    }
}

fn parse_key(pid: Pid, start_time_ticks: &str) -> Result<ProcessKey, String> {
    let start_time_ticks = start_time_ticks
        .parse()
        .map_err(|_| format!("invalid process start time: {start_time_ticks}"))?;
    Ok(ProcessKey {
        pid,
        start_time_ticks,
    })
}

/// Serializable per-process historical series derived from `ProcessHistory`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessHistoryDto {
    pub key: ProcessKeyDto,
    pub cpu_percent: Vec<f32>,
    pub rss_mib: Vec<f32>,
}

impl From<ProcessHistory> for ProcessHistoryDto {
    fn from(history: ProcessHistory) -> Self {
        Self {
            key: history.key.into(),
            cpu_percent: history.cpu_percent.iter_chronological().collect(),
            rss_mib: history.rss_mib.iter_chronological().collect(),
        }
    }
}

/// Serializable global + top-process 60-second history snapshot for late subscribers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryDto {
    pub cpu_total_percent: Vec<f32>,
    pub mem_used_percent: Vec<f32>,
    pub top_processes: Vec<ProcessHistoryDto>,
}

#[cfg(feature = "mock-telemetry")]
fn probe_capabilities() -> Result<TelemetryCapabilities, String> {
    Ok(TelemetryCapabilities {
        can_read_all_processes: true,
        has_per_pid_network: true,
        has_socket_table: true,
        can_suspend_resume: true,
        has_system_cpu: true,
        privilege_mode: sysmon_core::PrivilegeMode::StandardUser,
    })
}

#[cfg(not(feature = "mock-telemetry"))]
fn probe_capabilities() -> Result<TelemetryCapabilities, String> {
    use sysmon_core::platform::{create_native_probe, PlatformProbe};

    let probe = create_native_probe().map_err(|err| err.to_string())?;
    Ok(probe.capabilities())
}

/// Parses a UI process-action string into `sysmon_core::ProcessAction`.
pub fn parse_process_action(action: &str) -> Result<ProcessAction, String> {
    match action {
        "suspend" => Ok(ProcessAction::Suspend),
        "resume" => Ok(ProcessAction::Resume),
        "terminate" => Ok(ProcessAction::Terminate),
        "kill" => Ok(ProcessAction::ForceKill),
        other => {
            if let Some(raw) = other.strip_prefix("priority:") {
                let value: i32 = raw
                    .parse()
                    .map_err(|_| format!("invalid priority value in action: {other}"))?;
                return Ok(ProcessAction::SetPriority(value));
            }
            Err(format!("unsupported process action: {action}"))
        }
    }
}

/// Returns runtime telemetry and process-control capabilities for the host OS.
#[tauri::command]
pub fn get_capabilities() -> Result<TelemetryCapabilities, String> {
    probe_capabilities()
}

/// Subscribes a frontend IPC channel to raw `bincode`-encoded `SystemSnapshot` frames.
#[tauri::command]
pub fn subscribe_telemetry(
    state: tauri::State<'_, AppState>,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let mut rx = state.collector.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(snapshot) => {
                    let Ok(bytes) = bincode::serialize(&*snapshot) else {
                        break;
                    };
                    if channel.send(InvokeResponseBody::Raw(bytes)).is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
    Ok(())
}

/// Returns all known static process descriptors as raw `bincode` bytes for late subscribers.
#[tauri::command]
pub fn get_static_catalog(state: tauri::State<'_, AppState>) -> Result<Response, String> {
    let catalog = state.collector.static_catalog();
    let bytes = bincode::serialize(&catalog).map_err(|err| err.to_string())?;
    Ok(Response::new(bytes))
}

/// Returns the 120-sample global CPU/memory and top-process ring-buffer history.
#[tauri::command]
pub fn get_history(state: tauri::State<'_, AppState>) -> HistoryDto {
    let history = state.collector.history();
    HistoryDto {
        cpu_total_percent: history.cpu_total_percent.iter_chronological().collect(),
        mem_used_percent: history.mem_used_percent.iter_chronological().collect(),
        top_processes: history
            .top_processes
            .into_iter()
            .map(ProcessHistoryDto::from)
            .collect(),
    }
}

/// Returns per-process historical series when tracked by the collector.
#[tauri::command]
pub fn get_process_history(
    state: tauri::State<'_, AppState>,
    pid: Pid,
    start_time_ticks: String,
) -> Result<Option<ProcessHistoryDto>, String> {
    let key = parse_key(pid, &start_time_ticks)?;
    Ok(state
        .collector
        .process_history(key)
        .map(ProcessHistoryDto::from))
}

/// Returns one process's open sockets and threads, read now.
#[tauri::command]
pub async fn get_process_details(
    state: tauri::State<'_, AppState>,
    pid: Pid,
    start_time_ticks: String,
) -> Result<ProcessDetails, String> {
    let key = parse_key(pid, &start_time_ticks)?;
    let collector = state.collector.clone();
    collector
        .fetch_process_details(key)
        .await
        .map_err(|err| format!("{err:#}"))
}

/// Why a process action did not happen, so the UI can say what to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionErrorKind {
    PermissionDenied,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionErrorDto {
    pub kind: ActionErrorKind,
    pub message: String,
}

impl From<String> for ActionErrorDto {
    fn from(message: String) -> Self {
        Self {
            kind: ActionErrorKind::Failed,
            message,
        }
    }
}

/// Validates and dispatches a process control signal/action via the collector thread.
#[tauri::command]
pub async fn dispatch_process_action(
    state: tauri::State<'_, AppState>,
    pid: Pid,
    action: String,
) -> Result<(), ActionErrorDto> {
    let parsed = parse_process_action(&action)?;
    let collector = state.collector.clone();
    collector
        .dispatch_action(pid, parsed)
        .await
        .map_err(|err| ActionErrorDto {
            kind: if is_permission_denied(&err) {
                ActionErrorKind::PermissionDenied
            } else {
                ActionErrorKind::Failed
            },
            message: format!("{err:#}"),
        })
}
