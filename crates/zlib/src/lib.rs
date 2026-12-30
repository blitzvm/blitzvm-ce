//! Safe access to the system's zlib: compression and decompression a piece at
//! a time, and gzip files. The bound functions are the ones declared in
//! `ffi.rs`.
//!
//! Why the lifetimes hold:
//! - A `z_stream` is boxed and never moved after its initialisation, as zlib
//!   keeps a pointer to it.
//! - The input and output pointers of a stream are set for one call and point
//!   into slices that live across it.
//! - A gzip file owns its descriptor and is closed once, on drop.

mod ffi;

use std::ffi::{c_int, c_void, CStr, CString};
use std::os::fd::{IntoRawFd, OwnedFd};

pub const NO_FLUSH: i32 = 0;
pub const PARTIAL_FLUSH: i32 = 1;
pub const SYNC_FLUSH: i32 = 2;
pub const FULL_FLUSH: i32 = 3;
pub const FINISH: i32 = 4;
pub const BLOCK: i32 = 5;

pub const OK: i32 = 0;
pub const STREAM_END: i32 = 1;
pub const NEED_DICT: i32 = 2;
pub const ERRNO: i32 = -1;
pub const STREAM_ERROR: i32 = -2;
pub const DATA_ERROR: i32 = -3;
pub const MEM_ERROR: i32 = -4;
pub const BUF_ERROR: i32 = -5;

pub const FILTERED: i32 = 1;
pub const HUFFMAN_ONLY: i32 = 2;
pub const RLE: i32 = 3;
pub const FIXED: i32 = 4;
pub const DEFAULT_STRATEGY: i32 = 0;
pub const MAX_MEM_LEVEL: i32 = 9;
pub const MAX_WBITS: i32 = 15;

const DEFLATED: c_int = 8;

/// The text zlib has for a status code.
pub fn error_text(code: i32) -> String {
    // SAFETY: the library's static table; codes outside it are not passed.
    let code = code.clamp(-6, 2);
    unsafe { CStr::from_ptr(ffi::zError(code)) }.to_string_lossy().into_owned()
}

/// The version of the library in use.
pub fn version() -> String {
    // SAFETY: a static terminated string.
    unsafe { CStr::from_ptr(ffi::zlibVersion()) }.to_string_lossy().into_owned()
}

fn blank() -> Box<ffi::Stream> {
    Box::new(ffi::Stream {
        next_in: std::ptr::null(),
        avail_in: 0,
        total_in: 0,
        next_out: std::ptr::null_mut(),
        avail_out: 0,
        total_out: 0,
        msg: std::ptr::null(),
        state: std::ptr::null_mut(),
        zalloc: None,
        zfree: None,
        opaque: std::ptr::null_mut(),
        data_type: 0,
        adler: 0,
        reserved: 0,
    })
}

/// What one call did.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub status: i32,
    pub consumed: usize,
    pub produced: usize,
}

fn step(
    stream: &mut ffi::Stream,
    input: &[u8],
    output: &mut [u8],
    call: impl FnOnce(*mut ffi::Stream) -> c_int,
) -> Step {
    let given = input.len().min(u32::MAX as usize);
    let room = output.len().min(u32::MAX as usize);
    stream.next_in = input.as_ptr();
    stream.avail_in = given as u32;
    stream.next_out = output.as_mut_ptr();
    stream.avail_out = room as u32;
    let status = call(stream);
    let done = Step { status, consumed: given - stream.avail_in as usize, produced: room - stream.avail_out as usize };
    stream.next_in = std::ptr::null();
    stream.avail_in = 0;
    stream.next_out = std::ptr::null_mut();
    stream.avail_out = 0;
    done
}

/// A compressor.
pub struct Deflate(Box<ffi::Stream>);

impl Deflate {
    /// `window_bits` as zlib takes it: negative for no header, above 16 for a
    /// gzip header.
    pub fn new(level: i32, window_bits: i32, mem_level: i32, strategy: i32) -> Result<Deflate, i32> {
        let mut stream = blank();
        // SAFETY: a zeroed stream with the default allocator, and the size
        // and version of the declaration in ffi.rs.
        let status = unsafe {
            ffi::deflateInit2_(&mut *stream, level, DEFLATED, window_bits, mem_level, strategy, ffi::zlibVersion(), size_of::<ffi::Stream>() as c_int)
        };
        match status {
            OK => Ok(Deflate(stream)),
            status => Err(status),
        }
    }

    pub fn run(&mut self, input: &[u8], output: &mut [u8], flush: i32) -> Step {
        // SAFETY: an initialised stream with its buffers set by `step`.
        step(&mut self.0, input, output, |stream| unsafe { ffi::deflate(stream, flush) })
    }

    pub fn reset(&mut self) {
        // SAFETY: an initialised stream.
        unsafe { ffi::deflateReset(&mut *self.0) };
    }

    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> i32 {
        // SAFETY: the dictionary is read during the call only.
        unsafe { ffi::deflateSetDictionary(&mut *self.0, dictionary.as_ptr(), dictionary.len() as u32) }
    }
}

impl Drop for Deflate {
    fn drop(&mut self) {
        // SAFETY: initialised in `new`, ended once.
        unsafe { ffi::deflateEnd(&mut *self.0) };
    }
}

/// A decompressor.
pub struct Inflate(Box<ffi::Stream>);

impl Inflate {
    /// `window_bits` as zlib takes it: negative for no header, above 16 for
    /// gzip, above 32 for either header.
    pub fn new(window_bits: i32) -> Result<Inflate, i32> {
        let mut stream = blank();
        // SAFETY: as in `Deflate::new`.
        let status = unsafe {
            ffi::inflateInit2_(&mut *stream, window_bits, ffi::zlibVersion(), size_of::<ffi::Stream>() as c_int)
        };
        match status {
            OK => Ok(Inflate(stream)),
            status => Err(status),
        }
    }

    pub fn run(&mut self, input: &[u8], output: &mut [u8], flush: i32) -> Step {
        // SAFETY: an initialised stream with its buffers set by `step`.
        step(&mut self.0, input, output, |stream| unsafe { ffi::inflate(stream, flush) })
    }

    pub fn reset(&mut self) {
        // SAFETY: an initialised stream.
        unsafe { ffi::inflateReset(&mut *self.0) };
    }

    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> i32 {
        // SAFETY: the dictionary is read during the call only.
        unsafe { ffi::inflateSetDictionary(&mut *self.0, dictionary.as_ptr(), dictionary.len() as u32) }
    }

    /// How many bytes of input have been taken since the start.
    pub fn total_in(&self) -> u64 {
        self.0.total_in
    }
}

impl Drop for Inflate {
    fn drop(&mut self) {
        // SAFETY: initialised in `new`, ended once.
        unsafe { ffi::inflateEnd(&mut *self.0) };
    }
}

/// An open gzip file.
pub struct GzFile(*mut c_void);

impl GzFile {
    /// Takes over the descriptor; `mode` is that of `gzopen`. `None` if zlib
    /// refuses the mode, and then the descriptor is closed.
    pub fn open(fd: OwnedFd, mode: &str) -> Option<GzFile> {
        use std::os::fd::FromRawFd;
        let mode = CString::new(mode).ok()?;
        let fd = fd.into_raw_fd();
        // SAFETY: an open descriptor that the file now owns.
        let file = unsafe { ffi::gzdopen(fd, mode.as_ptr()) };
        if file.is_null() {
            // SAFETY: zlib did not take it.
            drop(unsafe { OwnedFd::from_raw_fd(fd) });
            return None;
        }
        Some(GzFile(file))
    }

    /// The bytes read, or `None` on an error.
    pub fn read(&mut self, buffer: &mut [u8]) -> Option<usize> {
        let length = buffer.len().min(i32::MAX as usize) as u32;
        // SAFETY: the buffer has room for `length` bytes.
        let count = unsafe { ffi::gzread(self.0, buffer.as_mut_ptr(), length) };
        usize::try_from(count).ok()
    }

    /// The bytes written; 0 if none could be.
    pub fn write(&mut self, data: &[u8]) -> usize {
        let length = data.len().min(i32::MAX as usize) as u32;
        // SAFETY: `length` bytes of the slice are read.
        let count = unsafe { ffi::gzwrite(self.0, data.as_ptr(), length) };
        usize::try_from(count).unwrap_or(0)
    }

    /// The new position in the uncompressed data.
    pub fn seek(&mut self, offset: i64, whence: i32) -> Option<u64> {
        // SAFETY: an open file.
        u64::try_from(unsafe { ffi::gzseek(self.0, offset, whence) }).ok()
    }

    pub fn eof(&mut self) -> bool {
        // SAFETY: an open file.
        unsafe { ffi::gzeof(self.0) != 0 }
    }

    /// The status of the error noted on the file, or `OK`.
    pub fn error(&mut self) -> i32 {
        let mut code = 0;
        // SAFETY: an open file and a place for the code.
        unsafe { ffi::gzerror(self.0, &mut code) };
        code
    }

    pub fn flush(&mut self) -> bool {
        // SAFETY: an open file.
        unsafe { ffi::gzflush(self.0, SYNC_FLUSH) == OK }
    }

    pub fn set_level(&mut self, level: i32) -> bool {
        // SAFETY: an open file.
        unsafe { ffi::gzsetparams(self.0, level, DEFAULT_STRATEGY) == OK }
    }
}

impl Drop for GzFile {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed once.
        unsafe { ffi::gzclose(self.0) };
    }
}
