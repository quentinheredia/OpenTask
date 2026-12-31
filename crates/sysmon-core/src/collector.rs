//! The collector: one thread that polls a probe every tick, fetches static
//! process info once per `ProcessKey`, and broadcasts `SystemSnapshot` frames.
//!
//! Public API is part of the locked contract (Implementation_phase0.md §3.4.1).

use std::mem;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use rustc_hash::{FxHashMap, FxHashSet};
use tokio::sync::{broadcast, oneshot};

use crate::model::{
    MetricRingBuffer, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    SystemSnapshot, TelemetryCapabilities,
};
use crate::platform::{PlatformProbe, ProcessAction};

/// Samples kept per time series: 60 seconds at the default 500 ms tick.
pub const HISTORY_LEN: usize = 120;

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
const MIB: f64 = (1u64 << 20) as f64;

#[derive(Debug, Clone)]
pub struct CollectorConfig {
    /// Time between frames. The default, 500 ms, makes `HISTORY_LEN` samples 60 s.
    pub tick_interval: Duration,
    /// Frames buffered per subscriber before a slow one starts missing frames.
    pub channel_capacity: usize,
}

impl Default for CollectorConfig {
    fn default() -> Self {
        Self {
            tick_interval: Duration::from_millis(500),
            channel_capacity: 16,
        }
    }
}

/// Processes in `CollectorHistory::top_processes`.
pub const TOP_PROCESSES: usize = 8;

/// Time series for the 60-second scrubber, oldest first via
/// `MetricRingBuffer::iter_chronological`.
#[derive(Debug, Clone, Default)]
pub struct CollectorHistory {
    /// Holds no samples for ticks where the probe could not measure system CPU.
    pub cpu_total_percent: MetricRingBuffer<HISTORY_LEN>,
    pub mem_used_percent: MetricRingBuffer<HISTORY_LEN>,
    /// The `TOP_PROCESSES` processes with the highest CPU in the latest
    /// frame, busiest first (ties: lower PID first).
    pub top_processes: Vec<ProcessHistory>,
}

/// One process's time series. A ring starts when the process is first seen.
#[derive(Debug, Clone)]
pub struct ProcessHistory {
    pub key: ProcessKey,
    pub cpu_percent: MetricRingBuffer<HISTORY_LEN>,
    pub rss_mib: MetricRingBuffer<HISTORY_LEN>,
}

impl ProcessHistory {
    fn new(key: ProcessKey) -> Self {
        Self {
            key,
            cpu_percent: MetricRingBuffer::default(),
            rss_mib: MetricRingBuffer::default(),
        }
    }
}

type StaticCatalog = FxHashMap<ProcessKey, Arc<StaticProcessInfo>>;

#[derive(Default)]
struct Histories {
    cpu_total_percent: MetricRingBuffer<HISTORY_LEN>,
    mem_used_percent: MetricRingBuffer<HISTORY_LEN>,
    processes: FxHashMap<ProcessKey, ProcessHistory>,
}

#[derive(Default)]
struct Shared {
    catalog: Mutex<StaticCatalog>,
    histories: Mutex<Histories>,
}

/// Work for the collector thread, which owns the probe.
enum Request {
    Action {
        key: ProcessKey,
        action: ProcessAction,
        reply: oneshot::Sender<Result<()>>,
    },
    Details {
        key: ProcessKey,
        reply: oneshot::Sender<Result<ProcessDetails>>,
    },
    Capabilities {
        reply: oneshot::Sender<Result<TelemetryCapabilities>>,
    },
    Shutdown {
        reply: mpsc::Sender<()>,
    },
}

/// Cheap to clone. The collector thread stops once every handle is dropped.
#[derive(Clone)]
pub struct CollectorHandle {
    frames: broadcast::Sender<Arc<SystemSnapshot>>,
    requests: mpsc::Sender<Request>,
    shared: Arc<Shared>,
}

impl CollectorHandle {
    /// A receiver for every frame produced from now on. Call this before
    /// `static_catalog`, so no process falls between the two.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<SystemSnapshot>> {
        self.frames.subscribe()
    }

    /// Static info for every process the collector currently knows about.
    pub fn static_catalog(&self) -> Vec<Arc<StaticProcessInfo>> {
        lock(&self.shared.catalog).values().cloned().collect()
    }

    pub fn history(&self) -> CollectorHistory {
        let histories = lock(&self.shared.histories);
        let mut busiest: Vec<&ProcessHistory> = histories.processes.values().collect();
        busiest.sort_unstable_by(|a, b| {
            b.cpu_percent
                .latest()
                .total_cmp(&a.cpu_percent.latest())
                .then(a.key.pid.cmp(&b.key.pid))
        });
        CollectorHistory {
            cpu_total_percent: histories.cpu_total_percent.clone(),
            mem_used_percent: histories.mem_used_percent.clone(),
            top_processes: busiest.into_iter().take(TOP_PROCESSES).cloned().collect(),
        }
    }

    /// The time series of one live process, or `None` once it has exited or
    /// while its readings are withheld.
    pub fn process_history(&self, key: ProcessKey) -> Option<ProcessHistory> {
        lock(&self.shared.histories).processes.get(&key).cloned()
    }

    /// Runs `action` on the process `key` names, on the collector thread, and
    /// resolves with the probe's result.
    pub async fn dispatch_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()> {
        self.request(|reply| Request::Action { key, action, reply })?
            .await
            .map_err(|_| collector_stopped())?
    }

    /// `dispatch_action` for callers outside an async runtime. Panics if
    /// called from inside one (tokio's `blocking_recv` rule).
    pub fn blocking_dispatch_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()> {
        self.request(|reply| Request::Action { key, action, reply })?
            .blocking_recv()
            .map_err(|_| collector_stopped())?
    }

    /// Open sockets and threads of one process, read now. An error if that
    /// process instance has exited.
    pub async fn fetch_process_details(&self, key: ProcessKey) -> Result<ProcessDetails> {
        self.request(|reply| Request::Details { key, reply })?
            .await
            .map_err(|_| collector_stopped())?
    }

    /// `fetch_process_details` for callers outside an async runtime. Panics
    /// if called from inside one, as `blocking_dispatch_action` does.
    pub fn blocking_fetch_process_details(&self, key: ProcessKey) -> Result<ProcessDetails> {
        self.request(|reply| Request::Details { key, reply })?
            .blocking_recv()
            .map_err(|_| collector_stopped())?
    }

    /// What the collector's probe can do. Every frame carries it too.
    pub async fn capabilities(&self) -> Result<TelemetryCapabilities> {
        self.request(|reply| Request::Capabilities { reply })?
            .await
            .map_err(|_| collector_stopped())?
    }

    /// `capabilities` for callers outside an async runtime. Panics if called
    /// from inside one, as `blocking_dispatch_action` does.
    pub fn blocking_capabilities(&self) -> Result<TelemetryCapabilities> {
        self.request(|reply| Request::Capabilities { reply })?
            .blocking_recv()
            .map_err(|_| collector_stopped())?
    }

    /// Stops the collector and waits, for a moment at most, until its probe
    /// has let go of what it holds. Call this before the program exits: a
    /// Windows trace session outlives the process that started it.
    pub fn shutdown(&self) {
        let (reply, stopped) = mpsc::channel();
        if self.requests.send(Request::Shutdown { reply }).is_ok() {
            let _ = stopped.recv_timeout(SHUTDOWN_TIMEOUT);
        }
    }

    fn request<T>(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<T>>) -> Request,
    ) -> Result<oneshot::Receiver<Result<T>>> {
        let (reply, response) = oneshot::channel();
        self.requests
            .send(build(reply))
            .map_err(|_| collector_stopped())?;
        Ok(response)
    }
}

fn collector_stopped() -> anyhow::Error {
    anyhow!("the collector thread has stopped")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Starts the collector thread. With the `mock-telemetry` feature it streams
/// the synthetic 800-process mock; otherwise it uses the host's native probe.
pub fn spawn_collector(config: CollectorConfig) -> CollectorHandle {
    let (frames, _) = broadcast::channel(config.channel_capacity.max(1));
    let (requests, request_rx) = mpsc::channel();
    let shared = Arc::new(Shared::default());

    let handle = CollectorHandle {
        frames: frames.clone(),
        requests,
        shared: Arc::clone(&shared),
    };
    thread::Builder::new()
        .name("sysmon-collector".into())
        .spawn(move || match create_probe() {
            Ok(probe) => {
                Collector::new(probe, frames, shared).run(config.tick_interval, request_rx)
            }
            Err(err) => tracing::error!("no telemetry probe could be created: {err:#}"),
        })
        .expect("the OS can spawn the collector thread");
    handle
}

#[cfg(feature = "mock-telemetry")]
fn create_probe() -> Result<Box<dyn PlatformProbe>> {
    Ok(Box::new(crate::mock::MockProbe::new()))
}

#[cfg(not(feature = "mock-telemetry"))]
fn create_probe() -> Result<Box<dyn PlatformProbe>> {
    Ok(Box::new(crate::platform::create_native_probe()?))
}

struct Collector {
    probe: Box<dyn PlatformProbe>,
    frames: broadcast::Sender<Arc<SystemSnapshot>>,
    shared: Arc<Shared>,
    system: SystemMetrics,
    deltas: Vec<ProcessDelta>,
    live: FxHashSet<ProcessKey>,
    previously_live: FxHashSet<ProcessKey>,
}

impl Collector {
    fn new(
        probe: Box<dyn PlatformProbe>,
        frames: broadcast::Sender<Arc<SystemSnapshot>>,
        shared: Arc<Shared>,
    ) -> Self {
        Self {
            probe,
            frames,
            shared,
            system: SystemMetrics::default(),
            deltas: Vec::new(),
            live: FxHashSet::default(),
            previously_live: FxHashSet::default(),
        }
    }

    /// Ticks every `interval`, serving requests as they arrive in between.
    fn run(mut self, interval: Duration, requests: mpsc::Receiver<Request>) {
        let mut next_tick = Instant::now() + interval;
        loop {
            let wait = next_tick.saturating_duration_since(Instant::now());
            match requests.recv_timeout(wait) {
                Ok(Request::Action { key, action, reply }) => {
                    let _ = reply.send(self.probe.execute_action(key, action));
                }
                Ok(Request::Details { key, reply }) => {
                    let _ = reply.send(self.probe.fetch_process_details(key));
                }
                Ok(Request::Capabilities { reply }) => {
                    let _ = reply.send(Ok(self.probe.capabilities()));
                }
                Ok(Request::Shutdown { reply }) => {
                    drop(self);
                    let _ = reply.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {
                    match self.tick() {
                        // No subscribers is not an error: frames are simply dropped.
                        Ok(frame) => drop(self.frames.send(Arc::new(frame))),
                        Err(err) => tracing::warn!("telemetry tick skipped: {err:#}"),
                    }
                    next_tick += interval;
                    let now = Instant::now();
                    if next_tick < now {
                        next_tick = now + interval;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn tick(&mut self) -> Result<SystemSnapshot> {
        self.deltas.clear();
        self.probe
            .poll_fast_metrics(&mut self.system, &mut self.deltas)?;

        let mut new_static_procs = Vec::new();
        let mut catalog = lock(&self.shared.catalog);
        self.live.clear();
        for delta in &self.deltas {
            self.live.insert(delta.key);
            if catalog.contains_key(&delta.key) {
                continue;
            }
            match self.probe.fetch_static_process_info(delta.key) {
                Ok(info) => {
                    let info = Arc::new(info);
                    catalog.insert(delta.key, Arc::clone(&info));
                    new_static_procs.push(info);
                }
                // Usually a process that exited between the two calls; retried next tick.
                Err(err) => tracing::debug!("static info for pid {}: {err:#}", delta.key.pid),
            }
        }

        let mut dead_keys: Vec<ProcessKey> = self
            .previously_live
            .difference(&self.live)
            .copied()
            .collect();
        dead_keys.sort_unstable_by_key(|key| (key.pid, key.start_time_ticks));
        for key in &dead_keys {
            catalog.remove(key);
        }
        drop(catalog);
        mem::swap(&mut self.live, &mut self.previously_live);

        let capabilities = self.probe.capabilities();
        self.record_history(capabilities.has_system_cpu, &dead_keys);

        Ok(SystemSnapshot {
            capabilities,
            system: self.system.clone(),
            processes: self.deltas.clone(),
            new_static_procs,
            dead_keys,
        })
    }

    fn record_history(&self, has_system_cpu: bool, dead_keys: &[ProcessKey]) {
        let mem_used_percent = if self.system.mem_total_bytes == 0 {
            0.0
        } else {
            (self.system.mem_used_bytes as f64 / self.system.mem_total_bytes as f64 * 100.0) as f32
        };
        let mut histories = lock(&self.shared.histories);
        if has_system_cpu {
            histories
                .cpu_total_percent
                .push(self.system.cpu_total_percent);
        }
        histories.mem_used_percent.push(mem_used_percent);

        for key in dead_keys {
            histories.processes.remove(key);
        }
        for delta in &self.deltas {
            if !delta.is_measured() {
                histories.processes.remove(&delta.key);
                continue;
            }
            let process = histories
                .processes
                .entry(delta.key)
                .or_insert_with(|| ProcessHistory::new(delta.key));
            process.cpu_percent.push(delta.cpu_usage_percent);
            process.rss_mib.push((delta.rss_bytes as f64 / MIB) as f32);
        }
    }
}
