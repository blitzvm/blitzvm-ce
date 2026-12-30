//! `NumberFormatter` and the `numfmt_` functions.
//!
//! Ported from php-src `ext/intl/formatter` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{check, failed, set_code};
use super::object::{self, construct, error_code, error_message, locale_name, target};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::number::{NumberFormat, SYMBOLS};
use blitz_intl::{utf16, utf8, Status, ILLEGAL_ARGUMENT_ERROR, PARSE_ERROR};
use blitz_runtime::convert::{to_float, to_int};
use blitz_runtime::Value;
use indexmap::IndexMap;
use std::rc::Rc;

const UNSUPPORTED_ERROR: Status = 16;

// `NumberFormatter::TYPE_*`
const TYPE_DEFAULT: i64 = 0;
const TYPE_INT32: i64 = 1;
const TYPE_INT64: i64 = 2;
const TYPE_DOUBLE: i64 = 3;
const TYPE_CURRENCY: i64 = 4;

const SHARED: [(&str, &str, Handler); 17] = [
    ("create", "numfmt_create", create),
    ("format", "numfmt_format", format),
    ("parse", "numfmt_parse", parse),
    ("formatCurrency", "numfmt_format_currency", format_currency),
    ("parseCurrency", "numfmt_parse_currency", parse_currency),
    ("setAttribute", "numfmt_set_attribute", set_attribute),
    ("getAttribute", "numfmt_get_attribute", get_attribute),
    ("setTextAttribute", "numfmt_set_text_attribute", set_text_attribute),
    ("getTextAttribute", "numfmt_get_text_attribute", get_text_attribute),
    ("setSymbol", "numfmt_set_symbol", set_symbol),
    ("getSymbol", "numfmt_get_symbol", get_symbol),
    ("setPattern", "numfmt_set_pattern", set_pattern),
    ("getPattern", "numfmt_get_pattern", get_pattern),
    ("getLocale", "numfmt_get_locale", get_locale),
    ("getErrorCode", "numfmt_get_error_code", error_code::<NumberFormat>),
    ("getErrorMessage", "numfmt_get_error_message", error_message::<NumberFormat>),
    ("__construct", "numfmt_create", create),
];

pub(super) fn register(table: &mut Table) {
    for (method, function, handler) in SHARED {
        if method != "__construct" {
            table.add(function, handler);
        }
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, "NumberFormatter", &SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, "NumberFormatter", &[("__clone", |interp, args| {
        object::clone::<NumberFormat>(interp, args, "NumberFormatter", NumberFormat::duplicate)
    })]);
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    construct(interp, args, "NumberFormatter", |interp, args| {
        let style = args.int(1) as i32;
        let locale = match locale_name(interp, &args.str(0)) {
            Ok(locale) => locale,
            Err(error) => return Ok(Err(error)),
        };
        let pattern = match args.non_null(2) {
            Some(_) => match utf16(&args.str(2)) {
                Ok(pattern) => pattern,
                Err(code) => return Ok(Err((code, "error converting pattern to UTF-16".to_string()))),
            },
            None => Vec::new(),
        };
        if !blitz_intl::locale::has_language(&locale) {
            let message = format!("\"{}\" is invalid", locale.to_string_lossy());
            return Err(argument_value(interp, args, 0, &message));
        }
        let locale = blitz_intl::locale::canonical(&locale).unwrap_or(locale);
        Ok(match NumberFormat::open(style, &pattern, &locale) {
            (Some(format), status) => Ok((format, status)),
            (None, status) => {
                // The C function has its own word for a style that is none.
                let status = if status == UNSUPPORTED_ERROR { ILLEGAL_ARGUMENT_ERROR } else { status };
                Err((status, "number formatter creation failed".to_string()))
            }
        })
    })
}

fn format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let number = args.get(first).clone();
    let kind = match args.int_or(first + 1, TYPE_DEFAULT) {
        TYPE_DEFAULT if matches!(number, Value::Float(_)) => TYPE_DOUBLE,
        TYPE_DEFAULT => TYPE_INT64,
        kind => kind,
    };
    let format = &formatter.value;
    let written = match kind {
        TYPE_INT32 => format.format_int32(to_int(&number) as i32),
        // PHP casts a float as C does: one out of range gives the least integer.
        TYPE_INT64 => format.format_int64(match number {
            Value::Float(f) if f >= i64::MIN as f64 && f < i64::MAX as f64 => f as i64,
            Value::Float(_) => i64::MIN,
            _ => to_int(&number),
        }),
        TYPE_DOUBLE => format.format_double(to_float(&number)),
        TYPE_CURRENCY => {
            let instead = if args.this.is_some() { "NumberFormatter::formatCurrency()" } else { "numfmt_format_currency()" };
            let message = format!("cannot be NumberFormatter::TYPE_CURRENCY constant, use {instead} {} instead",
                if args.this.is_some() { "method" } else { "function" });
            return Err(argument_value(interp, args, first + 1, &message));
        }
        _ => return Err(argument_value(interp, args, first + 1, "must be a NumberFormatter::TYPE_* constant")),
    };
    text(interp, args, &formatter.error, written, "Number formatting failed")
}

/// A string ICU wrote, or `false` with its failure.
fn text(
    interp: &Interp,
    args: &Args,
    error: &std::cell::RefCell<super::error::Error>,
    written: std::result::Result<Vec<u16>, Status>,
    message: &str,
) -> Result<Value> {
    match written.and_then(|units| utf8(&units)) {
        Ok(bytes) => Ok(Value::str(bytes)),
        Err(code) => failed(interp, args, Some(error), code, message),
    }
}

fn format_currency(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let number = args.float(first);
    let currency = match utf16(&args.str(first + 1)) {
        Ok(currency) => currency,
        Err(code) => return failed(interp, args, Some(&formatter.error), code, "Currency conversion to UTF-16 failed"),
    };
    let written = formatter.value.format_currency(number, &currency);
    text(interp, args, &formatter.error, written, "Number formatting failed")
}

/// Where in the UTF-16 a byte offset of the string is. One outside the string
/// stays as it is; one inside a character fails.
fn units_before(text: &[u8], position: i32) -> std::result::Result<i32, Status> {
    match usize::try_from(position).ok().and_then(|at| text.get(..at)) {
        Some(before) => utf16(before).map(|units| units.len() as i32),
        None => Ok(position),
    }
}

/// The byte offset of a place in the UTF-16.
fn bytes_before(text: &[u16], position: i32) -> i32 {
    let Some(mut at) = usize::try_from(position).ok().filter(|&at| at <= text.len()) else { return position };
    // Not between the halves of a pair.
    if at > 0 && at < text.len() && (0xD800..0xDC00).contains(&text[at - 1]) && (0xDC00..0xE000).contains(&text[at]) {
        at -= 1;
    }
    utf8(&text[..at]).map_or(position, |bytes| bytes.len() as i32)
}

/// The `&$offset` argument.
fn offset(interp: &Interp, args: &mut Args, index: usize) -> Result<Option<i32>> {
    if args.len() <= index {
        return Ok(None);
    }
    let value = args.cell(index).borrow().clone();
    if matches!(value, Value::Null) {
        return Ok(None);
    }
    i32::try_from(to_int(&value)).map(Some).map_err(|_| {
        let message = format!("must be between {} and {}", i32::MIN, i32::MAX);
        argument_value(interp, args, index, &message)
    })
}

fn assign(args: &mut Args, index: usize, value: Value) {
    let old = args.cell(index).replace(value);
    drop(old);
}

fn parse(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let error = &formatter.error;
    let string = args.str(first);
    let kind = args.int_or(first + 1, TYPE_DOUBLE);
    let given = offset(interp, args, first + 2)?;
    let units = match utf16(&string) {
        Ok(units) => units,
        Err(code) => return failed(interp, args, Some(error), code, "String conversion to UTF-16 failed"),
    };
    let mut position = match units_before(&string, given.unwrap_or(0)) {
        Ok(position) => position,
        Err(code) => return failed(interp, args, Some(error), code, "Invalid UTF-8 offset"),
    };
    let format = &formatter.value;
    let (value, status) = match kind {
        TYPE_INT32 => {
            let (number, status) = format.parse_int32(&units, &mut position);
            (Value::Int(number.into()), status)
        }
        TYPE_INT64 => {
            let (number, status) = format.parse_int64(&units, &mut position);
            (Value::Int(number), status)
        }
        TYPE_DOUBLE => {
            let (number, status) = format.parse_double(&units, &mut position);
            (Value::Float(number), status)
        }
        TYPE_CURRENCY => {
            let message = if args.this.is_some() {
                "cannot be NumberFormatter::TYPE_CURRENCY constant, use NumberFormatter::parseCurrency() method instead"
            } else {
                "cannot be NumberFormatter::TYPE_CURRENCY constant, use numfmt_parse_currency() function instead"
            };
            return Err(argument_value(interp, args, first + 1, message));
        }
        _ => return Err(argument_value(interp, args, first + 1, "must be a NumberFormatter::TYPE_* constant")),
    };
    // A failed parse leaves the offset where it was.
    if let Some(given) = given {
        let at = if status == PARSE_ERROR { given } else { bytes_before(&units, position) };
        assign(args, first + 2, Value::Int(at.into()));
    }
    let fine = check(interp, args, error, status, "Number parsing failed")?;
    Ok(if fine { value } else { Value::Bool(false) })
}

fn parse_currency(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let error = &formatter.error;
    let string = args.str(first);
    let units = match utf16(&string) {
        Ok(units) => units,
        Err(code) => return failed(interp, args, Some(error), code, "String conversion to UTF-16 failed"),
    };
    let given = offset(interp, args, first + 2)?;
    let mut position = match units_before(&string, given.unwrap_or(0)) {
        Ok(position) => position,
        Err(code) => return failed(interp, args, Some(error), code, "Invalid UTF-8 offset"),
    };
    let (number, currency, status) = formatter.value.parse_currency(&units, &mut position);
    if status > 0 {
        return failed(interp, args, Some(error), PARSE_ERROR, "Number parsing failed");
    }
    if given.is_some() {
        assign(args, first + 2, Value::Int(bytes_before(&units, position).into()));
    }
    match utf8(&currency) {
        Ok(currency) => assign(args, first + 1, Value::str(currency)),
        Err(code) => return failed(interp, args, Some(error), code, "Currency conversion to UTF-8 failed"),
    }
    Ok(Value::Float(number))
}

/// The attributes that are whole numbers; `ROUNDING_INCREMENT` (12) is the one
/// that is not.
fn is_integer_attribute(attribute: i64) -> bool {
    matches!(attribute, 0..=11 | 13..=19)
}

fn get_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let attribute = args.int(first);
    let value = match attribute {
        12 => Some(formatter.value.double_attribute(12)).filter(|&v| v != -1.0).map(Value::Float),
        _ if is_integer_attribute(attribute) => {
            Some(formatter.value.attribute(attribute as i32)).filter(|&v| v != -1).map(|v| Value::Int(v.into()))
        }
        _ => None,
    };
    match value {
        Some(value) => Ok(value),
        None => failed(interp, args, Some(&formatter.error), UNSUPPORTED_ERROR, "Error getting attribute value"),
    }
}

fn set_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let (attribute, value) = (args.int(first), args.get(first + 1).clone());
    match attribute {
        12 => formatter.value.set_double_attribute(12, to_float(&value)),
        _ if is_integer_attribute(attribute) => {
            formatter.value.set_attribute(attribute as i32, to_int(&value) as i32);
        }
        _ => return failed(interp, args, Some(&formatter.error), UNSUPPORTED_ERROR, "Error setting attribute value"),
    }
    Ok(Value::Bool(true))
}

fn get_text_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let written = formatter.value.text_attribute(args.int(first) as i32);
    text(interp, args, &formatter.error, written, "Error getting attribute value")
}

fn set_text_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let value = match utf16(&args.str(first + 1)) {
        Ok(value) => value,
        Err(code) => {
            let message = "Error converting attribute value to UTF-16";
            return failed(interp, args, Some(&formatter.error), code, message);
        }
    };
    let status = formatter.value.set_text_attribute(args.int(first) as i32, &value);
    Ok(Value::Bool(check(interp, args, &formatter.error, status, "Error setting text attribute")?))
}

/// The number of a symbol; ICU reads past its table for others.
fn symbol(number: i64) -> Option<i32> {
    i32::try_from(number).ok().filter(|number| (0..SYMBOLS).contains(number))
}

/// The complaint about a symbol, which touches no object.
fn no_symbol(interp: &Interp, args: &Args) -> Result<Value> {
    set_code(interp, ILLEGAL_ARGUMENT_ERROR);
    failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "invalid symbol value")
}

fn get_symbol(interp: &Interp, args: &mut Args) -> Result<Value> {
    // Refused before the object is looked at, which keeps its last error.
    let Some(symbol) = symbol(args.int(usize::from(args.this.is_none()))) else { return no_symbol(interp, args) };
    let (formatter, _) = target::<NumberFormat>(interp, args)?;
    let written = formatter.value.symbol(symbol);
    text(interp, args, &formatter.error, written, "Error getting symbol value")
}

fn set_symbol(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(symbol) = symbol(args.int(usize::from(args.this.is_none()))) else { return no_symbol(interp, args) };
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let value = match utf16(&args.str(first + 1)) {
        Ok(value) => value,
        Err(code) => {
            let message = "Error converting symbol value to UTF-16";
            return failed(interp, args, Some(&formatter.error), code, message);
        }
    };
    let status = formatter.value.set_symbol(symbol, &value);
    Ok(Value::Bool(check(interp, args, &formatter.error, status, "Error setting symbol value")?))
}

fn get_pattern(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, _) = target::<NumberFormat>(interp, args)?;
    let written = formatter.value.pattern();
    text(interp, args, &formatter.error, written, "Error getting formatter pattern")
}

fn set_pattern(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    let pattern = match utf16(&args.str(first)) {
        Ok(pattern) => pattern,
        Err(code) => {
            return failed(interp, args, Some(&formatter.error), code, "Error converting pattern to UTF-16");
        }
    };
    match formatter.value.apply_pattern(&pattern) {
        Ok(status) => Ok(Value::Bool(check(interp, args, &formatter.error, status, "")?)),
        Err(e) => {
            let message = format!("Error setting pattern value at line {}, offset {}", e.line, e.offset);
            failed(interp, args, Some(&formatter.error), e.status, &message)
        }
    }
}

fn get_locale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<NumberFormat>(interp, args)?;
    // `ULOC_ACTUAL_LOCALE` is 0.
    let (name, status) = formatter.value.locale(args.int_or(first, 0) as i32);
    let fine = check(interp, args, &formatter.error, status, "Error getting locale")?;
    Ok(name.filter(|_| fine).map_or(Value::Bool(false), Value::str))
}
