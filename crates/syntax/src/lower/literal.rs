//! Numbers and plain strings.

use mago_syntax::cst;

use crate::ast::ExprKind;
use crate::escapes::unescape;

/// The value of a number as written. An integer too big for 64 bits becomes a
/// float.
pub(super) fn number(raw: &[u8]) -> ExprKind {
    let mut text = raw.to_vec();
    text.retain(|&b| b != b'_');
    let text = String::from_utf8_lossy(&text).to_ascii_lowercase();
    let (digits, radix) = match text.get(..2) {
        Some("0x") => (&text[2..], 16),
        Some("0b") => (&text[2..], 2),
        Some("0o") => (&text[2..], 8),
        _ if text.contains(['.', 'e']) => return ExprKind::Float(text.parse().unwrap_or(0.0)),
        // A leading zero means octal.
        _ if text.len() > 1 && text.starts_with('0') => (&text[1..], 8),
        _ => (&text[..], 10),
    };
    if let Ok(value) = i64::from_str_radix(digits, radix) {
        return ExprKind::Int(value);
    }
    let float = if radix == 10 {
        digits.parse().unwrap_or(0.0)
    } else if radix == 2 {
        // PHP adds the digit's character code and takes that of "0" away
        // again, which rounds differently beyond 53 bits.
        digits.bytes().fold(0.0, |sum, digit| sum * 2.0 + f64::from(digit) - f64::from(b'0'))
    } else {
        digits.chars().fold(0.0, |sum, digit| {
            sum * f64::from(radix) + f64::from(digit.to_digit(radix).unwrap_or(0))
        })
    };
    ExprKind::Float(float)
}

pub(super) fn literal(literal: &cst::Literal<'_>) -> ExprKind {
    match literal {
        cst::Literal::Null(_) => ExprKind::Null,
        cst::Literal::True(_) => ExprKind::Bool(true),
        cst::Literal::False(_) => ExprKind::Bool(false),
        cst::Literal::Integer(integer) => number(integer.raw),
        cst::Literal::Float(float) => number(float.raw),
        cst::Literal::String(string) => ExprKind::String(quoted(string.raw)),
    }
}

/// A quoted string with its quotes, and maybe a `b` prefix.
fn quoted(raw: &[u8]) -> Vec<u8> {
    let raw = match raw {
        [b'b' | b'B', rest @ ..] => rest,
        _ => raw,
    };
    let body = &raw[1..raw.len() - 1];
    if raw[0] == b'"' {
        // Bad escapes were reported before lowering.
        return unescape(body, b'"').map(|u| u.value).unwrap_or_default();
    }
    // Only `\\` and `\'` are escapes between single quotes.
    let mut out = Vec::with_capacity(body.len());
    let mut bytes = body.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        match bytes.peek() {
            Some(&next @ (b'\\' | b'\'')) if byte == b'\\' => {
                out.push(next);
                bytes.next();
            }
            _ => out.push(byte),
        }
    }
    out
}
