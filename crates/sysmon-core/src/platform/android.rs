//! Android probe, dual tier: sandboxed (`/proc/meminfo`, thermal zones, JNI
//! `ActivityManager`) or privileged through the ADB/Shizuku helper socket.
//!
//! Phase 0 stub. Every telemetry call returns an error naming the Phase 1 task
//! that implements it, so nothing downstream mistakes a stub for a zero reading.

use anyhow::{bail, Result};

use super::{PlatformProbe, ProcessAction};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};

pub struct AndroidProbe {
    _private: (),
}

impl AndroidProbe {
    pub fn new() -> Result<Self> {
        Ok(Self { _private: () })
    }
}

impl PlatformProbe for AndroidProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        TelemetryCapabilities {
            can_read_all_processes: false,
            has_per_pid_network: false,
            has_socket_table: false,
            can_suspend_resume: false,
            privilege_mode: PrivilegeMode::AndroidSandboxed,
        }
    }

    fn poll_fast_metrics(
        &mut self,
        _system_out: &mut SystemMetrics,
        _process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        bail!("Android tiered polling is not implemented yet (Phase 1, task A4)")
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        bail!(
            "Android static info for pid {} is not implemented yet (Phase 1, task A4)",
            key.pid
        )
    }

    fn execute_action(&self, pid: Pid, action: ProcessAction) -> Result<()> {
        bail!("Android {action:?} on pid {pid} is not implemented yet (Phase 1, task A4)")
    }
}
