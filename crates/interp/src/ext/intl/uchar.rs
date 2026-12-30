//! `IntlChar`.
//!
//! Ported from php-src `ext/intl/uchar` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, reset, set_code};
use super::add_methods;
use crate::builtin::{Args, Builtin, Handler};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::{uchar, utf8, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::convert::to_int;
use blitz_runtime::{Array, Value};
use indexmap::IndexMap;
use std::rc::Rc;

const METHODS: [(&str, Handler); 59] = [
    ("hasBinaryProperty", has_binary_property),
    ("charAge", age),
    ("charDigitValue", number),
    ("charDirection", number),
    ("charFromName", from_name),
    ("charMirror", mapping),
    ("charName", name),
    ("charType", number),
    ("chr", chr),
    ("digit", digit),
    ("enumCharNames", enum_names),
    ("enumCharTypes", enum_types),
    ("foldCase", fold_case),
    ("forDigit", for_digit),
    ("getBidiPairedBracket", mapping),
    ("getBlockCode", number),
    ("getCombiningClass", number),
    ("getFC_NFKC_Closure", closure),
    ("getIntPropertyMaxValue", property_max),
    ("getIntPropertyMinValue", property_min),
    ("getIntPropertyValue", property_value),
    ("getNumericValue", numeric_value),
    ("getPropertyEnum", property_enum),
    ("getPropertyName", property_name),
    ("getPropertyValueEnum", property_value_enum),
    ("getPropertyValueName", property_value_name),
    ("getUnicodeVersion", unicode_version),
    ("isalnum", predicate),
    ("isalpha", predicate),
    ("isbase", predicate),
    ("isblank", predicate),
    ("iscntrl", predicate),
    ("isdefined", predicate),
    ("isdigit", predicate),
    ("isgraph", predicate),
    ("isIDIgnorable", predicate),
    ("isIDPart", predicate),
    ("isIDStart", predicate),
    ("isISOControl", predicate),
    ("isJavaIDPart", predicate),
    ("isJavaIDStart", predicate),
    ("isJavaSpaceChar", predicate),
    ("islower", predicate),
    ("isMirrored", predicate),
    ("isprint", predicate),
    ("ispunct", predicate),
    ("isspace", predicate),
    ("istitle", predicate),
    ("isUAlphabetic", predicate),
    ("isULowercase", predicate),
    ("isupper", predicate),
    ("isUUppercase", predicate),
    ("isUWhiteSpace", predicate),
    ("isWhitespace", predicate),
    ("isxdigit", predicate),
    ("ord", ord),
    ("tolower", mapping),
    ("totitle", mapping),
    ("toupper", mapping),
];

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, "IntlChar", &METHODS);
}

fn refuse(interp: &Interp, args: &Args, message: &str) -> Result<()> {
    set_code(interp, ILLEGAL_ARGUMENT_ERROR);
    failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, message).map(drop)
}

/// A code point given as a number or as the UTF-8 of one character, and which
/// of the two it was. `None`, with the global error set, for anything else.
fn code_point(interp: &Interp, args: &Args, index: usize) -> Result<Option<(i32, bool)>> {
    let (code, text) = match args.get(index) {
        Value::String(bytes) => {
            // Bytes that are one broken sequence are a code point out of
            // range, as ICU reads them.
            let one = match std::str::from_utf8(&bytes) {
                Ok(text) => {
                    let mut characters = text.chars();
                    let first = characters.next().filter(|_| characters.next().is_none());
                    first.map(|character| i64::from(u32::from(character)))
                }
                Err(error) => {
                    let whole = error.error_len().unwrap_or(bytes.len()) == bytes.len();
                    (error.valid_up_to() == 0 && whole).then_some(-1)
                }
            };
            let Some(code) = one else {
                let message = "Passing a UTF-8 character for codepoint requires a string which is exactly one UTF-8 \
                               codepoint long.";
                refuse(interp, args, message)?;
                return Ok(None);
            };
            (code, true)
        }
        value => (to_int(&value), false),
    };
    if !(0..=0x10FFFF).contains(&code) {
        refuse(interp, args, "Codepoint out of range")?;
        return Ok(None);
    }
    Ok(Some((code as i32, text)))
}

/// Runs `answer` on the code point of the first argument; `null` if it is none.
fn on_code_point(interp: &Interp, args: &Args, answer: impl FnOnce(i32, bool) -> Result<Value>) -> Result<Value> {
    reset(interp);
    match code_point(interp, args, 0)? {
        Some((code, text)) => answer(code, text),
        None => Ok(Value::Null),
    }
}

/// The UTF-8 of a code point; half of a surrogate pair is encoded like any
/// other.
fn encoded(code: i32) -> Vec<u8> {
    let code = code as u32;
    let tail = |shift: u32| 0x80 | ((code >> shift) & 0x3F) as u8;
    match code {
        0..=0x7F => vec![code as u8],
        0x80..=0x7FF => vec![0xC0 | (code >> 6) as u8, tail(0)],
        0x800..=0xFFFF => vec![0xE0 | (code >> 12) as u8, tail(6), tail(0)],
        _ => vec![0xF0 | (code >> 18) as u8, tail(12), tail(6), tail(0)],
    }
}

/// A character for a character, a number for a number.
fn alike(code: i32, text: bool) -> Value {
    if text { Value::str(encoded(code)) } else { Value::Int(i64::from(code)) }
}

/// The function of a table that has the name of the method being run.
fn named<F: Copy>(args: &Args, table: &[(&str, F)]) -> Option<F> {
    let method = args.function.name.rsplit(':').next()?;
    table.iter().find(|(name, _)| *name == method).map(|&(_, function)| function)
}

fn predicate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = named(args, uchar::PREDICATES);
    on_code_point(interp, args, |code, _| Ok(function.map_or(Value::Null, |is| Value::Bool(is(code)))))
}

fn number(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = named(args, uchar::NUMBERS);
    on_code_point(interp, args, |code, _| Ok(function.map_or(Value::Null, |of| Value::Int(of(code)))))
}

fn mapping(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = named(args, uchar::MAPPINGS);
    on_code_point(interp, args, |code, text| Ok(function.map_or(Value::Null, |of| alike(of(code), text))))
}

fn chr(interp: &Interp, args: &mut Args) -> Result<Value> {
    on_code_point(interp, args, |code, _| Ok(Value::str(encoded(code))))
}

fn ord(interp: &Interp, args: &mut Args) -> Result<Value> {
    on_code_point(interp, args, |code, _| Ok(Value::Int(i64::from(code))))
}

fn numeric_value(interp: &Interp, args: &mut Args) -> Result<Value> {
    on_code_point(interp, args, |code, _| Ok(Value::Float(uchar::numeric_value(code))))
}

fn has_binary_property(interp: &Interp, args: &mut Args) -> Result<Value> {
    let property = args.int(1) as i32;
    on_code_point(interp, args, |code, _| Ok(Value::Bool(uchar::has_binary_property(code, property))))
}

fn property_value(interp: &Interp, args: &mut Args) -> Result<Value> {
    let property = args.int(1) as i32;
    on_code_point(interp, args, |code, _| Ok(Value::Int(i64::from(uchar::property_value(code, property)))))
}

fn property_min(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(Value::Int(i64::from(uchar::property_min(args.int(0) as i32))))
}

fn property_max(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(Value::Int(i64::from(uchar::property_max(args.int(0) as i32))))
}

fn fold_case(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.int_or(1, 0) as u32;
    on_code_point(interp, args, |code, text| Ok(alike(uchar::fold_case(code, options), text)))
}

fn digit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let radix = args.int_or(1, 10) as i8;
    let Some((code, _)) = ({
        reset(interp);
        code_point(interp, args, 0)?
    }) else {
        return Ok(Value::Null);
    };
    match uchar::digit(code, radix) {
        value @ 0.. => Ok(Value::Int(i64::from(value))),
        _ => {
            refuse(interp, args, "Invalid digit")?;
            Ok(Value::Bool(false))
        }
    }
}

fn for_digit(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(Value::Int(i64::from(uchar::for_digit(args.int(0) as i32, args.int_or(1, 10) as i8))))
}

fn version(parts: [u8; 4]) -> Value {
    Value::array(Array::from_values(parts.map(|part| Value::Int(i64::from(part)))))
}

fn age(interp: &Interp, args: &mut Args) -> Result<Value> {
    on_code_point(interp, args, |code, _| Ok(version(uchar::age(code))))
}

fn unicode_version(interp: &Interp, _: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(version(uchar::unicode_version()))
}

fn name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let choice = args.int_or(1, 0) as i32;
    let Some((code, _)) = ({
        reset(interp);
        code_point(interp, args, 0)?
    }) else {
        return Ok(Value::Null);
    };
    match uchar::name(code, choice) {
        Ok(name) => Ok(Value::str(name)),
        Err(status) => {
            set_code(interp, status);
            failed(interp, args, None, status, "Failure getting character name")?;
            Ok(Value::Null)
        }
    }
}

fn from_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match uchar::from_name(args.int_or(1, 0) as i32, &args.str(0)) {
        Ok(code) => Ok(Value::Int(i64::from(code))),
        Err(status) => {
            set_code(interp, status);
            Ok(Value::Null)
        }
    }
}

fn found(interp: &Interp, args: &Args, name: Option<Vec<u8>>) -> Result<Value> {
    match name {
        Some(name) => Ok(Value::str(name)),
        None => {
            refuse(interp, args, "Failed to get property name")?;
            Ok(Value::Bool(false))
        }
    }
}

/// `U_LONG_PROPERTY_NAME`.
const LONG_NAME: i64 = 1;

fn property_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    found(interp, args, uchar::property_name(args.int(0) as i32, args.int_or(1, LONG_NAME) as i32))
}

fn property_value_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let choice = args.int_or(2, LONG_NAME) as i32;
    found(interp, args, uchar::property_value_name(args.int(0) as i32, args.int(1) as i32, choice))
}

fn property_enum(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(Value::Int(i64::from(uchar::property_enum(&args.str(0)))))
}

fn property_value_enum(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(Value::Int(i64::from(uchar::property_value_enum(args.int(0) as i32, &args.str(1)))))
}

fn closure(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some((code, _)) = code_point(interp, args, 0)? else {
        return Ok(Value::Null);
    };
    let (status, message) = match uchar::fc_nfkc_closure(code) {
        Ok(units) => match utf8(&units) {
            Ok(bytes) => return Ok(Value::str(bytes)),
            Err(status) => (status, "Failed converting output to UTF8"),
        },
        Err(status) => (status, "Failed getting closure"),
    };
    set_code(interp, status);
    failed(interp, args, None, status, message)
}

fn enum_types(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let callback = args.get(0);
    interp.require_callable(&callback)?;
    let mut outcome = Ok(());
    uchar::for_each_type(&mut |start, limit, category| {
        let values = [start, limit, category].map(|part| Value::Int(i64::from(part)));
        outcome = interp.call_value(&callback, values.to_vec()).map(drop);
        outcome.is_ok()
    });
    outcome.map(|()| Value::Null)
}

fn enum_names(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let callback = args.get(2);
    interp.require_callable(&callback)?;
    let choice = args.int_or(3, 0) as i32;
    let Some((start, _)) = code_point(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let Some((limit, _)) = code_point(interp, args, 1)? else {
        return Ok(Value::Bool(false));
    };
    let mut outcome = Ok(());
    let status = uchar::for_each_name(start, limit, choice, &mut |code, choice, name| {
        let values = vec![Value::Int(i64::from(code)), Value::Int(i64::from(choice)), Value::str(name.to_vec())];
        outcome = interp.call_value(&callback, values).map(drop);
        outcome.is_ok()
    });
    outcome?;
    set_code(interp, status);
    Ok(Value::Bool(status <= 0))
}
