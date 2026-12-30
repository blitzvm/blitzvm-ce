//! Reading and writing memory by address.
//!
//! **These are not safe in Rust's sense**, though they are not marked
//! `unsafe`: each takes whatever address the caller computed and checks none.
//! The script that declares C types and pointers answers for it, as with any C
//! program, and `ffi.enable` decides which scripts may. A pointer a script
//! holds cannot be checked, and `blitz-interp`, which forbids `unsafe`, is
//! the caller. Use them for the ffi extension only.

use std::ffi::c_void;

/// Zeroed memory from the C allocator, so that C code may free or keep it.
pub fn allocate(size: usize) -> usize {
    unsafe { libc::calloc(1, size.max(1)) as usize }
}

/// Frees memory that [`allocate`] or a C library gave.
pub fn release(address: usize) {
    unsafe { libc::free(address as *mut c_void) }
}

pub fn read(address: usize, length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    if length > 0 {
        unsafe { std::ptr::copy(address as *const u8, bytes.as_mut_ptr(), length) }
    }
    bytes
}

pub fn write(address: usize, bytes: &[u8]) {
    if !bytes.is_empty() {
        unsafe { std::ptr::copy(bytes.as_ptr(), address as *mut u8, bytes.len()) }
    }
}

pub fn copy(to: usize, from: usize, length: usize) {
    if length > 0 {
        unsafe { std::ptr::copy(from as *const u8, to as *mut u8, length) }
    }
}

pub fn fill(address: usize, byte: u8, length: usize) {
    if length > 0 {
        unsafe { std::ptr::write_bytes(address as *mut u8, byte, length) }
    }
}

/// The bytes before the first NUL.
pub fn c_string(address: usize) -> Vec<u8> {
    unsafe { std::ffi::CStr::from_ptr(address as *const libc::c_char) }.to_bytes().to_vec()
}
