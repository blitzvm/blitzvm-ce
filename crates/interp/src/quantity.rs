//! The numbers of settings such as `128M`: `zend_ini_parse_quantity`.
//!
//! Source: `Zend/zend_ini.c` in php-src (Zend Engine, BSD-3-Clause).

/// `isspace` of C.
fn blank(byte: u8) -> bool {
    byte == b' ' || (b'\t'..=b'\r').contains(&byte)
}

/// Bytes as a message shows them.
fn escaped(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, &byte| {
        match byte {
            b'\n' => text.push_str("\\n"),
            b'\r' => text.push_str("\\r"),
            b'\t' => text.push_str("\\t"),
            0x0b => text.push_str("\\v"),
            0x0c => text.push_str("\\f"),
            0x1b => text.push_str("\\e"),
            b'\\' => text.push_str("\\\\"),
            b' '..=b'~' => text.push(char::from(byte)),
            _ => text.push_str(&format!("\\x{byte:02X}")),
        }
        text
    })
}

/// The quantity, and what is wrong with the way it is written.
pub fn quantity(value: &[u8]) -> (i64, Option<String>) {
    let start = value.iter().position(|&b| !blank(b)).unwrap_or(value.len());
    let end = value.iter().rposition(|&b| !blank(b)).map_or(start, |last| last + 1);
    let text = &value[start..end];
    if text.is_empty() {
        return (0, None);
    }
    let invalid = || format!("Invalid quantity \"{}\"", escaped(value));
    let nothing = |reason: &str| {
        (0, Some(format!("{}: {reason}, interpreting as \"0\" for backwards compatibility", invalid())))
    };
    let negative = text[0] == b'-';
    let mut digits = &text[usize::from(matches!(text[0], b'+' | b'-'))..];
    if !digits.first().is_some_and(u8::is_ascii_digit) {
        return nothing("no valid leading digits");
    }
    let mut base = 10;
    if digits[0] == b'0' {
        base = 8;
        match digits.get(1) {
            None => return (0, None),
            Some(b) if b.is_ascii_digit() => {}
            Some(b'g' | b'G' | b'm' | b'M' | b'k' | b'K') => {}
            Some(&prefix) => {
                base = match prefix {
                    b'x' | b'X' => 16,
                    b'o' | b'O' => 8,
                    b'b' | b'B' => 2,
                    _ => {
                        return (0, Some(format!(
                            "Invalid prefix \"0{}\", interpreting as \"0\" for backwards compatibility",
                            escaped(&[prefix])
                        )));
                    }
                };
                digits = &digits[2..];
                if digits.is_empty() || has_second_prefix(digits, base) {
                    return nothing("no digits after base prefix");
                }
            }
        }
    }
    let length = digits.iter().position(|&b| !char::from(b).is_digit(base)).unwrap_or(digits.len());
    if length == 0 {
        return nothing("no valid leading digits");
    }
    let magnitude = digits[..length].iter().try_fold(0u64, |sum, &b| {
        sum.checked_mul(u64::from(base))?.checked_add(u64::from(char::from(b).to_digit(base)?))
    });
    let mut overflow = magnitude.is_none();
    let mut number = magnitude.map_or(-1, |m| m as i64);
    if let Some(magnitude) = magnitude {
        // What does not fit is left as it was read.
        overflow = number < 0 && !(negative && magnitude == i64::MIN.unsigned_abs());
        if negative && !overflow {
            number = number.wrapping_neg();
        }
    }

    let rest = &digits[length..];
    let suffix = &rest[rest.iter().position(|&b| !blank(b)).unwrap_or(rest.len())..];
    // All that stands before the white space and the suffix.
    let before = &value[..end - suffix.len()];
    if let Some(&last) = suffix.last() {
        let factor: i64 = match last {
            b'g' | b'G' => 1 << 30,
            b'm' | b'M' => 1 << 20,
            b'k' | b'K' => 1 << 10,
            _ => {
                return (number, Some(format!(
                    "{}: unknown multiplier \"{}\", interpreting as \"{}\" for backwards compatibility",
                    invalid(),
                    escaped(&[last]),
                    escaped(before)
                )));
            }
        };
        overflow |= number.checked_mul(factor).is_none();
        number = number.wrapping_mul(factor);
        if suffix.len() > 1 {
            return (number, Some(format!(
                "{}, interpreting as \"{}{}\" for backwards compatibility",
                invalid(),
                escaped(before),
                escaped(&[last])
            )));
        }
    }
    let warning = overflow.then(|| {
        format!("{}: value is out of range, using overflow result for backwards compatibility", invalid())
    });
    (number, warning)
}

/// What follows a base prefix may not have a sign or a prefix of its own.
fn has_second_prefix(digits: &[u8], base: u32) -> bool {
    let mut rest = &digits[digits.iter().position(|&b| !blank(b)).unwrap_or(digits.len())..];
    rest = rest.strip_prefix(b"+").or_else(|| rest.strip_prefix(b"-")).unwrap_or(rest);
    if let [b'0', second, ..] = rest
        && (matches!(second, b'x' | b'X' | b'o' | b'O') || (matches!(second, b'b' | b'B') && base != 16))
    {
        rest = &rest[2..];
    }
    rest.len() != digits.len()
}

pub fn parse_quantity(value: &[u8]) -> i64 {
    quantity(value).0
}
