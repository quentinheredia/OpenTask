//! Per-process network bytes from Event Tracing for Windows (ETW).
//!
//! The kernel reports every TCP and UDP transfer with the process it belongs
//! to. A thread of our own receives those events and adds them up in `Table`;
//! the probe only reads two atomics per process and tick.
//!
//! Tracing the kernel needs an elevated process. A trace session belongs to
//! the system, not to the process that started it, and outlives a crash, so
//! it has a fixed name: starting ours first stops one left behind. That also
//! means the sysmon started last has the counters, and an earlier one goes
//! back to reporting per-process network as not measured.
//!
//! This calls ETW directly, not through `ferrisetw`, which cannot deliver
//! events more often than once a second and allocates for each of them.

use std::ffi::c_void;
use std::io;
use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows_sys::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, OpenTraceW, ProcessTrace, StartTraceW, CONTROLTRACE_HANDLE,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG_NETWORK_TCPIP, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE,
    PROCESSTRACE_HANDLE, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME,
    WNODE_FLAG_TRACED_GUID,
};

use super::Traffic;
use crate::model::Pid;

const SESSION: &str = "sysmon-net";
/// The session's name plus its terminator, with room to spare.
const NAME_UNITS: usize = 32;

/// `EVENT_TRACE_USE_MS_FLUSH_TIMER`, which `windows-sys` lacks: `FlushTimer`
/// is in milliseconds, not seconds.
const USE_MS_FLUSH_TIMER: u32 = 0x10;
/// How long an event may wait in the kernel. Well below the tick, or a rate
/// would swing between nothing and twice the truth.
const FLUSH_MS: u32 = 100;
const BUFFER_KB: u32 = 64;

const INVALID_TRACE: u64 = u64::MAX;

// The kernel's `TcpIp` and `UdpIp` event classes.
const TCP_IP: GUID = GUID::from_u128(0x9a280ac0_c8e0_11d1_84e2_00c04fb998a2);
const UDP_IP: GUID = GUID::from_u128(0xbf3a50c5_a9c9_4988_a005_2df0b7c80f80);
// Their event types, for IPv4 and IPv6.
const SEND: [u8; 2] = [10, 26];
const RECEIVE: [u8; 2] = [11, 27];

/// Bytes by process, written by the trace thread and read by the probe.
///
/// Process ids are multiples of four, and Windows reuses low ones, so
/// `pid / 4` gives every process a slot of its own up to id 262,144. Beyond
/// that two processes may share a slot, and the later one takes it over.
struct Table(Box<[Slot]>);

#[derive(Default)]
struct Slot {
    pid: AtomicU32,
    rx_bytes: AtomicU64,
    tx_bytes: AtomicU64,
}

const SLOTS: usize = 65_536;

impl Table {
    fn new() -> Self {
        Self((0..SLOTS).map(|_| Slot::default()).collect())
    }

    fn slot(&self, pid: Pid) -> &Slot {
        &self.0[pid as usize / 4 % SLOTS]
    }

    /// Only the trace thread calls this.
    fn add(&self, pid: Pid, rx_bytes: u64, tx_bytes: u64) {
        let slot = self.slot(pid);
        if slot.pid.load(Ordering::Relaxed) != pid {
            slot.rx_bytes.store(0, Ordering::Relaxed);
            slot.tx_bytes.store(0, Ordering::Relaxed);
            slot.pid.store(pid, Ordering::Release);
        }
        slot.rx_bytes.fetch_add(rx_bytes, Ordering::Relaxed);
        slot.tx_bytes.fetch_add(tx_bytes, Ordering::Relaxed);
    }

    /// A slot taken over while it is read gives counters that go backwards,
    /// which `RateTracker` takes for no traffic.
    fn of(&self, pid: Pid) -> Traffic {
        let slot = self.slot(pid);
        if slot.pid.load(Ordering::Acquire) != pid {
            return Traffic::default();
        }
        Traffic {
            rx_bytes: slot.rx_bytes.load(Ordering::Relaxed),
            tx_bytes: slot.tx_bytes.load(Ordering::Relaxed),
        }
    }
}

pub struct NetCounters {
    table: Arc<Table>,
    session: CONTROLTRACE_HANDLE,
    trace: PROCESSTRACE_HANDLE,
    /// Receives events until the session stops.
    thread: Option<JoinHandle<()>>,
}

impl NetCounters {
    pub fn load() -> Result<Self> {
        let name = session_name();
        let mut properties = Properties::new();
        // SAFETY: both point to valid memory. No session of that name is fine.
        unsafe {
            ControlTraceW(
                CONTROLTRACE_HANDLE { Value: 0 },
                name.as_ptr(),
                properties.as_mut_ptr(),
                EVENT_TRACE_CONTROL_STOP,
            )
        };

        let mut properties = Properties::new();
        let mut session = CONTROLTRACE_HANDLE { Value: 0 };
        // SAFETY: as above; the call copies the name in after the properties.
        win32(unsafe { StartTraceW(&mut session, name.as_ptr(), properties.as_mut_ptr()) })
            .context("starting the ETW session")?;
        // From here on, dropping `counters` stops the session.
        let mut counters = Self {
            table: Arc::new(Table::new()),
            session,
            trace: PROCESSTRACE_HANDLE {
                Value: INVALID_TRACE,
            },
            thread: None,
        };
        counters.receive(name)?;
        Ok(counters)
    }

    fn receive(&mut self, mut name: [u16; NAME_UNITS]) -> Result<()> {
        // SAFETY: zero is valid for every field of this plain C struct.
        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
        logfile.LoggerName = name.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(on_event);
        logfile.Context = Arc::as_ptr(&self.table).cast_mut().cast::<c_void>();
        // SAFETY: `logfile` and the name it points to outlive the call.
        self.trace = unsafe { OpenTraceW(&mut logfile) };
        if self.trace.Value == INVALID_TRACE {
            return Err(io::Error::last_os_error()).context("opening the ETW session");
        }

        let trace = self.trace.Value;
        // `on_event` borrows the table for as long as `ProcessTrace` runs.
        let table = Arc::clone(&self.table);
        let thread = std::thread::Builder::new()
            .name("sysmon-net".into())
            .spawn(move || {
                let trace = PROCESSTRACE_HANDLE { Value: trace };
                // SAFETY: an open trace, and null for "from now on, forever".
                let status = unsafe { ProcessTrace(&trace, 1, std::ptr::null(), std::ptr::null()) };
                if let Err(err) = win32(status) {
                    tracing::warn!("receiving ETW events: {err}");
                }
                drop(table);
            })
            .context("starting the ETW thread")?;
        self.thread = Some(thread);
        Ok(())
    }

    /// False once another sysmon has taken the session over.
    pub fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Bytes `pid` has transferred since the counters were loaded.
    pub fn of(&self, pid: Pid) -> Traffic {
        self.table.of(pid)
    }
}

impl Drop for NetCounters {
    fn drop(&mut self) {
        // If the thread has ended, the session is gone, and its handle may by
        // now stand for someone else's.
        if self.thread.is_none() || self.alive() {
            let mut properties = Properties::new();
            // SAFETY: valid properties, and a session we started.
            let status = unsafe {
                ControlTraceW(
                    CONTROLTRACE_HANDLE {
                        Value: self.session.Value,
                    },
                    std::ptr::null(),
                    properties.as_mut_ptr(),
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
            if let Err(err) = win32(status) {
                tracing::warn!("stopping the ETW session: {err}");
            }
        }
        if self.trace.Value != INVALID_TRACE {
            // SAFETY: opened by `receive`, closed only here. This also ends
            // `ProcessTrace` if stopping the session did not.
            unsafe {
                CloseTrace(PROCESSTRACE_HANDLE {
                    Value: self.trace.Value,
                })
            };
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// `EVENT_TRACE_PROPERTIES` with the space for the session's name behind it.
#[repr(C)]
struct Properties {
    properties: EVENT_TRACE_PROPERTIES,
    name: [u16; NAME_UNITS],
}

impl Properties {
    fn new() -> Self {
        // SAFETY: zero is valid for every field of these plain C structs.
        let mut this: Self = unsafe { std::mem::zeroed() };
        this.properties.Wnode.BufferSize = size_of::<Self>() as u32;
        this.properties.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        this.properties.BufferSize = BUFFER_KB;
        this.properties.LogFileMode =
            EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE | USE_MS_FLUSH_TIMER;
        this.properties.FlushTimer = FLUSH_MS;
        this.properties.EnableFlags = EVENT_TRACE_FLAG_NETWORK_TCPIP;
        this.properties.LoggerNameOffset = offset_of!(Self, name) as u32;
        this
    }

    /// Valid for the whole struct, name included.
    fn as_mut_ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        std::ptr::from_mut(self).cast()
    }
}

fn session_name() -> [u16; NAME_UNITS] {
    let mut name = [0; NAME_UNITS];
    for (unit, letter) in name.iter_mut().zip(SESSION.encode_utf16()) {
        *unit = letter;
    }
    name
}

/// Called by `ProcessTrace`, on our thread, for each event.
///
/// # Safety
/// `record` is valid for the call, and its context is the `Table` given to
/// `OpenTraceW`.
unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let record = unsafe { &*record };
    let header = &record.EventHeader;
    if !same_guid(&header.ProviderId, &TCP_IP) && !same_guid(&header.ProviderId, &UDP_IP) {
        return;
    }
    let sent = SEND.contains(&header.EventDescriptor.Opcode);
    if !sent && !RECEIVE.contains(&header.EventDescriptor.Opcode) {
        return;
    }
    // All these events begin with the process id and the size, both 32 bits.
    if usize::from(record.UserDataLength) < size_of::<[u32; 2]>() {
        return;
    }
    let [pid, size] = unsafe { record.UserData.cast::<[u32; 2]>().read_unaligned() };
    let table = unsafe { &*record.UserContext.cast::<Table>() };
    if sent {
        table.add(pid, 0, size.into());
    } else {
        table.add(pid, size.into(), 0);
    }
}

fn same_guid(a: &GUID, b: &GUID) -> bool {
    (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
}

fn win32(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_keeps_its_bytes_until_another_takes_its_slot() {
        let table = Table::new();
        table.add(8, 100, 0);
        table.add(8, 20, 7);
        table.add(12, 1, 1);
        assert_eq!((table.of(8).rx_bytes, table.of(8).tx_bytes), (120, 7));

        let later = 8 + 4 * SLOTS as Pid;
        assert_eq!(table.of(later).rx_bytes, 0);
        table.add(later, 5, 0);
        assert_eq!((table.of(later).rx_bytes, table.of(later).tx_bytes), (5, 0));
        assert_eq!(table.of(8).rx_bytes, 0);
    }
}
