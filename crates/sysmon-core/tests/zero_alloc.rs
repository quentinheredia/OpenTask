//! The fast path allocates nothing once warm (system.md goal 1).
//!
//! A counting global allocator in its own test binary, counting only on the
//! test's own thread, so the harness's allocations do not count. Each probe
//! adds a test here as it lands (Implementation_phase1.md §2.1).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use sysmon_core::platform::PlatformProbe;
use sysmon_core::SystemMetrics;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

struct CountingAllocator;

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn record() {
    if COUNTING.with(Cell::get) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// Warms `probe` up with 3 polls, then returns the allocations made by 10 more.
#[allow(dead_code)]
fn allocations_in_ten_warm_polls(probe: &mut dyn PlatformProbe) -> usize {
    let mut system = SystemMetrics::default();
    let mut deltas = Vec::with_capacity(8_192);
    for _ in 0..3 {
        probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();
    }
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    COUNTING.with(|c| c.set(true));
    for _ in 0..10 {
        probe.poll_fast_metrics(&mut system, &mut deltas).unwrap();
    }
    COUNTING.with(|c| c.set(false));
    ALLOCATIONS.load(Ordering::Relaxed) - before
}

#[cfg(target_os = "linux")]
#[test]
fn linux_probe_fast_path_allocates_nothing_once_warm() {
    let mut probe = sysmon_core::platform::linux::LinuxProbe::new().unwrap();
    assert_eq!(allocations_in_ten_warm_polls(&mut probe), 0);
}

#[cfg(target_os = "windows")]
#[test]
fn windows_probe_fast_path_allocates_nothing_once_warm() {
    let mut probe = sysmon_core::platform::windows::WindowsProbe::new().unwrap();
    assert_eq!(allocations_in_ten_warm_polls(&mut probe), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_probe_fast_path_allocates_nothing_once_warm() {
    let mut probe = sysmon_core::platform::macos::MacosProbe::new().unwrap();
    assert_eq!(allocations_in_ten_warm_polls(&mut probe), 0);
}

#[test]
fn the_counter_sees_an_allocation() {
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    COUNTING.with(|c| c.set(true));
    let boxed = std::hint::black_box(Box::new(42u64));
    COUNTING.with(|c| c.set(false));
    drop(boxed);
    assert!(ALLOCATIONS.load(Ordering::Relaxed) - before >= 1);
}
