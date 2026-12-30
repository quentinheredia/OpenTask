//! Cold-path `/proc` files: cgroup to a container or service, uid to a user
//! name, NUL-separated cmdline. Fixtures, so this runs on any host.

use sysmon_core::platform::procfs::{
    cgroup_group, cmdline_to_string, parse_net_sockets, parse_passwd_name, parse_status_uid,
};
use sysmon_core::{SocketInfo, SocketProtocol, TcpState};

const DOCKER_ID: &str = "4b1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9";

fn group(cgroup: &str) -> Option<String> {
    cgroup_group(cgroup.as_bytes())
}

#[test]
fn a_docker_scope_under_systemd_is_its_short_container_id() {
    let cgroup = format!("0::/system.slice/docker-{DOCKER_ID}.scope\n");
    assert_eq!(group(&cgroup).as_deref(), Some("docker/4b1b2c3d4e5f"));
}

#[test]
fn a_docker_cgroupfs_path_is_its_short_container_id() {
    let cgroup = format!("0::/docker/{DOCKER_ID}\n");
    assert_eq!(group(&cgroup).as_deref(), Some("docker/4b1b2c3d4e5f"));
}

#[test]
fn podman_and_containerd_are_named_by_runtime() {
    let podman = format!("0::/machine.slice/libpod-{DOCKER_ID}.scope\n");
    let k8s = format!(
        "0::/kubepods.slice/kubepods-burstable.slice/kubepods-burstable-pod1.slice/cri-containerd-{DOCKER_ID}.scope\n"
    );
    assert_eq!(group(&podman).as_deref(), Some("podman/4b1b2c3d4e5f"));
    assert_eq!(group(&k8s).as_deref(), Some("containerd/4b1b2c3d4e5f"));
}

#[test]
fn a_systemd_service_is_its_unit_name() {
    assert_eq!(
        group("0::/system.slice/nginx.service\n").as_deref(),
        Some("nginx.service")
    );
    assert_eq!(
        group("0::/user.slice/user-1000.slice/user@1000.service/app.slice/pipewire.service\n")
            .as_deref(),
        Some("pipewire.service")
    );
}

#[test]
fn a_login_session_or_the_root_cgroup_has_no_group() {
    assert_eq!(
        group("0::/user.slice/user-1000.slice/session-3.scope\n"),
        None
    );
    assert_eq!(group("0::/\n"), None);
}

#[test]
fn cgroup_v1_lines_are_read_when_there_is_no_unified_line() {
    let cgroup = format!("12:memory:/docker/{DOCKER_ID}\n11:cpu,cpuacct:/docker/{DOCKER_ID}\n");
    assert_eq!(group(&cgroup).as_deref(), Some("docker/4b1b2c3d4e5f"));
}

#[test]
fn status_uid_is_the_real_uid() {
    let status =
        b"Name:\tbash\nPPid:\t1\nUid:\t1000\t1001\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\n";
    assert_eq!(parse_status_uid(status), Some(1000));
}

#[test]
fn passwd_maps_a_uid_to_its_name() {
    let passwd = b"root:x:0:0:root:/root:/bin/bash\n# comment\nquentin:x:1000:1000::/home/quentin:/bin/zsh\n";
    assert_eq!(parse_passwd_name(passwd, 1000), Some(&b"quentin"[..]));
    assert_eq!(parse_passwd_name(passwd, 0), Some(&b"root"[..]));
    assert_eq!(parse_passwd_name(passwd, 4242), None);
}

#[test]
fn cmdline_arguments_are_joined_by_spaces() {
    assert_eq!(
        cmdline_to_string(b"/usr/bin/python3\0-m\0http.server\0"),
        "/usr/bin/python3 -m http.server"
    );
    assert_eq!(cmdline_to_string(b""), "", "kernel threads have no cmdline");
}

#[test]
fn net_tcp_rows_give_addresses_state_and_inode() {
    let tcp = b"  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41001 1 0000000000000000 100 0 0 10 0
   1: 0100007F:C350 0100007F:1F90 01 00000000:00000000 00:00000000 00000000  1000        0 41002 1 0000000000000000 20 4 30 10 -1
";
    let sockets = parse_net_sockets(tcp, SocketProtocol::Tcp);
    assert_eq!(
        sockets,
        vec![
            (
                41_001,
                SocketInfo {
                    protocol: SocketProtocol::Tcp,
                    local_addr: "127.0.0.1:8080".into(),
                    remote_addr: None,
                    state: Some(TcpState::Listen),
                }
            ),
            (
                41_002,
                SocketInfo {
                    protocol: SocketProtocol::Tcp,
                    local_addr: "127.0.0.1:50000".into(),
                    remote_addr: Some("127.0.0.1:8080".into()),
                    state: Some(TcpState::Established),
                }
            ),
        ]
    );
}

#[test]
fn net_udp6_rows_have_no_state() {
    let udp6 = b"  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  100: 00000000000000000000000001000000:0035 00000000000000000000000000000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 7 2 0000000000000000 0
";
    let sockets = parse_net_sockets(udp6, SocketProtocol::Udp6);
    assert_eq!(sockets.len(), 1);
    assert_eq!(sockets[0].0, 7);
    assert_eq!(sockets[0].1.local_addr, "[::1]:53");
    assert_eq!(sockets[0].1.remote_addr, None);
    assert_eq!(sockets[0].1.state, None);
}
