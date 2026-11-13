//! File reads for the `/proc` probes (Linux, and Android's two tiers):
//! whole small files into a caller's reused buffer, with no allocation.

use std::ffi::CStr;
use std::os::fd::AsFd;

use rustix::fs::{openat, Mode, OFlags};

/// Reads a whole file (up to `buf.len()` bytes) at `path`, relative to `dir`
/// unless absolute, and returns how many bytes were read.
pub fn read_file(dir: impl AsFd, path: &CStr, buf: &mut [u8]) -> rustix::io::Result<usize> {
    let fd = openat(dir, path, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())?;
    let mut len = 0;
    while len < buf.len() {
        match rustix::io::read(&fd, &mut buf[len..])? {
            0 => break,
            n => len += n,
        }
    }
    Ok(len)
}
