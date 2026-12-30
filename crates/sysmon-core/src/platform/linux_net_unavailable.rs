//! Stands in for `linux_net.rs` where eBPF is not built in: on Android, and
//! without the `ebpf` feature.

use anyhow::{bail, Result};

use crate::model::Pid;

#[derive(Debug, Clone, Copy, Default)]
pub struct Traffic {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

pub enum NetCounters {}

impl NetCounters {
    pub fn load() -> Result<Self> {
        bail!("built without eBPF")
    }

    pub fn of(&self, _pid: Pid) -> Traffic {
        match *self {}
    }
}
