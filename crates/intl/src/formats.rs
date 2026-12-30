//! `ulistfmt`, `unumrf` and `udatpg`: lists, ranges of numbers and the
//! patterns of dates.

use crate::{ffi, with_status, Status, BUFFER_OVERFLOW_ERROR, ZERO_ERROR};
use std::ffi::{c_void, CStr};

/// The text `call` writes into a buffer, first asked for its length.
fn written(mut call: impl FnMut(*mut u16, i32, &mut Status) -> i32) -> Result<Vec<u16>, Status> {
    let mut status = ZERO_ERROR;
    let length = call(std::ptr::null_mut(), 0, &mut status);
    if status > ZERO_ERROR && status != BUFFER_OVERFLOW_ERROR {
        return Err(status);
    }
    let mut out = vec![0u16; usize::try_from(length).unwrap_or(0) + 1];
    status = ZERO_ERROR;
    let length = call(out.as_mut_ptr(), out.len() as i32, &mut status);
    if status > ZERO_ERROR {
        return Err(status);
    }
    out.truncate(usize::try_from(length).unwrap_or(0));
    Ok(out)
}

fn made((handle, status): (*mut c_void, Status)) -> Result<*mut c_void, Status> {
    if status > ZERO_ERROR || handle.is_null() { Err(status) } else { Ok(handle) }
}

pub struct ListFormatter(*mut c_void);

impl Drop for ListFormatter {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::ulistfmt_close(self.0) };
    }
}

impl ListFormatter {
    /// The type and the width are those of ICU's two enumerations.
    pub fn open(locale: &CStr, kind: i32, width: i32) -> Result<ListFormatter, Status> {
        // SAFETY: a terminated name.
        let opened = with_status(|status| unsafe { ffi::ulistfmt_openForType(locale.as_ptr(), kind, width, status) });
        made(opened).map(ListFormatter)
    }

    pub fn format(&self, items: &[Vec<u16>]) -> Result<Vec<u16>, Status> {
        let pointers: Vec<*const u16> = items.iter().map(|item| item.as_ptr()).collect();
        let lengths: Vec<i32> = items.iter().map(|item| item.len() as i32).collect();
        let count = items.len() as i32;
        written(|out, capacity, status| {
            // SAFETY: the items with their lengths, the buffer with its own.
            unsafe {
                ffi::ulistfmt_format(self.0, pointers.as_ptr(), lengths.as_ptr(), count, out, capacity, status)
            }
        })
    }
}

#[derive(Clone, Copy)]
pub enum Number {
    Int(i64),
    Float(f64),
}

impl Number {
    /// As a double, if that loses nothing.
    fn exact(self) -> Option<f64> {
        match self {
            Number::Float(number) => Some(number),
            Number::Int(number) => (number.unsigned_abs() <= 1 << 53).then_some(number as f64),
        }
    }

    /// In decimal, as ICU reads it.
    fn decimal(self) -> String {
        match self {
            Number::Int(number) => number.to_string(),
            Number::Float(number) if number.is_nan() => "NaN".to_string(),
            Number::Float(number) if number == f64::INFINITY => "Infinity".to_string(),
            Number::Float(number) if number == f64::NEG_INFINITY => "-Infinity".to_string(),
            Number::Float(number) => format!("{number:e}"),
        }
    }
}

pub struct RangeFormatter(*mut c_void);

impl Drop for RangeFormatter {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::unumrf_close(self.0) };
    }
}

impl RangeFormatter {
    pub fn open(skeleton: &[u16], collapse: i32, identity: i32, locale: &CStr) -> Result<RangeFormatter, Status> {
        let mut error = ffi::ParseError { line: 0, offset: 0, pre_context: [0; 16], post_context: [0; 16] };
        // SAFETY: the skeleton with its length and a terminated name.
        let opened = with_status(|status| unsafe {
            let (text, length) = (skeleton.as_ptr(), skeleton.len() as i32);
            let locale = locale.as_ptr();
            ffi::unumrf_openForSkeletonWithCollapseAndIdentityFallback(
                text, length, collapse, identity, locale, &mut error, status,
            )
        });
        made(opened).map(RangeFormatter)
    }

    pub fn format(&self, first: Number, second: Number) -> Result<Vec<u16>, Status> {
        // SAFETY: the result is closed below, after the text it keeps is
        // copied; the numbers go with their lengths.
        unsafe {
            let mut status = ZERO_ERROR;
            let result = ffi::unumrf_openResult(&mut status);
            // Only the function for doubles knows that two numbers were equal
            // before they were rounded.
            match (first.exact(), second.exact()) {
                (Some(a), Some(b)) => ffi::unumrf_formatDoubleRange(self.0, a, b, result, &mut status),
                _ => {
                    let (a, b) = (first.decimal(), second.decimal());
                    let (a_length, b_length) = (a.len() as i32, b.len() as i32);
                    let (a, b) = (a.as_ptr(), b.as_ptr());
                    ffi::unumrf_formatDecimalRange(self.0, a, a_length, b, b_length, result, &mut status);
                }
            }
            let value = ffi::unumrf_resultAsValue(result, &mut status);
            let mut length = 0;
            let text = if status > ZERO_ERROR {
                std::ptr::null()
            } else {
                ffi::ufmtval_getString(value, &mut length, &mut status)
            };
            let out = if text.is_null() {
                Err(status)
            } else {
                Ok(std::slice::from_raw_parts(text, length as usize).to_vec())
            };
            ffi::unumrf_closeResult(result);
            out
        }
    }
}

pub struct PatternGenerator(*mut c_void);

impl Drop for PatternGenerator {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::udatpg_close(self.0) };
    }
}

impl PatternGenerator {
    pub fn open(locale: &CStr) -> Result<PatternGenerator, Status> {
        // SAFETY: a terminated name.
        let opened = with_status(|status| unsafe { ffi::udatpg_open(locale.as_ptr(), status) });
        made(opened).map(PatternGenerator)
    }

    pub fn duplicate(&self) -> Option<PatternGenerator> {
        // SAFETY: a live generator.
        made(with_status(|status| unsafe { ffi::udatpg_clone(self.0, status) })).ok().map(PatternGenerator)
    }

    pub fn best_pattern(&self, skeleton: &[u16]) -> Result<Vec<u16>, Status> {
        written(|out, capacity, status| {
            // SAFETY: the skeleton and the buffer with their lengths.
            unsafe {
                let (text, length) = (skeleton.as_ptr(), skeleton.len() as i32);
                ffi::udatpg_getBestPattern(self.0, text, length, out, capacity, status)
            }
        })
    }
}

/// The skeleton of a pattern; the base one tells no lengths of fields.
pub fn skeleton(pattern: &[u16], base: bool) -> Result<Vec<u16>, Status> {
    let function = if base { ffi::udatpg_getBaseSkeleton } else { ffi::udatpg_getSkeleton };
    written(|out, capacity, status| {
        // SAFETY: the pattern and the buffer with their lengths; the first
        // argument is not used.
        unsafe {
            function(std::ptr::null_mut(), pattern.as_ptr(), pattern.len() as i32, out, capacity, status)
        }
    })
}
