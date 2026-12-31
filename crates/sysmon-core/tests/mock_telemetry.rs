//! `mock-telemetry`: the collector streams deterministic 800-process frames, so
//! the UI agent can build against `spawn_collector` before any OS probe exists.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use sysmon_core::platform::{is_permission_denied, is_process_replaced};
use sysmon_core::{
    spawn_collector, CollectorConfig, CollectorHandle, ProcessAction, ProcessKey, SystemSnapshot,
    TcpState,
};
use tokio::sync::broadcast::Receiver;

const MOCK_PROCESSES: usize = 800;
/// Every 20 ticks one slot exits and its PID is reused (Implementation_phase0.md §3.4.3).
const CHURN_EVERY_TICKS: usize = 20;

fn fast_collector() -> CollectorHandle {
    spawn_collector(CollectorConfig {
        tick_interval: Duration::from_millis(5),
        channel_capacity: 256,
    })
}

fn next_frame(rx: &mut Receiver<Arc<SystemSnapshot>>) -> Arc<SystemSnapshot> {
    rx.blocking_recv().expect("collector keeps streaming")
}

fn delta_for(frame: &SystemSnapshot, pid: u32) -> Option<&sysmon_core::ProcessDelta> {
    frame.processes.iter().find(|d| d.key.pid == pid)
}

#[test]
fn first_frame_carries_800_processes_each_with_static_info() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);

    assert_eq!(frame.processes.len(), MOCK_PROCESSES);
    assert_eq!(frame.new_static_procs.len(), MOCK_PROCESSES);
    assert!(frame.dead_keys.is_empty());

    let static_keys: HashSet<ProcessKey> = frame.new_static_procs.iter().map(|s| s.key).collect();
    assert!(frame.processes.iter().all(|d| static_keys.contains(&d.key)));
    assert!(
        frame
            .new_static_procs
            .iter()
            .all(|s| s.name.starts_with("mock-")),
        "mock processes must be recognisably synthetic"
    );
}

#[test]
fn static_info_is_not_sent_again_for_a_known_process() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let _first = next_frame(&mut rx);
    let second = next_frame(&mut rx);

    assert_eq!(second.processes.len(), MOCK_PROCESSES);
    assert!(second.new_static_procs.is_empty());
    assert_eq!(collector.static_catalog().len(), MOCK_PROCESSES);
}

#[test]
fn a_reused_pid_arrives_as_a_new_key_and_the_old_key_dies() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();

    for _ in 0..=CHURN_EVERY_TICKS {
        let frame = next_frame(&mut rx);
        if let Some(dead) = frame.dead_keys.first() {
            let reborn = frame
                .new_static_procs
                .iter()
                .find(|s| s.key.pid == dead.pid)
                .expect("the exited PID is reused in the same frame");
            assert_ne!(reborn.key.start_time_ticks, dead.start_time_ticks);
            assert_eq!(frame.processes.len(), MOCK_PROCESSES);
            return;
        }
    }
    panic!("no PID was reused within {CHURN_EVERY_TICKS} ticks");
}

#[test]
fn suspend_and_resume_show_in_the_next_frame() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let key = next_frame(&mut rx).processes[0].key;
    let pid = key.pid;

    collector
        .blocking_dispatch_action(key, ProcessAction::Suspend)
        .expect("mock accepts suspend");
    let mut rx = collector.subscribe();
    let suspended = next_frame(&mut rx);
    let delta = delta_for(&suspended, pid).unwrap();
    assert_eq!(delta.state(), 'T');
    assert_eq!(delta.cpu_usage_percent, 0.0);

    collector
        .blocking_dispatch_action(key, ProcessAction::Resume)
        .expect("mock accepts resume");
    let mut rx = collector.subscribe();
    assert_ne!(delta_for(&next_frame(&mut rx), pid).unwrap().state(), 'T');
}

#[test]
fn a_killed_process_is_reported_dead_and_disappears() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let victim = next_frame(&mut rx).processes[1].key;

    collector
        .blocking_dispatch_action(victim, ProcessAction::ForceKill)
        .expect("mock accepts kill");
    // Frames already queued predate the kill; the dead key is in exactly one frame.
    let frame = (0..8)
        .map(|_| next_frame(&mut rx))
        .find(|f| f.dead_keys.contains(&victim))
        .expect("the killed key is reported dead");

    assert!(delta_for(&frame, victim.pid).is_none());
}

#[test]
fn an_action_on_an_unknown_pid_is_an_error() {
    let collector = fast_collector();
    let unknown = ProcessKey {
        pid: 7,
        start_time_ticks: 1,
    };
    let err = collector
        .blocking_dispatch_action(unknown, ProcessAction::Terminate)
        .unwrap_err();
    assert!(!is_process_replaced(&err), "{err:#}");
}

#[test]
fn an_action_on_a_reused_pid_is_refused_and_spares_the_new_process() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let key = next_frame(&mut rx).processes[1].key;
    let replaced = ProcessKey {
        start_time_ticks: key.start_time_ticks + 1,
        ..key
    };

    let err = collector
        .blocking_dispatch_action(replaced, ProcessAction::ForceKill)
        .unwrap_err();
    assert!(is_process_replaced(&err), "{err:#}");
    let mut rx = collector.subscribe();
    assert!(delta_for(&next_frame(&mut rx), key.pid).is_some());
}

#[test]
fn two_mock_collectors_produce_byte_identical_frames() {
    let first = |collector: CollectorHandle| {
        let mut rx = collector.subscribe();
        bincode::serialize(&*next_frame(&mut rx)).unwrap()
    };
    assert_eq!(first(fast_collector()), first(fast_collector()));
}

#[test]
fn history_records_the_global_cpu_of_each_frame() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let totals: Vec<f32> = (0..4)
        .map(|_| next_frame(&mut rx).system.cpu_total_percent)
        .collect();

    let ring: Vec<f32> = collector
        .history()
        .cpu_total_percent
        .iter_chronological()
        .collect();
    for total in totals {
        assert!(ring.contains(&total), "{total} missing from the CPU ring");
    }
}

#[test]
fn history_holds_one_sample_per_frame_not_120() {
    // Slow ticks so history() is read before the next frame lands.
    let collector = spawn_collector(CollectorConfig {
        tick_interval: Duration::from_millis(300),
        channel_capacity: 4,
    });
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);
    assert!(frame.capabilities.has_system_cpu);

    let history = collector.history();
    let cpu: Vec<f32> = history.cpu_total_percent.iter_chronological().collect();
    assert_eq!(cpu, vec![frame.system.cpu_total_percent]);
    assert_eq!(history.mem_used_percent.filled, 1);
    assert_eq!(history.top_processes[0].cpu_percent.filled, 1);
}

#[test]
fn history_holds_the_eight_busiest_processes_busiest_first() {
    // Slow ticks so history() is read before the next frame lands.
    let collector = spawn_collector(CollectorConfig {
        tick_interval: Duration::from_millis(300),
        channel_capacity: 4,
    });
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);
    let history = collector.history();

    let mut by_cpu = frame.processes.clone();
    by_cpu.sort_by(|a, b| b.cpu_usage_percent.total_cmp(&a.cpu_usage_percent));
    let expected: Vec<ProcessKey> = by_cpu.iter().take(8).map(|d| d.key).collect();
    let actual: Vec<ProcessKey> = history.top_processes.iter().map(|p| p.key).collect();
    assert_eq!(actual, expected);
    assert_eq!(
        history.top_processes[0].cpu_percent.latest(),
        by_cpu[0].cpu_usage_percent
    );
}

#[test]
fn any_live_process_has_a_cpu_history() {
    let collector = spawn_collector(CollectorConfig {
        tick_interval: Duration::from_millis(300),
        channel_capacity: 4,
    });
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);
    let quiet = frame.processes[500];

    let history = collector
        .process_history(quiet.key)
        .expect("every live process has a ring");
    assert_eq!(history.cpu_percent.latest(), quiet.cpu_usage_percent);
    assert!(collector
        .process_history(ProcessKey {
            pid: 1,
            start_time_ticks: 1
        })
        .is_none());
}

#[test]
fn process_details_are_deterministic_and_match_the_frame() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);
    assert!(frame.capabilities.has_socket_table);
    let process = frame.processes[5];

    let details = collector
        .blocking_fetch_process_details(process.key)
        .expect("a live process has details");
    assert_eq!(details.threads.len(), process.thread_count as usize);
    let sockets = details.sockets.clone().expect("the mock has sockets");
    assert!(sockets.iter().any(|s| s.state == Some(TcpState::Listen)));
    assert!(sockets.iter().any(|s| s.remote_addr.is_some()));

    let again = fast_collector();
    let mut rx = again.subscribe();
    let same = next_frame(&mut rx).processes[5].key;
    assert_eq!(
        again.blocking_fetch_process_details(same).unwrap(),
        details,
        "two mocks agree"
    );
}

#[test]
fn details_of_an_exited_process_are_an_error() {
    let collector = fast_collector();
    assert!(collector
        .blocking_fetch_process_details(ProcessKey {
            pid: 1000,
            start_time_ticks: 1
        })
        .is_err());
}

#[test]
fn capabilities_come_from_the_collectors_own_probe() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);
    let asked = collector.blocking_capabilities().unwrap();
    assert_eq!(
        asked.has_per_pid_network,
        frame.capabilities.has_per_pid_network
    );
    assert_eq!(asked.privilege_mode, frame.capabilities.privilege_mode);
}

#[test]
fn shutdown_returns_once_the_collector_has_stopped() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    next_frame(&mut rx);
    collector.shutdown();
    assert!(collector.blocking_capabilities().is_err());
    // A second one, from another handle, has nothing left to do.
    collector.clone().shutdown();
}

/// Slots 9, 19, 29, …: another user's processes, as macOS shows them.
fn is_withheld_slot(delta: &sysmon_core::ProcessDelta) -> bool {
    (delta.key.pid - 1000) / 4 % 10 == 9
}

#[test]
fn a_withheld_process_is_listed_without_readings() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);

    for delta in &frame.processes {
        assert_eq!(delta.is_measured(), !is_withheld_slot(delta), "{delta:?}");
        assert_eq!(delta.state() == '?', is_withheld_slot(delta), "{delta:?}");
        if !delta.is_measured() {
            assert_eq!(delta.cpu_usage_percent, 0.0);
            assert_eq!(delta.rss_bytes + delta.virtual_bytes, 0);
            assert_eq!(delta.disk_read_bps + delta.disk_write_bps, 0);
            assert_eq!(delta.thread_count, 0);
        }
    }
    let withheld = frame.processes[9].key;
    assert!(frame.new_static_procs.iter().any(|s| s.key == withheld));
}

#[test]
fn a_withheld_process_has_no_history() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let frame = next_frame(&mut rx);

    assert!(collector.process_history(frame.processes[9].key).is_none());
    assert!(collector.process_history(frame.processes[8].key).is_some());
}

#[test]
fn the_os_refuses_details_of_and_actions_on_a_withheld_process() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    let key = next_frame(&mut rx).processes[9].key;

    let action = collector.blocking_dispatch_action(key, ProcessAction::ForceKill);
    assert!(is_permission_denied(&action.unwrap_err()));
    let details = collector.blocking_fetch_process_details(key);
    assert!(is_permission_denied(&details.unwrap_err()));
}

#[test]
fn the_cpu_spike_always_lands_on_a_process_that_can_be_read() {
    let collector = fast_collector();
    let mut rx = collector.subscribe();
    // 40 ticks per spike; the seventh would fall on slot 609.
    for tick in 1..=250 {
        let frame = next_frame(&mut rx);
        if tick % 40 == 1 {
            assert!(
                frame.processes.iter().any(|d| d.cpu_usage_percent == 95.0),
                "no spike at tick {tick}"
            );
        }
    }
}
