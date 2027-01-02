//! Android probe, dual tier (system.md §4, blueprint §6.3).
//!
//! Tier 1, sandboxed: system metrics from `SandboxReader`, and the only
//! process an app can see in `/proc` under `hidepid=2`: itself. Other apps
//! come from `ActivityManager` (feat/android-activity-manager).
//! Tier 2, Shizuku/ADB: when the privileged helper answers on its port,
//! every call goes to it (`HelperClient`). If it stops answering,
//! the probe falls back to Tier 1 and keeps looking for one.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, ensure, Context, Result};
use rustix::fs::CWD;

use super::android_apps::{android_user_name, RunningAppProcess};
use super::android_sandbox::SandboxReader;
use super::helper_protocol::{HelperClient, HELPER_ADDRESS};
use super::proc_details::read_process_details;
use super::procfs::{self, normalize_state, parse_pid_stat};
use super::unix_io::read_file;
use super::{PlatformProbe, ProcessAction};
use crate::device::READINGS;
use crate::model::{
    Pid, ProcessDelta, ProcessDetails, ProcessKey, StaticProcessInfo, SystemMetrics,
    TelemetryCapabilities,
};
use crate::rates::{RateTracker, RawCounters};

/// How often Tier 1 looks for a helper started in the meantime.
const HELPER_RETRY: Duration = Duration::from_secs(3);

pub struct AndroidProbe {
    sandbox: SandboxReader,
    helper: Option<HelperClient>,
    looked_for_helper: Instant,
    own_pid: Pid,
    buf: Vec<u8>,
    rates: RateTracker,
    started: Instant,
    nanos_per_tick: u64,
    page_size: u64,
}

impl AndroidProbe {
    pub fn new() -> Result<Self> {
        Ok(Self {
            sandbox: SandboxReader::new(Path::new("/"))?,
            helper: HelperClient::connect(HELPER_ADDRESS).ok(),
            looked_for_helper: Instant::now(),
            own_pid: rustix::process::getpid().as_raw_nonzero().get() as Pid,
            buf: vec![0; 8 * 1024],
            rates: RateTracker::with_capacity(16),
            started: Instant::now(),
            nanos_per_tick: 1_000_000_000 / rustix::param::clock_ticks_per_second().max(1),
            page_size: rustix::param::page_size() as u64,
        })
    }

    fn require_own_process(&self, key: ProcessKey) -> Result<()> {
        if key.pid != self.own_pid {
            bail!(
                "pid {} is another app's; sandboxed apps see only their own process",
                key.pid
            );
        }
        Ok(())
    }

    fn own_process(&mut self) -> Result<ProcessDelta> {
        let len = read_file(CWD, c"/proc/self/stat", &mut self.buf)?;
        let stat = parse_pid_stat(&self.buf[..len])?;
        let key = ProcessKey {
            pid: self.own_pid,
            start_time_ticks: stat.starttime,
        };
        let rates = self.rates.update(
            key,
            RawCounters {
                cpu_time_ns: (stat.utime + stat.stime) * self.nanos_per_tick,
                ..RawCounters::default()
            },
        );
        Ok(ProcessDelta {
            key,
            cpu_usage_percent: rates.cpu_percent,
            rss_bytes: stat.rss_pages * self.page_size,
            virtual_bytes: stat.vsize,
            thread_count: stat.num_threads,
            state_code: normalize_state(stat.state),
            ..ProcessDelta::default()
        })
    }
}

impl PlatformProbe for AndroidProbe {
    fn capabilities(&self) -> TelemetryCapabilities {
        match &self.helper {
            Some(helper) => helper.capabilities(),
            None => self.sandbox.capabilities(),
        }
    }

    fn poll_fast_metrics(
        &mut self,
        system_out: &mut SystemMetrics,
        process_deltas: &mut Vec<ProcessDelta>,
    ) -> Result<()> {
        if self.helper.is_none() && self.looked_for_helper.elapsed() >= HELPER_RETRY {
            self.helper = HelperClient::connect(HELPER_ADDRESS).ok();
            self.looked_for_helper = Instant::now();
        }
        if let Some(helper) = &mut self.helper {
            match helper.poll_fast_metrics(system_out, process_deltas) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    tracing::warn!("privileged helper lost, falling back to Tier 1: {err:#}");
                    self.helper = None;
                }
            }
        }
        self.sandbox.poll_system(system_out)?;
        process_deltas.clear();
        self.rates
            .begin_sample(self.started.elapsed().as_nanos() as u64);
        process_deltas.push(self.own_process().context("reading /proc/self/stat")?);
        self.rates.end_sample();
        Ok(())
    }

    fn fetch_static_process_info(&mut self, key: ProcessKey) -> Result<StaticProcessInfo> {
        if let Some(helper) = &mut self.helper {
            return helper.fetch_static_process_info(key);
        }
        self.require_own_process(key)?;
        let len = read_file(CWD, c"/proc/self/stat", &mut self.buf)?;
        let stat_bytes = &self.buf[..len];
        let parent_pid = parse_pid_stat(stat_bytes)?.ppid;
        let name = procfs::pid_stat_comm(stat_bytes)
            .map(|comm| String::from_utf8_lossy(comm).into_owned())
            .unwrap_or_default();
        let exe_path = std::fs::read_link("/proc/self/exe")
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();

        // Inside an app, ActivityManager names the process by package.
        match running_app_processes() {
            Ok(apps) => {
                if let Some(app) = apps.iter().find(|app| app.pid == key.pid) {
                    return Ok(StaticProcessInfo {
                        exe_path,
                        ..app.to_static_info(key, parent_pid)
                    });
                }
            }
            Err(err) => tracing::debug!("ActivityManager unavailable: {err:#}"),
        }

        let len = read_file(CWD, c"/proc/self/cmdline", &mut self.buf)?;
        // An app process's cmdline is its package name.
        let cmdline = procfs::cmdline_to_string(&self.buf[..len]);
        let user = android_user_name(rustix::process::getuid().as_raw());
        Ok(StaticProcessInfo {
            key,
            parent_pid,
            name,
            exe_path,
            group_or_container: Some(cmdline.clone()),
            cmdline,
            user,
        })
    }

    fn fetch_process_details(&mut self, key: ProcessKey) -> Result<ProcessDetails> {
        if let Some(helper) = &mut self.helper {
            return helper.fetch_process_details(key);
        }
        self.require_own_process(key)?;
        read_process_details(key)
    }

    fn execute_action(&self, key: ProcessKey, action: ProcessAction) -> Result<()> {
        match &self.helper {
            Some(helper) => helper.execute_action(key, action),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "it needs the privileged helper (Shizuku or ADB)",
            ))
            .with_context(|| format!("{action:?} on pid {}", key.pid)),
        }
    }
}

/// Runs `call` with the app's `Context`. Fails when there is none, as in the
/// helper, which is a plain binary.
fn with_app_context<T>(
    call: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject) -> Result<T>,
) -> Result<T> {
    let context = std::panic::catch_unwind(ndk_context::android_context)
        .map_err(|_| anyhow!("no Android app context (ndk-context is not initialised)"))?;
    // SAFETY: ndk-context hands out the process's JavaVM and app Context;
    // both outlive this call, and the Context reference is not deleted here.
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let app = unsafe { jni::objects::JObject::from_raw(context.context().cast()) };
    let result = call(&mut env, &app);
    // A pending Java exception would fail the next call on this thread.
    if env.exception_check()? {
        env.exception_describe()?;
        env.exception_clear()?;
    }
    result
}

/// `DeviceReader.readAsArray()`, the same readings the home screen widget, the
/// lock screen card and the overlay show.
pub(crate) fn read_device_readings() -> Result<[f64; READINGS]> {
    use jni::objects::{JClass, JDoubleArray};

    with_app_context(|env, app| {
        // A thread that Rust attached finds only the system's classes by name.
        let loader = env
            .call_method(app, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
            .l()?;
        let name = env.new_string("dev.sysmon.app.DeviceReader")?;
        let class = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[(&name).into()],
            )?
            .l()?;
        let array = env
            .call_static_method(
                JClass::from(class),
                "readAsArray",
                "(Landroid/content/Context;)[D",
                &[app.into()],
            )?
            .l()?;
        let array = JDoubleArray::from(array);
        let length = env.get_array_length(&array)?;
        ensure!(
            length as usize == READINGS,
            "{length} device readings instead of {READINGS}"
        );
        let mut readings = [0.0; READINGS];
        env.get_double_array_region(&array, 0, &mut readings)?;
        Ok(readings)
    })
}

/// `ActivityManager.getRunningAppProcesses()` through JNI.
fn running_app_processes() -> Result<Vec<RunningAppProcess>> {
    with_app_context(running_app_processes_in)
}

fn running_app_processes_in(
    env: &mut jni::JNIEnv,
    app: &jni::objects::JObject,
) -> Result<Vec<RunningAppProcess>> {
    use jni::objects::JObjectArray;

    let service = env.new_string("activity")?;
    let manager = env
        .call_method(
            app,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[(&service).into()],
        )?
        .l()?;
    let list = env
        .call_method(
            &manager,
            "getRunningAppProcesses",
            "()Ljava/util/List;",
            &[],
        )?
        .l()?;
    if list.is_null() {
        return Ok(Vec::new());
    }

    let size = env.call_method(&list, "size", "()I", &[])?.i()?;
    let mut processes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    for index in 0..size {
        let info = env
            .call_method(&list, "get", "(I)Ljava/lang/Object;", &[index.into()])?
            .l()?;
        let pid = env.get_field(&info, "pid", "I")?.i()?;
        let uid = env.get_field(&info, "uid", "I")?.i()?;
        let name = env
            .get_field(&info, "processName", "Ljava/lang/String;")?
            .l()?;
        let process_name = java_string(env, name)?;
        let packages = JObjectArray::from(
            env.get_field(&info, "pkgList", "[Ljava/lang/String;")?
                .l()?,
        );
        let mut pkg_list = Vec::new();
        if !packages.is_null() {
            for element in 0..env.get_array_length(&packages)? {
                let package = env.get_object_array_element(&packages, element)?;
                pkg_list.push(java_string(env, package)?);
            }
        }
        env.delete_local_ref(info)?;
        processes.push(RunningAppProcess {
            pid: pid as Pid,
            uid: uid as u32,
            process_name,
            pkg_list,
        });
    }
    Ok(processes)
}

fn java_string(env: &mut jni::JNIEnv, object: jni::objects::JObject) -> Result<String> {
    if object.is_null() {
        return Ok(String::new());
    }
    let string = jni::objects::JString::from(object);
    let value: String = env.get_string(&string)?.into();
    env.delete_local_ref(string)?;
    Ok(value)
}
