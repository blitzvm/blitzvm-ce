//! `icu::MessageFormat`, through `msgfmt.cpp`.

use crate::{ffi::ParseError, text_of, with_status, Status, ZERO_ERROR};
use std::ffi::{c_char, c_int, c_void, CStr};

/// `BlitzValue`.
#[repr(C)]
struct RawValue {
    kind: i32,
    number: f64,
    integer: i64,
    text: *const u16,
    length: i32,
}

type Found = extern "C" fn(*mut c_void, *const u16, i32, i32, i32);

unsafe extern "C" {
    fn blitz_msg_open(
        pattern: *const u16,
        length: i32,
        locale: *const c_char,
        error: *mut ParseError,
        status: *mut c_int,
    ) -> *mut c_void;
    fn blitz_msg_close(format: *mut c_void);
    fn blitz_msg_clone(format: *const c_void) -> *mut c_void;
    fn blitz_msg_apply(format: *mut c_void, pattern: *const u16, length: i32, error: *mut ParseError, status: *mut c_int);
    fn blitz_msg_locale(format: *const c_void) -> *const c_char;
    fn blitz_msg_arguments(format: *const c_void, found: Found, context: *mut c_void) -> i32;
    fn blitz_msg_set_zone(format: *mut c_void, zone: *const u16, length: i32);
    fn blitz_msg_format(
        format: *const c_void,
        names: *const RawValue,
        values: *const RawValue,
        count: i32,
        out: *mut u16,
        capacity: i32,
        status: *mut c_int,
    ) -> i32;
    fn blitz_msg_parse(
        format: *const c_void,
        text: *const u16,
        length: i32,
        count: *mut i32,
        status: *mut c_int,
    ) -> *mut c_void;
    fn blitz_msg_value(values: *const c_void, index: i32, out: *mut RawValue);
    fn blitz_msg_values_close(values: *mut c_void);
}

/// The value of an argument.
pub enum Argument {
    /// Milliseconds since 1970.
    Date(f64),
    Double(f64),
    Int32(i32),
    Int64(i64),
    Text(Vec<u16>),
}

/// The type a pattern gives an argument.
#[derive(Clone, Copy, PartialEq)]
pub enum Type {
    Date,
    Double,
    Int32,
    Text,
    Int64,
    /// Not said.
    Unknown,
}

/// `Formattable::Type`.
fn type_of(number: i32) -> Type {
    match number {
        0 => Type::Date,
        1 => Type::Double,
        2 => Type::Int32,
        3 => Type::Text,
        5 => Type::Int64,
        _ => Type::Unknown,
    }
}

/// An argument as the pattern names it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Name {
    Number(i32),
    Word(Vec<u16>),
}

/// Where a pattern is wrong.
pub struct PatternError {
    pub status: Status,
    pub line: i32,
    pub offset: i32,
    pub before: Vec<u16>,
    pub after: Vec<u16>,
}

pub(crate) fn pattern_error(error: &ParseError, status: Status) -> PatternError {
    let context = |units: &[u16; 16]| units.iter().copied().take_while(|&unit| unit != 0).collect();
    PatternError {
        status,
        line: error.line,
        offset: error.offset,
        before: context(&error.pre_context),
        after: context(&error.post_context),
    }
}

pub struct MessageFormat(*mut c_void);

impl Drop for MessageFormat {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { blitz_msg_close(self.0) };
    }
}

extern "C" fn collect(context: *mut c_void, name: *const u16, length: i32, number: i32, kind: i32) {
    // SAFETY: the context is the vector `arguments` passes, and the name has
    // the length given.
    unsafe {
        let found = &mut *context.cast::<Vec<(Name, Type)>>();
        let name = if name.is_null() {
            Name::Number(number)
        } else {
            Name::Word(std::slice::from_raw_parts(name, length as usize).to_vec())
        };
        found.push((name, type_of(kind)));
    }
}

impl MessageFormat {
    pub fn open(pattern: &[u16], locale: &CStr) -> Result<(MessageFormat, Status), PatternError> {
        let mut error = ParseError { line: 0, offset: 0, pre_context: [0; 16], post_context: [0; 16] };
        // SAFETY: the pattern with its length, a terminated name.
        let (format, status) = with_status(|status| unsafe {
            blitz_msg_open(pattern.as_ptr(), pattern.len() as i32, locale.as_ptr(), &mut error, status)
        });
        let format = (!format.is_null()).then(|| MessageFormat(format));
        match format {
            Some(format) if status <= ZERO_ERROR => Ok((format, status)),
            _ => Err(pattern_error(&error, status)),
        }
    }

    /// A copy with the same pattern and settings.
    pub fn duplicate(&self) -> Option<MessageFormat> {
        // SAFETY: a live format; the result is a new one or null.
        let copy = unsafe { blitz_msg_clone(self.0) };
        (!copy.is_null()).then(|| MessageFormat(copy))
    }

    /// Changes the pattern. A format whose new pattern fails is of no use:
    /// apply it to a copy.
    pub fn apply(&self, pattern: &[u16]) -> Result<(), PatternError> {
        let mut error = ParseError { line: 0, offset: 0, pre_context: [0; 16], post_context: [0; 16] };
        // SAFETY: the pattern with its length.
        let ((), status) = with_status(|status| unsafe {
            blitz_msg_apply(self.0, pattern.as_ptr(), pattern.len() as i32, &mut error, status)
        });
        if status > ZERO_ERROR {
            return Err(pattern_error(&error, status));
        }
        Ok(())
    }

    pub fn locale(&self) -> Vec<u8> {
        // SAFETY: a terminated string that lives as long as the format.
        unsafe { CStr::from_ptr(blitz_msg_locale(self.0)) }.to_bytes().to_vec()
    }

    /// The arguments of the pattern and the type each use gives, or what is
    /// wrong with it.
    pub fn arguments(&self) -> Result<Vec<(Name, Type)>, &'static str> {
        let mut found: Vec<(Name, Type)> = Vec::new();
        // SAFETY: `collect` takes the vector given as its context.
        let failure = unsafe { blitz_msg_arguments(self.0, collect, std::ptr::from_mut(&mut found).cast()) };
        match failure {
            0 => Ok(found),
            1 => Err("Found part with negative number"),
            2 => Err("Invalid part type encountered"),
            _ => Err("Expected UMSGPAT_PART_TYPE_ARG_TYPE part following UMSGPAT_ARG_TYPE_SIMPLE part"),
        }
    }

    pub fn set_time_zone(&self, zone: &[u16]) {
        // SAFETY: the zone with its length.
        unsafe { blitz_msg_set_zone(self.0, zone.as_ptr(), zone.len() as i32) };
    }

    pub fn format(&self, arguments: &[(Vec<u16>, Argument)]) -> Result<Vec<u16>, Status> {
        let raw = |kind: i32, number: f64, integer: i64, text: &[u16]| RawValue {
            kind,
            number,
            integer,
            text: text.as_ptr(),
            length: text.len() as i32,
        };
        let names: Vec<RawValue> = arguments.iter().map(|(name, _)| raw(3, 0.0, 0, name)).collect();
        let values: Vec<RawValue> = arguments
            .iter()
            .map(|(_, value)| match value {
                Argument::Date(millis) => raw(0, *millis, 0, &[]),
                Argument::Double(number) => raw(1, *number, 0, &[]),
                Argument::Int32(number) => raw(2, 0.0, (*number).into(), &[]),
                Argument::Text(text) => raw(3, 0.0, 0, text),
                Argument::Int64(number) => raw(5, 0.0, *number, &[]),
            })
            .collect();
        // SAFETY: as many names as values, their texts borrowed from
        // `arguments`; `text_of` gives a buffer and its size.
        text_of(|out, capacity, status| unsafe {
            let count = values.len() as i32;
            blitz_msg_format(self.0, names.as_ptr(), values.as_ptr(), count, out, capacity, status)
        })
    }

    /// The values a message was made with; `None` for one of a kind that has
    /// no value here.
    pub fn parse(&self, text: &[u16]) -> Result<Vec<Option<Argument>>, Status> {
        let mut count = 0;
        // SAFETY: the text with its length, a place for the count.
        let (values, status) = with_status(|status| unsafe {
            blitz_msg_parse(self.0, text.as_ptr(), text.len() as i32, &mut count, status)
        });
        let read = |index: i32| {
            let mut value = RawValue { kind: -1, number: 0.0, integer: 0, text: std::ptr::null(), length: 0 };
            // SAFETY: an index below the count; the text lives until the
            // values are closed, after it is copied.
            unsafe {
                blitz_msg_value(values, index, &mut value);
                match value.kind {
                    0 => Some(Argument::Date(value.number)),
                    1 => Some(Argument::Double(value.number)),
                    2 => Some(Argument::Int32(value.integer as i32)),
                    3 => Some(Argument::Text(if value.length > 0 {
                        std::slice::from_raw_parts(value.text, value.length as usize).to_vec()
                    } else {
                        Vec::new()
                    })),
                    5 => Some(Argument::Int64(value.integer)),
                    _ => None,
                }
            }
        };
        let found = (status <= ZERO_ERROR).then(|| (0..count).map(read).collect());
        // SAFETY: what `parse` gave, or null.
        unsafe { blitz_msg_values_close(values) };
        found.ok_or(status)
    }
}
