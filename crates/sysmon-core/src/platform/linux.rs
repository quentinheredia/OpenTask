//! Linux probe: `/proc` via `rustix`, cgroups v2, signals.
//!
//! Phase 0 stub. Every telemetry call returns an error naming the Phase 1 task
//! that implements it, so nothing downstream mistakes a stub for a zero reading.

use anyhow::{bail, Result};

use super::{PlatformProbe, ProcessAction};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};

pub struct LinuxProbe {
    _private: (),
}

impl LinuxProbe {
    pub fn new() -> Result<Self> {
        Ok(Self { _private: () })
    }
}

impl PlatformProbe for LinuxProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        TelemetryCapabilities {
            can_read_all_processes: false,
            has_per_pid_network: false,
            has_socket_table: false,
            can_suspend_resume: false,
            privilege_mode: PrivilegeMode::StandardUser,
        }
    }

    fn poll_fast_metrics(
        &mut self,
        _system_out: &mut SystemMetrics,
        _process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        bail!("Linux /proc polling is not implemented yet (Phase 1, task A2)")
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        bail!(
            "Linux static info for pid {} is not implemented yet (Phase 1, task A2)",
            key.pid
        )
    }

    fn execute_action(&self, pid: Pid, action: ProcessAction) -> Result<()> {
        bail!("Linux {action:?} on pid {pid} is not implemented yet (Phase 1, task A2)")
    }
}
