//! Memory BIOs, and the pointer checks shared by the modules.

use openssl::error::ErrorStack;
use std::ffi::{c_char, c_int, c_long, c_void};
use std::marker::PhantomData;
use std::ptr;

unsafe extern "C" {
    fn BIO_s_mem() -> *const c_void;
    fn BIO_new(method: *const c_void) -> *mut c_void;
    fn BIO_new_mem_buf(buf: *const c_void, len: c_int) -> *mut c_void;
    fn BIO_free_all(bio: *mut c_void);
    fn BIO_ctrl(bio: *mut c_void, cmd: c_int, larg: c_long, parg: *mut c_void) -> c_long;
    fn BIO_write(bio: *mut c_void, data: *const c_void, len: c_int) -> c_int;
}

const BIO_CTRL_INFO: c_int = 3;

/// A BIO in memory: one to write into, or one that reads a borrowed slice.
pub(crate) struct Bio<'a>(*mut c_void, PhantomData<&'a [u8]>);

impl<'a> Bio<'a> {
    pub(crate) fn sink() -> Result<Bio<'a>, ErrorStack> {
        // SAFETY: the method is a static of the library.
        Ok(Bio(check(unsafe { BIO_new(BIO_s_mem()) })?, PhantomData))
    }

    pub(crate) fn reading(data: &'a [u8]) -> Result<Bio<'a>, ErrorStack> {
        // SAFETY: the BIO only reads, and cannot outlive the slice.
        let bio = unsafe { BIO_new_mem_buf(data.as_ptr().cast(), data.len() as c_int) };
        Ok(Bio(check(bio)?, PhantomData))
    }

    /// Takes over a BIO that was just made.
    pub(crate) fn owning(bio: *mut c_void) -> Bio<'a> {
        Bio(bio, PhantomData)
    }

    pub(crate) fn ptr(&self) -> *mut c_void {
        self.0
    }

    pub(crate) fn write(&self, data: &[u8]) {
        // SAFETY: the length is that of the slice.
        unsafe { BIO_write(self.0, data.as_ptr().cast(), data.len() as c_int) };
    }

    /// What has been written into it.
    pub(crate) fn contents(&self) -> Vec<u8> {
        let mut data: *mut c_char = ptr::null_mut();
        // SAFETY: BIO_get_mem_data; the pointer is valid until the next write,
        // and the bytes are copied at once.
        unsafe {
            let length = BIO_ctrl(self.0, BIO_CTRL_INFO, 0, (&raw mut data).cast());
            copy(data.cast(), length.max(0) as usize)
        }
    }
}

impl Drop for Bio<'_> {
    fn drop(&mut self) {
        // SAFETY: owned, freed once.
        unsafe { BIO_free_all(self.0) };
    }
}

/// The bytes at `data`, none for a null pointer.
///
/// # Safety
///
/// `data` must be null or point to `length` readable bytes.
pub(crate) unsafe fn copy(data: *const u8, length: usize) -> Vec<u8> {
    if data.is_null() || length == 0 {
        return Vec::new();
    }
    // SAFETY: as the caller promises.
    unsafe { std::slice::from_raw_parts(data, length) }.to_vec()
}

/// The errors of the library for a null result.
pub(crate) fn check<T>(pointer: *mut T) -> Result<*mut T, ErrorStack> {
    if pointer.is_null() { Err(ErrorStack::get()) } else { Ok(pointer) }
}

/// The errors of the library for a result that is not positive.
pub(crate) fn positive(result: c_int) -> Result<(), ErrorStack> {
    if result > 0 { Ok(()) } else { Err(ErrorStack::get()) }
}
