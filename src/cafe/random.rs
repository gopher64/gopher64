//! `getrandom` custom backend for Cafe OS.
//!
//! The Rust std for `powerpc-nintendo-cafe` fills random bytes from the console's `NSSGetRandom`;
//! this just forwards to it so crates that depend on `getrandom` (rand, ahash, ...) work.

use getrandom::Error;
use std::random::{Rng, SystemRng};

/// Fills `len` bytes at `dest` with random data.
///
/// # Safety
/// `dest` must be valid for writes of `len` bytes, which `getrandom` guarantees.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(dest: *mut u8, len: usize) -> Result<(), Error> {
    // SAFETY: the caller promises `dest..dest + len` is writable.
    let buf = unsafe { core::slice::from_raw_parts_mut(dest, len) };
    SystemRng.fill_bytes(buf);
    Ok(())
}
