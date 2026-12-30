//! The MIME codings: quoted-printable and uuencode.
//!
//! Translated from php-src 8.6 ext/standard/quot_print.c
//! (Copyright The PHP Group and Contributors; author Kirill Maximov and others),
//! Modified BSD License (BSD-3-Clause).
//!
//! and ext/standard/uuencode.c, which derives from the BSD uuencode
//! (author Ilia Alshanetsky).
//!
//! The uuencode portions: Copyright (c) 1983, 1993 The Regents of the
//! University of California (BSD licence, in THIRD_PARTY_NOTICES.md).

use super::hex_digit;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("quoted_printable_encode", quoted_printable_encode);
    table.add("quoted_printable_decode", quoted_printable_decode);
    table.add("convert_uuencode", convert_uuencode);
    table.add("convert_uudecode", convert_uudecode);
}

/// Lines are at most 75 characters before the soft break "=\r\n".
const LINE: usize = 75;

fn quoted_printable_encode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let mut out = Vec::new();
    let mut column = 0;
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        let next = text.get(i + 1).copied();
        i += 1;
        if c == b'\r' && next == Some(b'\n') {
            out.extend_from_slice(b"\r\n");
            i += 1;
            column = 0;
        } else if c.is_ascii_control() || c >= 0x80 || c == b'=' || (c == b' ' && next == Some(b'\r')) {
            column += 3;
            // The bytes of one UTF-8 character are kept on one line.
            let break_here = match c {
                0xC0..=0xDF => column + 3 > LINE,
                0xE0..=0xEF => column + 6 > LINE,
                0xF0..=0xF4 => column + 9 > LINE,
                _ => column > LINE,
            };
            if break_here {
                out.extend_from_slice(b"=\r\n");
                column = 3;
            }
            out.extend_from_slice(format!("={c:02X}").as_bytes());
        } else {
            column += 1;
            if column > LINE {
                out.extend_from_slice(b"=\r\n");
                column = 1;
            }
            out.push(c);
        }
    }
    Ok(Value::str(out))
}

fn quoted_printable_decode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    // PHP stops at the first zero byte.
    let text = &text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())];
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if text[i] != b'=' {
            out.push(text[i]);
            i += 1;
        } else if let (Some(high), Some(low)) = (hex_digit(at(i + 1)), hex_digit(at(i + 2))) {
            out.push(high << 4 | low);
            i += 3;
        } else {
            // A soft line break, possibly with white space before the newline.
            let mut k = 1;
            while matches!(at(i + k), b' ' | b'\t') {
                k += 1;
            }
            match at(i + k) {
                0 => i += k,
                b'\r' if at(i + k + 1) == b'\n' => i += k + 2,
                b'\r' | b'\n' => i += k + 1,
                _ => {
                    out.push(b'=');
                    i += 1;
                }
            }
        }
    }
    Ok(Value::str(out))
}

/// Six bits as a printable character; zero is written as a backquote.
fn uu(bits: u8) -> u8 {
    if bits & 63 == 0 { b'`' } else { (bits & 63) + b' ' }
}

fn convert_uuencode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let mut out = Vec::new();
    // Every line starts with the number of bytes it holds, at most 45. PHP
    // writes a final short group after the line's count.
    for line in text.chunks(45) {
        out.push(uu(line.len() as u8));
        for group in line.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| group.get(i).copied().unwrap_or(0));
            out.extend([uu(a >> 2), uu(a << 4 | b >> 4), uu(b << 2 | c >> 6), uu(c)]);
        }
        out.push(b'\n');
    }
    out.extend_from_slice(b"`\n");
    Ok(Value::str(out))
}

fn uudecode(text: &[u8]) -> Option<Vec<u8>> {
    if text.is_empty() {
        return None;
    }
    let value = |i: usize| text.get(i).copied().unwrap_or(0).wrapping_sub(b' ') & 63;
    let group = |s: usize| {
        [value(s) << 2 | value(s + 1) >> 4, value(s + 1) << 4 | value(s + 2) >> 2, value(s + 2) << 6 | value(s + 3)]
    };
    let mut out = Vec::new();
    let mut total = 0;
    let mut s = 0;
    while s < text.len() {
        let length = usize::from(value(s));
        s += 1;
        if length == 0 {
            break;
        }
        if length > text.len() {
            return None;
        }
        total += length;
        let end = s + if length == 45 { 60 } else { (length as f64 * 1.33).floor() as usize };
        if end > text.len() {
            return None;
        }
        while s < end {
            if s + 4 > text.len() {
                return None;
            }
            out.extend(group(s));
            s += 4;
        }
        if length < 45 {
            break;
        }
        // The newline.
        s += 1;
    }
    if total > out.len() {
        out.extend(group(s));
    }
    out.resize(total, 0);
    Some(out)
}

fn convert_uudecode(interp: &Interp, args: &mut Args) -> Result<Value> {
    match uudecode(&args.str(0)) {
        Some(out) => Ok(Value::str(out)),
        None => {
            interp.warning("convert_uudecode(): Argument #1 ($string) is not a valid uuencoded string")?;
            Ok(Value::Bool(false))
        }
    }
}
