//! `mock-telemetry`: a deterministic 800-process `PlatformProbe`.
//!
//! Every value derives from the tick number and the slot index (no RNG, no
//! clock), so two mocks produce byte-identical frames. Names start `mock-` and
//! groups `mock/`, so mock data cannot be mistaken for a real machine.
//! Behaviour is specified in Implementation_phase0.md §3.4.3.

use std::cell::RefCell;
use std::f64::consts::TAU;

use anyhow::{bail, Context, Result};

use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, SocketInfo, SocketProtocol,
    StaticProcessInfo, SystemMetrics, TcpState, TelemetryCapabilities, ThreadInfo,
};
use crate::platform::{PlatformProbe, ProcessAction, ProcessReplaced};

const SLOT_COUNT: usize = 800;
const PID_BASE: Pid = 1000;
const PID_STRIDE: Pid = 4;
const CORES: usize = 8;
const MEM_TOTAL_BYTES: u64 = 16 << 30;
const MEM_BASELINE_BYTES: u64 = 2 << 30;
const SWAP_TOTAL_BYTES: u64 = 4 << 30;
const MIB: f64 = (1 << 20) as f64;

/// One slot exits and is respawned with the same PID every this many ticks.
const CHURN_EVERY_TICKS: u64 = 20;
/// One slot spikes to `SPIKE_CPU_PERCENT` for `SPIKE_TICKS` every this many ticks.
const SPIKE_EVERY_TICKS: u64 = 40;
const SPIKE_TICKS: u64 = 6;
const SPIKE_CPU_PERCENT: f32 = 95.0;
/// A killed slot comes back, with a new key, this many ticks later.
const RESPAWN_AFTER_KILL_TICKS: u64 = 10;
/// Every tenth slot is another user's process, and the OS withholds its
/// readings, as macOS does.
const WITHHELD_EVERY: usize = 10;

const ROLES: [&str; 12] = [
    "browser",
    "compositor",
    "indexer",
    "database",
    "webserver",
    "shell",
    "compiler",
    "audio",
    "sync",
    "updater",
    "agent",
    "worker",
];
const USERS: [&str; 3] = ["mock-root", "mock-service", "mock-user"];
const GROUPS: [Option<&str>; 4] = [
    Some("mock/docker/web"),
    Some("mock/systemd/db.service"),
    Some("mock/package/org.sysmon.mock"),
    None,
];

#[derive(Debug, Clone, Copy)]
struct Slot {
    start_time_ticks: u64,
    alive: bool,
    suspended: bool,
    respawn_at_tick: u64,
}

pub(crate) struct MockProbe {
    tick: u64,
    // `execute_action` takes `&self`; the probe is only ever used from the
    // collector thread, so a RefCell is enough.
    slots: RefCell<Vec<Slot>>,
}

impl MockProbe {
    pub(crate) fn new() -> Self {
        let slots = (0..SLOT_COUNT)
            .map(|slot| Slot {
                start_time_ticks: (slot as u64 + 1) * 7,
                alive: true,
                suspended: false,
                respawn_at_tick: 0,
            })
            .collect();
        Self {
            tick: 0,
            slots: RefCell::new(slots),
        }
    }

    fn slot_index(pid: Pid) -> Option<usize> {
        let offset = pid.checked_sub(PID_BASE)?;
        let index = (offset / PID_STRIDE) as usize;
        (offset % PID_STRIDE == 0 && index < SLOT_COUNT).then_some(index)
    }

    fn pid(slot: usize) -> Pid {
        PID_BASE + PID_STRIDE * slot as Pid
    }

    /// Exits, then immediately respawns, one rotating slot with the same PID.
    fn churn(&self) {
        let mut slots = self.slots.borrow_mut();
        if self.tick.is_multiple_of(CHURN_EVERY_TICKS) {
            let index = ((self.tick / CHURN_EVERY_TICKS) * 37) as usize % SLOT_COUNT;
            if slots[index].alive {
                respawn(&mut slots[index], self.tick, index);
            }
        }
        for (index, slot) in slots.iter_mut().enumerate() {
            if !slot.alive && slot.respawn_at_tick <= self.tick {
                respawn(slot, self.tick, index);
            }
        }
    }

    fn spiking_slot(&self) -> Option<usize> {
        (self.tick % SPIKE_EVERY_TICKS < SPIKE_TICKS)
            .then(|| (((self.tick / SPIKE_EVERY_TICKS) * 101 + 3) % SLOT_COUNT as u64) as usize)
            // A spike nobody can see is no use.
            .map(|slot| if is_withheld(slot) { slot - 1 } else { slot })
    }

    fn delta(&self, index: usize, slot: &Slot, spiking: Option<usize>) -> ProcessDelta {
        let t = self.tick as f64;
        let s = index as f64;
        let wave = |period: f64, phase: f64| 0.5 + 0.5 * (TAU * t / period + phase).sin();

        let base = 0.05 + (index % 17) as f64 * 0.02;
        let amplitude = 0.2 + (index % 11) as f64 * 0.15;
        let period = 40.0 + ((index * 13) % 121) as f64;
        let cpu = if slot.suspended {
            0.0
        } else if spiking == Some(index) {
            SPIKE_CPU_PERCENT
        } else {
            (base + amplitude * wave(period, s * 0.37)) as f32
        };

        let rss_bytes =
            ((4.0 + (index % 32) as f64 * 0.5) * MIB * (0.9 + 0.2 * wave(50.0, s))) as u64;
        let io = |every: usize, peak_mib: f64, period: f64| {
            if index.is_multiple_of(every) && !slot.suspended {
                (peak_mib * MIB * wave(period, s * 0.11)) as u64
            } else {
                0
            }
        };

        let key = ProcessKey {
            pid: Self::pid(index),
            start_time_ticks: slot.start_time_ticks,
        };
        let (net_rx_bps, net_tx_bps) = (io(7, 4.0, 25.0), io(7, 0.5, 35.0));
        if is_withheld(index) {
            return ProcessDelta {
                net_rx_bps,
                net_tx_bps,
                ..ProcessDelta::withheld(key)
            };
        }

        ProcessDelta {
            key,
            cpu_usage_percent: cpu,
            rss_bytes,
            virtual_bytes: rss_bytes * 4,
            disk_read_bps: io(5, 2.0, 30.0),
            disk_write_bps: io(5, 1.0, 45.0),
            net_rx_bps,
            net_tx_bps,
            thread_count: 1 + (index % 48) as u32,
            state_code: if slot.suspended {
                b'T'
            } else if cpu > 5.0 {
                b'R'
            } else {
                b'S'
            },
        }
    }

    fn fill_system(&self, system: &mut SystemMetrics, deltas: &[ProcessDelta]) {
        let t = self.tick as f64;
        let cpu_sum: f32 = deltas.iter().map(|d| d.cpu_usage_percent).sum();
        let cpu_total = (cpu_sum / CORES as f32).min(100.0);
        let rss_sum: u64 = deltas.iter().map(|d| d.rss_bytes).sum();
        let mem_used = (MEM_BASELINE_BYTES + rss_sum).min(MEM_TOTAL_BYTES);

        system.uptime_secs = 86_400 + self.tick / 2;
        system.cpu_total_percent = cpu_total;
        system.cpu_per_core_percent.resize(CORES, 0.0);
        for (core, value) in system.cpu_per_core_percent.iter_mut().enumerate() {
            let skew = 1.0 + 0.25 * (t / 15.0 + core as f64).sin();
            *value = (cpu_total as f64 * skew).clamp(0.0, 100.0) as f32;
        }
        system.mem_total_bytes = MEM_TOTAL_BYTES;
        system.mem_used_bytes = mem_used;
        system.mem_available_bytes = MEM_TOTAL_BYTES - mem_used;
        system.swap_total_bytes = SWAP_TOTAL_BYTES;
        system.swap_used_bytes = ((256.0 * MIB) * (1.0 + (t / 80.0).sin())) as u64;
        system.temp_celsius = Some((45.0 + 10.0 * (t / 60.0).sin()) as f32);
    }
}

fn is_withheld(index: usize) -> bool {
    index % WITHHELD_EVERY == WITHHELD_EVERY - 1
}

/// What the OS answers about a withheld process, however it is asked.
fn check_access(index: usize) -> Result<()> {
    if is_withheld(index) {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            .context("mock process of another user");
    }
    Ok(())
}

fn respawn(slot: &mut Slot, tick: u64, index: usize) {
    slot.start_time_ticks = tick * 1_000 + index as u64;
    slot.alive = true;
    slot.suspended = false;
}

/// A listener, a connection to a documentation address (RFC 5737), and for
/// every third slot a UDP socket.
fn mock_sockets(index: usize) -> Vec<SocketInfo> {
    let listen_port = 20_000 + index;
    let mut sockets = vec![
        SocketInfo {
            protocol: SocketProtocol::Tcp,
            local_addr: format!("127.0.0.1:{listen_port}"),
            remote_addr: None,
            state: Some(TcpState::Listen),
        },
        SocketInfo {
            protocol: SocketProtocol::Tcp,
            local_addr: format!("192.0.2.1:{}", 40_000 + index),
            remote_addr: Some(format!("198.51.100.{}:443", 1 + index % 254)),
            state: Some(TcpState::Established),
        },
    ];
    if index.is_multiple_of(3) {
        sockets.push(SocketInfo {
            protocol: SocketProtocol::Udp6,
            local_addr: format!("[::]:{listen_port}"),
            remote_addr: None,
            state: None,
        });
    }
    sockets
}

impl PlatformProbe for MockProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        TelemetryCapabilities {
            can_read_all_processes: true,
            has_per_pid_network: true,
            has_socket_table: true,
            can_suspend_resume: true,
            has_system_cpu: true,
            privilege_mode: PrivilegeMode::StandardUser,
        }
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        self.tick += 1;
        self.churn();
        let spiking = self.spiking_slot();

        process_deltas.clear();
        let slots = self.slots.borrow();
        for (index, slot) in slots.iter().enumerate().filter(|(_, slot)| slot.alive) {
            process_deltas.push(self.delta(index, slot, spiking));
        }
        drop(slots);
        self.fill_system(system_out, process_deltas);
        Ok(())
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        let Some(index) = Self::slot_index(key.pid) else {
            bail!("mock has no process with pid {}", key.pid);
        };
        let slot = self.slots.borrow()[index];
        if !slot.alive || slot.start_time_ticks != key.start_time_ticks {
            bail!("mock process {key:?} has exited");
        }

        let role = ROLES[index % ROLES.len()];
        let exe_path = format!("/mock/bin/{role}");
        Ok(StaticProcessInfo {
            key,
            parent_pid: if index == 0 { 0 } else { PID_BASE },
            name: format!("mock-{role}-{index:03}"),
            cmdline: format!("{exe_path} --mock-slot {index}"),
            exe_path,
            user: USERS[index % USERS.len()].to_owned(),
            group_or_container: GROUPS[index % GROUPS.len()].map(str::to_owned),
        })
    }

    fn fetch_process_details(&mut self, key: ProcessKey) -> Result<ProcessDetails> {
        let slots = self.slots.borrow();
        let Some((index, slot)) = Self::slot_index(key.pid)
            .map(|index| (index, slots[index]))
            .filter(|(_, slot)| slot.alive && slot.start_time_ticks == key.start_time_ticks)
        else {
            bail!("mock process {key:?} has exited");
        };
        check_access(index)?;
        let delta = self.delta(index, &slot, self.spiking_slot());
        Ok(ProcessDetails {
            sockets: Some(mock_sockets(index)),
            threads: (0..delta.thread_count)
                .map(|thread| ThreadInfo {
                    tid: key.pid * 100 + thread,
                    state_code: if thread == 0 { delta.state_code } else { b'S' },
                    cpu_time_ms: u64::from(delta.thread_count - thread) * 1_250,
                })
                .collect(),
        })
    }

    fn execute_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()> {
        let mut slots = self.slots.borrow_mut();
        let Some((index, slot)) = Self::slot_index(key.pid)
            .map(|index| (index, &mut slots[index]))
            .filter(|(_, slot)| slot.alive)
        else {
            bail!("mock has no running process with pid {}", key.pid);
        };
        if slot.start_time_ticks != key.start_time_ticks {
            return Err(ProcessReplaced { pid: key.pid }.into());
        }
        check_access(index)?;
        match action {
            ProcessAction::Suspend => slot.suspended = true,
            ProcessAction::Resume => slot.suspended = false,
            ProcessAction::Terminate | ProcessAction::ForceKill => {
                slot.alive = false;
                slot.respawn_at_tick = self.tick + RESPAWN_AFTER_KILL_TICKS;
            }
            ProcessAction::SetPriority(_) => {}
        }
        Ok(())
    }
}
