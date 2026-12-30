//! `Spoofchecker`.
//!
//! Ported from php-src `ext/intl/spoofchecker` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, set_code};
use super::object::{self, target, Instance};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::spoof::Checker;
use blitz_intl::{error_name, utf16, Status, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::Value;
use indexmap::IndexMap;
use std::ffi::CString;
use std::rc::Rc;

const CLASS: &str = "Spoofchecker";

struct Spoofchecker {
    checker: Checker,
}

type This = Rc<Instance<Spoofchecker>>;

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, Handler); 11] = [
        ("__construct", construct),
        ("__clone", clone),
        ("isSuspicious", is_suspicious),
        ("areConfusable", are_confusable),
        ("setAllowedLocales", set_allowed_locales),
        ("setChecks", set_checks),
        ("setRestrictionLevel", set_restriction_level),
        ("setAllowedChars", set_allowed_chars),
        ("getSkeleton", get_skeleton),
        ("getBidiSkeleton", get_bidi_skeleton),
        ("areBidiConfusable", are_bidi_confusable),
    ];
    add_methods(table, CLASS, &methods);
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    object::construct(interp, args, CLASS, |_, _| {
        let mut status = 0;
        Ok(match Checker::open(&mut status) {
            Some(checker) => Ok((Spoofchecker { checker }, 0)),
            None => Err((status, "unable to open ICU Spoof Checker".to_string())),
        })
    })
}

fn clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    object::clone::<Spoofchecker>(interp, args, "SpoofChecker", |original| {
        let checker = original.checker.duplicate()?;
        Some(Spoofchecker { checker })
    })
}

/// Runs `call` with a status of its own.
fn run<T>(this: &This, call: impl FnOnce(&Checker, &mut Status) -> T) -> (T, Status) {
    let mut status = 0;
    let result = call(&this.value.checker, &mut status);
    (result, status)
}

/// Tells of a failure by a warning and the global code.
fn warn(interp: &Interp, args: &Args, status: Status) -> Result<()> {
    set_code(interp, status);
    interp.warning(format!("{}(): ({status}) {}", args.function.name, error_name(status)))
}

/// The answer of a check: `true` for one that failed, else whether it found
/// anything, which is also told through the argument at `index`.
fn verdict(interp: &Interp, args: &mut Args, index: usize, (found, status): (i64, Status)) -> Result<Value> {
    if status > 0 {
        warn(interp, args, status)?;
        return Ok(Value::Bool(true));
    }
    if args.len() > index {
        let old = args.cell(index).replace(Value::Int(found));
        drop(old);
    }
    Ok(Value::Bool(found != 0))
}

fn is_suspicious(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let text = args.str(0);
    let found = run(&this, |checker, status| i64::from(checker.check(&text, status)));
    verdict(interp, args, 1, found)
}

fn are_confusable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let (first, second) = (args.str(0), args.str(1));
    let found = run(&this, |checker, status| i64::from(checker.confusable(&first, &second, status)));
    verdict(interp, args, 2, found)
}

/// Takes the direction argument of the two bidirectional methods.
fn direction(interp: &Interp, args: &Args) -> Result<i32> {
    match args.int(0) {
        direction @ 0..=1 => Ok(direction as i32),
        _ => Err(argument_value(interp, args, 0, "must be either Spoofchecker::LTR or Spoofchecker::RTL")),
    }
}

fn are_bidi_confusable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let direction = direction(interp, args)?;
    let (first, second) = (args.str(1), args.str(2));
    let found =
        run(&this, |checker, status| i64::from(checker.bidi_confusable(direction, &first, &second, status)));
    verdict(interp, args, 3, found)
}

fn set_allowed_locales(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let locales = args.str(0);
    let end = locales.iter().position(|&byte| byte == 0).unwrap_or(locales.len());
    let locales = CString::new(&locales[..end]).unwrap_or_default();
    let ((), status) = run(&this, |checker, status| checker.set_allowed_locales(&locales, status));
    if status > 0 {
        warn(interp, args, status)?;
    }
    Ok(Value::Null)
}

fn set_checks(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let checks = args.int(0) as i32;
    let ((), status) = run(&this, |checker, status| checker.set_checks(checks, status));
    if status > 0 {
        warn(interp, args, status)?;
    }
    Ok(Value::Null)
}

/// `USPOOF_ASCII` and the levels above it.
const LEVELS: [i64; 6] = [0x1000_0000, 0x2000_0000, 0x3000_0000, 0x4000_0000, 0x5000_0000, 0x6000_0000];

fn set_restriction_level(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let level = args.int(0);
    if !LEVELS.contains(&level) {
        let message = "must be one of Spoofchecker::ASCII, Spoofchecker::SINGLE_SCRIPT_RESTRICTIVE, \
                       Spoofchecker::HIGHLY_RESTRICTIVE, Spoofchecker::MODERATELY_RESTRICTIVE, \
                       Spoofchecker::MINIMALLY_RESTRICTIVE, or Spoofchecker::UNRESTRICTIVE";
        return Err(argument_value(interp, args, 0, message));
    }
    this.value.checker.set_restriction_level(level as i32);
    Ok(Value::Null)
}

/// `USET_IGNORE_SPACE` alone or with one of the case options.
const PATTERN_OPTIONS: [i64; 5] = [0, 1, 3, 5, 7];

fn set_allowed_chars(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let pattern = args.str(0);
    if !(pattern.starts_with(b"[") && pattern.ends_with(b"]")) {
        return Err(argument_value(interp, args, 0, "must be a valid regular expression character set pattern"));
    }
    let described = |status: Status| format!("({status}) {}", error_name(status));
    let units = match utf16(&pattern) {
        Ok(units) => units,
        Err(status) => {
            let message = format!("string conversion to unicode encoding failed {}", described(status));
            return Err(argument_value(interp, args, 0, &message));
        }
    };
    let options = args.int_or(1, 0);
    if !PATTERN_OPTIONS.contains(&options) {
        let message = "must be a valid pattern option, 0 or (SpoofChecker::IGNORE_SPACE|(<none> or \
                       SpoofChecker::CASE_INSENSITIVE or SpoofChecker::ADD_CASE_MAPPINGS or \
                       SpoofChecker::SIMPLE_CASE_INSENSITIVE))";
        return Err(argument_value(interp, args, 1, message));
    }
    let (outcome, status) = run(&this, |checker, status| checker.set_allowed_chars(&units, options as u32, status));
    if let Err(status) = outcome {
        let message = format!("must be a valid regular expression character set pattern {}", described(status));
        return Err(argument_value(interp, args, 0, &message));
    }
    if status > 0 {
        warn(interp, args, status)?;
    }
    Ok(Value::Null)
}

fn skeleton(interp: &Interp, args: &Args, this: &This, text: &[u8], direction: Option<i32>) -> Result<Value> {
    let refuse = |status: Status, message: &str| failed(interp, args, Some(&this.error), status, message);
    let unreadable = match text.len() > i32::MAX as usize {
        true => Some(ILLEGAL_ARGUMENT_ERROR),
        false => utf16(text).err(),
    };
    if let Some(status) = unreadable {
        return refuse(status, "Failed to convert input string to UTF-16");
    }
    let (out, status) = run(this, |checker, status| checker.skeleton(text, direction, status));
    if status > 0 {
        return refuse(status, "Failed to generate skeleton");
    }
    Ok(Value::str(out))
}

fn get_skeleton(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    skeleton(interp, args, &this, &args.str(0), None)
}

fn get_bidi_skeleton(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, _) = target::<Spoofchecker>(interp, args)?;
    let direction = direction(interp, args)?;
    skeleton(interp, args, &this, &args.str(1), Some(direction))
}
