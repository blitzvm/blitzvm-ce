//! The arithmetic of bcmath on `Decimal`s: the four operations, remainders,
//! powers, roots and rounding.

use super::decimal::{power_of_ten, Decimal};
use num_bigint::{BigInt, Sign};
use std::cmp::Ordering;

pub fn add(a: &Decimal, b: &Decimal) -> Decimal {
    let (x, y, scale) = a.aligned(b);
    Decimal::new(x + y, scale)
}

pub fn subtract(a: &Decimal, b: &Decimal) -> Decimal {
    let (x, y, scale) = a.aligned(b);
    Decimal::new(x - y, scale)
}

pub fn multiply(a: &Decimal, b: &Decimal) -> Decimal {
    Decimal::new(&a.digits * &b.digits, a.scale + b.scale)
}

/// `a / b`, cut off after `scale` digits of the fraction. `b` is not zero.
pub fn divide(a: &Decimal, b: &Decimal, scale: usize) -> Decimal {
    if a.is_zero() {
        return a.clone();
    }
    // The quotient's digits are a.digits * 10^(scale + b.scale - a.scale)
    // divided by b.digits.
    let up = scale + b.scale;
    let quotient = if up >= a.scale {
        &a.digits * power_of_ten(up - a.scale) / &b.digits
    } else {
        &a.digits / (&b.digits * power_of_ten(a.scale - up))
    };
    Decimal::new(quotient, scale)
}

/// The quotient of `a / b` cut off to a whole number, and what that leaves
/// of `a`, which has the sign of `a`. `b` is not zero.
pub fn divide_with_remainder(a: &Decimal, b: &Decimal) -> (Decimal, Decimal) {
    let (x, y, scale) = a.aligned(b);
    (Decimal::whole(&x / &y), Decimal::new(x % y, scale))
}

/// About how many bytes `base` to the power `exponent` takes.
pub fn power_size(base: &Decimal, exponent: u64) -> u64 {
    (base.digits.bits() + base.scale as u64).saturating_mul(exponent) / 8
}

/// `base` to the power `exponent`, cut off after `scale` digits of the
/// fraction. `base` is not zero if the exponent is negative.
pub fn power(base: &Decimal, exponent: i64, scale: usize) -> Decimal {
    if base.is_zero() && exponent > 0 {
        return base.clone();
    }
    let count = u32::try_from(exponent.unsigned_abs()).unwrap_or(u32::MAX);
    let raised = Decimal::new(base.digits.pow(count), base.scale * count as usize);
    if exponent < 0 {
        divide(&Decimal::whole(1), &raised, scale)
    } else {
        raised.truncated(scale)
    }
}

/// Why `power_modulo` has no result.
pub enum PowerModulo {
    BaseFraction,
    ExponentFraction,
    ExponentNegative,
    ModulusFraction,
    ModulusZero,
}

/// The remainder of `base ^ exponent` by `modulus`, all whole numbers. It has
/// the sign of the power.
pub fn power_modulo(base: &Decimal, exponent: &Decimal, modulus: &Decimal) -> Result<Decimal, PowerModulo> {
    if base.scale != 0 {
        return Err(PowerModulo::BaseFraction);
    }
    if exponent.scale != 0 {
        return Err(PowerModulo::ExponentFraction);
    }
    if exponent.is_negative() {
        return Err(PowerModulo::ExponentNegative);
    }
    if modulus.scale != 0 {
        return Err(PowerModulo::ModulusFraction);
    }
    if modulus.is_zero() {
        return Err(PowerModulo::ModulusZero);
    }
    let magnitude = base.digits.magnitude().modpow(exponent.digits.magnitude(), modulus.digits.magnitude());
    let negative = base.is_negative() && exponent.digits.bit(0);
    let sign = if negative { Sign::Minus } else { Sign::Plus };
    Ok(Decimal::whole(BigInt::from_biguint(sign, magnitude)))
}

/// The square root of a number that is not negative, cut off after `scale`
/// digits of the fraction.
pub fn square_root(a: &Decimal, scale: usize) -> Decimal {
    // The root of n / 10^(2 * scale) is the root of n, with `scale` digits.
    let wanted = 2 * scale;
    let radicand = if wanted >= a.scale {
        &a.digits * power_of_ten(wanted - a.scale)
    } else {
        &a.digits / power_of_ten(a.scale - wanted)
    };
    Decimal::new(radicand.sqrt(), scale)
}

/// The next whole number towards negative (`floor`) or positive infinity.
pub fn floor_or_ceil(a: &Decimal, floor: bool) -> Decimal {
    let mode = if floor { Rounding::NegativeInfinity } else { Rounding::PositiveInfinity };
    round(a, 0, mode)
}

/// The cases of PHP's `RoundingMode`.
#[derive(Clone, Copy)]
pub enum Rounding {
    HalfAwayFromZero,
    HalfTowardsZero,
    HalfEven,
    HalfOdd,
    TowardsZero,
    AwayFromZero,
    NegativeInfinity,
    PositiveInfinity,
}

/// About how many digits `round` has to build before the point: 0 unless the
/// precision is negative. Only rounding away from zero makes a number longer.
pub fn rounded_length(a: &Decimal, precision: i64, mode: Rounding) -> u64 {
    if precision >= 0 || a.is_zero() {
        return 0;
    }
    let away = match mode {
        Rounding::AwayFromZero => true,
        Rounding::NegativeInfinity => a.is_negative(),
        Rounding::PositiveInfinity => !a.is_negative(),
        _ => false,
    };
    let asked = precision.unsigned_abs();
    if away { asked } else { asked.min(a.digits.bits()) }
}

/// Rounds to `precision` digits after the point; a negative precision rounds
/// that many digits before it. Callers make sure that `rounded_length` digits
/// fit in memory.
pub fn round(a: &Decimal, precision: i64, mode: Rounding) -> Decimal {
    // How many of the last digits go.
    let dropped = a.scale as i128 - i128::from(precision);
    if a.is_zero() || dropped <= 0 {
        return a.clone();
    }
    let magnitude = a.digits.magnitude();
    // With this many digits dropped nothing is kept, and what goes is less
    // than half of the last place: no need to build the divisor.
    let (mut kept, against_half) = if dropped > i128::from(magnitude.bits()) + 1 {
        (BigInt::from(0), Ordering::Less)
    } else {
        let divisor = power_of_ten(dropped as usize).magnitude().clone();
        let rest = magnitude % &divisor;
        if rest.bits() == 0 {
            return a.clone();
        }
        (BigInt::from(magnitude / &divisor), (rest * 2u32).cmp(&divisor))
    };
    let away = match mode {
        Rounding::TowardsZero => false,
        Rounding::AwayFromZero => true,
        Rounding::NegativeInfinity => a.is_negative(),
        Rounding::PositiveInfinity => !a.is_negative(),
        Rounding::HalfAwayFromZero => against_half != Ordering::Less,
        Rounding::HalfTowardsZero => against_half == Ordering::Greater,
        Rounding::HalfEven => against_half.then(if kept.bit(0) { Ordering::Greater } else { Ordering::Less }).is_gt(),
        Rounding::HalfOdd => against_half.then(if kept.bit(0) { Ordering::Less } else { Ordering::Greater }).is_gt(),
    };
    if away {
        kept += 1;
    }
    if a.is_negative() {
        kept = -kept;
    }
    place(kept, precision)
}

/// `digits` with its last digit at the place `precision` names.
fn place(digits: BigInt, precision: i64) -> Decimal {
    if precision >= 0 {
        Decimal::new(digits, precision as usize)
    } else if digits.sign() == Sign::NoSign {
        Decimal::whole(digits)
    } else {
        Decimal::whole(digits * power_of_ten(precision.unsigned_abs() as usize))
    }
}
