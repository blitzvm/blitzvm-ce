//! PHP's ctype extension: every byte of the string must be in the class
//! (ASCII, the "C" locale). The empty string is in no class.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

/// One class: its test, and what a (deprecated) int outside -128..255 gives.
struct Class {
    test: fn(u8) -> bool,
    /// Such an int is read as a string of digits, possibly with a minus sign.
    allows_digits: bool,
    allows_minus: bool,
}

macro_rules! ctype_functions {
    ($($name:ident: $test:expr, $digits:expr, $minus:expr;)*) => {
        pub fn register(table: &mut Table) {
            $(table.add(stringify!($name), $name);)*
        }
        $(
            fn $name(interp: &Interp, args: &mut Args) -> Result<Value> {
                check(interp, args, Class { test: $test, allows_digits: $digits, allows_minus: $minus })
            }
        )*
    };
}

ctype_functions! {
    ctype_alnum: |b| b.is_ascii_alphanumeric(), true, false;
    ctype_alpha: |b| b.is_ascii_alphabetic(), false, false;
    ctype_cntrl: |b| b.is_ascii_control(), false, false;
    ctype_digit: |b| b.is_ascii_digit(), true, false;
    ctype_lower: |b| b.is_ascii_lowercase(), false, false;
    ctype_graph: |b| b.is_ascii_graphic(), true, true;
    ctype_print: |b| b == b' ' || b.is_ascii_graphic(), true, true;
    ctype_punct: |b| b.is_ascii_punctuation(), false, false;
    ctype_space: |b| b == b' ' || (b'\t'..=b'\r').contains(&b), false, false;
    ctype_upper: |b| b.is_ascii_uppercase(), false, false;
    ctype_xdigit: |b| b.is_ascii_hexdigit(), true, false;
}

fn check(interp: &Interp, args: &mut Args, class: Class) -> Result<Value> {
    let value = args.get(0);
    if let Value::String(text) = &value {
        return Ok(Value::Bool(!text.is_empty() && text.iter().all(|&b| (class.test)(b))));
    }
    interp.deprecated(format!(
        "{}(): Argument of type {} will be interpreted as string in the future",
        args.function.name,
        // PHP names the type, not `true` or `false`.
        match value {
            Value::Bool(_) => "bool".to_string(),
            _ => value.type_name(),
        }
    ))?;
    // An int from -128 to 255 is the code of one character.
    let result = match value {
        Value::Int(code @ 0..=255) => (class.test)(code as u8),
        Value::Int(code @ -128..=-1) => (class.test)((code + 256) as u8),
        Value::Int(code) if code >= 0 => class.allows_digits,
        Value::Int(_) => class.allows_minus,
        _ => false,
    };
    Ok(Value::Bool(result))
}
