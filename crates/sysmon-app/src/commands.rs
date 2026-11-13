use sysmon_core::TelemetryCapabilities;

#[cfg(feature = "mock-telemetry")]
fn probe_capabilities() -> Result<TelemetryCapabilities, String> {
    Ok(TelemetryCapabilities {
        can_read_all_processes: true,
        has_per_pid_network: true,
        has_socket_table: false,
        can_suspend_resume: true,
        privilege_mode: sysmon_core::PrivilegeMode::StandardUser,
    })
}

#[cfg(not(feature = "mock-telemetry"))]
fn probe_capabilities() -> Result<TelemetryCapabilities, String> {
    use sysmon_core::platform::{create_native_probe, PlatformProbe};

    let probe = create_native_probe().map_err(|err| err.to_string())?;
    Ok(probe.capabilities())
}

/// Returns runtime telemetry and process-control capabilities for the host OS.
#[tauri::command]
pub fn get_capabilities() -> Result<TelemetryCapabilities, String> {
    probe_capabilities()
}
