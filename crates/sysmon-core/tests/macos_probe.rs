//! The macOS probe against the machine running the test.
//!
//! Run it as an ordinary user and again as root (CI does both): what may be
//! read differs, and the tests check each side.
#![cfg(target_os = "macos")]

use std::fs::File;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::parent_id;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sysmon_core::platform::macos::{app_bundle, MacosProbe};
use sysmon_core::platform::{is_permission_denied, PlatformProbe};
use sysmon_core::{PrivilegeMode, ProcessDelta, ProcessKey, SocketProtocol, SystemMetrics};

const LAUNCHD: u32 = 1;
const MIB: usize = 1024 * 1024;

fn is_root() -> bool {
    // SAFETY: no arguments, cannot fail.
    unsafe { libc::geteuid() == 0 }
}

fn poll(probe: &mut MacosProbe) -> (SystemMetrics, Vec<ProcessDelta>) {
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::new();
    probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();
    (system, deltas)
}

fn find(deltas: &[ProcessDelta], pid: u32) -> ProcessDelta {
    *deltas
        .iter()
        .find(|d| d.key.pid == pid)
        .unwrap_or_else(|| panic!("pid {pid} is not listed"))
}

fn own(probe: &mut MacosProbe) -> ProcessDelta {
    find(&poll(probe).1, std::process::id())
}

/// A child that is killed and reaped when the test ends, however it ends.
struct Running(Child);

impl Running {
    fn start(command: &mut Command) -> Self {
        Self(command.stdout(Stdio::null()).spawn().unwrap())
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }

    fn signal(&self, signal: libc::c_int) {
        // SAFETY: the child is ours and not reaped yet.
        assert_eq!(unsafe { libc::kill(self.pid() as i32, signal) }, 0);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The state of `pid` once it is `want`, or after 2 s.
fn state_becomes(probe: &mut MacosProbe, pid: u32, want: char) -> char {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        // For a moment while it exits, a process is neither readable nor a
        // zombie yet, and is not listed.
        let (_, deltas) = poll(probe);
        let state = deltas
            .iter()
            .find(|d| d.key.pid == pid)
            .map_or(' ', ProcessDelta::state);
        if state == want || Instant::now() > deadline {
            return state;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_test_process_is_listed_with_its_memory_and_threads() {
    let me = own(&mut MacosProbe::new().unwrap());

    assert!(me.is_measured());
    assert!(me.rss_bytes > 0);
    assert!(me.virtual_bytes >= me.rss_bytes);
    assert!(me.thread_count >= 1);
    assert!(me.key.start_time_ticks > 0);
}

#[test]
fn each_process_is_listed_once() {
    let (_, deltas) = poll(&mut MacosProbe::new().unwrap());
    let mut pids: Vec<u32> = deltas.iter().map(|d| d.key.pid).collect();
    pids.sort_unstable();
    pids.dedup();

    assert_eq!(pids.len(), deltas.len());
    assert!(pids.contains(&LAUNCHD));
}

#[test]
fn an_ordinary_user_is_told_that_launchd_is_withheld_and_root_reads_it() {
    let mut probe = MacosProbe::new().unwrap();
    let launchd = find(&poll(&mut probe).1, LAUNCHD);
    let capabilities = probe.capabilities();

    assert_eq!(launchd.is_measured(), is_root());
    assert_eq!(launchd.rss_bytes > 0, is_root());
    assert_eq!(launchd.thread_count > 0, is_root());
    assert_eq!(capabilities.can_read_all_processes, is_root());
    assert_eq!(
        capabilities.privilege_mode == PrivilegeMode::ElevatedAdminOrRoot,
        is_root()
    );
}

#[test]
fn the_probe_claims_no_network_per_process() {
    let probe = MacosProbe::new().unwrap();
    assert!(!probe.capabilities().has_per_pid_network);
}

#[test]
fn system_metrics_come_from_the_kernel() {
    let mut probe = MacosProbe::new().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let (system, _) = poll(&mut probe);

    assert!(system.mem_used_bytes > 0);
    assert_eq!(
        system.mem_used_bytes + system.mem_available_bytes,
        system.mem_total_bytes
    );
    assert!(system.swap_used_bytes <= system.swap_total_bytes);
    assert_eq!(
        system.cpu_per_core_percent.len(),
        std::thread::available_parallelism().unwrap().get()
    );
    for percent in system
        .cpu_per_core_percent
        .iter()
        .chain([&system.cpu_total_percent])
    {
        assert!((0.0..=100.0).contains(percent), "{percent}%");
    }
    assert!(system.uptime_secs > 0);
}

#[test]
fn the_memory_total_and_uptime_agree_with_the_system_tools() {
    let sysctl = |name: &str| {
        let output = Command::new("sysctl").args(["-n", name]).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let (system, _) = poll(&mut MacosProbe::new().unwrap());
    // "{ sec = 1767045600, usec = 0 } Tue Dec 30 ..."
    let booted_at: u64 = sysctl("kern.boottime")
        .split([' ', ','])
        .find_map(|word| word.parse().ok())
        .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();

    assert_eq!(
        system.mem_total_bytes.to_string(),
        sysctl("hw.memsize").trim()
    );
    assert!(system.uptime_secs.abs_diff(now - booted_at) <= 2);
}

/// Per-process CPU time is in units of 125/3 ns on Apple Silicon. Read as
/// nanoseconds, a full core would show as 2.4%.
#[test]
fn a_child_that_keeps_one_core_busy_reads_as_about_one_core() {
    let mut probe = MacosProbe::new().unwrap();
    let busy = Running::start(&mut Command::new("yes"));
    poll(&mut probe);
    std::thread::sleep(Duration::from_millis(1_000));
    let (system, deltas) = poll(&mut probe);
    let child = find(&deltas, busy.pid());

    // Less than a full core where the machine is shared with other tests.
    assert!(
        (30.0..=115.0).contains(&child.cpu_usage_percent),
        "{}%",
        child.cpu_usage_percent
    );
    assert!(system.cpu_total_percent > 0.0);
}

#[test]
fn memory_that_is_touched_shows_up_as_resident() {
    const ALLOCATED: usize = 64 * MIB;
    let mut probe = MacosProbe::new().unwrap();
    let before = own(&mut probe).rss_bytes;
    let block = std::hint::black_box(vec![1u8; ALLOCATED]);
    let after = own(&mut probe).rss_bytes;
    drop(block);

    let grown = after.saturating_sub(before);
    assert!(grown > ALLOCATED as u64 * 9 / 10, "grew by {grown} bytes");
}

#[test]
fn bytes_written_to_disk_are_counted() {
    const WRITTEN: usize = 32 * MIB;
    let path = std::env::temp_dir().join(format!("sysmon-disk-{}", std::process::id()));
    let mut probe = MacosProbe::new().unwrap();
    own(&mut probe);
    let started = Instant::now();
    let mut file = File::create(&path).unwrap();
    file.write_all(&vec![7u8; WRITTEN]).unwrap();
    file.sync_all().unwrap();
    // The probe times itself; a longer interval makes the difference small.
    std::thread::sleep(Duration::from_millis(500));
    let rate = own(&mut probe).disk_write_bps;
    let seconds = started.elapsed().as_secs_f64();
    std::fs::remove_file(&path).unwrap();

    let counted = rate as f64 * seconds;
    assert!(
        counted > WRITTEN as f64 * 0.9 && counted < WRITTEN as f64 * 2.0,
        "{counted} bytes counted"
    );
}

#[test]
fn sleeping_stopped_and_zombie_children_have_their_states() {
    let mut probe = MacosProbe::new().unwrap();
    let child = Running::start(Command::new("sleep").arg("30"));

    assert_eq!(state_becomes(&mut probe, child.pid(), 'S'), 'S');
    child.signal(libc::SIGSTOP);
    assert_eq!(state_becomes(&mut probe, child.pid(), 'T'), 'T');
    child.signal(libc::SIGCONT);
    assert_eq!(state_becomes(&mut probe, child.pid(), 'S'), 'S');
    child.signal(libc::SIGKILL); // and not reaped yet
    assert_eq!(state_becomes(&mut probe, child.pid(), 'Z'), 'Z');
}

#[test]
fn the_same_process_keeps_the_same_key() {
    let mut probe = MacosProbe::new().unwrap();
    assert_eq!(own(&mut probe).key, own(&mut probe).key);
}

#[test]
fn static_info_of_the_test_process_is_complete() {
    let mut probe = MacosProbe::new().unwrap();
    let key = own(&mut probe).key;
    let info = probe.fetch_static_process_info(key).unwrap();
    let exe = std::env::current_exe().unwrap();
    let whoami = Command::new("whoami").output().unwrap().stdout;

    assert_eq!(info.key, key);
    assert_eq!(info.exe_path, exe.to_string_lossy());
    // Longer than the 16 characters that the kernel keeps of a name.
    assert_eq!(info.name, exe.file_name().unwrap().to_string_lossy());
    assert_eq!(info.parent_pid, parent_id());
    assert_eq!(info.user, String::from_utf8(whoami).unwrap().trim());
    assert_eq!(info.group_or_container, None);
}

#[test]
fn launchd_has_a_name_a_path_and_a_user_for_everyone() {
    let mut probe = MacosProbe::new().unwrap();
    let key = find(&poll(&mut probe).1, LAUNCHD).key;
    let info = probe.fetch_static_process_info(key).unwrap();

    assert_eq!(info.name, "launchd");
    assert_eq!(info.exe_path, "/sbin/launchd");
    assert_eq!(info.user, "root");
}

/// The kernel returns the environment right after the arguments, and
/// environments hold secrets. Checked on this process because the kernel
/// leaves out the environment of the programs that come with macOS.
#[test]
fn the_command_line_has_nothing_of_the_environment() {
    let mut probe = MacosProbe::new().unwrap();
    let key = own(&mut probe).key;
    let info = probe.fetch_static_process_info(key).unwrap();
    let arguments: Vec<String> = std::env::args().collect();

    assert!(std::env::vars().count() > 0);
    assert_eq!(info.cmdline, arguments.join(" "));
}

#[test]
fn the_command_line_has_every_argument_even_empty_ones() {
    let mut probe = MacosProbe::new().unwrap();
    let child =
        Running::start(Command::new("/bin/sh").args(["-c", "sleep 30; true", "", "last argument"]));
    std::thread::sleep(Duration::from_millis(200)); // until it has called exec
    let key = find(&poll(&mut probe).1, child.pid()).key;
    let info = probe.fetch_static_process_info(key).unwrap();

    assert_eq!(info.cmdline, "/bin/sh -c sleep 30; true  last argument");
}

#[test]
fn static_info_of_a_reused_pid_is_refused() {
    let mut probe = MacosProbe::new().unwrap();
    let key = own(&mut probe).key;
    let earlier = ProcessKey {
        start_time_ticks: key.start_time_ticks - 1,
        ..key
    };

    assert!(probe.fetch_static_process_info(earlier).is_err());
}

#[test]
fn the_details_of_another_users_process_are_refused_unless_root_asks() {
    let mut probe = MacosProbe::new().unwrap();
    let key = find(&poll(&mut probe).1, LAUNCHD).key;

    match probe.fetch_process_details(key) {
        Ok(details) => {
            assert!(is_root());
            assert!(!details.threads.is_empty());
            assert!(details.sockets.is_some());
        }
        Err(err) => {
            assert!(!is_root(), "{err:#}");
            assert!(is_permission_denied(&err), "{err:#}");
        }
    }
}

#[test]
fn a_zombie_has_no_threads_or_sockets_which_is_not_an_error() {
    let mut probe = MacosProbe::new().unwrap();
    let child = Running::start(Command::new("sleep").arg("30"));
    let key = find(&poll(&mut probe).1, child.pid()).key;
    child.signal(libc::SIGKILL);
    assert_eq!(state_becomes(&mut probe, child.pid(), 'Z'), 'Z');

    let details = probe.fetch_process_details(key).unwrap();
    assert!(details.threads.is_empty());
    assert_eq!(details.sockets, Some(Vec::new()));
}

#[test]
fn the_threads_of_a_stopped_process_are_stopped() {
    let mut probe = MacosProbe::new().unwrap();
    let child = Running::start(Command::new("sleep").arg("30"));
    child.signal(libc::SIGSTOP);
    assert_eq!(state_becomes(&mut probe, child.pid(), 'T'), 'T');

    let key = find(&poll(&mut probe).1, child.pid()).key;
    let threads = probe.fetch_process_details(key).unwrap().threads;
    assert!(!threads.is_empty());
    assert!(threads.iter().all(|t| t.state_code == b'T'), "{threads:?}");
}

#[test]
fn a_socket_with_two_descriptors_is_listed_once() {
    let mut probe = MacosProbe::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let _second = listener.try_clone().unwrap();
    let local = listener.local_addr().unwrap().to_string();

    let key = own(&mut probe).key;
    let sockets = probe.fetch_process_details(key).unwrap().sockets.unwrap();
    assert_eq!(sockets.iter().filter(|s| s.local_addr == local).count(), 1);
}

/// It accepts IPv4 too, so the kernel marks it as both.
#[test]
fn an_ipv6_listener_on_every_address_is_listed_as_ipv6() {
    let mut probe = MacosProbe::new().unwrap();
    let listener = TcpListener::bind("[::]:0").unwrap();
    let local = listener.local_addr().unwrap().to_string();
    let client = TcpStream::connect(("127.0.0.1", listener.local_addr().unwrap().port())).unwrap();
    let (accepted, _) = listener.accept().unwrap();

    let key = own(&mut probe).key;
    let sockets = probe.fetch_process_details(key).unwrap().sockets.unwrap();
    let find = |local: &str| sockets.iter().find(|s| s.local_addr == local);
    assert_eq!(find(&local).unwrap().protocol, SocketProtocol::Tcp6);
    let accepted = find(&accepted.local_addr().unwrap().to_string()).unwrap();
    assert_eq!(accepted.protocol, SocketProtocol::Tcp6);
    assert!(accepted
        .remote_addr
        .as_deref()
        .unwrap()
        .contains("127.0.0.1"));
    drop(client);
}

#[test]
fn processes_are_grouped_by_the_app_they_belong_to() {
    let group = |path| app_bundle(path);

    assert_eq!(
        group("/Applications/Safari.app/Contents/MacOS/Safari"),
        Some("Safari.app")
    );
    // Helpers are apps inside the app.
    assert_eq!(
        group("/Applications/A B.app/Contents/Helpers/H.app/Contents/MacOS/H"),
        Some("A B.app")
    );
    assert_eq!(group("/usr/libexec/not.application/x"), None);
    assert_eq!(group("/tmp/tool.app"), None); // a file, not a bundle
    assert_eq!(group(""), None);
}
