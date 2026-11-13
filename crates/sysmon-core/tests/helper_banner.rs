//! The helper names its socket the way people write it, `\0sysmon_...`,
//! not with a real NUL byte, which terminals print as nothing or garbage.
#![cfg(target_os = "linux")]

use sysmon_core::platform::android_sandbox::helper_socket_display;

#[test]
fn the_socket_name_is_printable() {
    let shown = helper_socket_display();
    assert!(!shown.contains('\0'), "{shown:?} contains a NUL byte");
    assert_eq!(shown, "\\0sysmon_privileged_helper");
}
