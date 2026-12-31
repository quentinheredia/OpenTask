//! macOS probe: `sysctl`, `libproc` and the Mach host calls, through `libc`.
//!
//! Fast path, every tick: one `sysctl(KERN_PROC_ALL)` into a reused buffer
//! lists every process, then `proc_pidinfo` and `proc_pid_rusage` read each
//! one. `host_processor_info` and `host_statistics64` give the system's CPU
//! and memory. Buffers only grow when the kernel says they are too small, so a
//! warm poll allocates nothing (`tests/zero_alloc.rs`).
//!
//! An ordinary user may not read other users' processes, only see that they
//! exist. Those are listed as `ProcessDelta::withheld`. Root reads them all.
//!
//! Not measured: network per process (its counters need an entitlement that
//! Apple keeps to itself) and temperature (no public API).

use std::ffi::{c_char, c_int, c_void, CStr};
use std::io;
use std::mem::{size_of, size_of_val, zeroed};
use std::path::{Component, Path};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use rustc_hash::FxHashMap;

use super::macos_details::read_process_details;
use super::procfs::cmdline_to_string;
use super::{macos_control, PlatformProbe, ProcessAction, ProcessReplaced};
use crate::model::{
    Pid, PrivilegeMode, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};
use crate::rates::{RateTracker, RawCounters};

const EXPECTED_PROCESSES: usize = 2_048;
const PASSWD_BUF_BYTES: usize = 16 * 1024;
const CPU_STATES: usize = libc::CPU_STATE_MAX as usize;

// `libc` lacks these, or marks them as deprecated in favour of another crate.
extern "C" {
    fn mach_host_self() -> libc::mach_port_t;
    pub(super) fn mach_port_deallocate(task: libc::mach_port_t, name: libc::mach_port_t) -> c_int;
    fn mach_timebase_info(info: *mut Timebase) -> c_int;
    pub(super) static mach_task_self_: libc::mach_port_t;
}

/// `struct mach_timebase_info`: how many nanoseconds a unit of CPU time is.
/// 125/3 on Apple Silicon, 1/1 on Intel.
#[repr(C)]
#[derive(Clone, Copy)]
struct Timebase {
    numer: u32,
    denom: u32,
}

impl Timebase {
    fn read() -> Self {
        let mut timebase = Self { numer: 1, denom: 1 };
        // SAFETY: a valid pointer to the structure it fills. It cannot fail.
        unsafe { mach_timebase_info(&mut timebase) };
        timebase
    }

    fn to_nanos(self, units: u64) -> u64 {
        (u128::from(units) * u128::from(self.numer) / u128::from(self.denom.max(1))) as u64
    }
}

/// The fields we use of `struct kinfo_proc`, which `libc` does not declare.
/// A test compares their places with the SDK's.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct KinfoProc {
    p_starttime: libc::timeval,
    _pointers_and_flags: [u8; 20],
    pub(super) p_stat: u8,
    _padding: [u8; 3],
    pub(super) p_pid: i32,
    _scheduling: [u8; 199],
    p_comm: [u8; NAME_BYTES + 1],
    _credentials: [u8; 160],
    cr_uid: u32,
    _groups: [u8; 136],
    e_ppid: i32,
    _session: [u8; 84],
}

/// The kernel cuts process names to this length (`MAXCOMLEN`).
const NAME_BYTES: usize = 16;
const _: () = assert!(size_of::<KinfoProc>() == 648);
pub(super) const STATE_STOPPED: u8 = 4; // SSTOP
pub(super) const STATE_ZOMBIE: u8 = 5; // SZOMB

impl KinfoProc {
    fn key(&self) -> ProcessKey {
        ProcessKey {
            pid: self.p_pid as Pid,
            start_time_ticks: self.p_starttime.tv_sec as u64 * 1_000_000
                + self.p_starttime.tv_usec as u64,
        }
    }

    fn short_name(&self) -> &[u8] {
        let len = self.p_comm.iter().position(|&b| b == 0);
        &self.p_comm[..len.unwrap_or(NAME_BYTES)]
    }
}

pub struct MacosProbe {
    processes: Vec<KinfoProc>,
    /// CPU ticks per core and state, now and at the previous poll.
    cores: Vec<[u32; CPU_STATES]>,
    cores_before: Vec<[u32; CPU_STATES]>,
    rates: RateTracker,
    started: Instant,
    host: libc::mach_port_t,
    timebase: Timebase,
    page_size: u64,
    mem_total_bytes: u64,
    capabilities: TelemetryCapabilities,
    users: FxHashMap<u32, String>,
}

impl MacosProbe {
    pub fn new() -> Result<Self> {
        // SAFETY: no arguments, cannot fail.
        let root = unsafe { libc::geteuid() } == 0;
        let mut mem_total_bytes = 0u64;
        sysctl_by_name(c"hw.memsize", &mut mem_total_bytes)?;
        let mut probe = Self {
            // SAFETY: all zeros is a valid `KinfoProc`.
            processes: vec![unsafe { zeroed() }; EXPECTED_PROCESSES],
            cores: Vec::new(),
            cores_before: Vec::new(),
            rates: RateTracker::with_capacity(EXPECTED_PROCESSES),
            started: Instant::now(),
            // SAFETY: no arguments. Each call adds a reference to the port, so
            // it is made once.
            host: unsafe { mach_host_self() },
            timebase: Timebase::read(),
            // SAFETY: no pointers involved.
            page_size: unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64,
            mem_total_bytes,
            capabilities: TelemetryCapabilities {
                can_read_all_processes: root,
                has_per_pid_network: false,
                // Our own processes always; others' with root.
                has_socket_table: true,
                can_suspend_resume: true,
                has_system_cpu: true,
                privilege_mode: if root {
                    PrivilegeMode::ElevatedAdminOrRoot
                } else {
                    PrivilegeMode::StandardUser
                },
            },
            users: FxHashMap::default(),
        };
        // Baseline, so the first poll's CPU % covers the time since `new`, not since boot.
        probe.read_cores()?;
        probe.cores_before.extend_from_slice(&probe.cores);
        Ok(probe)
    }

    /// Fills `cores`.
    fn read_cores(&mut self) -> Result<()> {
        let mut core_count: libc::natural_t = 0;
        let mut info: libc::processor_info_array_t = std::ptr::null_mut();
        let mut info_len: libc::mach_msg_type_number_t = 0;
        // SAFETY: the out-pointers are valid. On success `info` points to
        // `info_len` integers that the kernel mapped for us, `CPU_STATES` a core.
        let status = unsafe {
            libc::host_processor_info(
                self.host,
                libc::PROCESSOR_CPU_LOAD_INFO,
                &mut core_count,
                &mut info,
                &mut info_len,
            )
        };
        if status != libc::KERN_SUCCESS {
            bail!("host_processor_info failed: {status}");
        }
        // SAFETY: see above. The memory is ours to unmap, and is not used after.
        unsafe {
            let ticks = std::slice::from_raw_parts(info.cast::<u32>(), info_len as usize);
            self.cores.clear();
            self.cores.extend_from_slice(ticks.as_chunks().0);
            libc::vm_deallocate(
                mach_task_self_,
                info as libc::vm_address_t,
                size_of_val(ticks) as libc::vm_size_t,
            );
        }
        Ok(())
    }

    fn poll_cpu(&mut self, system: &mut SystemMetrics) -> Result<()> {
        std::mem::swap(&mut self.cores, &mut self.cores_before);
        self.read_cores()?;
        system.cpu_per_core_percent.resize(self.cores.len(), 0.0);
        let (mut busy_sum, mut total_sum) = (0u64, 0u64);
        for (index, (percent, now)) in system
            .cpu_per_core_percent
            .iter_mut()
            .zip(&self.cores)
            .enumerate()
        {
            let before = self.cores_before.get(index).unwrap_or(now);
            // The counters are 32 bits wide and wrap.
            let spent = |state: usize| u64::from(now[state].wrapping_sub(before[state]));
            let total = (0..CPU_STATES).map(spent).sum::<u64>();
            let busy = total - spent(libc::CPU_STATE_IDLE as usize);
            busy_sum += busy;
            total_sum += total;
            *percent = percentage(busy, total);
        }
        system.cpu_total_percent = percentage(busy_sum, total_sum);
        Ok(())
    }

    fn poll_memory(&self, system: &mut SystemMetrics) -> Result<()> {
        // SAFETY: all zeros is a valid `vm_statistics64`.
        let mut vm: libc::vm_statistics64 = unsafe { zeroed() };
        let mut len = libc::HOST_VM_INFO64_COUNT;
        // SAFETY: `vm` has room for `len` integers.
        let status = unsafe {
            libc::host_statistics64(
                self.host,
                libc::HOST_VM_INFO64,
                std::ptr::from_mut(&mut vm).cast(),
                &mut len,
            )
        };
        if status != libc::KERN_SUCCESS {
            bail!("host_statistics64 failed: {status}");
        }
        // Activity Monitor's "Memory Used": what apps hold, what the kernel
        // cannot page out, and compressed pages. The rest is free or a cache.
        let app_pages =
            u64::from(vm.internal_page_count).saturating_sub(u64::from(vm.purgeable_count));
        let used_pages = app_pages + u64::from(vm.wire_count) + u64::from(vm.compressor_page_count);
        system.mem_total_bytes = self.mem_total_bytes;
        system.mem_used_bytes = (used_pages * self.page_size).min(self.mem_total_bytes);
        system.mem_available_bytes = self.mem_total_bytes - system.mem_used_bytes;

        // SAFETY: all zeros is a valid `xsw_usage`.
        let mut swap: libc::xsw_usage = unsafe { zeroed() };
        sysctl_by_name(c"vm.swapusage", &mut swap)?;
        system.swap_total_bytes = swap.xsu_total;
        system.swap_used_bytes = swap.xsu_used;
        Ok(())
    }

    /// Fills `processes` and returns how many there are.
    fn list_processes(&mut self) -> Result<usize> {
        loop {
            match sysctl(
                &mut [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL],
                &mut self.processes,
            ) {
                Ok(bytes) => return Ok(bytes / size_of::<KinfoProc>()),
                Err(err) if err.raw_os_error() == Some(libc::ENOMEM) => {
                    let len = self.processes.len() * 2;
                    // SAFETY: all zeros is a valid `KinfoProc`.
                    self.processes.resize(len, unsafe { zeroed() });
                }
                Err(err) => return Err(err).context("listing processes"),
            }
        }
    }

    /// The name for `uid`, or the number if it has none. Cached.
    fn user_name(&mut self, uid: u32) -> String {
        self.users
            .entry(uid)
            .or_insert_with(|| look_up_user(uid).unwrap_or_else(|| uid.to_string()))
            .clone()
    }
}

impl Drop for MacosProbe {
    fn drop(&mut self) {
        // SAFETY: gives back the reference that `new` took.
        unsafe { mach_port_deallocate(mach_task_self_, self.host) };
    }
}

impl PlatformProbe for MacosProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        self.capabilities
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        self.poll_cpu(system_out)?;
        self.poll_memory(system_out)?;
        system_out.uptime_secs = seconds_since_boot();
        system_out.temp_celsius = None;

        process_deltas.clear();
        let count = self.list_processes()?;
        self.rates
            .begin_sample(self.started.elapsed().as_nanos() as u64);
        for process in &self.processes[..count] {
            process_deltas.extend(read_process(process, &mut self.rates, self.timebase));
        }
        self.rates.end_sample();
        Ok(())
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        let process = find_process(key)?;
        let exe_path = executable_path(key.pid).unwrap_or_default();
        Ok(StaticProcessInfo {
            key,
            parent_pid: process.e_ppid as Pid,
            name: full_name(process.short_name(), &exe_path),
            cmdline: read_cmdline(key.pid).unwrap_or_default(),
            user: self.user_name(process.cr_uid),
            group_or_container: app_bundle(&exe_path).map(str::to_owned),
            exe_path,
        })
    }

    fn fetch_process_details(&mut self, key: ProcessKey) -> Result<ProcessDetails> {
        read_process_details(key)
    }

    fn execute_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()> {
        macos_control::execute_action(key, action)
    }
}

/// One process's delta, or `None` if it exited while being read.
fn read_process(
    process: &KinfoProc,
    rates: &mut RateTracker,
    timebase: Timebase,
) -> Option<ProcessDelta> {
    let key = process.key();
    if process.p_stat == STATE_ZOMBIE {
        // It has nothing left to measure, which is not the same as withheld.
        return Some(ProcessDelta {
            key,
            state_code: b'Z',
            ..ProcessDelta::default()
        });
    }
    let task = match read_task(process.p_pid) {
        Ok(task) => task,
        Err(err) if err.raw_os_error() == Some(libc::ESRCH) => return None,
        Err(_) => return Some(ProcessDelta::withheld(key)),
    };
    let disk = read_disk(process.p_pid).unwrap_or_default();
    let rates = rates.update(
        key,
        RawCounters {
            cpu_time_ns: timebase.to_nanos(task.pti_total_user + task.pti_total_system),
            disk_read_bytes: disk.read_bytes,
            disk_write_bytes: disk.write_bytes,
            net_rx_bytes: 0,
            net_tx_bytes: 0,
        },
    );
    Some(ProcessDelta {
        key,
        cpu_usage_percent: rates.cpu_percent,
        rss_bytes: task.pti_resident_size,
        virtual_bytes: task.pti_virtual_size,
        disk_read_bps: rates.disk_read_bps,
        disk_write_bps: rates.disk_write_bps,
        net_rx_bps: 0,
        net_tx_bps: 0,
        thread_count: task.pti_threadnum as u32,
        // The kernel's list calls every live process running.
        state_code: match process.p_stat {
            STATE_STOPPED => b'T',
            _ if task.pti_numrunning > 0 => b'R',
            _ => b'S',
        },
    })
}

fn read_task(pid: c_int) -> io::Result<libc::proc_taskinfo> {
    // SAFETY: all zeros is a valid `proc_taskinfo`.
    let mut task: libc::proc_taskinfo = unsafe { zeroed() };
    let size = size_of_val(&task) as c_int;
    // SAFETY: the buffer is `size` bytes long.
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTASKINFO,
            0,
            std::ptr::from_mut(&mut task).cast(),
            size,
        )
    };
    if read == size {
        Ok(task)
    } else {
        Err(io::Error::last_os_error())
    }
}

#[derive(Default)]
struct DiskBytes {
    read_bytes: u64,
    write_bytes: u64,
}

fn read_disk(pid: c_int) -> Option<DiskBytes> {
    // SAFETY: all zeros is a valid `rusage_info_v2`.
    let mut usage: libc::rusage_info_v2 = unsafe { zeroed() };
    // SAFETY: the flavor matches the structure behind the pointer.
    let status = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V2,
            std::ptr::from_mut(&mut usage).cast(),
        )
    };
    (status == 0).then_some(DiskBytes {
        read_bytes: usage.ri_diskio_bytesread,
        write_bytes: usage.ri_diskio_byteswritten,
    })
}

// -------------------------------------------------------------- static info

/// The process that `key` names, unless it has exited.
pub(super) fn find_process(key: ProcessKey) -> Result<KinfoProc> {
    // SAFETY: all zeros is a valid `KinfoProc`.
    let mut found: [KinfoProc; 1] = [unsafe { zeroed() }];
    let bytes = sysctl(
        &mut [
            libc::CTL_KERN,
            libc::KERN_PROC,
            libc::KERN_PROC_PID,
            key.pid as c_int,
        ],
        &mut found,
    )
    .with_context(|| format!("looking up pid {}", key.pid))?;
    if bytes == 0 {
        bail!("pid {} has exited", key.pid);
    }
    if found[0].key() != key {
        return Err(ProcessReplaced { pid: key.pid }.into());
    }
    Ok(found[0])
}

fn executable_path(pid: Pid) -> Option<String> {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as stated.
    let len =
        unsafe { libc::proc_pidpath(pid as c_int, path.as_mut_ptr().cast(), path.len() as u32) };
    (len > 0).then(|| String::from_utf8_lossy(&path[..len as usize]).into_owned())
}

/// The kernel's name, completed from the executable's if it was cut short.
fn full_name(short: &[u8], exe_path: &str) -> String {
    let file = exe_path.rsplit('/').next().unwrap_or_default();
    if short.len() == NAME_BYTES && file.as_bytes().starts_with(short) {
        file.to_owned()
    } else {
        String::from_utf8_lossy(short).into_owned()
    }
}

/// The outermost app that an executable is part of, such as `Safari.app`.
pub fn app_bundle(exe_path: &str) -> Option<&str> {
    Path::new(exe_path)
        .parent()?
        .components()
        .find_map(|component| match component {
            Component::Normal(name) => name.to_str().filter(|name| name.ends_with(".app")),
            _ => None,
        })
}

/// The arguments, joined by spaces. `None` if we may not read them.
fn read_cmdline(pid: Pid) -> Option<String> {
    let mut max: c_int = 0;
    sysctl_by_name(c"kern.argmax", &mut max).ok()?;
    let mut buf = vec![0u8; max as usize];
    let len = sysctl(
        &mut [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as c_int],
        &mut buf,
    )
    .ok()?;
    arguments(&buf[..len]).map(cmdline_to_string)
}

/// The NUL-separated arguments in a `KERN_PROCARGS2` answer: their number, the
/// executable's path, padding, the arguments, and then the environment, which
/// is left out because environments hold secrets.
fn arguments(answer: &[u8]) -> Option<&[u8]> {
    let (count, rest) = answer.split_first_chunk::<{ size_of::<c_int>() }>()?;
    let count = c_int::from_ne_bytes(*count) as usize;
    let path_end = rest.iter().position(|&b| b == 0)?;
    let padding = rest[path_end..].iter().position(|&b| b != 0)?;
    let start = path_end + padding;
    let len: usize = rest[start..]
        .split_inclusive(|&b| b == 0)
        .take(count)
        .map(<[u8]>::len)
        .sum();
    Some(&rest[start..start + len])
}

fn look_up_user(uid: u32) -> Option<String> {
    // SAFETY: all zeros is a valid `passwd`.
    let mut passwd: libc::passwd = unsafe { zeroed() };
    let mut buf: [c_char; PASSWD_BUF_BYTES] = [0; PASSWD_BUF_BYTES];
    let mut found = std::ptr::null_mut();
    // SAFETY: every pointer is valid and `buf` is as long as stated.
    let status =
        unsafe { libc::getpwuid_r(uid, &mut passwd, buf.as_mut_ptr(), buf.len(), &mut found) };
    if status != 0 || found.is_null() {
        return None;
    }
    // SAFETY: on success `pw_name` is a C string inside `buf`.
    let name = unsafe { CStr::from_ptr(passwd.pw_name) };
    Some(name.to_string_lossy().into_owned())
}

// ------------------------------------------------------------------ helpers

fn percentage(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        return 0.0;
    }
    (part as f64 * 100.0 / whole as f64) as f32
}

fn seconds_since_boot() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid pointer. This clock exists on every macOS and, unlike
    // `Instant`, keeps going while the machine sleeps.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    now.tv_sec as u64
}

/// Fills `out` with the kernel's answer and returns its length in bytes.
/// `T` must be valid for any bytes, as the structures and integers here are.
fn sysctl<T: Copy>(name: &mut [c_int], out: &mut [T]) -> io::Result<usize> {
    let mut len = size_of_val(out);
    // SAFETY: both buffers are as long as stated, and nothing is set.
    let status = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name.len() as u32,
            out.as_mut_ptr().cast::<c_void>(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status == 0 {
        Ok(len)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Like `sysctl`, for one value that has a name.
fn sysctl_by_name<T: Copy>(name: &CStr, out: &mut T) -> Result<()> {
    let mut len = size_of::<T>();
    // SAFETY: `out` is `len` bytes long, and nothing is set.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::from_mut(out).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("reading {name:?}"));
    }
    if len != size_of::<T>() {
        bail!("{name:?} is {len} bytes long, not {}", size_of::<T>());
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::mem::offset_of;
    use std::process::Command;

    /// The numbers that a C program prints, built with the SDK's headers.
    pub(in crate::platform) fn sdk_says(name: &str, program: &str) -> Vec<usize> {
        let dir = std::env::temp_dir().join(format!("sysmon-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (source, binary) = (dir.join("layout.c"), dir.join("layout"));
        std::fs::write(&source, program).unwrap();
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x86_64"
        };
        let compiled = Command::new("cc")
            .args(["-arch", arch, "-o"])
            .args([&binary, &source])
            .status();
        assert!(compiled.unwrap().success());
        let output = Command::new(&binary).output().unwrap().stdout;
        std::fs::remove_dir_all(&dir).unwrap();
        String::from_utf8(output)
            .unwrap()
            .split(' ')
            .map(|number| number.parse().unwrap())
            .collect()
    }

    /// `KinfoProc` is written by hand; the SDK's compiler knows the truth.
    #[test]
    fn the_process_structure_matches_the_sdk() {
        let ours = [
            size_of::<KinfoProc>(),
            offset_of!(KinfoProc, p_starttime),
            offset_of!(KinfoProc, p_stat),
            offset_of!(KinfoProc, p_pid),
            offset_of!(KinfoProc, p_comm),
            offset_of!(KinfoProc, cr_uid),
            offset_of!(KinfoProc, e_ppid),
        ];
        let sdk = sdk_says(
            "process",
            r#"
            #include <stddef.h>
            #include <stdio.h>
            #include <sys/sysctl.h>
            #define AT(field) offsetof(struct kinfo_proc, field)
            int main(void) {
                printf("%zu %zu %zu %zu %zu %zu %zu", sizeof(struct kinfo_proc),
                       AT(kp_proc.p_starttime), AT(kp_proc.p_stat), AT(kp_proc.p_pid),
                       AT(kp_proc.p_comm), AT(kp_eproc.e_ucred.cr_uid), AT(kp_eproc.e_ppid));
            }"#,
        );
        assert_eq!(sdk, ours);
    }

    #[test]
    fn an_answer_that_is_cut_short_gives_no_arguments_past_its_end() {
        let count = 3i32.to_ne_bytes();
        let answer = [&count[..], b"/bin/x\0\0\0x\0-v"].concat();

        assert_eq!(arguments(&answer), Some(&b"x\0-v"[..]));
        assert_eq!(arguments(&count), None);
        assert_eq!(arguments(b""), None);
    }
}
