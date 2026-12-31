//! The shared contract both agents program against: the data model survives the
//! binary IPC encoding unchanged, the history ring wraps where the 60-second
//! scrubber expects it to, and the host's native probe can be constructed.

use std::sync::Arc;

use sysmon_core::model::{
    MetricRingBuffer, PrivilegeMode, ProcessDelta, ProcessKey, StaticProcessInfo, SystemMetrics,
    SystemSnapshot, TelemetryCapabilities,
};
use sysmon_core::platform::{create_native_probe, PlatformProbe};

const HISTORY_LEN: usize = 120;

fn sample_snapshot() -> SystemSnapshot {
    let key = ProcessKey {
        pid: 4242,
        start_time_ticks: 987_654_321,
    };
    SystemSnapshot {
        capabilities: TelemetryCapabilities {
            can_read_all_processes: true,
            has_per_pid_network: false,
            has_socket_table: true,
            can_suspend_resume: true,
            has_system_cpu: true,
            privilege_mode: PrivilegeMode::ElevatedAdminOrRoot,
        },
        system: SystemMetrics {
            uptime_secs: 3_600,
            cpu_total_percent: 12.5,
            cpu_per_core_percent: vec![10.0, 15.0],
            mem_total_bytes: 16 << 30,
            mem_used_bytes: 4 << 30,
            mem_available_bytes: 12 << 30,
            swap_total_bytes: 2 << 30,
            swap_used_bytes: 0,
            temp_celsius: Some(48.5),
        },
        processes: vec![ProcessDelta {
            key,
            cpu_usage_percent: 3.25,
            rss_bytes: 128 << 20,
            virtual_bytes: 1 << 30,
            disk_read_bps: 4_096,
            disk_write_bps: 8_192,
            net_rx_bps: 1_000,
            net_tx_bps: 2_000,
            thread_count: 12,
            state_code: b'R',
        }],
        new_static_procs: vec![Arc::new(StaticProcessInfo {
            key,
            parent_pid: 1,
            name: "contract-test".into(),
            exe_path: "/usr/bin/contract-test".into(),
            cmdline: "contract-test --flag".into(),
            user: "tester".into(),
            group_or_container: Some("docker/abc123def456".into()),
        })],
        dead_keys: vec![ProcessKey {
            pid: 77,
            start_time_ticks: 5,
        }],
    }
}

#[test]
fn snapshot_round_trips_through_bincode() {
    let snapshot = sample_snapshot();
    let bytes = bincode::serialize(&snapshot).expect("snapshot serializes");
    let decoded: SystemSnapshot = bincode::deserialize(&bytes).expect("snapshot deserializes");

    assert_eq!(bincode::serialize(&decoded).unwrap(), bytes);
    assert_eq!(decoded.processes[0].key, snapshot.processes[0].key);
    assert_eq!(decoded.processes[0].state_code, b'R');
    assert_eq!(decoded.new_static_procs[0].name, "contract-test");
    assert_eq!(
        decoded.new_static_procs[0].group_or_container.as_deref(),
        Some("docker/abc123def456")
    );
    assert_eq!(decoded.system.temp_celsius, Some(48.5));
    assert_eq!(decoded.dead_keys, snapshot.dead_keys);
}

#[test]
fn process_delta_has_the_documented_wire_size() {
    let bytes = bincode::serialize(&ProcessDelta::default()).unwrap();
    assert_eq!(bytes.len(), 69, "Agent B's decoder relies on this size");
}

#[test]
fn a_withheld_process_keeps_the_wire_size_and_says_so() {
    let key = ProcessKey {
        pid: 1,
        start_time_ticks: 7,
    };
    let delta = ProcessDelta::withheld(key);
    assert_eq!(delta.key, key);
    assert_eq!(delta.state(), '?');
    assert!(!delta.is_measured());
    assert!(sample_snapshot().processes[0].is_measured());
    assert_eq!(bincode::serialize(&delta).unwrap().len(), 69);
}

#[test]
fn ring_buffer_wraps_after_120_samples() {
    let mut ring = MetricRingBuffer::<HISTORY_LEN>::default();
    for i in 0..(HISTORY_LEN + 5) {
        ring.push(i as f32);
    }

    assert_eq!(ring.write_idx, 5);
    assert_eq!(ring.filled, HISTORY_LEN, "filled saturates at N");
    assert_eq!(ring.latest(), (HISTORY_LEN + 4) as f32);
    let chronological: Vec<f32> = ring.iter_chronological().collect();
    assert_eq!(chronological.len(), HISTORY_LEN);
    assert_eq!(chronological[0], 5.0, "oldest surviving sample comes first");
    assert_eq!(chronological[HISTORY_LEN - 1], (HISTORY_LEN + 4) as f32);
}

#[test]
fn ring_buffer_round_trips_through_bincode() {
    let mut ring = MetricRingBuffer::<HISTORY_LEN>::default();
    for i in 0..7 {
        ring.push(i as f32 * 1.5);
    }
    let bytes = bincode::serialize(&ring).unwrap();
    let decoded: MetricRingBuffer<HISTORY_LEN> = bincode::deserialize(&bytes).unwrap();

    assert_eq!(decoded.samples, ring.samples);
    assert_eq!(decoded.write_idx, 7);
    assert_eq!(decoded.filled, 7);
}

#[test]
fn a_partly_filled_ring_yields_only_the_samples_it_holds() {
    let mut ring = MetricRingBuffer::<HISTORY_LEN>::default();
    assert_eq!(ring.iter_chronological().count(), 0);
    for i in 1..=10 {
        ring.push(i as f32);
    }

    assert_eq!(ring.filled, 10);
    let chronological: Vec<f32> = ring.iter_chronological().collect();
    let pushed: Vec<f32> = (1..=10).map(|i| i as f32).collect();
    assert_eq!(chronological, pushed, "no zeros for time never measured");
}

#[test]
fn ring_buffer_rejects_a_sample_count_that_does_not_match_its_length() {
    let mut short = MetricRingBuffer::<4>::default();
    short.push(1.0);
    let bytes = bincode::serialize(&short).unwrap();

    assert!(bincode::deserialize::<MetricRingBuffer<HISTORY_LEN>>(&bytes).is_err());
}

#[test]
fn native_probe_is_constructed_on_the_host_without_privileges() {
    let probe = create_native_probe().expect("probe constructs without elevation");
    // An Android app may be sandboxed away from /proc/stat; the others never are.
    if cfg!(not(target_os = "android")) {
        assert!(probe.capabilities().has_system_cpu);
    }
}
