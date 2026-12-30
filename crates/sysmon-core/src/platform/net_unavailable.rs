//! Stands in for `linux_net.rs` and `windows_net.rs` where they are not built
//! in: on Android, and without the `ebpf` or `etw` feature.

use anyhow::{bail, Result};

use super::Traffic;
use crate::model::Pid;

pub enum NetCounters {}

impl NetCounters {
    pub fn load() -> Result<Self> {
        bail!("not built in")
    }

    #[cfg(target_os = "windows")]
    pub fn alive(&self) -> bool {
        match *self {}
    }

    pub fn of(&self, _pid: Pid) -> Traffic {
        match *self {}
    }
}
