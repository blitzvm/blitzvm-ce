//! How PHP writes floats.
//!
//! Follows `Zend/zend_strtod.c` and `Zend/zend_smart_str.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

/// The digits of `f` (without trailing zeros) and the decimal exponent of the
/// first one. `precision` is the number of significant digits, or `None`
/// for the shortest form that reads back as the same number.
fn digits(f: f64, precision: Option<usize>) -> (String, i32) {
    let text = match precision {
        Some(p) => format!("{:.*e}", p.max(1) - 1, f.abs()),
        None => shortest(f.abs()),
    };
    let (mantissa, exponent) = text.split_once('e').expect("exponent form");
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    (digits, exponent.parse().expect("exponent"))
}

/// The fewest digits that read back as `f`, the closest to `f` of those, and
/// of two equally close ones the even.
fn shortest(f: f64) -> String {
    let text = format!("{f:e}");
    let mantissa = text.split('e').next().unwrap_or_default();
    let places = mantissa.len().saturating_sub(2);
    let rounded = format!("{f:.places$e}");
    match rounded.parse() == Ok(f) {
        true => rounded,
        false => text,
    }
}

/// A float as `echo` (`precision` = 14) or `var_export` (`precision` = -1,
/// PHP's `serialize_precision`) writes it. `zero_fraction` adds ".0" to
/// whole numbers, as `var_export` and `json_encode`'s flag do.
pub fn format(f: f64, precision: i64, zero_fraction: bool) -> String {
    // A precision of no digits still writes one before changing form.
    let precision = if precision == 0 { 1 } else { precision };
    written(f, precision, zero_fraction)
}

/// A float as `serialize` writes it, which differs for a precision of 0: every
/// number of 1 or more then has the exponent form.
pub fn serialized(f: f64, precision: i64) -> String {
    written(f, precision, false)
}

fn written(f: f64, precision: i64, zero_fraction: bool) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f < 0.0 { "-INF" } else { "INF" }.into();
    }
    let sign = if f.is_sign_negative() { "-" } else { "" };
    let shortest = precision < 0;
    // No double has more than 767 significant digits.
    let precision = precision.min(1000);
    let (digits, exponent) = digits(f, (!shortest).then_some(precision as usize));
    // PHP switches to the exponent form below 1.0E-4 and when the integer part
    // would need more digits than the precision.
    let limit = if shortest { 17 } else { precision as i32 };
    let mut out = String::from(sign);
    if exponent < -4 || exponent >= limit {
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(if digits.len() > 1 { &digits[1..] } else { "0" });
        out.push('E');
        out.push(if exponent < 0 { '-' } else { '+' });
        out.push_str(&exponent.unsigned_abs().to_string());
        return out;
    }
    if exponent < 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-exponent - 1) as usize));
        out.push_str(&digits);
        return out;
    }
    let whole = exponent as usize + 1;
    if digits.len() <= whole {
        out.push_str(&digits);
        out.push_str(&"0".repeat(whole - digits.len()));
        if zero_fraction {
            out.push_str(".0");
        }
    } else {
        out.push_str(&digits[..whole]);
        out.push('.');
        out.push_str(&digits[whole..]);
    }
    out
}
