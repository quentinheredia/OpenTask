//! Prints five mock frames: `cargo run -p sysmon-core --example mock_stream --features mock-telemetry`

use std::collections::HashMap;
use std::time::Duration;

use sysmon_core::{spawn_collector, CollectorConfig};

fn main() {
    let collector = spawn_collector(CollectorConfig {
        tick_interval: Duration::from_millis(250),
        ..CollectorConfig::default()
    });
    let mut frames = collector.subscribe();
    let mut names = HashMap::new();

    for _ in 0..5 {
        let frame = frames.blocking_recv().expect("collector is streaming");
        for info in &frame.new_static_procs {
            names.insert(info.key, info.name.clone());
        }
        for key in &frame.dead_keys {
            names.remove(key);
        }
        let top = frame
            .processes
            .iter()
            .max_by(|a, b| a.cpu_usage_percent.total_cmp(&b.cpu_usage_percent))
            .expect("mock always has processes");
        println!(
            "{} processes ({} new, {} exited) | CPU {:5.1}% | RAM {:5.2}/{:.0} GiB | top: {} {:.1}%",
            frame.processes.len(),
            frame.new_static_procs.len(),
            frame.dead_keys.len(),
            frame.system.cpu_total_percent,
            frame.system.mem_used_bytes as f64 / (1u64 << 30) as f64,
            frame.system.mem_total_bytes as f64 / (1u64 << 30) as f64,
            names.get(&top.key).map_or("?", String::as_str),
            top.cpu_usage_percent,
        );
    }
}
