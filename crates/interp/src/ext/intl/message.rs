//! `MessageFormatter` and the `msgfmt_` functions, on ICU's
//! `icu::MessageFormat`.
//!
//! Ported from php-src `ext/intl/msgformat` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::date::{millis, zone_argument};
use super::error::{failed, set_code, Error};
use super::object::{self, construct, error_code, error_message, locale_name, target};
use super::add_methods;
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::message::{Argument, MessageFormat, Name, PatternError, Type};
use blitz_intl::{utf16, utf8, Status, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::convert::{float_to_int, to_float, to_int};
use blitz_runtime::{Array, Key, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const PATTERN_SYNTAX_ERROR: Status = 65799;
const ARGUMENT_TYPE_MISMATCH: Status = 65804;

struct Formatter {
    format: RefCell<MessageFormat>,
    /// As it was given.
    pattern: RefCell<Vec<u8>>,
    zone_set: Cell<bool>,
}

impl Formatter {
    fn new(format: MessageFormat, pattern: Vec<u8>) -> Formatter {
        Formatter { format: RefCell::new(format), pattern: RefCell::new(pattern), zone_set: Cell::new(false) }
    }

    fn duplicate(&self) -> Option<Formatter> {
        let copy = Formatter::new(self.format.borrow().duplicate()?, self.pattern.borrow().clone());
        copy.zone_set.set(self.zone_set.get());
        Some(copy)
    }
}

const SHARED: [(&str, &str, Handler); 10] = [
    ("create", "msgfmt_create", create),
    ("format", "msgfmt_format", format),
    ("formatMessage", "msgfmt_format_message", format_message),
    ("parse", "msgfmt_parse", parse),
    ("parseMessage", "msgfmt_parse_message", parse_message),
    ("setPattern", "msgfmt_set_pattern", set_pattern),
    ("getPattern", "msgfmt_get_pattern", |interp, args| {
        Ok(Value::str(target::<Formatter>(interp, args)?.0.value.pattern.borrow().clone()))
    }),
    ("getLocale", "msgfmt_get_locale", |interp, args| {
        Ok(Value::str(target::<Formatter>(interp, args)?.0.value.format.borrow().locale()))
    }),
    ("getErrorCode", "msgfmt_get_error_code", error_code::<Formatter>),
    ("getErrorMessage", "msgfmt_get_error_message", error_message::<Formatter>),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED {
        table.add(function, handler);
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, "MessageFormatter", &SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, "MessageFormatter", &[
        ("__construct", create),
        ("__clone", |interp, args| {
            object::clone::<Formatter>(interp, args, "MessageFormatter", Formatter::duplicate)
        }),
    ]);
}

/// The words for a pattern that is wrong.
fn syntax_error(error: &PatternError) -> String {
    format!("pattern syntax error ({})", syntax_error_text(error))
}

/// Where ICU's parser says it failed.
pub(super) fn syntax_error_text(error: &PatternError) -> String {
    let mut parts = Vec::new();
    if error.line > 0 {
        parts.push(format!("on line {}", error.line));
    }
    if error.offset >= 0 {
        let at = if parts.is_empty() { "at " } else { "" };
        parts.push(format!("{at}offset {}", error.offset));
    }
    for (words, context) in [("after", &error.before), ("before or at", &error.after)] {
        if !context.is_empty() {
            parts.push(format!("{words} \"{}\"", String::from_utf16_lossy(context)));
        }
    }
    format!("parse error {}", parts.join(", "))
}

/// A format for the pattern, or the status and words of why there is none.
fn open(
    interp: &Interp,
    locale: &[u8],
    pattern: &[u8],
    otherwise: &str,
) -> std::result::Result<(MessageFormat, Status), (Status, String)> {
    let locale = locale_name(interp, locale)?;
    let units = utf16(pattern).map_err(|code| (code, "error converting pattern to UTF-16".to_string()))?;
    // ICU's C function, which PHP calls, takes no empty pattern.
    if units.is_empty() {
        return Err((ILLEGAL_ARGUMENT_ERROR, otherwise.to_string()));
    }
    MessageFormat::open(&units, &locale).map_err(|error| {
        let message =
            if error.status == PATTERN_SYNTAX_ERROR { syntax_error(&error) } else { otherwise.to_string() };
        (error.status, message)
    })
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    construct(interp, args, "MessageFormatter", |interp, args| {
        let pattern = args.str(1).to_vec();
        Ok(open(interp, &args.str(0), &pattern, "message formatter creation failed")
            .map(|(format, status)| (Formatter::new(format, pattern), status)))
    })
}

/// The type of each argument, as all its uses give it.
fn types(format: &MessageFormat) -> std::result::Result<HashMap<Name, Type>, (Status, &'static str)> {
    let mut types = HashMap::new();
    for (name, kind) in format.arguments().map_err(|message| (ILLEGAL_ARGUMENT_ERROR, message))? {
        let stored = types.entry(name).or_insert(Type::Unknown);
        if *stored != Type::Unknown && *stored != kind {
            return Err((ARGUMENT_TYPE_MISMATCH, "Inconsistent types declared for an argument"));
        }
        *stored = kind;
    }
    Ok(types)
}

/// The words may quote a string that is not UTF-8.
type Failure = (Status, Vec<u8>);

fn illegal(message: impl Into<String>) -> Failure {
    (ILLEGAL_ARGUMENT_ERROR, message.into().into_bytes())
}

fn text_argument(interp: &Interp, value: &Value) -> Result<std::result::Result<Argument, Failure>> {
    let text = interp.to_string(value)?;
    Ok(utf16(&text).map(Argument::Text).map_err(|code| {
        (code, [b"Invalid UTF-8 data in string argument: '", text.as_slice(), b"'"].concat())
    }))
}

/// One value, as the pattern wants it or else by its own type.
fn argument(
    interp: &Interp,
    name: &str,
    value: &Value,
    wanted: Type,
) -> Result<std::result::Result<Argument, Failure>> {
    Ok(match wanted {
        Type::Text => return text_argument(interp, value),
        Type::Double => Ok(Argument::Double(to_float(value))),
        Type::Int32 => match value {
            Value::Float(f) if *f > f64::from(i32::MAX) || *f < f64::from(i32::MIN) => {
                Err(illegal("Found PHP float with absolute value too large for 32 bit integer argument"))
            }
            Value::Int(i) => i32::try_from(*i).map(Argument::Int32).map_err(|_| {
                illegal("Found PHP integer with absolute value too large for 32 bit integer argument")
            }),
            other => Ok(Argument::Int32(to_int(other) as i32)),
        },
        Type::Int64 => match value {
            Value::Float(f) if *f > i64::MAX as f64 || *f < i64::MIN as f64 => {
                Err(illegal("Found PHP float with absolute value too large for 64 bit integer argument"))
            }
            Value::Float(f) => Ok(Argument::Int64(float_to_int(*f))),
            other => Ok(Argument::Int64(to_int(other))),
        },
        Type::Date => match millis(interp, value)? {
            Ok(date) => Ok(Argument::Date(date)),
            Err((code, _)) => {
                Err((code, format!("The argument for key '{name}' cannot be used as a date or time").into_bytes()))
            }
        },
        Type::Unknown => match value {
            Value::Float(f) => Ok(Argument::Double(*f)),
            Value::Int(i) => Ok(Argument::Int64(*i)),
            Value::Null | Value::Bool(false) => Ok(Argument::Int64(0)),
            Value::Bool(true) => Ok(Argument::Int64(1)),
            Value::String(_) | Value::Object(_) => return text_argument(interp, value),
            _ => Err(illegal(format!(
                "No strategy to convert the value given for the argument with key '{name}' is available"
            ))),
        },
    })
}

/// The arguments of `format` under their names in the pattern.
fn arguments(
    interp: &Interp,
    values: &Array,
    types: &HashMap<Name, Type>,
) -> Result<std::result::Result<Vec<(Vec<u16>, Argument)>, Failure>> {
    let mut out = Vec::new();
    for (key, slot) in values.iter() {
        let (units, name, shown) = match key {
            Key::Int(i) => {
                let Ok(number) = i32::try_from(*i) else {
                    return Ok(Err(illegal("Found negative or too large array key")));
                };
                if number < 0 {
                    return Ok(Err(illegal("Found negative or too large array key")));
                }
                let text = number.to_string();
                (text.encode_utf16().collect::<Vec<u16>>(), Name::Number(number), text)
            }
            Key::Str(key) => {
                let shown = String::from_utf8_lossy(key).into_owned();
                match utf16(key) {
                    Ok(units) => (units.clone(), Name::Word(units), shown),
                    Err(code) => {
                        let message = [b"Invalid UTF-8 data in argument key: '", key.as_slice(), b"'"].concat();
                        return Ok(Err((code, message)));
                    }
                }
            }
        };
        let wanted = types.get(&name).copied().unwrap_or(Type::Unknown);
        match argument(interp, &shown, &slot.get(), wanted)? {
            Ok(value) => out.push((units, value)),
            Err(failure) => return Ok(Err(failure)),
        }
    }
    Ok(Ok(out))
}

/// `format` on an object or, with none, for `formatMessage`.
fn formatted(
    interp: &Interp,
    args: &Args,
    error: Option<&RefCell<Error>>,
    formatter: &Formatter,
    values: &Array,
) -> Result<Value> {
    // The borrow ends before the arguments are converted, which runs scripts.
    let types = types(&formatter.format.borrow());
    let types = match types {
        Ok(types) => types,
        Err((code, message)) => return failed(interp, args, error, code, message),
    };
    let values = match arguments(interp, values, &types)? {
        Ok(values) => values,
        Err((code, message)) => return failed(interp, args, error, code, &message),
    };
    if !formatter.zone_set.get() {
        match zone_argument(interp, args, 0, &Value::Null)? {
            Ok(zone) => formatter.format.borrow().set_time_zone(&zone),
            Err((code, message)) => return failed(interp, args, error, code, &message),
        }
        formatter.zone_set.set(true);
    }
    let written = formatter.format.borrow().format(&values);
    match written {
        Ok(units) => match utf8(&units) {
            Ok(bytes) => {
                set_code(interp, 0);
                Ok(Value::str(bytes))
            }
            Err(code) => failed(interp, args, error, code, "Error converting result to UTF-8"),
        },
        Err(code) => failed(interp, args, error, code, "Call to ICU MessageFormat::format() has failed"),
    }
}

fn format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let values = args.array(first);
    formatted(interp, args, Some(&formatter.error), &formatter.value, &values)
}

/// The complaint of a static function about its pattern. Like PHP's, it sets
/// the code only for a syntax error.
fn refuse_pattern(interp: &Interp, args: &Args, code: Status, message: &str) -> Result<Value> {
    let code = if code == PATTERN_SYNTAX_ERROR { code } else { super::error::code(interp) };
    failed(interp, args, None, code, message)
}

/// Whether the locale given to a static function is short enough.
fn short_locale(interp: &Interp, args: &Args, locale: &[u8]) -> Result<bool> {
    match locale_name(interp, locale) {
        Ok(_) => Ok(true),
        Err((code, message)) => {
            super::error::fail(interp, args, None, code, &message)?;
            Ok(false)
        }
    }
}

fn format_message(interp: &Interp, args: &mut Args) -> Result<Value> {
    // PHP's two static functions do not forget the last error.
    let (locale, pattern, values) = (args.str(0), args.str(1), args.array(2));
    if !short_locale(interp, args, &locale)? {
        return Ok(Value::Null);
    }
    match open(interp, &locale, &pattern, "Creating message formatter failed") {
        Ok((format, _)) => formatted(interp, args, None, &Formatter::new(format, Vec::new()), &values),
        Err(_) if utf16(&pattern).is_err() => {
            failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "error converting pattern to UTF-16")
        }
        Err((code, message)) => refuse_pattern(interp, args, code, &message),
    }
}

fn parsed(
    interp: &Interp,
    args: &Args,
    error: Option<&RefCell<Error>>,
    format: &MessageFormat,
    source: &[u8],
) -> Result<Value> {
    let units = match utf16(source) {
        Ok(units) => units,
        Err(code) => return failed(interp, args, error, code, "Converting parse string failed"),
    };
    let values = match format.parse(&units) {
        Ok(values) => values,
        Err(code) => return failed(interp, args, error, code, "Parsing failed"),
    };
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        out.push(match value {
            Some(Argument::Date(millis)) => Value::Float(millis / 1000.0),
            Some(Argument::Double(number)) => Value::Float(number),
            Some(Argument::Int32(number)) => Value::Int(number.into()),
            Some(Argument::Int64(number)) => Value::Int(number),
            Some(Argument::Text(text)) => match utf8(&text) {
                Ok(bytes) => Value::str(bytes),
                Err(code) => return failed(interp, args, error, code, "Parsing failed"),
            },
            None => return failed(interp, args, error, ILLEGAL_ARGUMENT_ERROR, "Parsing failed"),
        });
    }
    set_code(interp, 0);
    Ok(Value::array(Array::from_values(out)))
}

fn parse(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let source = args.str(first);
    let format = formatter.value.format.borrow();
    parsed(interp, args, Some(&formatter.error), &format, &source)
}

fn parse_message(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (locale, pattern, source) = (args.str(0), args.str(1), args.str(2));
    if !short_locale(interp, args, &locale)? {
        return Ok(Value::Null);
    }
    match open(interp, &locale, &pattern, "Creating message formatter failed") {
        Ok((format, _)) => parsed(interp, args, None, &format, &source),
        Err((code, _)) => failed(interp, args, None, code, "Creating message formatter failed"),
    }
}

fn set_pattern(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let pattern = args.str(first).to_vec();
    let units = match utf16(&pattern) {
        Ok(units) => units,
        Err(code) => {
            return failed(interp, args, Some(&formatter.error), code, "Error converting pattern to UTF-16");
        }
    };
    let value = &formatter.value;
    let copy = value.format.borrow().duplicate();
    let Some(copy) = copy else { return Ok(Value::Bool(false)) };
    if let Err(error) = copy.apply(&units) {
        let message = format!("Error setting symbol value at line {}, offset {}", error.line, error.offset);
        return failed(interp, args, Some(&formatter.error), error.status, &message);
    }
    value.format.replace(copy);
    value.pattern.replace(pattern);
    value.zone_set.set(false);
    Ok(Value::Bool(true))
}
