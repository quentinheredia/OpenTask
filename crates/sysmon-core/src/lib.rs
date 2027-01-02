//! `sysmon-core`: the cross-platform telemetry model, OS probes and collector.
//!
//! `model`, `platform` and the collector's public API are the contract shared
//! by the HAL and UI agents. Changing a field name or type there needs a
//! `SCHEMA_PROPOSAL` in `SYNC_STATUS.md`.

pub mod collector;
pub mod device;
pub mod model;
pub mod platform;
pub mod rates;

#[cfg(feature = "mock-telemetry")]
mod mock;

pub use collector::{
    spawn_collector, CollectorConfig, CollectorHandle, CollectorHistory, ProcessHistory,
};
pub use model::{
    MetricRingBuffer, Pid, PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, SocketInfo,
    SocketProtocol, StaticProcessInfo, SystemMetrics, SystemSnapshot, TcpState,
    TelemetryCapabilities, ThreadInfo,
};
pub use platform::ProcessAction;
