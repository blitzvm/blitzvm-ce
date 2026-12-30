//! `explode`, `implode`, `str_split` and `strtok`.
//!
//! Follows `ext/standard/string.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::common::find;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Str, Value};
use std::cell::RefCell;

pub fn register(table: &mut Table) {
    table.add("explode", explode);
    table.add("implode", implode);
    table.alias("join", "implode");
    table.add("str_split", str_split);
    table.add("strtok", strtok);
}

fn list(parts: Vec<&[u8]>) -> Value {
    Value::array(Array::from_values(parts.into_iter().map(Value::str)))
}

/// A positive limit keeps the rest in the last part; a negative one drops that
/// many parts from the end; 0 counts as 1.
///
fn explode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (delimiter, text) = (args.str(0), args.str(1));
    let limit = if args.len() > 2 { args.int(2) } else { i64::MAX };
    if delimiter.is_empty() {
        return Err(interp.value_error(
            "explode(): Argument #1 ($separator) must not be empty, use str_split() to split a string into characters",
        ));
    }
    if text.is_empty() {
        return Ok(list(if limit >= 0 { vec![b""] } else { Vec::new() }));
    }
    let most = match limit {
        0 => 1,
        1.. => limit as u64,
        _ => u64::MAX,
    };
    let mut parts = Vec::new();
    let mut start = 0;
    while (parts.len() as u64) + 1 < most {
        let Some(at) = find(&text, &delimiter, start) else {
            break;
        };
        parts.push(&text[start..at]);
        start = at + delimiter.len();
    }
    parts.push(&text[start..]);
    if limit < 0 {
        parts.truncate(parts.len().saturating_sub(limit.unsigned_abs() as usize));
    }
    Ok(list(parts))
}

/// `implode($separator, $array)`, or just `implode($array)`.
fn implode(interp: &Interp, args: &mut Args) -> Result<Value> {
    // Also called as `join`, and the messages say which.
    let name = &args.function.name;
    let (separator, pieces) = match (args.get(0), args.non_null(1)) {
        (Value::Array(pieces), None) => (Str::default(), pieces),
        (Value::Array(_), Some(_)) => {
            return Err(interp.type_error(format!("{name}(): Argument #1 ($separator) must be of type string, array given")));
        }
        (separator, Some(Value::Array(pieces))) => (interp.to_string(&separator)?, pieces),
        _ => {
            return Err(interp.type_error(format!(
                "{name}(): If argument #1 ($separator) is of type string, argument #2 ($array) must be of type array, null given"
            )));
        }
    };
    let mut out = Vec::new();
    for (i, value) in pieces.values().enumerate() {
        if i > 0 {
            out.extend_from_slice(&separator);
        }
        out.extend_from_slice(&interp.to_string(&value)?);
    }
    Ok(Value::str(out))
}

fn str_split(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let length = if args.len() > 1 { args.int(1) } else { 1 };
    if length <= 0 {
        return Err(interp.value_error("str_split(): Argument #2 ($length) must be greater than 0"));
    }
    Ok(list(text.chunks(length as usize).collect()))
}

/// The string `strtok` is going through, and how far it is.
struct Tokenizer {
    text: Str,
    position: usize,
}

/// PHP keeps this for the whole request.
#[derive(Default)]
struct Current(RefCell<Option<Tokenizer>>);

/// Drops the string being gone through.
pub(crate) fn forget_tokens(interp: &Interp) {
    interp.state::<Current>().0.replace(None);
}

/// `strtok($string, $delimiters)` starts; `strtok($delimiters)` continues.
fn strtok(interp: &Interp, args: &mut Args) -> Result<Value> {
    let current = interp.state::<Current>();
    let delimiters = match args.non_null(1) {
        Some(_) => {
            let tokenizer = Tokenizer { text: args.str(0), position: 0 };
            current.0.replace(Some(tokenizer));
            args.str(1)
        }
        None => args.str(0),
    };
    let token = next_token(&mut current.0.borrow_mut(), &delimiters);
    match token {
        Some(token) => Ok(token.unwrap_or(Value::Bool(false))),
        None => {
            interp.warning("strtok(): Both arguments must be provided when starting tokenization")?;
            Ok(Value::Bool(false))
        }
    }
}

/// The next token, `Some(None)` at the end, `None` when nothing was started.
fn next_token(slot: &mut Option<Tokenizer>, delimiters: &[u8]) -> Option<Option<Value>> {
    let tokenizer = slot.as_mut()?;
    let text = tokenizer.text.clone();
    if tokenizer.position >= text.len() {
        return Some(None);
    }
    // Delimiters before a token are skipped.
    let Some(skipped) = text[tokenizer.position..].iter().position(|b| !delimiters.contains(b)) else {
        *slot = None;
        return Some(None);
    };
    let start = tokenizer.position + skipped;
    let end = text[start..].iter().position(|b| delimiters.contains(b)).map_or(text.len(), |n| start + n);
    tokenizer.position = end + 1;
    Some(Some(Value::str(&text[start..end])))
}
