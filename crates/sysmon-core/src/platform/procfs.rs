//! Byte-slice parsers for `/proc` and `/sys` files, shared by the Linux probe
//! and the Android Tier 2 helper (system.md §4).
//!
//! Nothing here allocates except where noted, and nothing touches the OS: the
//! caller reads a file into its scratch buffer and passes the bytes in. That
//! is also why this module compiles on every target, so its tests run anywhere.

use std::net::{IpAddr, SocketAddr};

use thiserror::Error;

use crate::model::{SocketInfo, SocketProtocol, TcpState};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProcfsError {
    #[error("{file}: missing or malformed `{field}`")]
    Missing {
        file: &'static str,
        field: &'static str,
    },
}

fn missing(file: &'static str, field: &'static str) -> ProcfsError {
    ProcfsError::Missing { file, field }
}

/// ASCII decimal to `u64`, with no sign, no whitespace, and no allocation.
pub fn parse_u64(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0u64, |acc, &b| {
        let digit = b.wrapping_sub(b'0');
        (digit < 10)
            .then_some(())
            .and_then(|()| acc.checked_mul(10)?.checked_add(u64::from(digit)))
    })
}

/// Whitespace-separated fields of a line, without allocating.
pub fn fields(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|b| b.is_ascii_whitespace())
        .filter(|field| !field.is_empty())
}

fn lines(buf: &[u8]) -> impl Iterator<Item = &[u8]> {
    buf.split(|&b| b == b'\n')
}

// ---------------------------------------------------------------- /proc/stat

/// One `cpu` line of `/proc/stat`, in clock ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuTimes {
    /// Ticks spent doing work (everything but idle and iowait).
    pub fn busy(&self) -> u64 {
        self.user + self.nice + self.system + self.irq + self.softirq + self.steal
    }

    pub fn total(&self) -> u64 {
        self.busy() + self.idle + self.iowait
    }

    fn from_fields<'a>(mut values: impl Iterator<Item = &'a [u8]>) -> Option<Self> {
        let mut next = || values.next().and_then(parse_u64);
        Some(Self {
            user: next()?,
            nice: next()?,
            system: next()?,
            idle: next()?,
            // Fields added in later kernels; absent means zero.
            iowait: next().unwrap_or(0),
            irq: next().unwrap_or(0),
            softirq: next().unwrap_or(0),
            steal: next().unwrap_or(0),
        })
    }
}

/// Parses `/proc/stat` into the aggregate line and one entry per core.
/// `per_core` is cleared and refilled, so its allocation is reused.
pub fn parse_proc_stat(
    buf: &[u8],
    total: &mut CpuTimes,
    per_core: &mut Vec<CpuTimes>,
) -> Result<(), ProcfsError> {
    per_core.clear();
    let mut saw_total = false;
    for line in lines(buf) {
        let mut parts = fields(line);
        let Some(label) = parts.next() else { continue };
        if !label.starts_with(b"cpu") {
            // The cpu lines come first; the rest of the file is not needed.
            break;
        }
        let times = CpuTimes::from_fields(parts).ok_or(missing("/proc/stat", "cpu"))?;
        if label == b"cpu" {
            *total = times;
            saw_total = true;
        } else {
            per_core.push(times);
        }
    }
    saw_total.then_some(()).ok_or(missing("/proc/stat", "cpu"))
}

/// CPU usage between two samples of the same `cpu` line, in percent.
pub fn cpu_percent(before: &CpuTimes, after: &CpuTimes) -> f32 {
    let total = after.total().saturating_sub(before.total());
    if total == 0 {
        return 0.0;
    }
    let busy = after.busy().saturating_sub(before.busy());
    (busy as f64 * 100.0 / total as f64) as f32
}

// ------------------------------------------------------------- /proc/meminfo

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemInfo {
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub available_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_free_bytes: u64,
}

/// Parses `/proc/meminfo`. Kernels before 3.14 have no `MemAvailable`; it is
/// then estimated as free + buffers + cached.
pub fn parse_meminfo(buf: &[u8]) -> Result<MemInfo, ProcfsError> {
    let mut total = None;
    let (mut free, mut available, mut buffers, mut cached) = (0, None, 0, 0);
    let (mut swap_total, mut swap_free) = (0, 0);
    for line in lines(buf) {
        let mut parts = fields(line);
        let (Some(label), Some(value)) = (parts.next(), parts.next().and_then(parse_u64)) else {
            continue;
        };
        let bytes = value * 1024;
        match label {
            b"MemTotal:" => total = Some(bytes),
            b"MemFree:" => free = bytes,
            b"MemAvailable:" => available = Some(bytes),
            b"Buffers:" => buffers = bytes,
            b"Cached:" => cached = bytes,
            b"SwapTotal:" => swap_total = bytes,
            b"SwapFree:" => swap_free = bytes,
            _ => {}
        }
    }
    Ok(MemInfo {
        total_bytes: total.ok_or(missing("/proc/meminfo", "MemTotal"))?,
        free_bytes: free,
        available_bytes: available.unwrap_or(free + buffers + cached),
        swap_total_bytes: swap_total,
        swap_free_bytes: swap_free,
    })
}

// -------------------------------------------------------------- /proc/uptime

/// Whole seconds since boot, from `/proc/uptime`.
pub fn parse_uptime(buf: &[u8]) -> Result<u64, ProcfsError> {
    fields(buf)
        .next()
        .and_then(|seconds| seconds.split(|&b| b == b'.').next())
        .and_then(parse_u64)
        .ok_or(missing("/proc/uptime", "uptime"))
}

// ------------------------------------------- /sys/class/thermal/thermal_zone*

/// `/sys/class/thermal/thermal_zoneN/temp` (millidegrees Celsius) in degrees.
pub fn parse_thermal_millidegrees(buf: &[u8]) -> Option<f32> {
    let digits = fields(buf).next()?;
    let (negative, digits) = match digits.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, digits),
    };
    let millidegrees = parse_u64(digits)? as f32;
    Some(
        if negative {
            -millidegrees
        } else {
            millidegrees
        } / 1000.0,
    )
}

// ---------------------------------------------------------- /proc/[pid]/stat

/// The fields of `/proc/[pid]/stat` the probe uses (proc(5) numbering).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PidStat {
    /// Field 3, raw kernel state; see `normalize_state`.
    pub state: u8,
    /// Field 4.
    pub ppid: u32,
    /// Field 14, clock ticks.
    pub utime: u64,
    /// Field 15, clock ticks.
    pub stime: u64,
    /// Field 20.
    pub num_threads: u32,
    /// Field 22, clock ticks after boot. Together with the PID, unique.
    pub starttime: u64,
    /// Field 23, bytes.
    pub vsize: u64,
    /// Field 24, pages.
    pub rss_pages: u64,
}

/// Parses `/proc/[pid]/stat`. `comm` (field 2) may contain spaces and `)`,
/// so fields are counted from the last `)`.
pub fn parse_pid_stat(buf: &[u8]) -> Result<PidStat, ProcfsError> {
    const FILE: &str = "/proc/[pid]/stat";
    let close = buf
        .iter()
        .rposition(|&b| b == b')')
        .ok_or(missing(FILE, "comm"))?;
    // After ')' the fields start at 3, so field n is at index n - 3.
    let mut rest = fields(&buf[close + 1..]).enumerate();
    let mut field = |n: usize| -> Result<&[u8], ProcfsError> {
        rest.find(|&(index, _)| index == n - 3)
            .map(|(_, value)| value)
            .ok_or(missing(FILE, "field"))
    };
    let number = |value: &[u8]| parse_u64(value).ok_or(missing(FILE, "number"));

    let state = *field(3)?.first().ok_or(missing(FILE, "state"))?;
    let ppid = number(field(4)?)? as u32;
    let utime = number(field(14)?)?;
    let stime = number(field(15)?)?;
    let num_threads = number(field(20)?)? as u32;
    let starttime = number(field(22)?)?;
    let vsize = number(field(23)?)?;
    let rss_pages = number(field(24)?)?;
    Ok(PidStat {
        state,
        ppid,
        utime,
        stime,
        num_threads,
        starttime,
        vsize,
        rss_pages,
    })
}

/// `comm` from `/proc/[pid]/stat`: between the first `(` and the last `)`.
pub fn pid_stat_comm(buf: &[u8]) -> Option<&[u8]> {
    let open = buf.iter().position(|&b| b == b'(')?;
    let close = buf.iter().rposition(|&b| b == b')')?;
    (open < close).then(|| &buf[open + 1..close])
}

/// Maps a kernel state letter onto the model's four: R, S, T, Z.
pub fn normalize_state(kernel_state: u8) -> u8 {
    match kernel_state {
        b'R' => b'R',
        b'T' | b't' => b'T',
        b'Z' | b'X' | b'x' => b'Z',
        // S, D (uninterruptible), I (idle), W, K, P: not running, not stopped.
        _ => b'S',
    }
}

// ------------------------------------------------------------ /proc/[pid]/io

/// Bytes the process caused to be fetched from or sent to storage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PidIo {
    pub read_bytes: u64,
    pub write_bytes: u64,
}

/// Parses `/proc/[pid]/io`. Uses `read_bytes`/`write_bytes` (storage I/O),
/// not `rchar`/`wchar`, which also count page-cache hits and pipes.
pub fn parse_pid_io(buf: &[u8]) -> Result<PidIo, ProcfsError> {
    const FILE: &str = "/proc/[pid]/io";
    let (mut read_bytes, mut write_bytes) = (None, None);
    for line in lines(buf) {
        let mut parts = fields(line);
        match (parts.next(), parts.next().and_then(parse_u64)) {
            (Some(b"read_bytes:"), Some(value)) => read_bytes = Some(value),
            (Some(b"write_bytes:"), Some(value)) => write_bytes = Some(value),
            _ => {}
        }
    }
    Ok(PidIo {
        read_bytes: read_bytes.ok_or(missing(FILE, "read_bytes"))?,
        write_bytes: write_bytes.ok_or(missing(FILE, "write_bytes"))?,
    })
}

// -------------------------------------------------------- /proc/[pid]/status

/// The effective capability mask (`CapEff:`, hex) from `/proc/[pid]/status`.
pub fn parse_status_cap_eff(buf: &[u8]) -> Option<u64> {
    lines(buf).find_map(|line| {
        let mut parts = fields(line);
        (parts.next()? == b"CapEff:")
            .then(|| parts.next())
            .flatten()
            .and_then(|hex| u64::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok())
    })
}

/// The real uid (first `Uid:` value) from `/proc/[pid]/status`.
pub fn parse_status_uid(buf: &[u8]) -> Option<u32> {
    lines(buf).find_map(|line| {
        let mut parts = fields(line);
        (parts.next()? == b"Uid:")
            .then(|| parts.next().and_then(parse_u64))
            .flatten()
            .map(|uid| uid as u32)
    })
}

// ------------------------------------------------------------- cold path only
//
// The functions below allocate. They run once per new process, or when a
// person inspects one, never per tick.

/// The sockets in a `/proc/[pid]/net/{tcp,tcp6,udp,udp6}` file, each with the
/// inode that `/proc/[pid]/fd` links name. Rows that do not parse (the header)
/// are skipped.
pub fn parse_net_sockets(buf: &[u8], protocol: SocketProtocol) -> Vec<(u64, SocketInfo)> {
    let has_state = matches!(protocol, SocketProtocol::Tcp | SocketProtocol::Tcp6);
    lines(buf)
        .filter_map(|line| {
            // sl local remote st tx:rx tr:when retrnsmt uid timeout inode
            let mut parts = fields(line).skip(1);
            let local = parse_net_address(parts.next()?)?;
            let remote = parse_net_address(parts.next()?)?;
            let state = parts.next()?;
            let inode = parse_u64(parts.nth(5)?)?;
            let connected = remote.port() != 0 || !remote.ip().is_unspecified();
            Some((
                inode,
                SocketInfo {
                    protocol,
                    local_addr: local.to_string(),
                    remote_addr: connected.then(|| remote.to_string()),
                    state: if has_state {
                        Some(tcp_state(parse_hex(state)?))
                    } else {
                        None
                    },
                },
            ))
        })
        .collect()
}

/// The user whose established connection from `local` to `remote` a
/// `/proc/net/tcp` file lists.
pub fn parse_net_tcp_uid(buf: &[u8], local: SocketAddr, remote: SocketAddr) -> Option<u32> {
    lines(buf).find_map(|line| {
        let mut parts = fields(line).skip(1);
        let is_it = parse_net_address(parts.next()?)? == local
            && parse_net_address(parts.next()?)? == remote
            && tcp_state(parse_hex(parts.next()?)?) == TcpState::Established;
        // Then tx:rx, tr:when and retrnsmt.
        let uid = parse_u64(parts.nth(3)?)?;
        is_it.then_some(u32::try_from(uid).ok()?)
    })
}

fn parse_hex(digits: &[u8]) -> Option<u32> {
    u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
}

/// `0100007F:1F90`: the address as 32-bit words in host byte order, then the
/// port as a plain number.
fn parse_net_address(text: &[u8]) -> Option<SocketAddr> {
    let colon = text.iter().position(|&b| b == b':')?;
    let port = u16::try_from(parse_hex(&text[colon + 1..])?).ok()?;
    let mut words = text[..colon].chunks(8).map(parse_hex);
    let ip = match colon {
        8 => IpAddr::from(words.next()??.to_ne_bytes()),
        32 => {
            let mut octets = [0u8; 16];
            for (index, word) in words.enumerate() {
                octets[index * 4..][..4].copy_from_slice(&word?.to_ne_bytes());
            }
            IpAddr::from(octets)
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

/// Linux's `TCP_*` numbers (include/net/tcp_states.h).
fn tcp_state(kernel_state: u32) -> TcpState {
    match kernel_state {
        1 => TcpState::Established,
        2 => TcpState::SynSent,
        3 | 12 => TcpState::SynReceived,
        4 => TcpState::FinWait1,
        5 => TcpState::FinWait2,
        6 => TcpState::TimeWait,
        8 => TcpState::CloseWait,
        9 => TcpState::LastAck,
        10 => TcpState::Listen,
        11 => TcpState::Closing,
        _ => TcpState::Closed,
    }
}

/// The user name for `uid` in an `/etc/passwd` file.
pub fn parse_passwd_name(passwd: &[u8], uid: u32) -> Option<&[u8]> {
    lines(passwd)
        .filter(|line| !line.starts_with(b"#"))
        .find_map(|line| {
            let mut parts = line.split(|&b| b == b':');
            let name = parts.next()?;
            let uid_field = parts.nth(1)?;
            (parse_u64(uid_field)? == u64::from(uid)).then_some(name)
        })
}

/// `/proc/[pid]/cmdline` (NUL-separated arguments) joined by spaces.
/// Kernel threads have an empty cmdline.
pub fn cmdline_to_string(buf: &[u8]) -> String {
    let end = buf.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let joined: Vec<u8> = buf[..end]
        .iter()
        .map(|&b| if b == 0 { b' ' } else { b })
        .collect();
    String::from_utf8_lossy(&joined).into_owned()
}

/// The container or service a process belongs to, from `/proc/[pid]/cgroup`:
/// `docker/<12-hex>`, `podman/<id>`, `containerd/<id>`, `crio/<id>`, or a
/// systemd `<unit>.service`. `None` for login sessions and the root cgroup.
pub fn cgroup_group(buf: &[u8]) -> Option<String> {
    // "hierarchy:controllers:path". cgroup v2's unified line has no controllers.
    let paths = || {
        lines(buf).filter_map(|line| {
            let mut parts = line.splitn(3, |&b| b == b':');
            let _hierarchy = parts.next()?;
            let controllers = parts.next()?;
            Some((controllers.is_empty(), parts.next()?))
        })
    };
    let path = paths()
        .find(|&(unified, _)| unified)
        .or_else(|| paths().next())?
        .1;

    let components: Vec<&[u8]> = path
        .split(|&b| b == b'/')
        .filter(|c| !c.is_empty())
        .collect();
    for (index, component) in components.iter().enumerate().rev() {
        if let Some(group) = container_scope(component) {
            return Some(group);
        }
        let parent = index.checked_sub(1).map(|i| components[i]);
        if parent == Some(b"docker".as_slice()) && is_container_id(component) {
            return Some(format!("docker/{}", short_id(component)));
        }
        if component.ends_with(b".service") {
            return Some(String::from_utf8_lossy(component).into_owned());
        }
    }
    None
}

/// `docker-<id>.scope`, `libpod-<id>.scope`, `cri-containerd-<id>.scope`, `crio-<id>.scope`.
fn container_scope(component: &[u8]) -> Option<String> {
    const RUNTIMES: [(&[u8], &str); 4] = [
        (b"docker-", "docker"),
        (b"libpod-", "podman"),
        (b"cri-containerd-", "containerd"),
        (b"crio-", "crio"),
    ];
    let scope = component.strip_suffix(b".scope")?;
    RUNTIMES.iter().find_map(|(prefix, runtime)| {
        let id = scope.strip_prefix(*prefix)?;
        is_container_id(id).then(|| format!("{runtime}/{}", short_id(id)))
    })
}

fn is_container_id(id: &[u8]) -> bool {
    id.len() == 64 && id.iter().all(u8::is_ascii_hexdigit)
}

fn short_id(id: &[u8]) -> &str {
    std::str::from_utf8(&id[..12]).expect("checked hex digits")
}

// ------------------------------------------------- samplers shared by probes

/// System CPU % between consecutive `/proc/stat` readings. Its buffers are
/// reused, so sampling allocates nothing once the core count is stable.
#[derive(Debug, Default)]
pub struct CpuSampler {
    before: CpuTimes,
    cores_before: Vec<CpuTimes>,
    cores_now: Vec<CpuTimes>,
}

impl CpuSampler {
    /// Takes the first reading, so the first `sample` covers the time since now.
    pub fn baseline(&mut self, proc_stat: &[u8]) -> Result<(), ProcfsError> {
        parse_proc_stat(proc_stat, &mut self.before, &mut self.cores_before)
    }

    /// Writes total and per-core CPU % since the previous reading into `system`.
    pub fn sample(
        &mut self,
        proc_stat: &[u8],
        system: &mut crate::model::SystemMetrics,
    ) -> Result<(), ProcfsError> {
        let mut now = CpuTimes::default();
        parse_proc_stat(proc_stat, &mut now, &mut self.cores_now)?;
        system.cpu_total_percent = cpu_percent(&self.before, &now);
        system
            .cpu_per_core_percent
            .resize(self.cores_now.len(), 0.0);
        for (index, (percent, core_now)) in system
            .cpu_per_core_percent
            .iter_mut()
            .zip(&self.cores_now)
            .enumerate()
        {
            // A core that came online since the last reading has no interval yet.
            *percent = self
                .cores_before
                .get(index)
                .map_or(0.0, |core_before| cpu_percent(core_before, core_now));
        }
        self.before = now;
        self.cores_before.clone_from(&self.cores_now);
        Ok(())
    }
}

/// Copies `/proc/meminfo` totals into `system`; used = total − available.
pub fn fill_memory(mem: &MemInfo, system: &mut crate::model::SystemMetrics) {
    system.mem_total_bytes = mem.total_bytes;
    system.mem_available_bytes = mem.available_bytes.min(mem.total_bytes);
    system.mem_used_bytes = mem.total_bytes - system.mem_available_bytes;
    system.swap_total_bytes = mem.swap_total_bytes;
    system.swap_used_bytes = mem.swap_total_bytes.saturating_sub(mem.swap_free_bytes);
}
