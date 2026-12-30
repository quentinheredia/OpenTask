//! Android Tier 1: what `ActivityManager.getRunningAppProcesses()` returns,
//! turned into the model. Fixtures, so this runs on any host.

use sysmon_core::platform::android_apps::{
    android_user_name, describe_android_process, RunningAppProcess,
};
use sysmon_core::{ProcessKey, StaticProcessInfo};

fn app(process_name: &str, pkg_list: &[&str], uid: u32) -> RunningAppProcess {
    RunningAppProcess {
        pid: 4321,
        uid,
        process_name: process_name.into(),
        pkg_list: pkg_list.iter().map(|p| p.to_string()).collect(),
    }
}

#[test]
fn the_package_is_the_group_and_the_process_name_the_name() {
    let key = ProcessKey {
        pid: 4321,
        start_time_ticks: 99,
    };
    let info = app("org.sysmon.app:telemetry", &["org.sysmon.app"], 10_123).to_static_info(key, 1);

    assert_eq!(info.key, key);
    assert_eq!(info.parent_pid, 1);
    assert_eq!(info.name, "org.sysmon.app:telemetry");
    assert_eq!(info.cmdline, "org.sysmon.app:telemetry");
    assert_eq!(info.group_or_container.as_deref(), Some("org.sysmon.app"));
    assert_eq!(info.user, "u0_a123");
}

#[test]
fn without_a_package_list_the_process_name_before_the_colon_is_the_package() {
    let info =
        app("com.example.player:media", &[], 10_050).to_static_info(ProcessKey::default(), 0);
    assert_eq!(
        info.group_or_container.as_deref(),
        Some("com.example.player")
    );
}

#[test]
fn android_uids_have_android_user_names() {
    assert_eq!(android_user_name(0), "root");
    assert_eq!(android_user_name(1000), "system");
    assert_eq!(android_user_name(2000), "shell");
    assert_eq!(android_user_name(10_123), "u0_a123");
    assert_eq!(
        android_user_name(1_010_123),
        "u10_a123",
        "secondary user 10"
    );
    assert_eq!(
        android_user_name(1_234),
        "1234",
        "other system uids stay numeric"
    );
}

fn described(comm: &str, cmdline: &str, uid: u32) -> StaticProcessInfo {
    let mut info = StaticProcessInfo {
        key: ProcessKey::default(),
        parent_pid: 1,
        name: comm.into(),
        exe_path: String::new(),
        cmdline: cmdline.into(),
        user: String::new(),
        group_or_container: None,
    };
    describe_android_process(&mut info, uid);
    info
}

#[test]
fn the_helper_names_apps_by_their_whole_package() {
    let app = described("ndroid.systemui", "com.android.systemui", 10_123);
    assert_eq!(app.name, "com.android.systemui");
    assert_eq!(app.user, "u0_a123");
    assert_eq!(
        app.group_or_container.as_deref(),
        Some("com.android.systemui")
    );

    let service = described("le.player:media", "com.example.player:media", 10_050);
    assert_eq!(service.name, "com.example.player:media");
    assert_eq!(
        service.group_or_container.as_deref(),
        Some("com.example.player")
    );
}

#[test]
fn the_helper_leaves_native_processes_their_names() {
    for (comm, cmdline) in [
        ("surfaceflinger", "/system/bin/surfaceflinger"),
        ("media.codec", "media.codec hw/android.hardware.media.omx"),
        ("zygote64", "zygote64"),
        ("kthreadd", ""),
    ] {
        let info = described(comm, cmdline, 1000);
        assert_eq!(info.name, comm);
        assert_eq!(info.group_or_container, None);
        assert_eq!(info.user, "system");
    }
}
