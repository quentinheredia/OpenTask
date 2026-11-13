//! The Android Tier 2 privileged helper.
//!
//! Started as the `shell` user (UID 2000) through Shizuku or wireless ADB
//! (launch scripts: `Android/`), it serves the `/proc` probe on the abstract
//! socket `\0sysmon_privileged_helper`. It also runs on Linux, for testing.

#[cfg(any(target_os = "linux", target_os = "android"))]
fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "android")]
    use std::os::android::net::SocketAddrExt;
    #[cfg(target_os = "linux")]
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener};

    use sysmon_core::platform::android_sandbox::{helper_socket_display, HELPER_SOCKET_NAME};
    use sysmon_core::platform::helper_protocol::serve;
    use sysmon_core::platform::linux::LinuxProbe;

    let listener = UnixListener::bind_addr(&SocketAddr::from_abstract_name(HELPER_SOCKET_NAME)?)?;
    eprintln!("sysmon-helper: serving {}", helper_socket_display());
    serve(listener, LinuxProbe::new()?)?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn main() {
    eprintln!("sysmon-helper runs on Android (and Linux) only");
    std::process::exit(1);
}
