//! The number bcmath works on: a whole number of any length with a decimal
//! point in it, read from and written as PHP writes numbers.

use num_bigint::{BigInt, Sign};
use std::cmp::Ordering;

/// `digits / 10^scale`. No zeros are kept at the end of the fraction, so a
/// scale of 0 means a whole number. There is no negative zero.
#[derive(Clone)]
pub struct Decimal {
    pub digits: BigInt,
    pub scale: usize,
}

/// `10^exponent`. Callers make sure that a number this long fits in memory.
pub fn power_of_ten(exponent: usize) -> BigInt {
    BigInt::from(10).pow(u32::try_from(exponent).unwrap_or(u32::MAX))
}

impl Decimal {
    pub fn new(mut digits: BigInt, mut scale: usize) -> Decimal {
        if digits.sign() == Sign::NoSign {
            scale = 0;
        }
        while scale > 0 && (&digits % 10u32).sign() == Sign::NoSign {
            digits /= 10u32;
            scale -= 1;
        }
        Decimal { digits, scale }
    }

    pub fn whole(digits: impl Into<BigInt>) -> Decimal {
        Decimal { digits: digits.into(), scale: 0 }
    }

    /// Reads an optional sign, digits and an optional point followed by
    /// digits, any of which may be left out. Also returns the number of
    /// digits written after the point, zeros at the end included.
    pub fn parse(text: &[u8]) -> Option<(Decimal, usize)> {
        let (negative, unsigned) = match text {
            [b'-', rest @ ..] => (true, rest),
            [b'+', rest @ ..] => (false, rest),
            _ => (false, text),
        };
        let (whole, fraction) = match unsigned.iter().position(|&byte| byte == b'.') {
            Some(point) => (&unsigned[..point], &unsigned[point + 1..]),
            None => (unsigned, &unsigned[unsigned.len()..]),
        };
        if !whole.iter().chain(fraction).all(u8::is_ascii_digit) {
            return None;
        }
        let kept = fraction.iter().rposition(|&byte| byte != b'0').map_or(0, |last| last + 1);
        let written = [whole, &fraction[..kept]].concat();
        let digits = if written.is_empty() { BigInt::from(0) } else { BigInt::parse_bytes(&written, 10)? };
        let digits = if negative { -digits } else { digits };
        Some((Decimal::new(digits, kept), fraction.len()))
    }

    /// The number with exactly `scale` digits after the point: further digits
    /// are cut off, missing ones are zeros.
    pub fn to_text(&self, scale: usize) -> String {
        let mut digits = self.digits.magnitude().to_string();
        // At least one digit stands before the point.
        if digits.len() <= self.scale {
            digits.insert_str(0, &"0".repeat(self.scale + 1 - digits.len()));
        }
        let point = digits.len() - self.scale;
        if scale < self.scale {
            digits.truncate(point + scale);
        } else {
            digits.push_str(&"0".repeat(scale - self.scale));
        }
        // What is cut down to zero has no sign.
        let negative = self.digits.sign() == Sign::Minus && digits.bytes().any(|byte| byte != b'0');
        if scale > 0 {
            digits.insert(point, '.');
        }
        if negative {
            digits.insert(0, '-');
        }
        digits
    }

    pub fn is_zero(&self) -> bool {
        self.digits.sign() == Sign::NoSign
    }

    pub fn is_negative(&self) -> bool {
        self.digits.sign() == Sign::Minus
    }

    /// The number cut off (towards zero) after `scale` digits of its fraction.
    pub fn truncated(&self, scale: usize) -> Decimal {
        if self.scale <= scale {
            self.clone()
        } else {
            Decimal::new(&self.digits / power_of_ten(self.scale - scale), scale)
        }
    }

    /// The digits of two numbers brought to the same scale, and that scale.
    pub fn aligned(&self, other: &Decimal) -> (BigInt, BigInt, usize) {
        let scale = self.scale.max(other.scale);
        let widen = |n: &Decimal| &n.digits * power_of_ten(scale - n.scale);
        (widen(self), widen(other), scale)
    }

    pub fn compare(&self, other: &Decimal) -> Ordering {
        let (a, b, _) = self.aligned(other);
        a.cmp(&b)
    }
}
