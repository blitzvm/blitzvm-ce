//! Taking path names apart; no file is looked at.
//!
//! Follows `ext/standard/string.c` and `Zend/zend_compile.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

const DIRNAME: i64 = 1;
const BASENAME: i64 = 2;
const EXTENSION: i64 = 4;
const FILENAME: i64 = 8;
const ALL: i64 = 15;

pub fn register(table: &mut Table) {
    table.add("basename", basename);
    table.add("dirname", dirname);
    table.add("pathinfo", pathinfo);
}

/// The last component, without trailing slashes, and without `suffix` unless
/// that is all there is.
pub fn base_name(path: &[u8], suffix: &[u8]) -> Vec<u8> {
    let end = path.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    let start = path[..end].iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
    let name = &path[start..end];
    match name.strip_suffix(suffix) {
        Some(rest) if !rest.is_empty() => rest.to_vec(),
        _ => name.to_vec(),
    }
}

/// All but the last component, as POSIX dirname() and PHP do it.
pub fn dir_name(path: &[u8]) -> Vec<u8> {
    if path.is_empty() {
        return Vec::new();
    }
    let strip_slashes = |p: &[u8]| p.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    let end = strip_slashes(path);
    if end == 0 {
        return b"/".to_vec();
    }
    match path[..end].iter().rposition(|&b| b == b'/') {
        None => b".".to_vec(),
        Some(slash) => match strip_slashes(&path[..slash]) {
            0 => b"/".to_vec(),
            parent => path[..parent].to_vec(),
        },
    }
}

fn basename(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let suffix = if args.len() > 1 { args.str(1).to_vec() } else { Vec::new() };
    Ok(Value::str(base_name(&args.str(0), &suffix)))
}

fn dirname(interp: &Interp, args: &mut Args) -> Result<Value> {
    let levels = args.int_or(1, 1);
    if levels < 1 {
        return Err(interp.value_error("dirname(): Argument #2 ($levels) must be greater than or equal to 1"));
    }
    let mut path = args.str(0).to_vec();
    for _ in 0..levels {
        let parent = dir_name(&path);
        if parent == path {
            break;
        }
        path = parent;
    }
    Ok(Value::str(path))
}

fn pathinfo(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    let flags = args.int_or(1, ALL);
    if !(DIRNAME..=ALL).contains(&flags) {
        return Err(interp.value_error("pathinfo(): Argument #2 ($flags) must be one of the PATHINFO_* constants"));
    }
    if flags != ALL && flags.count_ones() > 1 {
        return Err(interp.value_error("pathinfo(): Argument #2 ($flags) must be only one of the PATHINFO_* constants"));
    }
    let mut parts = Array::new();
    if flags & DIRNAME != 0 {
        let directory = dir_name(&path);
        if !directory.is_empty() {
            parts.set_str("dirname", Value::str(directory));
        }
    }
    let name = base_name(&path, b"");
    let dot = name.iter().rposition(|&b| b == b'.');
    if flags & BASENAME != 0 {
        parts.set_str("basename", Value::str(name.clone()));
    }
    if flags & EXTENSION != 0
        && let Some(dot) = dot
    {
        parts.set_str("extension", Value::str(&name[dot + 1..]));
    }
    if flags & FILENAME != 0 {
        parts.set_str("filename", Value::str(&name[..dot.unwrap_or(name.len())]));
    }
    Ok(if flags == ALL {
        Value::array(parts)
    } else {
        parts.values().next().unwrap_or_else(|| Value::str(Vec::new()))
    })
}
