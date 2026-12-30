//! Adding and removing backslashes, and `nl2br`.
//!
//! Follows `ext/standard/string.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::super::common::char_mask;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("addslashes", addslashes);
    table.add("stripslashes", stripslashes);
    table.add("addcslashes", addcslashes);
    table.add("stripcslashes", stripcslashes);
    table.add("quotemeta", quotemeta);
    table.add("nl2br", nl2br);
}

fn addslashes(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Vec::new();
    for &byte in args.str(0).iter() {
        match byte {
            0 => out.extend_from_slice(b"\\0"),
            b'\'' | b'"' | b'\\' => out.extend([b'\\', byte]),
            _ => out.push(byte),
        }
    }
    Ok(Value::str(out))
}

/// `\x` becomes `x`, except that `\0` is a NUL byte. A lone backslash at the
/// end is dropped.
fn stripslashes(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Vec::new();
    let text = args.str(0);
    let mut bytes = text.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
        } else if let Some(next) = bytes.next() {
            out.push(if next == b'0' { 0 } else { next });
        }
    }
    Ok(Value::str(out))
}

fn addcslashes(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (text, list) = (args.str(0), args.str(1));
    if text.is_empty() || list.is_empty() {
        return Ok(Value::String(text));
    }
    let mask = char_mask(interp, "addcslashes", &list)?;
    let mut out = Vec::new();
    for &byte in text.iter() {
        if !mask[byte as usize] {
            out.push(byte);
            continue;
        }
        out.push(b'\\');
        // Printable characters are escaped as they are; the others get a C
        // letter or three octal digits.
        match byte {
            b'\n' => out.push(b'n'),
            b'\t' => out.push(b't'),
            b'\r' => out.push(b'r'),
            7 => out.push(b'a'),
            11 => out.push(b'v'),
            8 => out.push(b'b'),
            12 => out.push(b'f'),
            32..=126 => out.push(byte),
            _ => out.extend_from_slice(format!("{byte:03o}").as_bytes()),
        }
    }
    Ok(Value::str(out))
}

/// Reads C escapes: letters, `\xHH` and `\ooo`.
fn stripcslashes(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if text[i] != b'\\' || i + 1 >= text.len() {
            out.push(text[i]);
            i += 1;
            continue;
        }
        i += 1;
        let letter = match text[i] {
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b'a' => Some(7),
            b't' => Some(b'\t'),
            b'v' => Some(11),
            b'b' => Some(8),
            b'f' => Some(12),
            b'\\' => Some(b'\\'),
            _ => None,
        };
        if let Some(letter) = letter {
            out.push(letter);
            i += 1;
        } else if text[i] == b'x' && text.get(i + 1).is_some_and(u8::is_ascii_hexdigit) {
            let (value, used) = number(&text[i + 1..], 16, 2);
            out.push(value);
            i += 1 + used;
        } else {
            let (value, used) = number(&text[i..], 8, 3);
            if used > 0 {
                out.push(value);
                i += used;
            } else {
                out.push(text[i]);
                i += 1;
            }
        }
    }
    Ok(Value::str(out))
}

/// Up to `most` digits in the given base, and how many there were.
fn number(text: &[u8], base: u32, most: usize) -> (u8, usize) {
    let mut value = 0u32;
    let mut used = 0;
    for digit in text.iter().take(most).map_while(|&b| char::from(b).to_digit(base)) {
        value = value * base + digit;
        used += 1;
    }
    (value as u8, used)
}

fn quotemeta(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Vec::new();
    for &byte in args.str(0).iter() {
        if b".\\+*?[^]$()".contains(&byte) {
            out.push(b'\\');
        }
        out.push(byte);
    }
    Ok(Value::str(out))
}

/// A break goes before each newline; "\r\n" and "\n\r" count as one.
fn nl2br(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let is_xhtml = args.len() < 2 || args.bool(1);
    let break_tag: &[u8] = if is_xhtml { b"<br />" } else { b"<br>" };
    let mut out = Vec::new();
    let mut bytes = text.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        if byte == b'\r' || byte == b'\n' {
            out.extend_from_slice(break_tag);
            out.push(byte);
            let partner = if byte == b'\r' { b'\n' } else { b'\r' };
            if let Some(next) = bytes.next_if_eq(&partner) {
                out.push(next);
            }
        } else {
            out.push(byte);
        }
    }
    Ok(Value::str(out))
}
