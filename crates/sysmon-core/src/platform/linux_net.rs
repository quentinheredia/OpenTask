//! Per-process network bytes from eBPF (`Linux/ebpf/net.bpf.c`), loaded with
//! `aya`.
//!
//! The kernel counts; the probe only looks up one map entry per process and
//! tick, which allocates nothing. Loading fails without privileges, without
//! BTF (`CONFIG_DEBUG_INFO_BTF`), or where the kernel cannot attach to
//! functions (Linux before 5.5 on x86_64 and 6.4 on aarch64). The probe then
//! reports per-process network as not measured.

use anyhow::{ensure, Context, Result};
use aya::maps::{HashMap, MapData};
use aya::programs::Program;
use aya::{include_bytes_aligned, Btf, Ebpf, Pod};

use crate::model::Pid;

/// Built from `Linux/ebpf/net.bpf.c` by `Linux/ebpf/build.sh`.
static OBJECT: &[u8] = include_bytes_aligned!("net.bpf.o");

/// Kernel functions the object hangs on. The program of each has its name.
const REQUIRED: [&str; 4] = [
    "tcp_sendmsg",
    "tcp_cleanup_rbuf",
    "udp_sendmsg",
    "skb_consume_udp",
];
/// Missing when the kernel has no IPv6, or has it as a module.
const OPTIONAL: [&str; 1] = ["udpv6_sendmsg"];

/// The inode of the first PID namespace (`PROC_PID_INIT_INO`).
const HOST_PID_NAMESPACE: &str = "pid:[4026531836]";

/// `struct traffic` in `net.bpf.c`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Traffic {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

// SAFETY: two integers, with no padding.
unsafe impl Pod for Traffic {}

pub struct NetCounters {
    traffic: HashMap<MapData, Pid, Traffic>,
    /// Detaches the programs when dropped.
    _programs: Ebpf,
}

impl NetCounters {
    pub fn load() -> Result<Self> {
        // The kernel counts by its own process ids, which a container does
        // not see: every lookup would miss or, worse, hit another process.
        let namespace =
            std::fs::read_link("/proc/self/ns/pid").context("reading the PID namespace")?;
        ensure!(
            namespace.as_os_str() == HOST_PID_NAMESPACE,
            "not in the host's PID namespace"
        );
        let btf = Btf::from_sys_fs().context("reading the kernel's BTF")?;
        let mut programs = Ebpf::load(OBJECT).context("loading the eBPF object")?;
        for name in REQUIRED {
            attach(&mut programs, name, &btf).with_context(|| format!("attaching to {name}"))?;
        }
        for name in OPTIONAL {
            if let Err(err) = attach(&mut programs, name, &btf) {
                tracing::info!("not counting {name}: {err:#}");
            }
        }
        let map = programs.take_map("TRAFFIC").context("no TRAFFIC map")?;
        Ok(Self {
            traffic: HashMap::try_from(map)?,
            _programs: programs,
        })
    }

    /// Bytes `pid` has transferred since the counters were loaded.
    pub fn of(&self, pid: Pid) -> Traffic {
        // No entry: it has transferred nothing, or not for a long time.
        self.traffic.get(&pid, 0).unwrap_or_default()
    }
}

fn attach(programs: &mut Ebpf, name: &str, btf: &Btf) -> Result<()> {
    match programs.program_mut(name) {
        Some(Program::FEntry(program)) => {
            program.load(name, btf)?;
            program.attach()?;
        }
        Some(Program::FExit(program)) => {
            program.load(name, btf)?;
            program.attach()?;
        }
        _ => anyhow::bail!("the object has no such program"),
    }
    Ok(())
}
