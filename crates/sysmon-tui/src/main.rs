//! Placeholder for the ratatui terminal dashboard (Phase 1, task B5).

fn main() {
    let action = sysmon_core::ProcessAction::Suspend;
    println!(
        "sysmon-tui {}: the terminal dashboard lands in Phase 1, task B5 ({action:?} and friends wired then)",
        env!("CARGO_PKG_VERSION")
    );
}
