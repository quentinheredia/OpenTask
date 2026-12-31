use std::sync::Arc;

use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use sysmon_core::{
    PrivilegeMode, ProcessDelta, ProcessKey, StaticProcessInfo, SystemMetrics, SystemSnapshot,
    TelemetryCapabilities,
};
use sysmon_tui::{DashboardApp, SortColumn};

fn make_mock_800_snapshot() -> SystemSnapshot {
    let mut processes = Vec::with_capacity(800);
    let mut static_procs = Vec::with_capacity(800);

    for slot in 0..800u32 {
        let pid = 1000 + slot * 4;
        let key = ProcessKey {
            pid,
            start_time_ticks: 10_000 + u64::from(slot),
        };
        let (name, cpu_usage_percent) = if slot == 3 {
            ("mock-database-003".to_string(), 95.0)
        } else {
            (format!("mock-worker-{slot:03}"), (slot % 40) as f32)
        };

        static_procs.push(Arc::new(StaticProcessInfo {
            key,
            parent_pid: 1,
            name,
            exe_path: "/usr/bin/mock-svc".to_string(),
            cmdline: "mock-svc --daemon".to_string(),
            user: "sysmon".to_string(),
            group_or_container: Some("mock.service".to_string()),
        }));

        processes.push(ProcessDelta {
            key,
            cpu_usage_percent,
            rss_bytes: 64 * 1024 * 1024 + u64::from(slot) * 1024,
            virtual_bytes: 128 * 1024 * 1024,
            disk_read_bps: 4096,
            disk_write_bps: 1024,
            net_rx_bps: 2048,
            net_tx_bps: 512,
            thread_count: 4,
            state_code: b'S',
        });
    }

    SystemSnapshot {
        capabilities: TelemetryCapabilities {
            can_read_all_processes: true,
            has_per_pid_network: true,
            has_socket_table: false,
            can_suspend_resume: true,
            has_system_cpu: true,
            privilege_mode: PrivilegeMode::StandardUser,
        },
        system: SystemMetrics {
            uptime_secs: 3600,
            cpu_total_percent: 42.5,
            cpu_per_core_percent: vec![40.0, 45.0, 38.0, 47.0],
            mem_total_bytes: 16 * 1024 * 1024 * 1024,
            mem_used_bytes: 6 * 1024 * 1024 * 1024,
            mem_available_bytes: 10 * 1024 * 1024 * 1024,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
            temp_celsius: Some(54.0),
        },
        processes,
        new_static_procs: static_procs,
        dead_keys: Vec::new(),
    }
}

fn buffer_lines(backend: &TestBackend) -> Vec<String> {
    let buf = backend.buffer();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn renders_800_process_mock_frame_with_spike_first_and_right_aligned_numbers() {
    let snapshot = make_mock_800_snapshot();
    let mut app = DashboardApp::new();
    app.ingest_snapshot(&snapshot);

    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("test terminal builds");
    terminal
        .draw(|frame| app.render(frame))
        .expect("dashboard render succeeds");

    let lines = buffer_lines(terminal.backend());
    let full_text = lines.join("\n");

    assert!(
        lines.iter().take(6).any(|l| l.contains("800 processes")),
        "expected header to contain '800 processes', got:\n{full_text}"
    );

    let first_data_row = lines
        .iter()
        .find(|line| line.contains("mock-database-003"))
        .expect("expected mock-database-003 to render in top rows");
    assert!(
        first_data_row.contains(" 1012") && first_data_row.contains(" 95.0%"),
        "expected right-aligned PID 1012 and 95.0% in first data row, got: {first_data_row}"
    );
    assert!(
        first_data_row.contains("MiB"),
        "expected right-aligned MiB memory column in row, got: {first_data_row}"
    );
}

#[test]
fn keyboard_navigation_sort_freeze_thaw_and_kill_confirmation_flow() {
    let snapshot = make_mock_800_snapshot();
    let mut app = DashboardApp::new();
    app.ingest_snapshot(&snapshot);

    assert_eq!(app.selected_index(), 0);
    assert_eq!(app.selected_pid(), Some(1012));

    app.handle_key(key(KeyCode::Char('j')), None);
    assert_eq!(app.selected_index(), 1);

    app.handle_key(key(KeyCode::Down), None);
    assert_eq!(app.selected_index(), 2);

    app.handle_key(key(KeyCode::Char('k')), None);
    assert_eq!(app.selected_index(), 1);

    app.handle_key(key(KeyCode::Up), None);
    assert_eq!(app.selected_index(), 0);

    assert_eq!(app.sort_column(), SortColumn::Cpu);
    app.handle_key(key(KeyCode::Char('s')), None);
    assert_ne!(app.sort_column(), SortColumn::Cpu);

    app.handle_key(key(KeyCode::Char('f')), None);
    app.handle_key(key(KeyCode::Char('t')), None);

    app.handle_key(key(KeyCode::Char('K')), None);
    assert!(app.pending_kill().is_some());
    app.handle_key(key(KeyCode::Char('y')), None);
    assert!(app.pending_kill().is_none());

    app.handle_key(key(KeyCode::Char('K')), None);
    assert!(app.pending_kill().is_some());
    app.handle_key(key(KeyCode::Enter), None);
    assert!(app.pending_kill().is_none());

    assert!(!app.should_quit());
    app.handle_key(key(KeyCode::Char('q')), None);
    assert!(app.should_quit());
}

#[cfg(feature = "mock-telemetry")]
#[test]
fn live_mock_collector_frame_renders_and_dispatches_actions() {
    let collector = sysmon_core::spawn_collector(sysmon_core::CollectorConfig {
        tick_interval: std::time::Duration::from_millis(50),
        channel_capacity: 16,
    });
    let mut rx = collector.subscribe();
    let snapshot = rx.blocking_recv().expect("mock collector emits frame");

    let mut app = DashboardApp::new();
    app.ingest_snapshot(&snapshot);

    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("test terminal builds");
    terminal
        .draw(|frame| app.render(frame))
        .expect("live collector frame renders");

    let lines = buffer_lines(terminal.backend());
    assert!(lines.iter().take(6).any(|l| l.contains("800 processes")));
    assert!(lines
        .iter()
        .any(|l| l.contains("mock-database-003") && l.contains("95.0%")));

    app.handle_key(key(KeyCode::Char('f')), Some(&collector));
    app.handle_key(key(KeyCode::Char('t')), Some(&collector));
    app.handle_key(key(KeyCode::Char('K')), Some(&collector));
    app.handle_key(key(KeyCode::Char('y')), Some(&collector));
}

#[test]
fn unmeasured_system_cpu_reads_as_not_available_rather_than_idle() {
    let mut snapshot = make_mock_800_snapshot();
    snapshot.capabilities.has_system_cpu = false;
    snapshot.system.cpu_total_percent = 0.0;
    snapshot.system.cpu_per_core_percent.clear();
    let mut app = DashboardApp::new();
    app.ingest_snapshot(&snapshot);

    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("test terminal builds");
    terminal
        .draw(|frame| app.render(frame))
        .expect("dashboard render succeeds");

    let header = buffer_lines(terminal.backend())[..5].join("\n");
    assert!(header.contains("CPU n/a"), "{header}");
    assert!(!header.contains("0.0%"), "{header}");
}

fn render_text(snapshot: &SystemSnapshot) -> String {
    let mut app = DashboardApp::new();
    app.ingest_snapshot(snapshot);
    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    buffer_lines(terminal.backend()).join("\n")
}

#[test]
fn network_reads_na_when_the_probe_cannot_measure_it() {
    let mut snapshot = make_mock_800_snapshot();
    snapshot.capabilities.has_per_pid_network = false;
    let text = render_text(&snapshot);
    let row = text
        .lines()
        .find(|line| line.contains("mock-database-003"))
        .unwrap();
    assert!(row.contains("n/a"), "{row}");
}

#[test]
fn the_header_names_the_privilege_mode_in_words() {
    let mut snapshot = make_mock_800_snapshot();
    snapshot.capabilities.privilege_mode = PrivilegeMode::AndroidShizukuOrAdb;
    assert!(render_text(&snapshot).contains("Android Shizuku/ADB"));
}

#[test]
fn a_process_with_an_empty_name_is_shown_by_its_pid() {
    let mut snapshot = make_mock_800_snapshot();
    snapshot.processes.truncate(1);
    snapshot.new_static_procs.truncate(1);
    Arc::make_mut(&mut snapshot.new_static_procs[0]).name = String::new();
    assert!(render_text(&snapshot).contains("pid-1000"));
}

/// While the question is open, the process exits and its PID is reused.
#[test]
fn the_kill_question_stays_about_the_process_it_was_asked_for() {
    let mut snapshot = make_mock_800_snapshot();
    snapshot.processes.truncate(1);
    let picked = snapshot.processes[0].key;
    let mut app = DashboardApp::new();
    app.ingest_snapshot(&snapshot);
    app.handle_key(key(KeyCode::Char('K')), None);

    snapshot.processes[0].key.start_time_ticks += 1;
    snapshot.dead_keys = vec![picked];
    app.ingest_snapshot(&snapshot);
    assert_eq!(app.pending_kill(), Some(picked));
}

/// On the live probe: the mock knows nothing of a real child.
#[cfg(not(feature = "mock-telemetry"))]
#[test]
fn an_action_on_a_replaced_process_is_refused_and_says_so() {
    let mut child = if cfg!(windows) {
        std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
    } else {
        std::process::Command::new("sleep").arg("30").spawn()
    }
    .unwrap();
    let mut snapshot = make_mock_800_snapshot();
    snapshot.processes.truncate(1);
    // The child has the PID, but did not start at the time the row says.
    snapshot.processes[0].key = ProcessKey {
        pid: child.id(),
        start_time_ticks: 1,
    };
    let collector = sysmon_core::spawn_collector(sysmon_core::CollectorConfig {
        tick_interval: std::time::Duration::from_millis(50),
        channel_capacity: 16,
    });

    let mut app = DashboardApp::new();
    app.ingest_snapshot(&snapshot);
    app.handle_key(key(KeyCode::Char('K')), Some(&collector));
    app.handle_key(key(KeyCode::Char('y')), Some(&collector));

    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    let text = buffer_lines(terminal.backend()).join("\n");
    let still_runs = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    child.wait().unwrap();
    assert!(still_runs, "the child was killed in another's place");
    assert!(text.contains("another process"), "{text}");
}

#[test]
fn withheld_readings_show_as_not_available_and_sort_last() {
    let mut snapshot = make_mock_800_snapshot();
    snapshot.processes.truncate(3);
    // The lowest PID, so that only the missing readings can put it last.
    snapshot.processes[0] = ProcessDelta {
        net_rx_bps: 2048,
        ..ProcessDelta::withheld(snapshot.processes[0].key)
    };
    snapshot.processes[1].cpu_usage_percent = 0.0;
    snapshot.processes[1].rss_bytes = 0;
    snapshot.processes[1].disk_read_bps = 0;
    snapshot.processes[1].disk_write_bps = 0;

    let mut app = DashboardApp::new();
    app.ingest_snapshot(&snapshot);
    let mut terminal = Terminal::new(TestBackend::new(120, 20)).expect("test terminal builds");
    terminal
        .draw(|frame| app.render(frame))
        .expect("dashboard renders");
    let lines = buffer_lines(terminal.backend());
    let row = lines
        .iter()
        .find(|line| line.contains("mock-worker-000"))
        .expect("the process is listed");
    assert_eq!(row.matches("n/a").count(), 3, "CPU, memory and disk: {row}");
    assert!(row.contains("2.0K/s"), "network is its own reading: {row}");
    assert!(!row.contains('%'), "{row}");

    for column in [SortColumn::Cpu, SortColumn::Mem, SortColumn::Disk] {
        while app.sort_column() != column {
            app.handle_key(key(KeyCode::Char('s')), None);
        }
        assert_eq!(app.rows()[2].pid, 1000, "sorted by {column:?}");
    }
    while app.sort_column() != SortColumn::Pid {
        app.handle_key(key(KeyCode::Char('s')), None);
    }
    assert_eq!(app.rows()[0].pid, 1000, "a PID is always known");
}
