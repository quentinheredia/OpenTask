//! Raw counters become rates: CPU % from CPU time, bytes per second from byte
//! counters, keyed by `ProcessKey` so a reused PID never inherits a stranger's
//! history.

use sysmon_core::rates::{RateTracker, RawCounters};
use sysmon_core::ProcessKey;

const MS: u64 = 1_000_000;

fn key(pid: u32, start_time_ticks: u64) -> ProcessKey {
    ProcessKey {
        pid,
        start_time_ticks,
    }
}

fn counters(cpu_time_ns: u64, disk_read_bytes: u64) -> RawCounters {
    RawCounters {
        cpu_time_ns,
        disk_read_bytes,
        ..RawCounters::default()
    }
}

#[test]
fn fifty_ms_of_cpu_in_500_ms_is_ten_percent_of_one_core() {
    let mut tracker = RateTracker::with_capacity(16);
    let process = key(42, 100);

    tracker.begin_sample(0);
    tracker.update(process, counters(1_000 * MS, 0));
    tracker.end_sample();

    tracker.begin_sample(500 * MS);
    let rates = tracker.update(process, counters(1_050 * MS, 0));
    tracker.end_sample();

    assert!(
        (rates.cpu_percent - 10.0).abs() < 1e-4,
        "{}",
        rates.cpu_percent
    );
}

#[test]
fn byte_counters_become_bytes_per_second() {
    let mut tracker = RateTracker::with_capacity(16);
    let process = key(42, 100);

    tracker.begin_sample(0);
    tracker.update(process, counters(0, 10_000));
    tracker.end_sample();

    tracker.begin_sample(500 * MS);
    let rates = tracker.update(process, counters(0, 10_000 + 2_048));
    tracker.end_sample();

    assert_eq!(rates.disk_read_bps, 4_096);
}

#[test]
fn a_process_seen_for_the_first_time_has_no_rate_yet() {
    let mut tracker = RateTracker::with_capacity(16);
    tracker.begin_sample(500 * MS);
    let rates = tracker.update(key(7, 1), counters(9_999 * MS, 1 << 30));

    assert_eq!(rates.cpu_percent, 0.0);
    assert_eq!(rates.disk_read_bps, 0);
}

#[test]
fn a_reused_pid_starts_from_zero_instead_of_a_negative_rate() {
    let mut tracker = RateTracker::with_capacity(16);

    tracker.begin_sample(0);
    tracker.update(key(42, 100), counters(5_000 * MS, 1 << 30));
    tracker.end_sample();

    // PID 42 exited and was reused: same pid, new start time, small counters.
    tracker.begin_sample(500 * MS);
    let rates = tracker.update(key(42, 900), counters(10 * MS, 4_096));
    tracker.end_sample();

    assert_eq!(rates.cpu_percent, 0.0);
    assert_eq!(rates.disk_read_bps, 0);
}

#[test]
fn a_counter_that_goes_backwards_reads_as_zero_not_a_huge_rate() {
    let mut tracker = RateTracker::with_capacity(16);
    let process = key(42, 100);

    tracker.begin_sample(0);
    tracker.update(process, counters(5_000 * MS, 1 << 30));
    tracker.end_sample();

    tracker.begin_sample(500 * MS);
    let rates = tracker.update(process, counters(4_000 * MS, 1_000));
    tracker.end_sample();

    assert_eq!(rates.cpu_percent, 0.0);
    assert_eq!(rates.disk_read_bps, 0);
}

#[test]
fn processes_missing_from_a_sample_are_forgotten() {
    let mut tracker = RateTracker::with_capacity(16);
    tracker.begin_sample(0);
    tracker.update(key(1, 1), counters(0, 0));
    tracker.update(key(2, 2), counters(0, 0));
    tracker.end_sample();
    assert_eq!(tracker.len(), 2);

    tracker.begin_sample(500 * MS);
    tracker.update(key(1, 1), counters(0, 0));
    tracker.end_sample();

    assert_eq!(tracker.len(), 1);
}
