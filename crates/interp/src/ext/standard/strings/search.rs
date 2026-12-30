//! Finding and cutting out parts of strings.
//!
//! Follows `ext/standard/string.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::common::find;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Str, Value};

pub fn register(table: &mut Table) {
    table.add("strpos", strpos);
    table.add("stripos", stripos);
    table.add("strrpos", strrpos);
    table.add("strripos", strripos);
    table.add("strstr", strstr);
    table.alias("strchr", "strstr");
    table.add("stristr", stristr);
    table.add("strrchr", strrchr);
    table.add("str_contains", str_contains);
    table.add("str_starts_with", str_starts_with);
    table.add("str_ends_with", str_ends_with);
    table.add("substr", substr);
    table.add("substr_count", substr_count);
    table.add("strspn", strspn);
    table.add("strcspn", strcspn);
    table.add("strpbrk", strpbrk);
}

/// Both strings, lower-cased when case is to be ignored.
fn operands(args: &Args, fold_case: bool) -> (Str, Str) {
    let (haystack, needle) = (args.str(0), args.str(1));
    if fold_case {
        (haystack.to_ascii_lowercase().into(), needle.to_ascii_lowercase().into())
    } else {
        (haystack, needle)
    }
}

fn position(found: Option<usize>) -> Value {
    found.map_or(Value::Bool(false), |p| Value::Int(p as i64))
}

fn offset_error(interp: &Interp, function: &str, number: u32, name: &str) -> crate::control::Unwind {
    interp.value_error(format!(
        "{function}(): Argument #{number} (${name}) must be contained in argument #1 ($haystack)"
    ))
}

/// `strpos` and `stripos`: a negative offset counts from the end.
fn first_position(interp: &Interp, args: &Args, function: &str, fold_case: bool) -> Result<Value> {
    let (haystack, needle) = operands(args, fold_case);
    let length = haystack.len() as i64;
    let mut offset = args.int(2);
    if offset < 0 {
        offset = offset.saturating_add(length);
    }
    if !(0..=length).contains(&offset) {
        return Err(offset_error(interp, function, 3, "offset"));
    }
    Ok(position(find(&haystack, &needle, offset as usize)))
}

fn strpos(interp: &Interp, args: &mut Args) -> Result<Value> {
    first_position(interp, args, "strpos", false)
}

fn stripos(interp: &Interp, args: &mut Args) -> Result<Value> {
    first_position(interp, args, "stripos", true)
}

/// `strrpos` and `strripos`. A positive offset says where the search stops
/// going backwards; a negative one where a match may last start.
fn last_position(interp: &Interp, args: &Args, function: &str, fold_case: bool) -> Result<Value> {
    let (haystack, needle) = operands(args, fold_case);
    let offset = args.int(2);
    if offset.unsigned_abs() > haystack.len() as u64 {
        return Err(offset_error(interp, function, 3, "offset"));
    }
    let Some(last_fit) = haystack.len().checked_sub(needle.len()) else {
        return Ok(Value::Bool(false));
    };
    let (first, last) = if offset >= 0 {
        (offset as usize, last_fit)
    } else {
        (0, last_fit.min(haystack.len() - offset.unsigned_abs() as usize))
    };
    let found = (first..=last).rev().find(|&i| haystack[i..].starts_with(&needle));
    Ok(position(found))
}

fn strrpos(interp: &Interp, args: &mut Args) -> Result<Value> {
    last_position(interp, args, "strrpos", false)
}

fn strripos(interp: &Interp, args: &mut Args) -> Result<Value> {
    last_position(interp, args, "strripos", true)
}

/// The part from the first match on, or before it.
fn from_first_match(args: &Args, fold_case: bool) -> Result<Value> {
    let (haystack, needle) = operands(args, fold_case);
    let original = args.str(0);
    Ok(match find(&haystack, &needle, 0) {
        Some(at) if args.bool(2) => Value::str(&original[..at]),
        Some(at) => Value::str(&original[at..]),
        None => Value::Bool(false),
    })
}

fn strstr(_interp: &Interp, args: &mut Args) -> Result<Value> {
    from_first_match(args, false)
}

fn stristr(_interp: &Interp, args: &mut Args) -> Result<Value> {
    from_first_match(args, true)
}

/// Looks for the last occurrence of the needle's first byte only.
fn strrchr(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let haystack = args.str(0);
    let byte = args.str(1).first().copied().unwrap_or(0);
    Ok(match haystack.iter().rposition(|&b| b == byte) {
        Some(at) if args.bool(2) => Value::str(&haystack[..at]),
        Some(at) => Value::str(&haystack[at..]),
        None => Value::Bool(false),
    })
}

fn str_contains(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(find(&args.str(0), &args.str(1), 0).is_some()))
}

fn str_starts_with(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(args.str(0).starts_with(&args.str(1))))
}

fn str_ends_with(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(args.str(0).ends_with(&args.str(1))))
}

/// The start and end of the part that `offset` and `length` select, both
/// counting from the end when negative and clipped to the string.
pub fn slice_bounds(size: usize, offset: i64, length: Option<i64>) -> (usize, usize) {
    let size = size as i64;
    let start = if offset < 0 { offset.saturating_add(size).max(0) } else { offset.min(size) };
    let end = match length {
        None => size,
        Some(length) if length < 0 => size.saturating_add(length).max(start),
        Some(length) => start.saturating_add(length).min(size),
    };
    (start as usize, end as usize)
}

fn substr(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let length = args.non_null(2).map(|_| args.int(2));
    let (start, end) = slice_bounds(text.len(), args.int(1), length);
    Ok(Value::str(&text[start..end]))
}

/// Matches do not overlap.
fn substr_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (haystack, needle) = (args.str(0), args.str(1));
    if needle.is_empty() {
        return Err(interp.value_error("substr_count(): Argument #2 ($needle) must not be empty"));
    }
    let mut offset = args.int(2);
    let size = haystack.len() as i64;
    if offset < 0 {
        offset = offset.saturating_add(size);
    }
    if !(0..=size).contains(&offset) {
        return Err(offset_error(interp, "substr_count", 3, "offset"));
    }
    let mut text = &haystack[offset as usize..];
    if args.non_null(3).is_some() {
        let mut length = args.int(3);
        if length < 0 {
            length = length.saturating_add(text.len() as i64);
        }
        if !(0..=text.len() as i64).contains(&length) {
            return Err(offset_error(interp, "substr_count", 4, "length"));
        }
        text = &text[..length as usize];
    }
    let mut count = 0;
    let mut from = 0;
    while let Some(at) = find(text, &needle, from) {
        count += 1;
        from = at + needle.len();
    }
    Ok(Value::Int(count))
}

/// The length of the first run of bytes that are (`strspn`) or are not
/// (`strcspn`) in the set.
fn span(args: &Args, in_set: bool) -> Result<Value> {
    let (text, set) = (args.str(0), args.str(1));
    let length = args.non_null(3).map(|_| args.int(3));
    let (start, end) = slice_bounds(text.len(), args.int(2), length);
    let run = text[start..end].iter().take_while(|b| set.contains(b) == in_set).count();
    Ok(Value::Int(run as i64))
}

fn strspn(_interp: &Interp, args: &mut Args) -> Result<Value> {
    span(args, true)
}

fn strcspn(_interp: &Interp, args: &mut Args) -> Result<Value> {
    span(args, false)
}

fn strpbrk(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (text, set) = (args.str(0), args.str(1));
    if set.is_empty() {
        return Err(interp.value_error("strpbrk(): Argument #2 ($characters) must be a non-empty string"));
    }
    Ok(match text.iter().position(|b| set.contains(b)) {
        Some(at) => Value::str(&text[at..]),
        None => Value::Bool(false),
    })
}
