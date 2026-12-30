//! Binary entry point for the headless `sysmon-tui` terminal dashboard.

use std::io::{self, IsTerminal};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::{CrosstermBackend, TestBackend};
use ratatui::Terminal;
use sysmon_core::{spawn_collector, CollectorConfig, CollectorHandle};
use sysmon_tui::DashboardApp;
use tokio::sync::broadcast::error::TryRecvError;

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode().context("enable terminal raw mode")?;
        if let Err(err) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(err).context("enter alternate terminal screen");
        }
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

fn parse_ticks_arg() -> Result<Option<usize>> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--ticks" {
            let value = args
                .next()
                .context("--ticks requires a positive integer argument")?;
            let count: usize = value
                .parse()
                .context("--ticks must be a positive integer")?;
            if count == 0 {
                bail!("--ticks must be at least 1");
            }
            return Ok(Some(count));
        }
    }
    Ok(None)
}

fn run_headless_smoke(collector: &CollectorHandle, ticks: usize) -> Result<()> {
    let mut app = DashboardApp::new();
    app.seed_static_catalog(collector.static_catalog());
    let mut rx = collector.subscribe();
    let mut terminal =
        Terminal::new(TestBackend::new(120, 40)).context("create offscreen buffer")?;

    let mut rendered = 0;
    while rendered < ticks {
        match rx.blocking_recv() {
            Ok(snapshot) => {
                app.ingest_snapshot(&snapshot);
                terminal
                    .draw(|frame| app.render(frame))
                    .context("render headless dashboard frame")?;
                rendered += 1;
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                bail!("telemetry collector stopped before finishing smoke ticks");
            }
        }
    }

    println!(
        "sysmon-tui: rendered {ticks} tick(s) ({} processes)",
        app.rows().len()
    );
    Ok(())
}

fn run_interactive(collector: &CollectorHandle) -> Result<()> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend).context("initialize crossterm terminal")?;

    let mut app = DashboardApp::new();
    app.seed_static_catalog(collector.static_catalog());
    let mut rx = collector.subscribe();

    while !app.should_quit() {
        loop {
            match rx.try_recv() {
                Ok(snapshot) => app.ingest_snapshot(&snapshot),
                Err(TryRecvError::Lagged(_)) => continue,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Closed) => bail!("telemetry collector stopped"),
            }
        }

        terminal
            .draw(|frame| app.render(frame))
            .context("draw interactive dashboard frame")?;

        if event::poll(Duration::from_millis(50)).context("poll terminal events")? {
            if let Event::Key(key) = event::read().context("read terminal event")? {
                if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
                    app.handle_key(key, Some(collector));
                }
            }
        }
    }

    Ok(())
}

fn main() -> Result<()> {
    let ticks = parse_ticks_arg()?;
    let collector = spawn_collector(CollectorConfig::default());

    let result = if let Some(count) = ticks {
        run_headless_smoke(&collector, count)
    } else if !io::stdout().is_terminal() {
        run_headless_smoke(&collector, 1)
    } else {
        run_interactive(&collector)
    };
    collector.shutdown();
    result
}
