//! `IntlListFormatter`, `IntlNumberRangeFormatter` and
//! `IntlDatePatternGenerator`.
//!
//! Ported from php-src `ext/intl/listformatter`, `rangeformatter` and
//! `dateformat/datepatterngenerator*` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, set_code, Error};
use super::object::{self, default_locale, target};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::formats::{self, ListFormatter, Number, PatternGenerator, RangeFormatter};
use blitz_intl::{utf16, utf8, Status, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::Value;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::ffi::CString;
use std::rc::Rc;

const LIST: &str = "IntlListFormatter";
const RANGE: &str = "IntlNumberRangeFormatter";
const GENERATOR: &str = "IntlDatePatternGenerator";

/// The longest locale name ICU takes.
const MAX_LOCALE: usize = 156;

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let list: [(&str, Handler); 4] = [
        ("__construct", list_construct),
        ("format", list_format),
        ("getErrorCode", code_of::<ListFormatter>),
        ("getErrorMessage", message_of::<ListFormatter>),
    ];
    add_methods(table, LIST, &list);
    let range: [(&str, Handler); 4] = [
        ("createFromSkeleton", range_create),
        ("format", range_format),
        ("getErrorCode", code_of::<RangeFormatter>),
        ("getErrorMessage", message_of::<RangeFormatter>),
    ];
    add_methods(table, RANGE, &range);
    let generator: [(&str, Handler); 6] = [
        ("__construct", generator_construct),
        ("__clone", generator_clone),
        ("create", generator_construct),
        ("getBestPattern", best_pattern),
        ("getSkeleton", |interp, args| skeleton(interp, args, false)),
        ("getBaseSkeleton", |interp, args| skeleton(interp, args, true)),
    ];
    add_methods(table, GENERATOR, &generator);
}

fn c_string(name: &[u8]) -> CString {
    let end = name.iter().position(|&byte| byte == 0).unwrap_or(name.len());
    CString::new(&name[..end]).unwrap_or_default()
}

/// A locale argument that has to name a language, the default one if empty.
fn language_locale(interp: &Interp, args: &Args, index: usize, too_long: &str) -> Result<CString> {
    let mut name = args.str(index).to_vec();
    if name.is_empty() {
        name = default_locale(interp);
    }
    if name.len() > MAX_LOCALE {
        return Err(argument_value(interp, args, index, too_long));
    }
    let name = c_string(&name);
    if !blitz_intl::locale::has_language(&name) {
        let message = format!("\"{}\" is invalid", name.to_string_lossy());
        return Err(argument_value(interp, args, index, &message));
    }
    Ok(name)
}

fn list_construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let too_long = format!("must be less than or equal to {MAX_LOCALE} characters");
    let locale = language_locale(interp, args, 0, &too_long)?;
    let (kind, width) = (args.int_or(1, 0), args.int_or(2, 0));
    if !(0..=2).contains(&kind) {
        let message = "must be one of IntlListFormatter::TYPE_AND, IntlListFormatter::TYPE_OR, or \
                       IntlListFormatter::TYPE_UNITS";
        return Err(argument_value(interp, args, 1, message));
    }
    if !(0..=2).contains(&width) {
        let message = "must be one of IntlListFormatter::WIDTH_WIDE, IntlListFormatter::WIDTH_SHORT, or \
                       IntlListFormatter::WIDTH_NARROW";
        return Err(argument_value(interp, args, 2, message));
    }
    object::construct(interp, args, LIST, |_, _| {
        Ok(match ListFormatter::open(&locale, kind as i32, width as i32) {
            Ok(formatter) => Ok((formatter, 0)),
            Err(status) => Err((status, "Constructor failed".to_string())),
        })
    })
}

fn list_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<ListFormatter>(interp, args)?;
    let items = args.array(0);
    if items.is_empty() {
        return Ok(Value::str(Vec::new()));
    }
    let refuse = |status: Status, message: &str| failed(interp, args, Some(&this.error), status, message);
    let mut units = Vec::new();
    for (_, item) in items.iter() {
        match utf16(&interp.to_string(&item.get())?) {
            Ok(item) => units.push(item),
            Err(status) => return refuse(status, "Failed to convert string to UTF-16"),
        }
    }
    match this.value.format(&units) {
        Ok(out) => match utf8(&out) {
            Ok(bytes) => Ok(Value::str(bytes)),
            Err(status) => refuse(status, "Failed to convert result to UTF-8"),
        },
        Err(status) => refuse(status, "Failed to format list"),
    }
}

/// Throws the exception that PHP throws here whatever the settings say.
fn thrown<T>(
    interp: &Interp,
    args: &Args,
    object: Option<&RefCell<Error>>,
    status: Status,
    message: &str,
) -> Result<T> {
    set_code(interp, status);
    failed(interp, args, object, status, message)?;
    let message = format!("{}(): {message}", args.function.name);
    Err(interp.throw_new("IntlException", message))
}

fn range_create(interp: &Interp, args: &mut Args) -> Result<Value> {
    super::error::reset(interp);
    let too_long = format!("must be no longer than {MAX_LOCALE} characters");
    let locale = language_locale(interp, args, 1, &too_long)?;
    let (collapse, identity) = (args.int(2), args.int(3));
    if !(0..=3).contains(&collapse) {
        let message = "must be one of IntlNumberRangeFormatter::COLLAPSE_AUTO, \
                       IntlNumberRangeFormatter::COLLAPSE_NONE, IntlNumberRangeFormatter::COLLAPSE_UNIT, or \
                       IntlNumberRangeFormatter::COLLAPSE_ALL";
        return Err(argument_value(interp, args, 2, message));
    }
    if !(0..=3).contains(&identity) {
        let message = "must be one of IntlNumberRangeFormatter::IDENTITY_FALLBACK_SINGLE_VALUE, \
                       IntlNumberRangeFormatter::IDENTITY_FALLBACK_APPROXIMATELY_OR_SINGLE_VALUE, \
                       IntlNumberRangeFormatter::IDENTITY_FALLBACK_APPROXIMATELY, or \
                       IntlNumberRangeFormatter::IDENTITY_FALLBACK_RANGE";
        return Err(argument_value(interp, args, 3, message));
    }
    let opened = utf16(&args.str(0))
        .and_then(|skeleton| RangeFormatter::open(&skeleton, collapse as i32, identity as i32, &locale));
    match opened {
        Ok(formatter) => object::wrap(interp, RANGE, formatter, 0),
        Err(status) => thrown(interp, args, None, status, "Failed to create the number skeleton"),
    }
}

fn number(value: Value) -> Number {
    match value {
        Value::Float(number) => Number::Float(number),
        number => Number::Int(blitz_runtime::convert::to_int(&number)),
    }
}

/// `getErrorCode`, which here forgets nothing.
fn code_of<T: 'static>(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(asked::<T>(interp, args)?.error.borrow().code.into()))
}

fn message_of<T: 'static>(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(asked::<T>(interp, args)?.error.borrow().full_message()))
}

fn asked<T: 'static>(interp: &Interp, args: &Args) -> Result<Rc<object::Instance<T>>> {
    let instance = args.this.as_ref().and_then(|object| object.internal::<object::Instance<T>>());
    instance.ok_or_else(|| interp.error("Object not initialized"))
}

fn range_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<RangeFormatter>(interp, args)?;
    let written = this.value.format(number(args.get(0)), number(args.get(1)));
    let (status, message) = match written {
        Ok(out) => match utf8(&out) {
            Ok(bytes) => return Ok(Value::str(bytes)),
            Err(status) => (status, "Failed to convert result to UTF-8"),
        },
        Err(status) => (status, "Failed to format number range"),
    };
    thrown(interp, args, Some(&this.error), status, message)
}

fn generator_construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let locale = args.non_null(0).map(|_| args.str(0).to_vec()).unwrap_or_default();
    let constructing = args.function.name.ends_with("::__construct");
    let made = args.this.as_ref().is_some_and(|object| object.internal::<object::Instance<PatternGenerator>>().is_some());
    if constructing && made {
        let (this, _) = target::<PatternGenerator>(interp, args)?;
        let status = ILLEGAL_ARGUMENT_ERROR;
        return thrown(interp, args, Some(&this.error), status, "Cannot call constructor twice");
    }
    object::construct(interp, args, GENERATOR, |interp, _| {
        if locale.len() > MAX_LOCALE {
            let message = format!("Locale string too long, should be no longer than {MAX_LOCALE} characters");
            return Ok(Err((ILLEGAL_ARGUMENT_ERROR, message)));
        }
        let locale = match locale.is_empty() {
            true => c_string(&default_locale(interp)),
            false => c_string(&locale),
        };
        Ok(match PatternGenerator::open(&locale) {
            Ok(generator) => Ok((generator, 0)),
            Err(status) => Err((status, "Error creating DateTimePatternGenerator".to_string())),
        })
    })
}

fn generator_clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    object::clone::<PatternGenerator>(interp, args, GENERATOR, PatternGenerator::duplicate)
}

fn best_pattern(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, first) = target::<PatternGenerator>(interp, args)?;
    let refuse = |status: Status, message: &str| failed(interp, args, Some(&this.error), status, message);
    let asked = match utf16(&args.str(first)) {
        Ok(units) => units,
        Err(status) => return refuse(status, "Skeleton is not a valid UTF-8 string"),
    };
    let skeleton = match formats::skeleton(&asked, false) {
        Ok(skeleton) => skeleton,
        Err(status) => return refuse(status, "Error getting cleaned skeleton"),
    };
    match this.value.best_pattern(&skeleton) {
        Ok(pattern) => match utf8(&pattern) {
            Ok(bytes) => Ok(Value::str(bytes)),
            Err(status) => refuse(status, "Error converting result to UTF-8"),
        },
        Err(status) => refuse(status, "Error retrieving pattern"),
    }
}

fn skeleton(interp: &Interp, args: &mut Args, base: bool) -> Result<Value> {
    super::error::reset(interp);
    let refuse = |status: Status, message: &str| {
        set_code(interp, status);
        failed(interp, args, None, status, message)
    };
    let pattern = match utf16(&args.str(0)) {
        Ok(units) => units,
        Err(status) => return refuse(status, "Pattern is not a valid UTF-8 string"),
    };
    let message = if base { "Error getting base skeleton" } else { "Error getting skeleton" };
    match formats::skeleton(&pattern, base) {
        Ok(skeleton) => match utf8(&skeleton) {
            Ok(bytes) => Ok(Value::str(bytes)),
            Err(status) => refuse(status, "Error converting result to UTF-8"),
        },
        Err(status) => refuse(status, message),
    }
}
