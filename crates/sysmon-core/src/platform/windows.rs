//! Windows probe (blueprint §6.2).
//!
//! Fast path, every tick: one `NtQuerySystemInformation(SystemProcessInformation)`
//! into a reused, 8-byte-aligned buffer gives every process's CPU times,
//! working set, I/O counters and threads. One more
//! (`SystemProcessorPerformanceInformation`) gives per-core CPU time.
//! `GlobalMemoryStatusEx` and `GetTickCount64` give memory and uptime. The
//! buffers only grow when the kernel says they are too small, so a warm poll
//! allocates nothing. An elevated process also counts network bytes per
//! process, on a thread of its own (`windows_net.rs`).
//!
//! Cold path: `QueryFullProcessImageNameW`, the token's user via
//! `LookupAccountSidW`, and the Windows services hosted by the process. For the
//! inspector, the thread array of a fresh snapshot and the socket tables
//! (`windows_sockets.rs`).
//!
//! The ntdll functions and the full `SYSTEM_PROCESS_INFORMATION` layout are
//! declared here: `windows-sys` exposes only the documented, truncated struct
//! (no I/O counters) and not `NtSuspendProcess`/`NtResumeProcess`.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rustc_hash::FxHashMap;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, LookupAccountSidW, TokenElevation, TokenUser, SID_NAME_USE,
    TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, ENUM_SERVICE_STATUS_PROCESSW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    SetPriorityClass, TerminateProcess, ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS,
    HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_TERMINATE,
};

use super::windows_net::NetCounters;
use super::windows_sockets::sockets_of;
use super::{PlatformProbe, ProcessAction, ProcessReplaced, Traffic};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities, ThreadInfo,
};
use crate::rates::{RateTracker, RawCounters};

// ------------------------------------------------------------------ ntdll

type NtStatus = i32;
const STATUS_INFO_LENGTH_MISMATCH: NtStatus = 0xC000_0004_u32 as i32;
const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS: u32 = 8;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(
        class: u32,
        buffer: *mut c_void,
        length: u32,
        return_length: *mut u32,
    ) -> NtStatus;
    fn NtSuspendProcess(process: HANDLE) -> NtStatus;
    fn NtResumeProcess(process: HANDLE) -> NtStatus;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

/// `SYSTEM_PROCESS_INFORMATION`, full layout (as used by Process Hacker and
/// the Windows Internals book), not winternl.h's truncated one.
#[repr(C)]
struct SystemProcessInformation {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

/// `SYSTEM_THREAD_INFORMATION`; an array of these follows each process.
#[repr(C)]
struct SystemThreadInformation {
    kernel_time: i64,
    user_time: i64,
    create_time: i64,
    wait_time: u32,
    start_address: usize,
    client_id: [usize; 2],
    priority: i32,
    base_priority: i32,
    context_switches: u32,
    thread_state: u32,
    wait_reason: u32,
}

const THREAD_STATE_WAITING: u32 = 5;
const WAIT_REASON_SUSPENDED: u32 = 5;
const STATUS_ACCESS_DENIED: NtStatus = 0xC000_0022_u32 as NtStatus;
const THREAD_STATE_RUNNING: u32 = 2;
const THREAD_STATE_TERMINATED: u32 = 4;

/// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`, one per logical processor.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorTimes {
    idle_time: i64,
    /// Includes idle time.
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
}

impl ProcessorTimes {
    fn busy_and_total(&self) -> (u64, u64) {
        let total = (self.kernel_time + self.user_time) as u64;
        (total.saturating_sub(self.idle_time as u64), total)
    }
}

/// 100 ns units (FILETIME, LARGE_INTEGER times) to nanoseconds.
const NANOS_PER_UNIT: u64 = 100;
const UNITS_PER_MILLI: u64 = 10_000;
const PROCESS_BUF_BYTES: usize = 512 * 1024;
const EXPECTED_PROCESSES: usize = 1_024;
const SERVICE_MAP_TTL: Duration = Duration::from_secs(5);

// ------------------------------------------------------------------ probe

pub struct WindowsProbe {
    /// `u64` words keep the buffer 8-byte aligned for the structs above.
    process_buf: Vec<u64>,
    processor_buf: Vec<ProcessorTimes>,
    processors_before: Vec<ProcessorTimes>,
    rates: RateTracker,
    started: Instant,
    capabilities: TelemetryCapabilities,
    /// `None` when per-process network is not measured.
    net: Option<NetCounters>,
    services: FxHashMap<Pid, String>,
    services_read_at: Option<Instant>,
}

impl WindowsProbe {
    pub fn new() -> Result<Self> {
        let processors = std::thread::available_parallelism().map_or(64, |n| n.get());
        let elevated = current_process_is_elevated();
        let net = if elevated {
            NetCounters::load()
                .inspect_err(|err| tracing::info!("per-process network not measured: {err:#}"))
                .ok()
        } else {
            None
        };
        let mut probe = Self {
            process_buf: vec![0; PROCESS_BUF_BYTES / size_of::<u64>()],
            processor_buf: vec![ProcessorTimes::default(); processors.max(1) * 2],
            processors_before: Vec::with_capacity(processors * 2),
            rates: RateTracker::with_capacity(EXPECTED_PROCESSES),
            started: Instant::now(),
            capabilities: TelemetryCapabilities {
                // NtQuerySystemInformation lists every process without elevation.
                can_read_all_processes: true,
                has_per_pid_network: false, // see `capabilities()`
                has_socket_table: true,
                can_suspend_resume: true,
                has_system_cpu: true,
                privilege_mode: if elevated {
                    PrivilegeMode::ElevatedAdminOrRoot
                } else {
                    PrivilegeMode::StandardUser
                },
            },
            net,
            services: FxHashMap::default(),
            services_read_at: None,
        };
        // Baseline, so the first poll's CPU % covers the time since `new`.
        let count = probe.query_processors()?;
        probe
            .processors_before
            .extend_from_slice(&probe.processor_buf[..count]);
        Ok(probe)
    }

    /// Fills `processor_buf` and returns how many processors it holds.
    fn query_processors(&mut self) -> Result<usize> {
        let bytes = self.processor_buf.len() * size_of::<ProcessorTimes>();
        let mut returned = 0u32;
        // SAFETY: the buffer is valid for `bytes` bytes and suitably aligned.
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS,
                self.processor_buf.as_mut_ptr().cast(),
                bytes as u32,
                &mut returned,
            )
        };
        if status < 0 {
            bail!("NtQuerySystemInformation(processor times) failed: {status:#x}");
        }
        Ok(returned as usize / size_of::<ProcessorTimes>())
    }

    /// Fills `process_buf`, growing it only when the kernel says it is too small.
    fn query_processes(&mut self) -> Result<()> {
        loop {
            let bytes = (self.process_buf.len() * size_of::<u64>()) as u32;
            let mut needed = 0u32;
            // SAFETY: the buffer is valid for `bytes` bytes and 8-byte aligned.
            let status = unsafe {
                NtQuerySystemInformation(
                    SYSTEM_PROCESS_INFORMATION_CLASS,
                    self.process_buf.as_mut_ptr().cast(),
                    bytes,
                    &mut needed,
                )
            };
            match status {
                0.. => return Ok(()),
                STATUS_INFO_LENGTH_MISMATCH => {
                    // Room for processes started before the next call.
                    let words = (needed as usize + 64 * 1024) / size_of::<u64>();
                    self.process_buf
                        .resize(words.max(self.process_buf.len() * 2), 0);
                }
                _ => bail!("NtQuerySystemInformation(processes) failed: {status:#x}"),
            }
        }
    }

    fn poll_system(&mut self, system: &mut SystemMetrics) -> Result<()> {
        let count = self.query_processors()?;
        let now = &self.processor_buf[..count];
        system.cpu_per_core_percent.resize(count, 0.0);
        let (mut busy_sum, mut total_sum) = (0u64, 0u64);
        for (index, (percent, core_now)) in
            system.cpu_per_core_percent.iter_mut().zip(now).enumerate()
        {
            let (busy_now, total_now) = core_now.busy_and_total();
            let (busy_before, total_before) = self
                .processors_before
                .get(index)
                .map_or((busy_now, total_now), ProcessorTimes::busy_and_total);
            let busy = busy_now.saturating_sub(busy_before);
            let total = total_now.saturating_sub(total_before);
            busy_sum += busy;
            total_sum += total;
            *percent = percentage(busy, total);
        }
        system.cpu_total_percent = percentage(busy_sum, total_sum);
        self.processors_before.clear();
        self.processors_before.extend_from_slice(now);

        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: `memory` is a MEMORYSTATUSEX with dwLength set.
        if unsafe { GlobalMemoryStatusEx(&mut memory) } == 0 {
            bail!(
                "GlobalMemoryStatusEx failed: {}",
                std::io::Error::last_os_error()
            );
        }
        system.mem_total_bytes = memory.ullTotalPhys;
        system.mem_available_bytes = memory.ullAvailPhys.min(memory.ullTotalPhys);
        system.mem_used_bytes = memory.ullTotalPhys - system.mem_available_bytes;
        // The commit limit is RAM plus page files; what is beyond RAM is "swap".
        system.swap_total_bytes = memory.ullTotalPageFile.saturating_sub(memory.ullTotalPhys);
        let committed = memory
            .ullTotalPageFile
            .saturating_sub(memory.ullAvailPageFile);
        system.swap_used_bytes = committed
            .saturating_sub(system.mem_used_bytes)
            .min(system.swap_total_bytes);

        // SAFETY: no arguments.
        system.uptime_secs = unsafe { GetTickCount64() } / 1_000;
        // Needs a driver or WMI; not measured.
        system.temp_celsius = None;
        Ok(())
    }

    /// `pid` → the services it hosts, refreshed at most every few seconds.
    fn service_names(&mut self, pid: Pid) -> Option<String> {
        let stale = self
            .services_read_at
            .is_none_or(|read_at| read_at.elapsed() > SERVICE_MAP_TTL);
        if stale {
            self.services = services_by_pid().unwrap_or_default();
            self.services_read_at = Some(Instant::now());
        }
        self.services.get(&pid).cloned()
    }
}

fn percentage(busy: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (busy as f64 * 100.0 / total as f64) as f32
    }
}

impl PlatformProbe for WindowsProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        TelemetryCapabilities {
            has_per_pid_network: self.net.as_ref().is_some_and(NetCounters::alive),
            ..self.capabilities
        }
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        self.poll_system(system_out)?;
        self.query_processes()?;

        process_deltas.clear();
        self.rates
            .begin_sample(self.started.elapsed().as_nanos() as u64);
        let buf_bytes = self.process_buf.len() * size_of::<u64>();
        let base = self.process_buf.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            if offset + size_of::<SystemProcessInformation>() > buf_bytes {
                break;
            }
            // SAFETY: the kernel wrote a chain of entries into the buffer; each
            // offset stays inside it (checked above) and is 8-byte aligned.
            let process = unsafe { &*base.add(offset).cast::<SystemProcessInformation>() };
            let pid = process.unique_process_id as Pid;
            // PID 0 is the Idle "process": idle time, not a process.
            if pid != 0 {
                let threads = threads_of(base, offset, buf_bytes, process);
                let traffic = self
                    .net
                    .as_ref()
                    .map_or_else(Traffic::default, |net| net.of(pid));
                process_deltas.push(delta_for(process, threads, traffic, &mut self.rates));
            }
            if process.next_entry_offset == 0 {
                break;
            }
            offset += process.next_entry_offset as usize;
        }
        self.rates.end_sample();
        Ok(())
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        let (snapshot_name, parent_pid) = self
            .snapshot_entry(key)
            .ok_or_else(|| anyhow!("pid {} is no longer running", key.pid))?;
        // Protected processes (System, csrss, ...) cannot be opened without
        // elevation. They keep the snapshot's image name, with no path or user,
        // rather than failing, which the collector would retry every tick.
        let opened = OwnedHandle::open(key.pid, PROCESS_QUERY_LIMITED_INFORMATION).ok();
        let exe_path = opened
            .as_ref()
            .and_then(|process| image_path(process).ok())
            .unwrap_or_default();
        let user = opened
            .as_ref()
            .and_then(|process| token_user(process).ok())
            .unwrap_or_default();
        Ok(StaticProcessInfo {
            key,
            parent_pid,
            name: snapshot_name,
            cmdline: exe_path.clone(),
            exe_path,
            user,
            group_or_container: self.service_names(key.pid),
        })
    }

    fn fetch_process_details(&mut self, key: ProcessKey) -> Result<ProcessDetails> {
        self.query_processes()?;
        let (_, threads) = self
            .find_in_snapshot(key)
            .ok_or_else(|| anyhow!("pid {} has exited", key.pid))?;
        let mut threads: Vec<ThreadInfo> = threads.iter().map(thread_info).collect();
        threads.sort_unstable_by_key(|thread| (std::cmp::Reverse(thread.cpu_time_ms), thread.tid));
        Ok(ProcessDetails {
            // Readable for every process, without elevation.
            sockets: Some(sockets_of(key.pid)?),
            threads,
        })
    }

    fn execute_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()> {
        let access = match action {
            ProcessAction::Suspend | ProcessAction::Resume => PROCESS_SUSPEND_RESUME,
            ProcessAction::Terminate | ProcessAction::ForceKill => PROCESS_TERMINATE,
            ProcessAction::SetPriority(_) => PROCESS_SET_INFORMATION,
        };
        let process = OwnedHandle::open(key.pid, access | PROCESS_QUERY_LIMITED_INFORMATION)?;
        // The handle stays with the process it was opened for, whatever
        // happens to the PID after this check.
        if process.creation_time()? != key.start_time_ticks {
            return Err(ProcessReplaced { pid: key.pid })
                .with_context(|| format!("{action:?} on pid {}", key.pid));
        }
        // SAFETY: `process` is an open handle with the access each call needs.
        unsafe {
            match action {
                ProcessAction::Suspend => nt_result(NtSuspendProcess(process.0)),
                ProcessAction::Resume => nt_result(NtResumeProcess(process.0)),
                // Windows has no polite terminate for a process without a window.
                ProcessAction::Terminate | ProcessAction::ForceKill => {
                    win32_result(TerminateProcess(process.0, 1))
                }
                ProcessAction::SetPriority(nice) => {
                    win32_result(SetPriorityClass(process.0, priority_class(nice)))
                }
            }
        }
        .with_context(|| format!("{action:?} on pid {}", key.pid))
    }
}

fn nt_result(status: NtStatus) -> io::Result<()> {
    let kind = match status {
        0.. => return Ok(()),
        STATUS_ACCESS_DENIED => io::ErrorKind::PermissionDenied,
        _ => io::ErrorKind::Other,
    };
    Err(io::Error::new(kind, format!("NTSTATUS {status:#x}")))
}

fn win32_result(ok: i32) -> io::Result<()> {
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

impl WindowsProbe {
    /// Image name and parent PID of `key` from the last snapshot (cold path),
    /// or `None` if that process instance is not in it.
    fn snapshot_entry(&self, key: ProcessKey) -> Option<(String, Pid)> {
        let (process, _) = self.find_in_snapshot(key)?;
        Some((
            image_name(process),
            process.inherited_from_unique_process_id as Pid,
        ))
    }

    /// `key`'s entry in the last snapshot and the threads that follow it.
    fn find_in_snapshot(
        &self,
        key: ProcessKey,
    ) -> Option<(&SystemProcessInformation, &[SystemThreadInformation])> {
        let buf_bytes = self.process_buf.len() * size_of::<u64>();
        let base = self.process_buf.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        while offset + size_of::<SystemProcessInformation>() <= buf_bytes {
            // SAFETY: as in `poll_fast_metrics`.
            let process = unsafe { &*base.add(offset).cast::<SystemProcessInformation>() };
            if process.unique_process_id as Pid == key.pid
                && process.create_time as u64 == key.start_time_ticks
            {
                return Some((process, threads_of(base, offset, buf_bytes, process)));
            }
            if process.next_entry_offset == 0 {
                return None;
            }
            offset += process.next_entry_offset as usize;
        }
        None
    }
}

/// The snapshot's image name (`ImageName`), e.g. `svchost.exe`. Its buffer
/// points into the same snapshot buffer, so it is read before the next poll.
fn image_name(process: &SystemProcessInformation) -> String {
    let name = process.image_name;
    if name.buffer.is_null() || name.length == 0 {
        // PID 4 has no image name; Task Manager calls it "System".
        return "System".to_owned();
    }
    // SAFETY: the kernel wrote `length` bytes of UTF-16 at `buffer`.
    let units = unsafe { std::slice::from_raw_parts(name.buffer, usize::from(name.length) / 2) };
    String::from_utf16_lossy(units)
}

// The layouts above must match the kernel's, or every field after the first
// mismatch is garbage. Sizes from the x64/arm64 ABI.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<SystemProcessInformation>() == 0x100);
    assert!(size_of::<SystemThreadInformation>() == 0x50);
    assert!(size_of::<ProcessorTimes>() == 48);
};

/// The thread array that follows a process entry, bounded by the buffer.
fn threads_of<'a>(
    base: *const u8,
    offset: usize,
    buf_bytes: usize,
    process: &SystemProcessInformation,
) -> &'a [SystemThreadInformation] {
    let start = offset + size_of::<SystemProcessInformation>();
    let room = buf_bytes.saturating_sub(start) / size_of::<SystemThreadInformation>();
    let count = (process.number_of_threads as usize).min(room);
    // SAFETY: `count` entries fit inside the buffer after the process entry.
    unsafe { std::slice::from_raw_parts(base.add(start).cast::<SystemThreadInformation>(), count) }
}

fn delta_for(
    process: &SystemProcessInformation,
    threads: &[SystemThreadInformation],
    traffic: Traffic,
    rates: &mut RateTracker,
) -> ProcessDelta {
    let key = ProcessKey {
        pid: process.unique_process_id as Pid,
        start_time_ticks: process.create_time as u64,
    };
    let rates = rates.update(
        key,
        RawCounters {
            cpu_time_ns: (process.user_time + process.kernel_time) as u64 * NANOS_PER_UNIT,
            // All I/O, not only disk: Windows does not split it per process.
            disk_read_bytes: process.read_transfer_count as u64,
            disk_write_bytes: process.write_transfer_count as u64,
            net_rx_bytes: traffic.rx_bytes,
            net_tx_bytes: traffic.tx_bytes,
        },
    );
    ProcessDelta {
        key,
        cpu_usage_percent: rates.cpu_percent,
        rss_bytes: process.working_set_size as u64,
        virtual_bytes: process.virtual_size as u64,
        disk_read_bps: rates.disk_read_bps,
        disk_write_bps: rates.disk_write_bps,
        net_rx_bps: rates.net_rx_bps,
        net_tx_bps: rates.net_tx_bps,
        thread_count: process.number_of_threads,
        state_code: state_of(threads),
    }
}

fn thread_info(thread: &SystemThreadInformation) -> ThreadInfo {
    ThreadInfo {
        tid: thread.client_id[1] as u32,
        state_code: if thread.thread_state == THREAD_STATE_TERMINATED {
            b'Z'
        } else {
            state_of(std::slice::from_ref(thread))
        },
        cpu_time_ms: (thread.kernel_time + thread.user_time) as u64 / UNITS_PER_MILLI,
    }
}

/// 'T' when every thread is suspended, 'R' when one is running, else 'S'.
fn state_of(threads: &[SystemThreadInformation]) -> u8 {
    let suspended = |t: &SystemThreadInformation| {
        t.thread_state == THREAD_STATE_WAITING && t.wait_reason == WAIT_REASON_SUSPENDED
    };
    if !threads.is_empty() && threads.iter().all(suspended) {
        b'T'
    } else if threads
        .iter()
        .any(|t| t.thread_state == THREAD_STATE_RUNNING)
    {
        b'R'
    } else {
        b'S'
    }
}

/// Unix nice (-20..19) to a Windows priority class. Never realtime.
fn priority_class(nice: i32) -> u32 {
    match nice {
        ..=-10 => HIGH_PRIORITY_CLASS,
        -9..=-1 => ABOVE_NORMAL_PRIORITY_CLASS,
        0 => NORMAL_PRIORITY_CLASS,
        1..=9 => BELOW_NORMAL_PRIORITY_CLASS,
        _ => IDLE_PRIORITY_CLASS,
    }
}

// ------------------------------------------------------------- cold path

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn open(pid: Pid, access: u32) -> Result<Self> {
        // SAFETY: plain Win32 call; a null handle means failure.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        if handle.is_null() {
            return Err(io::Error::last_os_error()).with_context(|| format!("opening pid {pid}"));
        }
        Ok(Self(handle))
    }

    /// When the process started, in the units of `ProcessKey`. The handle
    /// needs `PROCESS_QUERY_LIMITED_INFORMATION`.
    fn creation_time(&self) -> Result<u64> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open, and the four outputs are ours.
        win32_result(unsafe {
            GetProcessTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user)
        })
        .context("GetProcessTimes")?;
        Ok(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        unsafe { CloseHandle(self.0) };
    }
}

fn image_path(process: &OwnedHandle) -> Result<String> {
    let mut path = vec![0u16; 32 * 1024];
    let mut len = path.len() as u32;
    // SAFETY: `path` holds `len` UTF-16 units.
    let ok = unsafe {
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len)
    };
    if ok == 0 {
        bail!(
            "QueryFullProcessImageNameW: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(String::from_utf16_lossy(&path[..len as usize]))
}

/// `DOMAIN\name` of the process token's user.
fn token_user(process: &OwnedHandle) -> Result<String> {
    let token = open_token(process.0)?;
    let mut needed = 0u32;
    // SAFETY: size query with a null buffer.
    unsafe { GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut needed) };
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buf` holds `needed` bytes, 8-byte aligned for TOKEN_USER.
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        bail!("GetTokenInformation: {}", std::io::Error::last_os_error());
    }
    // SAFETY: the call above wrote a TOKEN_USER at the start of `buf`.
    let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let (mut name, mut domain) = (vec![0u16; 256], vec![0u16; 256]);
    let (mut name_len, mut domain_len) = (name.len() as u32, domain.len() as u32);
    let mut kind: SID_NAME_USE = 0;
    // SAFETY: buffers hold the lengths given.
    if unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            sid,
            name.as_mut_ptr(),
            &mut name_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut kind,
        )
    } == 0
    {
        bail!("LookupAccountSidW: {}", std::io::Error::last_os_error());
    }
    Ok(format!(
        "{}\\{}",
        String::from_utf16_lossy(&domain[..domain_len as usize]),
        String::from_utf16_lossy(&name[..name_len as usize])
    ))
}

fn open_token(process: HANDLE) -> Result<OwnedHandle> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `token` receives a handle we then own.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        bail!("OpenProcessToken: {}", std::io::Error::last_os_error());
    }
    Ok(OwnedHandle(token))
}

fn current_process_is_elevated() -> bool {
    // SAFETY: the pseudo-handle needs no closing; `open_token` owns the token.
    let Ok(token) = open_token(unsafe { GetCurrentProcess() }) else {
        return false;
    };
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut returned = 0u32;
    // SAFETY: `elevation` is a TOKEN_ELEVATION of the size given.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    ok != 0 && elevation.TokenIsElevated != 0
}

/// Active Win32 services, grouped by hosting PID: `svc/<name>` or
/// `svc/<first>+<n more>` for a shared svchost.
fn services_by_pid() -> Result<FxHashMap<Pid, String>> {
    // SAFETY: plain Win32 calls; every handle opened here is closed here.
    unsafe {
        let manager = OpenSCManagerW(
            std::ptr::null(),
            std::ptr::null(),
            SC_MANAGER_ENUMERATE_SERVICE,
        );
        if manager.is_null() {
            return Err(anyhow!(
                "OpenSCManagerW: {}",
                std::io::Error::last_os_error()
            ));
        }
        let result = enumerate_services(manager);
        CloseServiceHandle(manager);
        result
    }
}

/// # Safety
/// `manager` must be an open SCM handle with SC_MANAGER_ENUMERATE_SERVICE.
unsafe fn enumerate_services(
    manager: windows_sys::Win32::System::Services::SC_HANDLE,
) -> Result<FxHashMap<Pid, String>> {
    let (mut needed, mut count, mut resume) = (0u32, 0u32, 0u32);
    // Size query.
    unsafe {
        EnumServicesStatusExW(
            manager,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_ACTIVE,
            std::ptr::null_mut(),
            0,
            &mut needed,
            &mut count,
            &mut resume,
            std::ptr::null(),
        )
    };
    let mut buf = vec![0u64; (needed as usize).div_ceil(8) + 1024];
    resume = 0;
    let ok = unsafe {
        EnumServicesStatusExW(
            manager,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_ACTIVE,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut needed,
            &mut count,
            &mut resume,
            std::ptr::null(),
        )
    };
    if ok == 0 {
        bail!("EnumServicesStatusExW: {}", std::io::Error::last_os_error());
    }
    let entries = unsafe {
        std::slice::from_raw_parts(
            buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
            count as usize,
        )
    };
    let mut names: FxHashMap<Pid, Vec<String>> = FxHashMap::default();
    for entry in entries {
        let pid = entry.ServiceStatusProcess.dwProcessId;
        if pid == 0 {
            continue;
        }
        let name = unsafe { wide_c_string(entry.lpServiceName) };
        names.entry(pid).or_default().push(name);
    }
    Ok(names
        .into_iter()
        .map(|(pid, mut services)| {
            services.sort();
            let label = match services.len() {
                1 => format!("svc/{}", services[0]),
                n => format!("svc/{}+{}", services[0], n - 1),
            };
            (pid, label)
        })
        .collect())
}

/// # Safety
/// `text` must point to a NUL-terminated UTF-16 string.
unsafe fn wide_c_string(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let mut len = 0;
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) })
}
