//! `/proc` system files parse from raw bytes to the numbers the kernel wrote.
//! Fixtures, so this runs on any host.

use sysmon_core::platform::procfs::{
    cpu_percent, parse_meminfo, parse_proc_stat, parse_thermal_millidegrees, parse_uptime, CpuTimes,
};

const PROC_STAT: &[u8] = b"cpu  10132153 290696 3084719 46828483 16683 0 25195 0 175628 0
cpu0 1393280 32966 572056 13343292 6130 0 17875 0 23933 0
cpu1 1335834 21048 417451 13512049 3378 0 1260 0 21541 0
intr 199292311 9 0 0
ctxt 6152381131
btime 1700000000
processes 1182016
procs_running 2
";

const MEMINFO: &[u8] = b"MemTotal:       16303428 kB
MemFree:         1201788 kB
MemAvailable:    9474392 kB
Buffers:          372176 kB
Cached:          7744800 kB
SwapCached:         1104 kB
SwapTotal:       2097148 kB
SwapFree:        2094076 kB
";

#[test]
fn proc_stat_gives_the_aggregate_and_every_core() {
    let mut total = CpuTimes::default();
    let mut cores = Vec::new();
    parse_proc_stat(PROC_STAT, &mut total, &mut cores).unwrap();

    assert_eq!(total.user, 10_132_153);
    assert_eq!(total.idle, 46_828_483);
    assert_eq!(total.steal, 0);
    assert_eq!(cores.len(), 2);
    assert_eq!(cores[1].system, 417_451);
    assert_eq!(cores[1].softirq, 1_260);
}

#[test]
fn proc_stat_reuses_the_per_core_buffer() {
    let mut total = CpuTimes::default();
    let mut cores = Vec::with_capacity(8);
    let capacity = cores.capacity();
    parse_proc_stat(PROC_STAT, &mut total, &mut cores).unwrap();
    parse_proc_stat(PROC_STAT, &mut total, &mut cores).unwrap();

    assert_eq!(cores.len(), 2, "cores are replaced, not appended");
    assert_eq!(cores.capacity(), capacity);
}

#[test]
fn cpu_percent_is_busy_time_over_total_time() {
    let before = CpuTimes {
        user: 100,
        idle: 900,
        ..CpuTimes::default()
    };
    let after = CpuTimes {
        user: 130,
        system: 20,
        idle: 950,
        ..CpuTimes::default()
    };
    // 50 busy of 100 elapsed ticks.
    assert_eq!(cpu_percent(&before, &after), 50.0);
    assert_eq!(
        cpu_percent(&after, &after),
        0.0,
        "no elapsed time, no usage"
    );
}

#[test]
fn meminfo_values_are_bytes() {
    let mem = parse_meminfo(MEMINFO).unwrap();

    assert_eq!(mem.total_bytes, 16_303_428 * 1024);
    assert_eq!(mem.available_bytes, 9_474_392 * 1024);
    assert_eq!(mem.swap_total_bytes, 2_097_148 * 1024);
    assert_eq!(mem.swap_free_bytes, 2_094_076 * 1024);
}

#[test]
fn meminfo_without_memavailable_estimates_it() {
    let old_kernel = b"MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 200 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n";
    let mem = parse_meminfo(old_kernel).unwrap();
    assert_eq!(mem.available_bytes, 350 * 1024);
}

#[test]
fn meminfo_without_memtotal_is_an_error() {
    assert!(parse_meminfo(b"MemFree: 100 kB\n").is_err());
}

#[test]
fn uptime_is_whole_seconds() {
    assert_eq!(parse_uptime(b"350735.47 234388.90\n").unwrap(), 350_735);
}

#[test]
fn thermal_zone_millidegrees_become_celsius() {
    assert_eq!(parse_thermal_millidegrees(b"48500\n"), Some(48.5));
    assert_eq!(parse_thermal_millidegrees(b"garbage"), None);
}
