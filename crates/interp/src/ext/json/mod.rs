//! PHP's json extension.
//!
//! Behaviour follows php-src ext/json (json.c, json_encoder.c,
//! json_scanner.re, json_parser.y; BSD-3-Clause, Omar Kilani, Jakub Zelenka).

pub(crate) mod decode;
mod encode;
mod error;
mod scanner;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
pub use error::{JsonError, LastError};

pub const PRELUDE: &str = include_str!("json.php");

const HEX_TAG: i64 = 1;
const HEX_AMP: i64 = 2;
const HEX_APOS: i64 = 4;
const HEX_QUOT: i64 = 8;
const FORCE_OBJECT: i64 = 16;
const NUMERIC_CHECK: i64 = 32;
const UNESCAPED_SLASHES: i64 = 64;
const PRETTY_PRINT: i64 = 128;
const UNESCAPED_UNICODE: i64 = 256;
const PARTIAL_OUTPUT_ON_ERROR: i64 = 512;
const PRESERVE_ZERO_FRACTION: i64 = 1024;
const UNESCAPED_LINE_TERMINATORS: i64 = 2048;
const OBJECT_AS_ARRAY: i64 = 1;
const BIGINT_AS_STRING: i64 = 2;
const INVALID_UTF8_IGNORE: i64 = 1 << 20;
const INVALID_UTF8_SUBSTITUTE: i64 = 1 << 21;
const THROW_ON_ERROR: i64 = 1 << 22;

/// The parser takes the depth as a C int.
const INT_MAX: i64 = i32::MAX as i64;

pub fn register(table: &mut Table) {
    table.add("json_encode", json_encode);
    table.add("json_decode", json_decode);
    table.add("json_validate", json_validate);
    table.add("json_last_error", json_last_error);
    table.add("json_last_error_msg", json_last_error_msg);
}

fn json_encode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.int_or(1, 0);
    let depth = args.int_or(2, 512);
    if i32::try_from(depth).is_err() {
        return Err(interp.value_error(format!(
            "json_encode(): Argument #3 ($depth) must be between {} and {}",
            i32::MIN,
            i32::MAX
        )));
    }
    let (output, error) = encode::encode(interp, &args.get(0), options, depth)?;
    let partial = options & PARTIAL_OUTPUT_ON_ERROR != 0;
    if options & THROW_ON_ERROR == 0 || partial {
        interp.state::<LastError>().set(error, None);
        if error != JsonError::None && !partial {
            return Ok(Value::Bool(false));
        }
    } else if error != JsonError::None {
        return Err(error::exception(interp, error, None));
    }
    Ok(Value::str(output))
}

fn json_decode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let depth = args.int_or(2, 512);
    let mut options = args.int_or(3, 0);
    let throws = options & THROW_ON_ERROR != 0;
    if !throws {
        interp.state::<LastError>().set(JsonError::None, None);
    }
    if text.is_empty() {
        if throws {
            return Err(error::exception(interp, JsonError::Syntax, None));
        }
        interp.state::<LastError>().set(JsonError::Syntax, None);
        return Ok(Value::Null);
    }
    check_depth(interp, "json_decode", 3, depth)?;
    // $associative, when given, overrides the JSON_OBJECT_AS_ARRAY bit.
    if let Some(associative) = args.non_null(1) {
        if blitz_runtime::convert::to_bool(&associative) {
            options |= OBJECT_AS_ARRAY;
        } else {
            options &= !OBJECT_AS_ARRAY;
        }
    }
    match decode::decode(interp, &text, options, depth, true)? {
        Ok(value) => Ok(value),
        Err(failure) => {
            if throws {
                return Err(error::exception(interp, failure.error, Some(failure.location)));
            }
            interp.state::<LastError>().set(failure.error, Some(failure.location));
            Ok(Value::Null)
        }
    }
}

fn check_depth(interp: &Interp, function: &str, position: u32, depth: i64) -> Result<()> {
    if depth <= 0 {
        return Err(interp.value_error(format!("{function}(): Argument #{position} ($depth) must be greater than 0")));
    }
    if depth > INT_MAX {
        return Err(interp.value_error(format!("{function}(): Argument #{position} ($depth) must be less than or equal to {INT_MAX}")));
    }
    Ok(())
}

fn json_validate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let depth = args.int_or(1, 512);
    let options = args.int_or(2, 0);
    if options != 0 && options != INVALID_UTF8_IGNORE {
        return Err(interp.value_error(
            "json_validate(): Argument #3 ($flags) must be a valid flag (allowed flags: JSON_INVALID_UTF8_IGNORE)",
        ));
    }
    if text.is_empty() {
        interp.state::<LastError>().set(JsonError::Syntax, None);
        return Ok(Value::Bool(false));
    }
    interp.state::<LastError>().set(JsonError::None, None);
    check_depth(interp, "json_validate", 2, depth)?;
    Ok(match decode::decode(interp, &text, options, depth, false)? {
        Ok(_) => Value::Bool(true),
        Err(failure) => {
            interp.state::<LastError>().set(failure.error, Some(failure.location));
            Value::Bool(false)
        }
    })
}

pub(crate) fn clear_last_error(interp: &Interp) {
    interp.state::<LastError>().set(JsonError::None, None);
}

fn json_last_error(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.state::<LastError>().get().0 as i64))
}

fn json_last_error_msg(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let (error, location) = interp.state::<LastError>().get();
    Ok(Value::from(error::message(error, location).as_str()))
}
