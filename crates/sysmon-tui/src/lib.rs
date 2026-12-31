//! Headless `ratatui` + `crossterm` terminal dashboard for `sysmon`.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Sparkline, Table, TableState};
use ratatui::Frame;
use sysmon_core::platform::is_permission_denied;
use sysmon_core::{
    CollectorHandle, Pid, PrivilegeMode, ProcessAction, ProcessDelta, ProcessKey,
    StaticProcessInfo, SystemMetrics, SystemSnapshot, TelemetryCapabilities,
};

const HISTORY_CAPACITY: usize = 120;

const COLOR_BG: Color = Color::Rgb(9, 10, 15);
const COLOR_SURFACE: Color = Color::Rgb(18, 21, 30);
const COLOR_BORDER: Color = Color::Rgb(42, 50, 68);
const COLOR_TEXT: Color = Color::Rgb(226, 232, 240);
const COLOR_MUTED: Color = Color::Rgb(148, 163, 184);
const COLOR_ACCENT: Color = Color::Rgb(56, 189, 248);
const COLOR_OK: Color = Color::Rgb(16, 185, 129);
const COLOR_WARN: Color = Color::Rgb(245, 158, 11);
const COLOR_CRIT: Color = Color::Rgb(239, 68, 68);

/// Active process table sort key cycled by pressing `s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Cpu,
    Mem,
    Disk,
    Net,
    Pid,
    Name,
}

impl SortColumn {
    /// Cycles to the next sort column.
    pub fn next(self) -> Self {
        match self {
            Self::Cpu => Self::Mem,
            Self::Mem => Self::Disk,
            Self::Disk => Self::Net,
            Self::Net => Self::Pid,
            Self::Pid => Self::Name,
            Self::Name => Self::Cpu,
        }
    }

    /// Human-readable label shown in the header bar.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU%",
            Self::Mem => "MEM",
            Self::Disk => "DISK",
            Self::Net => "NET",
            Self::Pid => "PID",
            Self::Name => "NAME",
        }
    }
}

/// Merged process row rendered in the terminal table.
#[derive(Debug, Clone)]
pub struct TuiRow {
    pub key: ProcessKey,
    pub pid: Pid,
    pub name: String,
    pub state_char: char,
    /// False when the OS withholds the CPU, memory and disk readings.
    pub measured: bool,
    pub cpu_usage_percent: f32,
    pub rss_bytes: u64,
    pub disk_bps: u64,
    pub net_bps: u64,
    pub group_or_container: String,
}

/// Stateful terminal dashboard model fed by `SystemSnapshot` deltas and keyboard events.
#[derive(Debug)]
pub struct DashboardApp {
    static_cache: HashMap<ProcessKey, Arc<StaticProcessInfo>>,
    rows: Vec<TuiRow>,
    system: Option<SystemMetrics>,
    capabilities: Option<TelemetryCapabilities>,
    cpu_history: Vec<u64>,
    mem_history: Vec<u64>,
    selected_index: usize,
    sort_column: SortColumn,
    pending_kill: Option<ProcessKey>,
    status_message: Option<String>,
    quit: bool,
}

impl Default for DashboardApp {
    fn default() -> Self {
        Self::new()
    }
}

impl DashboardApp {
    /// Creates an empty terminal dashboard state.
    pub fn new() -> Self {
        Self {
            static_cache: HashMap::new(),
            rows: Vec::new(),
            system: None,
            capabilities: None,
            cpu_history: Vec::with_capacity(HISTORY_CAPACITY),
            mem_history: Vec::with_capacity(HISTORY_CAPACITY),
            selected_index: 0,
            sort_column: SortColumn::Cpu,
            pending_kill: None,
            status_message: None,
            quit: false,
        }
    }

    /// Pre-populates static process metadata obtained from `CollectorHandle::static_catalog`.
    pub fn seed_static_catalog(&mut self, catalog: Vec<Arc<StaticProcessInfo>>) {
        for info in catalog {
            self.static_cache.insert(info.key, info);
        }
    }

    /// Merges a `SystemSnapshot` delta frame into the static cache and re-sorts visible rows.
    pub fn ingest_snapshot(&mut self, snapshot: &SystemSnapshot) {
        for dead in &snapshot.dead_keys {
            self.static_cache.remove(dead);
        }
        for info in &snapshot.new_static_procs {
            self.static_cache.insert(info.key, Arc::clone(info));
        }

        self.capabilities = Some(snapshot.capabilities);
        self.system = Some(snapshot.system.clone());

        if snapshot.capabilities.has_system_cpu {
            push_ring(
                &mut self.cpu_history,
                snapshot.system.cpu_total_percent.clamp(0.0, 100.0).round() as u64,
            );
        }
        let mem_pct = if snapshot.system.mem_total_bytes > 0 {
            ((snapshot.system.mem_used_bytes as f64 / snapshot.system.mem_total_bytes as f64)
                * 100.0)
                .clamp(0.0, 100.0)
                .round() as u64
        } else {
            0
        };
        push_ring(&mut self.mem_history, mem_pct);

        self.rows.clear();
        self.rows.reserve(snapshot.processes.len());
        for delta in &snapshot.processes {
            self.rows.push(self.build_row(delta));
        }
        self.resort();
    }

    fn build_row(&self, delta: &ProcessDelta) -> TuiRow {
        let info = self.static_cache.get(&delta.key);
        let name = info
            .map(|i| i.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("pid-{}", delta.key.pid));
        let group_or_container = info
            .and_then(|i| i.group_or_container.clone())
            .unwrap_or_else(|| "-".to_string());

        TuiRow {
            key: delta.key,
            pid: delta.key.pid,
            name,
            state_char: delta.state(),
            measured: delta.is_measured(),
            cpu_usage_percent: delta.cpu_usage_percent,
            rss_bytes: delta.rss_bytes,
            disk_bps: delta.disk_read_bps.saturating_add(delta.disk_write_bps),
            net_bps: delta.net_rx_bps.saturating_add(delta.net_tx_bps),
            group_or_container,
        }
    }

    fn resort(&mut self) {
        let col = self.sort_column;
        self.rows.sort_by(|a, b| compare_rows(a, b, col));
        if self.rows.is_empty() {
            self.selected_index = 0;
        } else if self.selected_index >= self.rows.len() {
            self.selected_index = self.rows.len() - 1;
        }
    }

    pub fn selected_index(&self) -> usize {
        self.selected_index
    }

    pub fn selected_pid(&self) -> Option<Pid> {
        self.rows.get(self.selected_index).map(|row| row.pid)
    }

    pub fn selected_key(&self) -> Option<ProcessKey> {
        self.rows.get(self.selected_index).map(|row| row.key)
    }

    pub fn sort_column(&self) -> SortColumn {
        self.sort_column
    }

    /// The process the open kill question is about.
    pub fn pending_kill(&self) -> Option<ProcessKey> {
        self.pending_kill
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn rows(&self) -> &[TuiRow] {
        &self.rows
    }

    /// Processes a single keyboard event and optionally dispatches process actions synchronously.
    pub fn handle_key(&mut self, key: KeyEvent, collector: Option<&CollectorHandle>) {
        if let Some(target) = self.pending_kill {
            match key.code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                    self.pending_kill = None;
                    self.dispatch_action(target, ProcessAction::ForceKill, "ForceKill", collector);
                }
                KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                    self.pending_kill = None;
                    self.status_message = Some(format!("Cancelled kill for PID {}", target.pid));
                }
                _ => {}
            }
            return;
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                self.quit = true;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !self.rows.is_empty() && self.selected_index + 1 < self.rows.len() {
                    self.selected_index += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected_index = self.selected_index.saturating_sub(1);
            }
            KeyCode::Char('s') => {
                self.sort_column = self.sort_column.next();
                self.resort();
                self.status_message = Some(format!("Sorted by {}", self.sort_column.label()));
            }
            KeyCode::Char('f') => {
                if let Some(target) = self.selected_key() {
                    self.dispatch_action(target, ProcessAction::Suspend, "Suspend", collector);
                }
            }
            KeyCode::Char('t') => {
                if let Some(target) = self.selected_key() {
                    self.dispatch_action(target, ProcessAction::Resume, "Resume", collector);
                }
            }
            KeyCode::Char('K') => {
                if let Some(target) = self.selected_key() {
                    self.pending_kill = Some(target);
                    self.status_message =
                        Some(format!("Confirm ForceKill PID {}? [y/N]", target.pid));
                }
            }
            _ => {}
        }
    }

    fn dispatch_action(
        &mut self,
        target: ProcessKey,
        action: ProcessAction,
        label: &str,
        collector: Option<&CollectorHandle>,
    ) {
        let pid = target.pid;
        if let Some(handle) = collector {
            match handle.blocking_dispatch_action(target, action) {
                Ok(()) => {
                    self.status_message = Some(format!("{label} dispatched for PID {pid}"));
                }
                Err(err) => {
                    self.status_message = Some(if is_permission_denied(&err) {
                        format!("{label} refused for PID {pid}: permission denied")
                    } else {
                        format!("{label} failed for PID {pid}: {err:#}")
                    });
                }
            }
        } else {
            self.status_message = Some(format!("{label} queued (offline) for PID {pid}"));
        }
    }

    /// Renders the Obsidian terminal dashboard across header metrics, table, and status bar.
    pub fn render(&self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let chunks = Layout::vertical([
            Constraint::Length(5),
            Constraint::Min(8),
            Constraint::Length(3),
        ])
        .split(area);

        self.render_header(frame, chunks[0]);
        self.render_table(frame, chunks[1]);
        self.render_footer(frame, chunks[2]);
    }

    fn render_header(&self, frame: &mut Frame<'_>, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(COLOR_BORDER))
            .style(Style::default().bg(COLOR_SURFACE).fg(COLOR_TEXT))
            .title(Span::styled(
                " SYSMON TUI ",
                Style::default()
                    .fg(COLOR_ACCENT)
                    .add_modifier(Modifier::BOLD),
            ));

        let inner = block.inner(area);
        frame.render_widget(block, area);

        let split = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(inner);

        let priv_label = self
            .capabilities
            .as_ref()
            .map_or("Connecting", |c| privilege_label(c.privilege_mode));

        let cpu_measured = self.capabilities.is_some_and(|c| c.has_system_cpu);
        let (cpu_total, cores_label, mem_used_mib, mem_total_mib, mem_pct, temp_label, uptime) =
            if let Some(sys) = &self.system {
                let cores = if cpu_measured {
                    format!("{} cores", sys.cpu_per_core_percent.len())
                } else {
                    "Not measured".to_string()
                };
                let used = sys.mem_used_bytes as f64 / (1024.0 * 1024.0);
                let total = sys.mem_total_bytes as f64 / (1024.0 * 1024.0);
                let pct = if total > 0.0 {
                    (used / total) * 100.0
                } else {
                    0.0
                };
                let temp = sys
                    .temp_celsius
                    .map(|t| format!("{t:.1} C"))
                    .unwrap_or_else(|| "n/a".to_string());
                (
                    sys.cpu_total_percent,
                    cores,
                    used,
                    total,
                    pct,
                    temp,
                    format_uptime(sys.uptime_secs),
                )
            } else {
                (
                    0.0,
                    "Not measured".to_string(),
                    0.0,
                    0.0,
                    0.0,
                    "n/a".to_string(),
                    "0s".to_string(),
                )
            };

        let (cpu_text, cpu_color) = if cpu_measured {
            (format!("{cpu_total:5.1}%"), severity_color(cpu_total))
        } else {
            ("n/a".to_string(), COLOR_MUTED)
        };

        let summary_lines = vec![
            Line::from(vec![
                Span::styled(
                    format!("{} processes", self.rows.len()),
                    Style::default().fg(COLOR_TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::raw(" | "),
                Span::styled(priv_label, Style::default().fg(COLOR_MUTED)),
                Span::raw(" | "),
                Span::styled(
                    format!("Sort: {}", self.sort_column.label()),
                    Style::default().fg(COLOR_ACCENT),
                ),
                Span::raw(" | "),
                Span::styled(
                    format!("Up {uptime} | Temp {temp_label}"),
                    Style::default().fg(COLOR_MUTED),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    format!("CPU {cpu_text} ({cores_label})"),
                    Style::default().fg(cpu_color),
                ),
                Span::raw("  |  "),
                Span::styled(
                    format!("MEM {mem_used_mib:.0}/{mem_total_mib:.0} MiB ({mem_pct:.1}%)"),
                    Style::default().fg(COLOR_OK),
                ),
            ]),
        ];
        frame.render_widget(Paragraph::new(summary_lines), split[0]);

        let sparkline = Sparkline::default()
            .data(&self.cpu_history)
            .max(100)
            .style(Style::default().fg(COLOR_ACCENT).bg(COLOR_SURFACE));
        frame.render_widget(sparkline, split[1]);
    }

    fn render_table(&self, frame: &mut Frame<'_>, area: Rect) {
        let header = Row::new([
            Cell::from(Line::from("PID").alignment(Alignment::Right)),
            Cell::from("NAME"),
            Cell::from("ST"),
            Cell::from(Line::from("CPU%").alignment(Alignment::Right)),
            Cell::from(Line::from("MEM").alignment(Alignment::Right)),
            Cell::from(Line::from("DISK/s").alignment(Alignment::Right)),
            Cell::from(Line::from("NET/s").alignment(Alignment::Right)),
            Cell::from("GROUP"),
        ])
        .style(
            Style::default()
                .fg(COLOR_MUTED)
                .bg(COLOR_SURFACE)
                .add_modifier(Modifier::BOLD),
        );

        let net_measured = self.capabilities.is_some_and(|c| c.has_per_pid_network);
        let table_rows = self.rows.iter().map(|row| {
            let mem_mib = row.rss_bytes as f64 / (1024.0 * 1024.0);
            let reading = |measured: bool, text: String| {
                if measured {
                    text
                } else {
                    "n/a".to_string()
                }
            };
            let cpu_text = reading(row.measured, format!("{:.1}%", row.cpu_usage_percent));
            let cpu_color = if row.measured {
                severity_color(row.cpu_usage_percent)
            } else {
                COLOR_MUTED
            };
            let mem_text = reading(row.measured, format!("{mem_mib:.0} MiB"));
            let disk_text = reading(row.measured, format_rate(row.disk_bps));
            let net_text = reading(net_measured, format_rate(row.net_bps));

            Row::new([
                Cell::from(Line::from(format!("{:>7}", row.pid)).alignment(Alignment::Right)),
                Cell::from(row.name.as_str()),
                Cell::from(row.state_char.to_string()),
                Cell::from(
                    Line::from(format!("{cpu_text:>6}"))
                        .alignment(Alignment::Right)
                        .style(Style::default().fg(cpu_color)),
                ),
                Cell::from(Line::from(format!("{mem_text:>10}")).alignment(Alignment::Right)),
                Cell::from(Line::from(format!("{disk_text:>10}")).alignment(Alignment::Right)),
                Cell::from(Line::from(format!("{net_text:>10}")).alignment(Alignment::Right)),
                Cell::from(row.group_or_container.as_str()),
            ])
            .style(Style::default().fg(COLOR_TEXT).bg(COLOR_BG))
        });

        let table = Table::new(
            table_rows,
            [
                Constraint::Length(8),
                Constraint::Min(22),
                Constraint::Length(3),
                Constraint::Length(7),
                Constraint::Length(11),
                Constraint::Length(11),
                Constraint::Length(11),
                Constraint::Length(18),
            ],
        )
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(COLOR_BORDER))
                .style(Style::default().bg(COLOR_BG)),
        )
        .row_highlight_style(
            Style::default()
                .bg(Color::Rgb(24, 34, 53))
                .fg(COLOR_ACCENT)
                .add_modifier(Modifier::BOLD),
        );

        let mut state = TableState::default().with_selected(if self.rows.is_empty() {
            None
        } else {
            Some(self.selected_index)
        });
        frame.render_stateful_widget(table, area, &mut state);
    }

    fn render_footer(&self, frame: &mut Frame<'_>, area: Rect) {
        let (text, color) = if let Some(ProcessKey { pid, .. }) = self.pending_kill {
            (
                format!(
                    "Confirm ForceKill PID {pid}? Press [y / Enter] to Kill, [n / Esc] to Cancel"
                ),
                COLOR_CRIT,
            )
        } else if let Some(msg) = &self.status_message {
            (
                format!("{msg}  |  j/k: nav | s: sort | f: freeze | t: thaw | K: kill | q: quit"),
                COLOR_ACCENT,
            )
        } else {
            (
                "j/k/Arrows: nav | s: sort | f: freeze | t: thaw | K: kill | q: quit".to_string(),
                COLOR_MUTED,
            )
        };

        let bar = Paragraph::new(Line::from(Span::styled(text, Style::default().fg(color)))).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(COLOR_BORDER))
                .style(Style::default().bg(COLOR_SURFACE)),
        );
        frame.render_widget(bar, area);
    }
}

fn push_ring(history: &mut Vec<u64>, value: u64) {
    if history.len() >= HISTORY_CAPACITY {
        history.remove(0);
    }
    history.push(value);
}

fn compare_rows(a: &TuiRow, b: &TuiRow, col: SortColumn) -> Ordering {
    let measured_first = b.measured.cmp(&a.measured);
    let primary = match col {
        SortColumn::Cpu => {
            measured_first.then_with(|| b.cpu_usage_percent.total_cmp(&a.cpu_usage_percent))
        }
        SortColumn::Mem => measured_first.then_with(|| b.rss_bytes.cmp(&a.rss_bytes)),
        SortColumn::Disk => measured_first.then_with(|| b.disk_bps.cmp(&a.disk_bps)),
        SortColumn::Net => b.net_bps.cmp(&a.net_bps),
        SortColumn::Pid => a.pid.cmp(&b.pid),
        SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    };
    primary.then_with(|| a.pid.cmp(&b.pid))
}

fn severity_color(cpu_percent: f32) -> Color {
    if cpu_percent >= 80.0 {
        COLOR_CRIT
    } else if cpu_percent >= 50.0 {
        COLOR_WARN
    } else {
        COLOR_OK
    }
}

fn privilege_label(mode: PrivilegeMode) -> &'static str {
    match mode {
        PrivilegeMode::StandardUser => "Standard",
        PrivilegeMode::ElevatedAdminOrRoot => "Elevated",
        PrivilegeMode::AndroidSandboxed => "Android Sandboxed",
        PrivilegeMode::AndroidShizukuOrAdb => "Android Shizuku/ADB",
    }
}

fn format_rate(bps: u64) -> String {
    if bps >= 1024 * 1024 {
        format!("{:.1}M/s", bps as f64 / (1024.0 * 1024.0))
    } else if bps >= 1024 {
        format!("{:.1}K/s", bps as f64 / 1024.0)
    } else {
        format!("{bps}B/s")
    }
}

fn format_uptime(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h{m:02}m")
    } else {
        format!("{m}m{s:02}s")
    }
}
