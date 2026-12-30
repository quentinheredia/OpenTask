//! The Android Tier 2 privileged helper.
//!
//! Started as the `shell` user (UID 2000) through Shizuku or wireless ADB by
//! `Android/scripts/start-helper.sh`, it serves the `/proc` probe to the
//! sysmon app, whose user id it is given. It also runs on Linux, for testing.

#[cfg(any(target_os = "linux", target_os = "android"))]
fn main() -> anyhow::Result<()> {
    use anyhow::{bail, Context};
    use sysmon_core::platform::helper_protocol::{serve, HELPER_ADDRESS};
    use sysmon_core::platform::linux::LinuxProbe;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let app_uid = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--app-uid", uid] => uid.parse().context("--app-uid takes a number")?,
        _ => bail!("usage: sysmon-helper --app-uid <user id of the sysmon app>"),
    };
    let listener = std::net::TcpListener::bind(HELPER_ADDRESS)
        .with_context(|| format!("listening on {HELPER_ADDRESS}"))?;
    println!("sysmon-helper: serving uid {app_uid} on {HELPER_ADDRESS}");
    serve(listener, LinuxProbe::new()?, app_uid)?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn main() {
    eprintln!("sysmon-helper runs on Android (and Linux) only");
    std::process::exit(1);
}
