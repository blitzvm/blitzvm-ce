//! Whole files read and written by the library, so that what goes wrong is in
//! its error queue.

use crate::mem::{Bio, check, positive};
use openssl::error::ErrorStack;
use std::ffi::{CStr, c_char, c_int, c_void};

unsafe extern "C" {
    fn BIO_new_file(filename: *const c_char, mode: *const c_char) -> *mut c_void;
    fn BIO_read(bio: *mut c_void, data: *mut c_void, len: c_int) -> c_int;
    fn BIO_write(bio: *mut c_void, data: *const c_void, len: c_int) -> c_int;
}

fn open(path: &CStr, mode: &CStr) -> Result<Bio<'static>, ErrorStack> {
    // SAFETY: both are NUL-terminated strings.
    let bio = unsafe { BIO_new_file(path.as_ptr(), mode.as_ptr()) };
    Ok(Bio::owning(check(bio)?))
}

pub fn read(path: &CStr) -> Result<Vec<u8>, ErrorStack> {
    let bio = open(path, c"rb")?;
    let mut data = Vec::new();
    let mut part = [0u8; 8192];
    loop {
        // SAFETY: the length is that of the buffer.
        let read = unsafe { BIO_read(bio.ptr(), part.as_mut_ptr().cast(), part.len() as c_int) };
        if read <= 0 {
            return Ok(data);
        }
        data.extend_from_slice(&part[..read as usize]);
    }
}

pub fn write(path: &CStr, data: &[u8]) -> Result<(), ErrorStack> {
    let bio = open(path, c"wb")?;
    for part in data.chunks(1 << 20) {
        // SAFETY: the length is that of the slice.
        positive(unsafe { BIO_write(bio.ptr(), part.as_ptr().cast(), part.len() as c_int) })?;
    }
    Ok(())
}
