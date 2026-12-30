//! `wordwrap` and `chunk_split`.
//!
//! Follows `ext/standard/string.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("wordwrap", wordwrap);
    table.add("chunk_split", chunk_split);
}

fn wordwrap(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let width = if args.len() > 1 { args.int(1) } else { 75 };
    let line_break = if args.len() > 2 { args.str(2).to_vec() } else { b"\n".to_vec() };
    let cut = args.bool(3);
    if text.is_empty() {
        return Ok(Value::from(""));
    }
    if line_break.is_empty() {
        return Err(interp.value_error("wordwrap(): Argument #3 ($break) must not be empty"));
    }
    if width == 0 && cut {
        return Err(interp.value_error("wordwrap(): Argument #4 ($cut_long_words) cannot be true when argument #2 ($width) is 0"));
    }
    // PHP sizes the result beforehand, for a break at every `width` bytes.
    let breaks = text.len() / usize::try_from(width).unwrap_or(0).max(1) + 1;
    interp.check_allocation(breaks.saturating_mul(line_break.len() - 1).saturating_add(text.len()))?;
    let out = if line_break.len() == 1 && !cut {
        wrap_in_place(&text, width, line_break[0])
    } else {
        wrap(&text, width, &line_break, cut)
    };
    Ok(Value::str(out))
}

/// With a one-byte break and no cutting, spaces simply turn into breaks.
fn wrap_in_place(text: &[u8], width: i64, line_break: u8) -> Vec<u8> {
    let mut out = text.to_vec();
    let (mut line_start, mut last_space) = (0i64, 0i64);
    for (i, &byte) in text.iter().enumerate() {
        let current = i as i64;
        if byte == line_break {
            line_start = current + 1;
            last_space = current + 1;
        } else if byte == b' ' {
            if current - line_start >= width {
                out[i] = line_break;
                line_start = current + 1;
            }
            last_space = current;
        } else if current - line_start >= width && line_start != last_space {
            out[last_space as usize] = line_break;
            line_start = last_space + 1;
        }
    }
    out
}

fn wrap(text: &[u8], width: i64, line_break: &[u8], cut: bool) -> Vec<u8> {
    let mut out = Vec::new();
    // Where the current line and its last space are.
    let (mut line_start, mut last_space) = (0usize, 0usize);
    let mut current = 0;
    let line_is_full = |current: usize, start: usize| current as i64 - start as i64 >= width;
    while current < text.len() {
        if text[current..].starts_with(line_break) {
            // An existing break starts a new line.
            out.extend_from_slice(&text[line_start..current + line_break.len()]);
            current += line_break.len() - 1;
            line_start = current + 1;
            last_space = current + 1;
        } else if text[current] == b' ' {
            if line_is_full(current, line_start) {
                out.extend_from_slice(&text[line_start..current]);
                out.extend_from_slice(line_break);
                line_start = current + 1;
            }
            last_space = current;
        } else if line_is_full(current, line_start) && cut && line_start >= last_space {
            out.extend_from_slice(&text[line_start..current]);
            out.extend_from_slice(line_break);
            line_start = current;
            last_space = current;
        } else if line_is_full(current, line_start) && line_start < last_space {
            out.extend_from_slice(&text[line_start..last_space]);
            out.extend_from_slice(line_break);
            line_start = last_space + 1;
            last_space = line_start;
        }
        current += 1;
    }
    if line_start < text.len() {
        out.extend_from_slice(&text[line_start..]);
    }
    out
}

fn chunk_split(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let length = if args.len() > 1 { args.int(1) } else { 76 };
    let end = if args.len() > 2 { args.str(2).to_vec() } else { b"\r\n".to_vec() };
    if length <= 0 {
        return Err(interp.value_error("chunk_split(): Argument #2 ($length) must be greater than 0"));
    }
    // A string shorter than a chunk still gets the ending, even when empty.
    if length as u64 > text.len() as u64 {
        return Ok(Value::str([&text[..], &end].concat()));
    }
    let mut out = Vec::new();
    for chunk in text.chunks(length as usize) {
        out.extend_from_slice(chunk);
        out.extend_from_slice(&end);
    }
    Ok(Value::str(out))
}
