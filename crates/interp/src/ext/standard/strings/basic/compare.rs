//! `strcmp` and its family. They answer the difference of the first two bytes
//! that differ, or -1, 0 or 1 when one string is the start of the other.
//!
//! Follows `ext/standard/string.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("strcmp", strcmp);
    table.add("strncmp", strncmp);
    table.add("strcasecmp", strcasecmp);
    table.add("strncasecmp", strncasecmp);
    table.add("strcoll", strcoll);
    table.add("substr_compare", substr_compare);
}

/// Compares at most `limit` bytes of each.
fn compare(a: &[u8], b: &[u8], limit: usize, fold_case: bool) -> Value {
    let a = &a[..a.len().min(limit)];
    let b = &b[..b.len().min(limit)];
    let fold = |c: u8| i64::from(if fold_case { c.to_ascii_lowercase() } else { c });
    let difference = a.iter().zip(b).map(|(&x, &y)| fold(x) - fold(y)).find(|&d| d != 0);
    Value::Int(difference.unwrap_or_else(|| a.len().cmp(&b.len()) as i64))
}

fn strcoll(interp: &Interp, args: &mut Args) -> Result<Value> {
    strcmp(interp, args)
}

fn strcmp(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(compare(&args.str(0), &args.str(1), usize::MAX, false))
}

fn strcasecmp(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(compare(&args.str(0), &args.str(1), usize::MAX, true))
}

fn length_limit(interp: &Interp, function: &str, length: i64) -> Result<usize> {
    if length < 0 {
        return Err(interp.value_error(format!(
            "{function}(): Argument #3 ($length) must be greater than or equal to 0"
        )));
    }
    Ok(length as usize)
}

fn strncmp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let limit = length_limit(interp, "strncmp", args.int(2))?;
    Ok(compare(&args.str(0), &args.str(1), limit, false))
}

fn strncasecmp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let limit = length_limit(interp, "strncasecmp", args.int(2))?;
    Ok(compare(&args.str(0), &args.str(1), limit, true))
}

fn substr_compare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (main, other) = (args.str(0), args.str(1));
    let mut offset = args.int(2);
    let length = args.non_null(3).map(|_| args.int(3));
    let fold_case = args.bool(4);
    if let Some(length) = length
        && length <= 0
    {
        if length == 0 {
            return Ok(Value::Int(0));
        }
        return Err(interp.value_error("substr_compare(): Argument #4 ($length) must be greater than or equal to 0"));
    }
    if offset < 0 {
        offset = (main.len() as i64 + offset).max(0);
    }
    if offset as u64 > main.len() as u64 {
        return Err(interp.value_error(
            "substr_compare(): Argument #3 ($offset) must be contained in argument #1 ($haystack)",
        ));
    }
    let tail = &main[offset as usize..];
    let limit = length.map_or(other.len().max(tail.len()), |l| l as usize);
    Ok(compare(tail, &other, limit, fold_case))
}
