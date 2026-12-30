//! Android app processes as `ActivityManager` reports them, mapped into the
//! model. The JNI query is in `android.rs`; this mapping is pure, so it
//! compiles everywhere and its tests run on any host.
//!
//! Since Android 5.1, `getRunningAppProcesses()` returns only the calling
//! app's own processes, so in Tier 1 this names sysmon's own processes by
//! package. Other apps need Tier 2.

use crate::model::{Pid, ProcessKey, StaticProcessInfo};

/// One `ActivityManager.RunningAppProcessInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningAppProcess {
    pub pid: Pid,
    pub uid: u32,
    /// e.g. `org.sysmon.app` or `org.sysmon.app:telemetry`.
    pub process_name: String,
    /// Packages running in this process.
    pub pkg_list: Vec<String>,
}

impl RunningAppProcess {
    pub fn to_static_info(&self, key: ProcessKey, parent_pid: Pid) -> StaticProcessInfo {
        let package = self.pkg_list.first().cloned().unwrap_or_else(|| {
            let base = self.process_name.split(':').next().unwrap_or_default();
            base.to_owned()
        });
        StaticProcessInfo {
            key,
            parent_pid,
            name: self.process_name.clone(),
            exe_path: String::new(),
            cmdline: self.process_name.clone(),
            user: android_user_name(self.uid),
            group_or_container: Some(package),
        }
    }
}

/// Names a process of the `/proc` probe, run by the Tier 2 helper, the way
/// Android does. The kernel's own name for an app is the last 15 bytes of its
/// package; the package itself is its command line.
pub fn describe_android_process(info: &mut StaticProcessInfo, uid: u32) {
    info.user = android_user_name(uid);
    let is_package = info.cmdline.contains('.') && !info.cmdline.contains(['/', ' ']);
    if is_package {
        info.name = info.cmdline.clone();
        let package = info.cmdline.split(':').next().unwrap_or_default();
        info.group_or_container = Some(package.to_owned());
    }
}

/// Android's name for a uid: `u<user>_a<app>` for app uids, the well-known
/// names for root, system and shell, and the number otherwise.
pub fn android_user_name(uid: u32) -> String {
    const PER_USER_RANGE: u32 = 100_000;
    const FIRST_APP_UID: u32 = 10_000;
    const LAST_APP_UID: u32 = 19_999;
    let (user, app_id) = (uid / PER_USER_RANGE, uid % PER_USER_RANGE);
    match app_id {
        0 if user == 0 => "root".into(),
        1000 if user == 0 => "system".into(),
        2000 if user == 0 => "shell".into(),
        FIRST_APP_UID..=LAST_APP_UID => format!("u{user}_a{}", app_id - FIRST_APP_UID),
        _ => uid.to_string(),
    }
}
