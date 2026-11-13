//! `sysmon-core`: the cross-platform telemetry model, OS probes and collector.
//!
//! `model` and `platform` are the contract shared by the HAL and UI agents.
//! Changing a field name or type there needs a `SCHEMA_PROPOSAL` in
//! `SYNC_STATUS.md`.

pub mod model;
pub mod platform;

pub use model::{
    MetricRingBuffer, Pid, PrivilegeMode, ProcessDelta, ProcessKey, StaticProcessInfo,
    SystemMetrics, SystemSnapshot, TelemetryCapabilities,
};
pub use platform::ProcessAction;
