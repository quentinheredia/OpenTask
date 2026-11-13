//! `/proc/[pid]/stat` and `/proc/[pid]/io` parse from raw bytes. Fixtures, so
//! this runs on any host.

use sysmon_core::platform::procfs::{normalize_state, parse_pid_io, parse_pid_stat, pid_stat_comm};

// A comm with spaces and a ')' inside it: only the last ')' ends it.
const PID_STAT: &[u8] = b"4242 (tmux: server) x) S 1 4242 4242 0 -1 4194560 2836 0 0 0 1234 567 0 0 20 0 3 0 98765 123456789 2048 18446744073709551615 1 1 0 0 0 0 0 3670016 134433283 0 0 0 17 3 0 0 0 0 0\n";

const PID_IO: &[u8] = b"rchar: 7000000
wchar: 3000000
syscr: 1200
syscw: 800
read_bytes: 409600
write_bytes: 8192
cancelled_write_bytes: 0
";

#[test]
fn pid_stat_fields_are_counted_after_the_last_parenthesis() {
    let stat = parse_pid_stat(PID_STAT).unwrap();

    assert_eq!(stat.state, b'S');
    assert_eq!(stat.ppid, 1);
    assert_eq!(stat.utime, 1234, "field 14");
    assert_eq!(stat.stime, 567, "field 15");
    assert_eq!(stat.num_threads, 3, "field 20");
    assert_eq!(stat.starttime, 98_765, "field 22");
    assert_eq!(stat.vsize, 123_456_789, "field 23");
    assert_eq!(stat.rss_pages, 2048, "field 24");
}

#[test]
fn pid_stat_comm_keeps_spaces_and_inner_parentheses() {
    assert_eq!(pid_stat_comm(PID_STAT), Some(&b"tmux: server) x"[..]));
}

#[test]
fn a_truncated_pid_stat_is_an_error() {
    assert!(parse_pid_stat(b"4242 (sh) S 1 4242").is_err());
}

#[test]
fn pid_io_reads_storage_bytes_not_cached_chars() {
    let io = parse_pid_io(PID_IO).unwrap();
    assert_eq!(io.read_bytes, 409_600);
    assert_eq!(io.write_bytes, 8_192);
}

#[test]
fn kernel_states_map_onto_the_model_four() {
    assert_eq!(normalize_state(b'R'), b'R');
    assert_eq!(
        normalize_state(b'D'),
        b'S',
        "uninterruptible sleep is asleep"
    );
    assert_eq!(normalize_state(b'I'), b'S', "idle kernel thread is asleep");
    assert_eq!(normalize_state(b't'), b'T', "traced is stopped");
    assert_eq!(normalize_state(b'X'), b'Z');
}
