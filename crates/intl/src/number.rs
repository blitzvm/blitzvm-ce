//! `unum`: number formats.

use crate::{ffi, text_of, with_status, Status, ZERO_ERROR};
use std::ffi::{c_void, CStr};

pub struct NumberFormat(*mut c_void);

/// Where a pattern went wrong.
pub struct PatternError {
    pub line: i32,
    pub offset: i32,
    pub status: Status,
}

impl Drop for NumberFormat {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::unum_close(self.0) };
    }
}

fn parse_error() -> ffi::ParseError {
    ffi::ParseError { line: 0, offset: 0, pre_context: [0; 16], post_context: [0; 16] }
}

impl NumberFormat {
    /// `style` is a `UNumberFormatStyle`; the pattern counts for the two
    /// styles that take one.
    pub fn open(style: i32, pattern: &[u16], locale: &CStr) -> (Option<NumberFormat>, Status) {
        let mut error = parse_error();
        // SAFETY: the pattern with its length, a terminated name.
        let (format, status) = with_status(|status| unsafe {
            ffi::unum_open(style, pattern.as_ptr(), pattern.len() as i32, locale.as_ptr(), &mut error, status)
        });
        let format = (!format.is_null()).then(|| NumberFormat(format));
        (format.filter(|_| status <= ZERO_ERROR), status)
    }

    /// A copy with the same settings.
    pub fn duplicate(&self) -> Option<NumberFormat> {
        // SAFETY: a live format; the result is a new one or null.
        let (copy, status) = with_status(|status| unsafe { ffi::unum_clone(self.0, status) });
        (!copy.is_null() && status <= ZERO_ERROR).then(|| NumberFormat(copy))
    }

    fn written(&self, call: impl FnMut(*mut u16, i32, *mut i32) -> i32) -> Result<Vec<u16>, Status> {
        text_of(call)
    }

    pub fn format_int32(&self, number: i32) -> Result<Vec<u16>, Status> {
        // SAFETY: `written` gives a buffer and its size; no position is asked.
        self.written(|out, capacity, status| unsafe {
            ffi::unum_format(self.0, number, out, capacity, std::ptr::null_mut(), status)
        })
    }

    pub fn format_int64(&self, number: i64) -> Result<Vec<u16>, Status> {
        // SAFETY: as above.
        self.written(|out, capacity, status| unsafe {
            ffi::unum_formatInt64(self.0, number, out, capacity, std::ptr::null_mut(), status)
        })
    }

    pub fn format_double(&self, number: f64) -> Result<Vec<u16>, Status> {
        // SAFETY: as above.
        self.written(|out, capacity, status| unsafe {
            ffi::unum_formatDouble(self.0, number, out, capacity, std::ptr::null_mut(), status)
        })
    }

    pub fn format_currency(&self, number: f64, currency: &[u16]) -> Result<Vec<u16>, Status> {
        let mut currency = [currency, &[0]].concat();
        // SAFETY: as above, with a terminated currency code.
        self.written(|out, capacity, status| unsafe {
            let position = std::ptr::null_mut();
            ffi::unum_formatDoubleCurrency(self.0, number, currency.as_mut_ptr(), out, capacity, position, status)
        })
    }

    /// Parses from `position`, which moves past what was read. ICU's C
    /// functions read outside the text for a position that is not in it; there
    /// is nothing to read there.
    fn parsed<T: Default>(
        &self,
        text: &[u16],
        position: &mut i32,
        call: impl FnOnce(*mut i32, *mut i32) -> T,
    ) -> (T, Status) {
        if !usize::try_from(*position).is_ok_and(|at| at <= text.len()) {
            return (T::default(), ZERO_ERROR);
        }
        with_status(|status| call(position, status))
    }

    pub fn parse_int32(&self, text: &[u16], position: &mut i32) -> (i32, Status) {
        // SAFETY: the text with its length, and places for the answers.
        self.parsed(text, position, |position, status| unsafe {
            ffi::unum_parse(self.0, text.as_ptr(), text.len() as i32, position, status)
        })
    }

    pub fn parse_int64(&self, text: &[u16], position: &mut i32) -> (i64, Status) {
        // SAFETY: as above.
        self.parsed(text, position, |position, status| unsafe {
            ffi::unum_parseInt64(self.0, text.as_ptr(), text.len() as i32, position, status)
        })
    }

    pub fn parse_double(&self, text: &[u16], position: &mut i32) -> (f64, Status) {
        // SAFETY: as above.
        self.parsed(text, position, |position, status| unsafe {
            ffi::unum_parseDouble(self.0, text.as_ptr(), text.len() as i32, position, status)
        })
    }

    /// The amount and its currency's code.
    pub fn parse_currency(&self, text: &[u16], position: &mut i32) -> (f64, Vec<u16>, Status) {
        if !usize::try_from(*position).is_ok_and(|at| at <= text.len()) {
            return (0.0, Vec::new(), crate::PARSE_ERROR);
        }
        // A code is three letters and a NUL.
        let mut currency = [0u16; 8];
        // SAFETY: as above; ICU writes a code into the room for one.
        let (number, status) = self.parsed(text, position, |position, status| unsafe {
            let length = text.len() as i32;
            ffi::unum_parseDoubleCurrency(self.0, text.as_ptr(), length, position, currency.as_mut_ptr(), status)
        });
        let end = currency.iter().position(|&unit| unit == 0).unwrap_or(currency.len());
        (number, currency[..end].to_vec(), status)
    }

    pub fn attribute(&self, attribute: i32) -> i32 {
        // SAFETY: a live format; ICU answers -1 for what it does not know.
        unsafe { ffi::unum_getAttribute(self.0, attribute) }
    }

    pub fn set_attribute(&self, attribute: i32, value: i32) {
        // SAFETY: as above.
        unsafe { ffi::unum_setAttribute(self.0, attribute, value) };
    }

    pub fn double_attribute(&self, attribute: i32) -> f64 {
        // SAFETY: as above.
        unsafe { ffi::unum_getDoubleAttribute(self.0, attribute) }
    }

    pub fn set_double_attribute(&self, attribute: i32, value: f64) {
        // SAFETY: as above.
        unsafe { ffi::unum_setDoubleAttribute(self.0, attribute, value) };
    }

    pub fn text_attribute(&self, attribute: i32) -> Result<Vec<u16>, Status> {
        // SAFETY: `written` gives a buffer and its size.
        self.written(|out, capacity, status| unsafe {
            ffi::unum_getTextAttribute(self.0, attribute, out, capacity, status)
        })
    }

    pub fn set_text_attribute(&self, attribute: i32, value: &[u16]) -> Status {
        // SAFETY: the value with its length.
        with_status(|status| unsafe {
            ffi::unum_setTextAttribute(self.0, attribute, value.as_ptr(), value.len() as i32, status)
        })
        .1
    }

    /// `symbol` must be below `SYMBOLS`.
    pub fn symbol(&self, symbol: i32) -> Result<Vec<u16>, Status> {
        // SAFETY: `written` gives a buffer and its size.
        self.written(|out, capacity, status| unsafe { ffi::unum_getSymbol(self.0, symbol, out, capacity, status) })
    }

    pub fn set_symbol(&self, symbol: i32, value: &[u16]) -> Status {
        // SAFETY: the value with its length.
        with_status(|status| unsafe {
            ffi::unum_setSymbol(self.0, symbol, value.as_ptr(), value.len() as i32, status)
        })
        .1
    }

    pub fn pattern(&self) -> Result<Vec<u16>, Status> {
        // SAFETY: `written` gives a buffer and its size.
        self.written(|out, capacity, status| unsafe { ffi::unum_toPattern(self.0, 0, out, capacity, status) })
    }

    pub fn apply_pattern(&self, pattern: &[u16]) -> Result<Status, PatternError> {
        let mut error = parse_error();
        // SAFETY: the pattern with its length.
        let ((), status) = with_status(|status| unsafe {
            ffi::unum_applyPattern(self.0, 0, pattern.as_ptr(), pattern.len() as i32, &mut error, status)
        });
        if status > ZERO_ERROR {
            return Err(PatternError { line: error.line, offset: error.offset, status });
        }
        Ok(status)
    }

    pub fn locale(&self, kind: i32) -> (Option<Vec<u8>>, Status) {
        // SAFETY: ICU checks the kind.
        let (name, status) = with_status(|status| unsafe { ffi::unum_getLocaleByType(self.0, kind, status) });
        // SAFETY: a terminated string that lives as long as the format.
        let name = (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) }.to_bytes().to_vec());
        (name, status)
    }
}

/// `UNUM_FORMAT_SYMBOL_COUNT`.
pub const SYMBOLS: i32 = 29;
