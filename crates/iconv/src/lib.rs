//! The C library's character set conversion behind a safe interface. This is a
//! C binding: the one place with `unsafe`.
//!
//! Functions bound, all from the C library: `iconv_open`, `iconv`,
//! `iconv_close` and `setlocale`.
//!
//! `//TRANSLIT` follows the locale of the process. As PHP does, the first
//! conversion sets its character type to `C.UTF-8`.
//!
//! Why the lifetimes hold:
//!
//! - [`Converter`] owns the descriptor, closes it once in `drop`, and is
//!   neither `Clone` nor `Copy`. The raw pointer field also keeps it off other
//!   threads.
//! - The character set names are read only during `iconv_open`.
//! - `iconv` reads the input and writes the output only during the call, within
//!   the lengths given to it; the descriptor keeps only its shift state, never
//!   a pointer into either.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr;
use std::sync::Once;

unsafe extern "C" {
    fn iconv_open(tocode: *const c_char, fromcode: *const c_char) -> *mut c_void;
    fn iconv(
        cd: *mut c_void,
        inbuf: *mut *mut c_char,
        inbytesleft: *mut usize,
        outbuf: *mut *mut c_char,
        outbytesleft: *mut usize,
    ) -> usize;
    fn iconv_close(cd: *mut c_void) -> c_int;
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
}

const LC_CTYPE: c_int = 0;

fn use_utf8_locale() {
    static ONCE: Once = Once::new();
    // SAFETY: the name is a NUL-terminated string, and the locale is set once.
    ONCE.call_once(|| {
        unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) };
    });
}

const E2BIG: i32 = 7;
const EINVAL: i32 = 22;
const EILSEQ: i32 = 84;

/// Why a conversion stopped, as `errno` says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The output is full.
    OutputFull,
    /// The input ends inside a character.
    Incomplete,
    /// The input holds something that is no character, or one that the target
    /// does not have.
    Illegal,
    Other(i32),
}

impl Error {
    fn last() -> Error {
        match errno() {
            E2BIG => Error::OutputFull,
            EINVAL => Error::Incomplete,
            EILSEQ => Error::Illegal,
            other => Error::Other(other),
        }
    }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// What one call did.
pub struct Step {
    /// Bytes of the input converted.
    pub read: usize,
    /// Bytes put into the output.
    pub written: usize,
    pub result: Result<(), Error>,
}

pub struct Converter {
    cd: *mut c_void,
}

impl Converter {
    /// The error is true if the C library does not know the conversion.
    pub fn open(to: &CStr, from: &CStr) -> Result<Converter, bool> {
        use_utf8_locale();
        // SAFETY: both names are NUL-terminated strings.
        let cd = unsafe { iconv_open(to.as_ptr(), from.as_ptr()) };
        if cd as isize == -1 { Err(errno() == EINVAL) } else { Ok(Converter { cd }) }
    }

    /// Converts as much of the input as fits. Without input, writes what ends
    /// the output and returns to the initial state.
    pub fn step(&mut self, input: Option<&[u8]>, output: &mut [u8]) -> Step {
        let mut out = output.as_mut_ptr().cast::<c_char>();
        let mut out_left = output.len();
        let (mut in_ptr, mut in_left) = match input {
            // iconv does not write through the input pointer.
            Some(input) => (input.as_ptr().cast_mut().cast::<c_char>(), input.len()),
            None => (ptr::null_mut(), 0),
        };
        let (in_ref, left_ref): (*mut *mut c_char, *mut usize) = match input {
            Some(_) => (&mut in_ptr, &mut in_left),
            None => (ptr::null_mut(), ptr::null_mut()),
        };
        // SAFETY: each pointer comes with the length of its buffer, and the
        // descriptor is open.
        let status = unsafe { iconv(self.cd, in_ref, left_ref, &mut out, &mut out_left) };
        let result = if status == usize::MAX { Err(Error::last()) } else { Ok(()) };
        Step { read: input.map_or(0, |i| i.len() - in_left), written: output.len() - out_left, result }
    }

    /// Forgets the shift state.
    pub fn reset(&mut self) {
        // SAFETY: all buffers may be null to reset the descriptor.
        unsafe { iconv(self.cd, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };
    }
}

impl Drop for Converter {
    fn drop(&mut self) {
        // SAFETY: the descriptor is open and closed only here.
        unsafe { iconv_close(self.cd) };
    }
}
