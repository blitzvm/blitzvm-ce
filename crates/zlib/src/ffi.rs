//! The declarations of zlib.h that are used.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

/// `z_stream`.
#[repr(C)]
pub struct Stream {
    pub next_in: *const u8,
    pub avail_in: c_uint,
    pub total_in: c_ulong,
    pub next_out: *mut u8,
    pub avail_out: c_uint,
    pub total_out: c_ulong,
    pub msg: *const c_char,
    pub state: *mut c_void,
    pub zalloc: Option<unsafe extern "C" fn(*mut c_void, c_uint, c_uint) -> *mut c_void>,
    pub zfree: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    pub opaque: *mut c_void,
    pub data_type: c_int,
    pub adler: c_ulong,
    pub reserved: c_ulong,
}

#[link(name = "z")]
unsafe extern "C" {
    pub fn zlibVersion() -> *const c_char;
    pub fn zError(code: c_int) -> *const c_char;
    pub fn deflateInit2_(stream: *mut Stream, level: c_int, method: c_int, window_bits: c_int, mem_level: c_int, strategy: c_int, version: *const c_char, size: c_int) -> c_int;
    pub fn deflate(stream: *mut Stream, flush: c_int) -> c_int;
    pub fn deflateEnd(stream: *mut Stream) -> c_int;
    pub fn deflateReset(stream: *mut Stream) -> c_int;
    pub fn deflateSetDictionary(stream: *mut Stream, dictionary: *const u8, length: c_uint) -> c_int;
    pub fn inflateInit2_(stream: *mut Stream, window_bits: c_int, version: *const c_char, size: c_int) -> c_int;
    pub fn inflate(stream: *mut Stream, flush: c_int) -> c_int;
    pub fn inflateEnd(stream: *mut Stream) -> c_int;
    pub fn inflateReset(stream: *mut Stream) -> c_int;
    pub fn inflateSetDictionary(stream: *mut Stream, dictionary: *const u8, length: c_uint) -> c_int;

    pub fn gzdopen(fd: c_int, mode: *const c_char) -> *mut c_void;
    pub fn gzread(file: *mut c_void, buffer: *mut u8, length: c_uint) -> c_int;
    pub fn gzwrite(file: *mut c_void, buffer: *const u8, length: c_uint) -> c_int;
    pub fn gzseek(file: *mut c_void, offset: i64, whence: c_int) -> i64;
    pub fn gzeof(file: *mut c_void) -> c_int;
    pub fn gzerror(file: *mut c_void, code: *mut c_int) -> *const c_char;
    pub fn gzflush(file: *mut c_void, flush: c_int) -> c_int;
    pub fn gzsetparams(file: *mut c_void, level: c_int, strategy: c_int) -> c_int;
    pub fn gzclose(file: *mut c_void) -> c_int;
}
