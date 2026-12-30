//! Safe access to the system's ICU.
//!
//! Why the calls are sound:
//! - Text is passed with its own length.
//! - Output goes into buffers made here, whose size ICU is told; where it
//!   asks for more, the call is made again with that much.
//! - Every object ICU gives is owned by one value that closes it.
//! - Nothing here can leave its thread.

pub mod breakiter;
pub mod breaks;
pub mod calendar;
pub mod collator;
pub mod converter;
pub mod date;
pub mod formats;
mod ffi;
pub mod idn;
pub mod locale;
pub mod message;
pub mod normalizer;
pub mod number;
pub mod resource;
pub mod spoof;
pub mod translit;
pub mod uchar;

use std::ffi::{c_int, CStr};

/// A `UErrorCode`: below zero a warning, above zero a failure.
pub type Status = i32;

pub const ZERO_ERROR: Status = 0;
pub const ILLEGAL_ARGUMENT_ERROR: Status = 1;
pub const PARSE_ERROR: Status = 9;
pub const INVALID_CHAR_FOUND: Status = 10;
pub const BUFFER_OVERFLOW_ERROR: Status = 15;
pub const INTERNAL_PROGRAM_ERROR: Status = 5;

pub fn error_name(code: Status) -> String {
    // SAFETY: a static terminated string for any number.
    unsafe { CStr::from_ptr(ffi::u_errorName(code)) }.to_string_lossy().into_owned()
}

pub fn utf16(text: &[u8]) -> Result<Vec<u16>, Status> {
    match std::str::from_utf8(text) {
        Ok(text) if text.len() <= i32::MAX as usize => Ok(text.encode_utf16().collect()),
        Ok(_) => Err(BUFFER_OVERFLOW_ERROR),
        Err(_) => Err(INVALID_CHAR_FOUND),
    }
}

pub fn utf8(text: &[u16]) -> Result<Vec<u8>, Status> {
    String::from_utf16(text).map(String::into_bytes).map_err(|_| INVALID_CHAR_FOUND)
}

/// The text a call writes: it is asked into a buffer and, if that was short,
/// again into one of the size it names.
fn text_of(mut call: impl FnMut(*mut u16, i32, *mut c_int) -> i32) -> Result<Vec<u16>, Status> {
    let mut buffer = vec![0u16; 64];
    loop {
        let mut status = ZERO_ERROR;
        let length = call(buffer.as_mut_ptr(), buffer.len() as i32, &mut status);
        if status == BUFFER_OVERFLOW_ERROR && length as usize > buffer.len() {
            buffer = vec![0; length as usize];
            continue;
        }
        if status > ZERO_ERROR {
            return Err(status);
        }
        buffer.truncate(usize::try_from(length).unwrap_or(0));
        return Ok(buffer);
    }
}

/// The result of a call and the status it left, a warning or a failure.
fn with_status<T>(call: impl FnOnce(*mut c_int) -> T) -> (T, Status) {
    let mut status = ZERO_ERROR;
    let result = call(&mut status);
    (result, status)
}

/// The words of an enumeration, which is closed.
fn words(list: *mut std::ffi::c_void) -> Vec<Vec<u8>> {
    let mut words = Vec::new();
    loop {
        // SAFETY: a live enumeration; a word lives until the next one.
        let (word, status) = with_status(|status| unsafe { ffi::uenum_next(list, std::ptr::null_mut(), status) });
        if word.is_null() || status > ZERO_ERROR {
            break;
        }
        // SAFETY: a terminated word.
        words.push(unsafe { std::ffi::CStr::from_ptr(word) }.to_bytes().to_vec());
    }
    // SAFETY: as above.
    unsafe { ffi::uenum_close(list) };
    words
}

/// ICU's default locale, the process's.
pub fn default_locale() -> Vec<u8> {
    // SAFETY: a terminated string ICU keeps.
    unsafe { CStr::from_ptr(ffi::uloc_getDefault()) }.to_bytes().to_vec()
}

/// The result of a call with a status.
fn checked<T>(call: impl FnOnce(*mut c_int) -> T) -> Result<T, Status> {
    let mut status = ZERO_ERROR;
    let result = call(&mut status);
    if status > ZERO_ERROR { Err(status) } else { Ok(result) }
}
