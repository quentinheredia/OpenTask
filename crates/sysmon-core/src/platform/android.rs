//! Android probe, dual tier (system.md §4, blueprint §6.3).
//!
//! Tier 1, sandboxed: system metrics from `SandboxReader`, and the only
//! process an app can see in `/proc` under `hidepid=2`: itself. Other apps
//! come from `ActivityManager` (feat/android-activity-manager).
//! Tier 2, Shizuku/ADB: when the privileged helper answers on its abstract
//! socket, every call goes to it (`HelperClient`). If it stops answering,
//! the probe falls back to Tier 1.

use std::path::Path;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use rustix::fs::CWD;

use super::android_sandbox::{SandboxReader, HELPER_SOCKET_NAME};
use super::helper_protocol::HelperClient;
use super::procfs::{self, normalize_state, parse_pid_stat};
use super::unix_io::read_file;
use super::{PlatformProbe, ProcessAction};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};
use crate::rates::{RateTracker, RawCounters};

pub struct AndroidProbe {
    sandbox: SandboxReader,
    helper: Option<HelperClient>,
    own_pid: Pid,
    buf: Vec<u8>,
    rates: RateTracker,
    started: Instant,
    nanos_per_tick: u64,
    page_size: u64,
}

impl AndroidProbe {
    pub fn new() -> Result<Self> {
        Ok(Self {
            sandbox: SandboxReader::new(Path::new("/"))?,
            helper: HelperClient::connect(HELPER_SOCKET_NAME).ok(),
            own_pid: rustix::process::getpid().as_raw_nonzero().get() as Pid,
            buf: vec![0; 8 * 1024],
            rates: RateTracker::with_capacity(16),
            started: Instant::now(),
            nanos_per_tick: 1_000_000_000 / rustix::param::clock_ticks_per_second().max(1),
            page_size: rustix::param::page_size() as u64,
        })
    }

    fn own_process(&mut self) -> Result<ProcessDelta> {
        let len = read_file(CWD, c"/proc/self/stat", &mut self.buf)?;
        let stat = parse_pid_stat(&self.buf[..len])?;
        let key = ProcessKey {
            pid: self.own_pid,
            start_time_ticks: stat.starttime,
        };
        let rates = self.rates.update(
            key,
            RawCounters {
                cpu_time_ns: (stat.utime + stat.stime) * self.nanos_per_tick,
                ..RawCounters::default()
            },
        );
        Ok(ProcessDelta {
            key,
            cpu_usage_percent: rates.cpu_percent,
            rss_bytes: stat.rss_pages * self.page_size,
            virtual_bytes: stat.vsize,
            thread_count: stat.num_threads,
            state_code: normalize_state(stat.state),
            ..ProcessDelta::default()
        })
    }
}

impl PlatformProbe for AndroidProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        match &self.helper {
            Some(helper) => helper.capabilities(),
            None => TelemetryCapabilities {
                can_read_all_processes: false,
                has_per_pid_network: false,
                has_socket_table: false,
                can_suspend_resume: false,
                privilege_mode: PrivilegeMode::AndroidSandboxed,
            },
        }
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        if let Some(helper) = &mut self.helper {
            match helper.poll_fast_metrics(system_out, process_deltas) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    tracing::warn!("privileged helper lost, falling back to Tier 1: {err:#}");
                    self.helper = None;
                }
            }
        }
        self.sandbox.poll_system(system_out)?;
        process_deltas.clear();
        self.rates
            .begin_sample(self.started.elapsed().as_nanos() as u64);
        process_deltas.push(self.own_process().context("reading /proc/self/stat")?);
        self.rates.end_sample();
        Ok(())
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        if let Some(helper) = &mut self.helper {
            return helper.fetch_static_process_info(key);
        }
        if key.pid != self.own_pid {
            bail!(
                "pid {} is another app's; sandboxed apps see only their own process",
                key.pid
            );
        }
        let len = read_file(CWD, c"/proc/self/stat", &mut self.buf)?;
        let stat_bytes = &self.buf[..len];
        let parent_pid = parse_pid_stat(stat_bytes)?.ppid;
        let name = procfs::pid_stat_comm(stat_bytes)
            .map(|comm| String::from_utf8_lossy(comm).into_owned())
            .unwrap_or_default();
        let len = read_file(CWD, c"/proc/self/cmdline", &mut self.buf)?;
        // An app process's cmdline is its package name.
        let cmdline = procfs::cmdline_to_string(&self.buf[..len]);
        let exe_path = std::fs::read_link("/proc/self/exe")
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let user = rustix::process::getuid().as_raw().to_string();
        Ok(StaticProcessInfo {
            key,
            parent_pid,
            name,
            exe_path,
            group_or_container: Some(cmdline.clone()),
            cmdline,
            user,
        })
    }

    fn execute_action(&self, pid: Pid, action: ProcessAction) -> Result<()> {
        match &self.helper {
            Some(helper) => helper.execute_action(pid, action),
            None => bail!("{action:?} on pid {pid} needs the privileged helper (Shizuku or ADB)"),
        }
    }
}
