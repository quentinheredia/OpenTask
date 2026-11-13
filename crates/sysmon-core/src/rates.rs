//! Raw counters to rates, shared by every probe.
//!
//! `ProcessDelta` carries rates (`cpu_usage_percent`, `*_bps`) and the locked
//! model has no field for raw counters, so each probe keeps a `RateTracker`
//! and converts its counters itself (Implementation_phase1.md §2.1).
//!
//! Allocation: the map is reserved up front and `end_sample` evicts with
//! `retain`, so a steady process count allocates nothing per sample.

use rustc_hash::FxHashMap;

use crate::model::ProcessKey;

/// Cumulative counters as the OS reports them. All monotonic for a living process.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawCounters {
    /// User + kernel CPU time, in nanoseconds.
    pub cpu_time_ns: u64,
    pub disk_read_bytes: u64,
    pub disk_write_bytes: u64,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
}

/// Rates over the interval since this process's previous sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rates {
    /// Percent of one core: a process saturating two cores reads 200.
    pub cpu_percent: f32,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
}

#[derive(Debug, Clone, Copy)]
struct Previous {
    counters: RawCounters,
    sampled_at_ns: u64,
    generation: u32,
}

/// Remembers each process's previous counters and turns new ones into rates.
///
/// Per sample: `begin_sample(now)`, `update` once per live process, then
/// `end_sample()` to forget processes that were not updated.
#[derive(Debug, Default)]
pub struct RateTracker {
    previous: FxHashMap<ProcessKey, Previous>,
    now_ns: u64,
    generation: u32,
}

impl RateTracker {
    pub fn with_capacity(processes: usize) -> Self {
        let mut previous = FxHashMap::default();
        previous.reserve(processes);
        Self {
            previous,
            now_ns: 0,
            generation: 0,
        }
    }

    /// Starts a sample taken at `now_ns`, a monotonic clock in nanoseconds.
    pub fn begin_sample(&mut self, now_ns: u64) {
        self.now_ns = now_ns;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Records `counters` for `key` and returns its rates since its last sample.
    /// A process seen for the first time has no interval yet: every rate is 0.
    pub fn update(&mut self, key: ProcessKey, counters: RawCounters) -> Rates {
        let current = Previous {
            counters,
            sampled_at_ns: self.now_ns,
            generation: self.generation,
        };
        match self.previous.insert(key, current) {
            Some(prev) => rates_between(&prev, &current),
            None => Rates::default(),
        }
    }

    /// Forgets every process not updated since `begin_sample`.
    pub fn end_sample(&mut self) {
        let generation = self.generation;
        self.previous
            .retain(|_, prev| prev.generation == generation);
    }

    /// Processes currently remembered.
    pub fn len(&self) -> usize {
        self.previous.len()
    }

    pub fn is_empty(&self) -> bool {
        self.previous.is_empty()
    }
}

fn rates_between(prev: &Previous, current: &Previous) -> Rates {
    let elapsed_ns = current.sampled_at_ns.saturating_sub(prev.sampled_at_ns);
    if elapsed_ns == 0 {
        return Rates::default();
    }
    let (old, new) = (&prev.counters, &current.counters);
    let per_second = |old: u64, new: u64| -> u64 {
        // A counter that went backwards was reset; it has no rate this interval.
        let delta = new.saturating_sub(old) as u128;
        (delta * 1_000_000_000 / elapsed_ns as u128) as u64
    };
    Rates {
        cpu_percent: (new.cpu_time_ns.saturating_sub(old.cpu_time_ns) as f64 * 100.0
            / elapsed_ns as f64) as f32,
        disk_read_bps: per_second(old.disk_read_bytes, new.disk_read_bytes),
        disk_write_bps: per_second(old.disk_write_bytes, new.disk_write_bytes),
        net_rx_bps: per_second(old.net_rx_bytes, new.net_rx_bytes),
        net_tx_bps: per_second(old.net_tx_bytes, new.net_tx_bytes),
    }
}
