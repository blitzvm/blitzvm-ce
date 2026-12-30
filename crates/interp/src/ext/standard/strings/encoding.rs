//! Byte-to-text codings: hex, base64, URL, MIME, uuencode, query strings and
//! the Latin-1/UTF-8 pair.
//!
//! Translated from php-src 8.6 ext/standard/base64.c, string.c and url.c
//! (Copyright The PHP Group and Contributors; authors Jim Winstead, Rasmus Lerdorf and others),
//! Modified BSD License (BSD-3-Clause).

mod mail;
pub(crate) mod query;
pub(crate) mod url;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("bin2hex", bin2hex);
    table.add("hex2bin", hex2bin);
    table.add("base64_encode", base64_encode);
    table.add("base64_decode", base64_decode);
    table.add("urlencode", urlencode);
    table.add("rawurlencode", rawurlencode);
    table.add("urldecode", urldecode);
    table.add("rawurldecode", rawurldecode);
    table.add("utf8_encode", utf8_encode);
    table.add("utf8_decode", utf8_decode);
    mail::register(table);
    query::register(table);
    url::register(table);
}

fn bin2hex(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let out: String = args.str(0).iter().map(|b| format!("{b:02x}")).collect();
    Ok(Value::from(out.as_str()))
}

pub fn hex_digit(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

fn hex2bin(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if text.len() % 2 != 0 {
        interp.warning("hex2bin(): Hexadecimal input string must have an even length")?;
        return Ok(Value::Bool(false));
    }
    let bytes: Option<Vec<u8>> =
        text.chunks(2).map(|pair| Some(hex_digit(pair[0])? << 4 | hex_digit(pair[1])?)).collect();
    match bytes {
        Some(bytes) => Ok(Value::str(bytes)),
        None => {
            interp.warning("hex2bin(): Input string must be hexadecimal string")?;
            Ok(Value::Bool(false))
        }
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Vec::new();
    for chunk in args.str(0).chunks(3) {
        let mut group = [0u8; 4];
        group[1..1 + chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes(group);
        // n bytes need n + 1 characters; the rest of the four is padding.
        for i in 0..4 {
            out.push(if i <= chunk.len() { BASE64[(bits >> (18 - 6 * i) & 63) as usize] } else { b'=' });
        }
    }
    Ok(Value::str(out))
}

/// PHP's lenient decoder skips everything outside the alphabet. The strict one
/// skips only white space and checks the padding.
pub(crate) fn decode_base64(text: &[u8], strict: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut bits, mut count, mut digits, mut padding) = (0u32, 0u32, 0usize, 0usize);
    for &c in text {
        if c == b'=' {
            padding += 1;
            continue;
        }
        let Some(value) = BASE64.iter().position(|&b| b == c) else {
            if strict && !matches!(c, b'\t' | b'\n' | b'\r' | b' ') {
                return None;
            }
            continue;
        };
        if strict && padding > 0 {
            return None;
        }
        bits = (bits << 6 | value as u32) & 0xFFF;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
        digits += 1;
    }
    let lone_digit = digits % 4 == 1;
    let bad_padding = padding > 0 && (padding > 2 || (digits + padding) % 4 != 0);
    (!strict || (!lone_digit && !bad_padding)).then_some(out)
}

fn base64_decode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(decode_base64(&args.str(0), args.bool(1)).map_or(Value::Bool(false), Value::str))
}

/// Percent-encodes. `raw` is RFC 3986; otherwise a space is '+' and '~' is
/// encoded, as in HTML forms.
pub fn url_encode(text: &[u8], raw: bool) -> Vec<u8> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = Vec::new();
    for &c in text {
        if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_') || (raw && c == b'~') {
            out.push(c);
        } else if !raw && c == b' ' {
            out.push(b'+');
        } else {
            out.extend([b'%', HEX[usize::from(c >> 4)], HEX[usize::from(c & 15)]]);
        }
    }
    out
}

/// A '%' not followed by two hex digits stays as it is.
pub fn url_decode(text: &[u8], raw: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        let escaped = (c == b'%' && i + 2 < text.len())
            .then(|| Some(hex_digit(text[i + 1])? << 4 | hex_digit(text[i + 2])?))
            .flatten();
        match escaped {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(if c == b'+' && !raw { b' ' } else { c });
                i += 1;
            }
        }
    }
    out
}

fn urlencode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(url_encode(&args.str(0), false)))
}

fn rawurlencode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(url_encode(&args.str(0), true)))
}

fn urldecode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(url_decode(&args.str(0), false)))
}

fn rawurldecode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(url_decode(&args.str(0), true)))
}

/// ISO-8859-1 bytes are the first 256 code points.
fn utf8_encode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text: String = args.str(0).iter().map(|&b| char::from(b)).collect();
    Ok(Value::from(text.as_str()))
}

/// Anything that is not a character up to U+00FF becomes '?', one for each
/// malformed sequence.
fn utf8_decode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        let code = super::html::Charset::Utf8.next(&text, &mut pos);
        out.push(code.and_then(|c| u8::try_from(c).ok()).unwrap_or(b'?'));
    }
    Ok(Value::str(out))
}
