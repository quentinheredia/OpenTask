//! Linux probe: `/proc` through `rustix`, parsed from byte slices.
//!
//! Fast path, every tick: `/proc/stat`, `/proc/meminfo`, `/proc/uptime`, one
//! thermal zone, then `getdents64` over `/proc` into a reused buffer and
//! `/proc/[pid]/stat` + `/proc/[pid]/io` for each PID. Paths are built in a
//! stack buffer and files read into reused scratch buffers, so a warm poll
//! allocates nothing (`tests/zero_alloc.rs`). With privileges, one eBPF map
//! lookup per PID adds network bytes (`linux_net.rs`).

use std::ffi::CStr;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use rustc_hash::FxHashMap;
use rustix::fs::{openat, Mode, OFlags, RawDir, SeekFrom, CWD};

use super::linux_net::NetCounters;
use super::proc_details::read_process_details;
use super::procfs::{
    self, fill_memory, normalize_state, parse_meminfo, parse_pid_io, parse_pid_stat,
    parse_thermal_millidegrees, parse_uptime, CpuSampler,
};
use super::unix_io::read_file;
use super::{PlatformProbe, ProcessAction, Traffic};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};
use crate::rates::{RateTracker, RawCounters};

/// `/proc/stat` grows with core count, and its `intr` line can be large.
const SYSTEM_BUF_BYTES: usize = 64 * 1024;
/// Enough for `/proc/[pid]/stat` and `/proc/[pid]/io`.
const PROCESS_BUF_BYTES: usize = 8 * 1024;
const DIRENT_BUF_BYTES: usize = 64 * 1024;
const EXPECTED_PROCESSES: usize = 2_048;
const CAP_SYS_ADMIN: u32 = 21;
const CAP_BPF: u32 = 39;

pub struct LinuxProbe {
    proc_dir: OwnedFd,
    dirent_buf: Vec<MaybeUninit<u8>>,
    system_buf: Vec<u8>,
    scratch_buf: Vec<u8>,
    cpu: CpuSampler,
    rates: RateTracker,
    started: Instant,
    nanos_per_tick: u64,
    page_size: u64,
    capabilities: TelemetryCapabilities,
    /// `None` when per-process network is not measured.
    net: Option<NetCounters>,
    users: FxHashMap<u32, String>,
}

impl LinuxProbe {
    pub fn new() -> Result<Self> {
        let proc_dir = openat(
            CWD,
            c"/proc",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .context("opening /proc")?;
        let mut capabilities = detect_capabilities();
        let net = if capabilities.privilege_mode == PrivilegeMode::ElevatedAdminOrRoot {
            NetCounters::load()
                .inspect_err(|err| tracing::info!("per-process network not measured: {err:#}"))
                .ok()
        } else {
            None
        };
        capabilities.has_per_pid_network = net.is_some();
        let mut probe = Self {
            proc_dir,
            dirent_buf: vec![MaybeUninit::uninit(); DIRENT_BUF_BYTES],
            system_buf: vec![0; SYSTEM_BUF_BYTES],
            scratch_buf: vec![0; PROCESS_BUF_BYTES],
            cpu: CpuSampler::default(),
            rates: RateTracker::with_capacity(EXPECTED_PROCESSES),
            started: Instant::now(),
            nanos_per_tick: 1_000_000_000 / rustix::param::clock_ticks_per_second().max(1),
            page_size: rustix::param::page_size() as u64,
            capabilities,
            net,
            users: FxHashMap::default(),
        };
        // Baseline, so the first poll's CPU % covers the time since `new`, not since boot.
        let len = read_file(&probe.proc_dir, c"stat", &mut probe.system_buf)?;
        probe.cpu.baseline(&probe.system_buf[..len])?;
        Ok(probe)
    }

    /// The name for `uid` from `/etc/passwd`, or the number if it has none.
    /// Cached: `/etc/passwd` is read once per unknown uid.
    fn user_name(&mut self, uid: u32) -> String {
        self.users
            .entry(uid)
            .or_insert_with(|| {
                std::fs::read("/etc/passwd")
                    .ok()
                    .and_then(|passwd| {
                        procfs::parse_passwd_name(&passwd, uid)
                            .map(|name| String::from_utf8_lossy(name).into_owned())
                    })
                    .unwrap_or_else(|| uid.to_string())
            })
            .clone()
    }

    fn poll_system(&mut self, system: &mut SystemMetrics) -> Result<()> {
        let len = read_file(&self.proc_dir, c"stat", &mut self.system_buf)?;
        self.cpu.sample(&self.system_buf[..len], system)?;

        let len = read_file(&self.proc_dir, c"meminfo", &mut self.system_buf)?;
        fill_memory(&parse_meminfo(&self.system_buf[..len])?, system);

        let len = read_file(&self.proc_dir, c"uptime", &mut self.system_buf)?;
        system.uptime_secs = parse_uptime(&self.system_buf[..len])?;

        system.temp_celsius = read_file(
            CWD,
            c"/sys/class/thermal/thermal_zone0/temp",
            &mut self.system_buf,
        )
        .ok()
        .and_then(|len| parse_thermal_millidegrees(&self.system_buf[..len]));
        Ok(())
    }
}

impl PlatformProbe for LinuxProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        self.capabilities
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        self.poll_system(system_out)?;

        process_deltas.clear();
        self.rates
            .begin_sample(self.started.elapsed().as_nanos() as u64);
        rustix::fs::seek(&self.proc_dir, SeekFrom::Start(0)).context("rewinding /proc")?;
        let mut entries = RawDir::new(&self.proc_dir, &mut self.dirent_buf);
        while let Some(entry) = entries.next() {
            let entry = entry.context("listing /proc")?;
            let Some(pid) = procfs::parse_u64(entry.file_name().to_bytes()) else {
                continue; // not a process directory
            };
            // A process can exit between listing and reading; it is then skipped.
            if let Some(delta) = read_process(
                &self.proc_dir,
                pid as Pid,
                &mut self.scratch_buf,
                &mut self.rates,
                self.net.as_ref(),
                self.nanos_per_tick,
                self.page_size,
            ) {
                process_deltas.push(delta);
            }
        }
        self.rates.end_sample();
        Ok(())
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        let mut path = PidPath::new();
        let len = read_file(
            &self.proc_dir,
            path.of(key.pid, b"stat"),
            &mut self.scratch_buf,
        )
        .with_context(|| format!("reading /proc/{}/stat", key.pid))?;
        let stat_bytes = &self.scratch_buf[..len];
        let stat = parse_pid_stat(stat_bytes)?;
        if stat.starttime != key.start_time_ticks {
            bail!("pid {} has exited and been reused", key.pid);
        }
        let name = procfs::pid_stat_comm(stat_bytes)
            .map(|comm| String::from_utf8_lossy(comm).into_owned())
            .unwrap_or_default();

        // Cold path: these allocate, once per process.
        let cmdline = read_file(
            &self.proc_dir,
            path.of(key.pid, b"cmdline"),
            &mut self.system_buf,
        )
        .map(|len| procfs::cmdline_to_string(&self.system_buf[..len]))
        .unwrap_or_default();
        let group_or_container = read_file(
            &self.proc_dir,
            path.of(key.pid, b"cgroup"),
            &mut self.system_buf,
        )
        .ok()
        .and_then(|len| procfs::cgroup_group(&self.system_buf[..len]));
        // Another user's exe link is unreadable without privileges: left empty.
        let exe_path = rustix::fs::readlinkat(&self.proc_dir, path.of(key.pid, b"exe"), Vec::new())
            .map(|target| String::from_utf8_lossy(target.as_bytes()).into_owned())
            .unwrap_or_default();
        let uid = read_file(
            &self.proc_dir,
            path.of(key.pid, b"status"),
            &mut self.system_buf,
        )
        .ok()
        .and_then(|len| procfs::parse_status_uid(&self.system_buf[..len]));
        let user = uid.map(|uid| self.user_name(uid)).unwrap_or_default();

        #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
        let mut info = StaticProcessInfo {
            key,
            parent_pid: stat.ppid,
            name,
            exe_path,
            cmdline,
            user,
            group_or_container,
        };
        #[cfg(target_os = "android")]
        if let Some(uid) = uid {
            super::android_apps::describe_android_process(&mut info, uid);
        }
        Ok(info)
    }

    fn fetch_process_details(&mut self, key: ProcessKey) -> Result<ProcessDetails> {
        read_process_details(key)
    }

    fn execute_action(&self, pid: Pid, action: ProcessAction) -> Result<()> {
        use rustix::process::{kill_process, setpriority_process, Signal};
        // 0 would signal our own process group, and a pid above i32::MAX
        // would wrap negative: neither is one process.
        let target = i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .with_context(|| format!("{pid} is not a process id"))?;
        match action {
            ProcessAction::Suspend => kill_process(target, Signal::Stop),
            ProcessAction::Resume => kill_process(target, Signal::Cont),
            ProcessAction::Terminate => kill_process(target, Signal::Term),
            ProcessAction::ForceKill => kill_process(target, Signal::Kill),
            ProcessAction::SetPriority(nice) => setpriority_process(Some(target), nice),
        }
        .map_err(std::io::Error::from)
        .with_context(|| format!("{action:?} on pid {pid}"))
    }
}

/// One process's delta, or `None` if it exited while being read.
fn read_process(
    proc_dir: &OwnedFd,
    pid: Pid,
    buf: &mut [u8],
    rates: &mut RateTracker,
    net: Option<&NetCounters>,
    nanos_per_tick: u64,
    page_size: u64,
) -> Option<ProcessDelta> {
    let mut path = PidPath::new();
    let len = read_file(proc_dir, path.of(pid, b"stat"), buf).ok()?;
    let stat = parse_pid_stat(&buf[..len]).ok()?;
    // /proc/[pid]/io is readable only for our own processes unless privileged.
    let io = read_file(proc_dir, path.of(pid, b"io"), buf)
        .ok()
        .and_then(|len| parse_pid_io(&buf[..len]).ok())
        .unwrap_or_default();

    let key = ProcessKey {
        pid,
        start_time_ticks: stat.starttime,
    };
    let traffic = net.map_or_else(Traffic::default, |net| net.of(pid));
    let rates = rates.update(
        key,
        RawCounters {
            cpu_time_ns: (stat.utime + stat.stime) * nanos_per_tick,
            disk_read_bytes: io.read_bytes,
            disk_write_bytes: io.write_bytes,
            net_rx_bytes: traffic.rx_bytes,
            net_tx_bytes: traffic.tx_bytes,
        },
    );
    Some(ProcessDelta {
        key,
        cpu_usage_percent: rates.cpu_percent,
        rss_bytes: stat.rss_pages * page_size,
        virtual_bytes: stat.vsize,
        disk_read_bps: rates.disk_read_bps,
        disk_write_bps: rates.disk_write_bps,
        net_rx_bps: rates.net_rx_bps,
        net_tx_bps: rates.net_tx_bps,
        thread_count: stat.num_threads,
        state_code: normalize_state(stat.state),
    })
}

/// `"<pid>/<file>\0"` built on the stack.
struct PidPath {
    buf: [u8; 48],
}

impl PidPath {
    fn new() -> Self {
        Self { buf: [0; 48] }
    }

    fn of(&mut self, pid: Pid, file: &[u8]) -> &CStr {
        let mut digits = [0u8; 10];
        let mut n = pid;
        let mut start = digits.len();
        loop {
            start -= 1;
            digits[start] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        let mut len = 0;
        for part in [&digits[start..], b"/", file, b"\0"] {
            self.buf[len..len + part.len()].copy_from_slice(part);
            len += part.len();
        }
        CStr::from_bytes_with_nul(&self.buf[..len]).expect("one trailing NUL")
    }
}

fn detect_capabilities() -> TelemetryCapabilities {
    let root = rustix::process::geteuid().is_root();
    let mut buf = [0u8; 4096];
    let cap_eff = read_file(CWD, c"/proc/self/status", &mut buf)
        .ok()
        .and_then(|len| procfs::parse_status_cap_eff(&buf[..len]))
        .unwrap_or(0);
    let has_cap = |cap: u32| cap_eff & (1 << cap) != 0;
    let elevated = root || has_cap(CAP_BPF) || has_cap(CAP_SYS_ADMIN);
    TelemetryCapabilities {
        can_read_all_processes: root,
        has_per_pid_network: false, // set once eBPF has loaded
        // Our own processes always; others' with root.
        has_socket_table: true,
        // Our own processes always; others' with root or CAP_KILL.
        can_suspend_resume: true,
        has_system_cpu: true,
        privilege_mode: if elevated {
            PrivilegeMode::ElevatedAdminOrRoot
        } else {
            PrivilegeMode::StandardUser
        },
    }
}
