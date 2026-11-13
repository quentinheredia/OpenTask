//! Byte-slice parsers for `/proc` and `/sys` files, shared by the Linux probe
//! and the Android Tier 2 helper (system.md §4).
//!
//! Nothing here allocates except where noted, and nothing touches the OS: the
//! caller reads a file into its scratch buffer and passes the bytes in. That
//! is also why this module compiles on every target, so its tests run anywhere.

use thiserror::Error;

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
