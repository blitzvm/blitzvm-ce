//! `assert`, `assert_options` and the deprecated `assert.*` settings.
//!
//! Follows `ext/standard/assert.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{convert, Value};
use std::cell::RefCell;

/// The callback `assert_options` or `ini_set` gave, which stands before the
/// one of the settings.
#[derive(Default)]
struct Callback(RefCell<Option<Value>>);

const ACTIVE: i64 = 1;
const CALLBACK: i64 = 2;
const BAIL: i64 = 3;
const WARNING: i64 = 4;
const EXCEPTION: i64 = 5;

pub fn register(table: &mut Table) {
    table.add("assert", assert);
    table.add("assert_options", assert_options);
}

/// Whether giving this setting this value is deprecated.
fn deprecated_value(name: &str, value: &[u8]) -> bool {
    let on = || crate::ini::parse_bool(value);
    match name {
        "assert.active" | "assert.exception" | "assert.warning" => !on(),
        "assert.bail" => on(),
        "assert.callback" => !value.is_empty(),
        _ => false,
    }
}

/// Warns, before the script runs, of the settings it was started with.
pub(crate) fn check_settings(interp: &Interp) -> Result<()> {
    for name in ["assert.active", "assert.bail", "assert.warning", "assert.callback", "assert.exception"] {
        if interp.ini.configured(name).is_some_and(|value| deprecated_value(name, &value)) {
            interp.deprecated(format!("PHP Startup: {name} INI setting is deprecated"))?;
        }
    }
    Ok(())
}

/// The same for `ini_set`.
pub(crate) fn check_new_setting(interp: &Interp, name: &str, value: &[u8]) -> Result<()> {
    if name == "assert.callback" {
        interp.state::<Callback>().0.replace((!value.is_empty()).then(|| Value::str(value.to_vec())));
    }
    if deprecated_value(name, value) {
        interp.deprecated(format!("ini_set(): {name} INI setting is deprecated"))?;
    }
    Ok(())
}

fn callback(interp: &Interp) -> Option<Value> {
    let set = interp.state::<Callback>().0.borrow().clone();
    set.or_else(|| interp.ini.get("assert.callback").filter(|name| !name.is_empty()).map(Value::str))
}

/// Without a description PHP quotes the source of the expression, which the
/// compiler passes.
fn assert(interp: &Interp, args: &mut Args) -> Result<Value> {
    let enabled = interp.ini.get("zend.assertions").is_some_and(|v| v.as_slice() == b"1");
    if !enabled || !interp.ini.get_bool("assert.active") || convert::to_bool(&args.get(0)) {
        return Ok(Value::Bool(true));
    }
    let description = match args.non_null(1) {
        Some(Value::Object(exception)) => return Err(Unwind::Throw(exception)),
        Some(description) => Some(interp.to_string(&description)?.to_vec()),
        None => None,
    };
    if let Some(callback) = callback(interp) {
        let (file, line) = interp.location();
        let mut arguments = vec![Value::String(file), Value::Int(i64::from(line)), Value::Null];
        arguments.extend(description.clone().map(Value::str));
        if let Err(reason) = interp.resolve_callable(&callback)? {
            let reason = crate::builtin::callback_reason(&callback, &reason);
            let name = interp.to_string(&callback)?;
            return Err(interp.error(format!("Invalid callback {}, {reason}", String::from_utf8_lossy(&name))));
        }
        match interp.call_value(&callback, arguments) {
            // Bailing out, what the callback threw is printed and the script
            // ends without unwinding further.
            Err(Unwind::Throw(thrown)) if interp.ini.get_bool("assert.bail") => {
                interp.report_uncaught(thrown);
                return Err(Unwind::Exit);
            }
            result => result?,
        };
    }
    let bail = interp.ini.get_bool("assert.bail");
    if interp.ini.get_bool("assert.exception") {
        return Err(interp.throw_new("AssertionError", description.unwrap_or_default()));
    }
    if interp.ini.get_bool("assert.warning") {
        let what = description.unwrap_or_else(|| b"Assertion".to_vec());
        interp.warning([b"assert(): ".as_slice(), &what, b" failed"].concat())?;
    }
    if bail {
        return Err(Unwind::Exit);
    }
    Ok(Value::Bool(false))
}

fn assert_options(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = (args.len() > 1).then(|| args.get(1));
    let name = match args.int(0) {
        ACTIVE => "assert.active",
        BAIL => "assert.bail",
        WARNING => "assert.warning",
        EXCEPTION => "assert.exception",
        CALLBACK => {
            let old = callback(interp).unwrap_or_default();
            if let Some(value) = value {
                // Null takes the callback away, also that of the setting.
                interp.state::<Callback>().0.replace((!value.is_null()).then_some(value));
            }
            return Ok(old);
        }
        _ => return Err(interp.value_error("assert_options(): Argument #1 ($option) must be an ASSERT_* constant")),
    };
    let old = interp.ini.get_bool(name);
    if let Some(value) = value {
        let value = interp.to_string(&value)?.to_vec();
        interp.ini.set(name, value);
    }
    Ok(Value::Int(i64::from(old)))
}
