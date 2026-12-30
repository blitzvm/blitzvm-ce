//! What libgmp computes and `num-bigint` does not: the written forms of a
//! number, the divisions and the number theory.

use num_bigint::{BigInt, BigUint, Sign};

fn zero() -> BigInt {
    BigInt::from(0)
}

/// As `mpz_set_str` reads: an optional `-`, then digits of the base among which
/// white space is skipped. Base 0 takes it from the prefix.
pub fn parse(text: &[u8], base: u32) -> Option<BigInt> {
    let (negative, mut rest) = match text.strip_prefix(b"-") {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let mut base = base;
    if base == 0 {
        base = match rest {
            [b'0', b'x' | b'X', ..] => 16,
            [b'0', b'b' | b'B', ..] => 2,
            [b'0', _, ..] => 8,
            _ => 10,
        };
        if matches!(base, 16 | 2) {
            rest = &rest[2..];
        }
    }
    let mut digits = Vec::new();
    for &byte in rest.iter().filter(|b| !b.is_ascii_whitespace() && **b != 0x0b) {
        // Above base 36 the capitals come first and the small letters after them.
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'A'..=b'Z' => byte - b'A' + 10,
            b'a'..=b'z' => byte - b'a' + if base > 36 { 36 } else { 10 },
            _ => return None,
        };
        if u32::from(digit) >= base {
            return None;
        }
        digits.push(digit);
    }
    if digits.is_empty() {
        return None;
    }
    // `from_radix_be` takes bases up to 256.
    let value = BigInt::from(BigUint::from_radix_be(&digits, base)?);
    Some(if negative { -value } else { value })
}

/// As `mpz_get_str` writes: a negative base up to -36 gives capitals.
pub fn write(value: &BigInt, base: i64) -> Vec<u8> {
    let radix = base.unsigned_abs() as u32;
    let symbols: &[u8] = if radix > 36 {
        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
    } else if base < 0 {
        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    } else {
        b"0123456789abcdefghijklmnopqrstuvwxyz"
    };
    let digits = value.magnitude().to_radix_be(radix);
    let sign = (value.sign() == Sign::Minus).then_some(b'-');
    sign.into_iter().chain(digits.into_iter().map(|d| symbols[usize::from(d)])).collect()
}

/// The low bits with the sign of the number, as `mpz_get_si` gives them.
pub fn low_int(value: &BigInt) -> i64 {
    let low = value.magnitude().iter_u64_digits().next().unwrap_or(0);
    let masked = (low & i64::MAX as u64) as i64;
    if let Ok(exact) = i64::try_from(value) {
        exact
    } else if value.sign() == Sign::Minus {
        -1 - ((low.wrapping_sub(1) & i64::MAX as u64) as i64)
    } else {
        masked
    }
}

/// Which way a quotient is rounded.
#[derive(Clone, Copy)]
pub enum Round {
    Zero,
    Up,
    Down,
}

/// Quotient and remainder; the divisor is not zero.
pub fn divide(a: &BigInt, b: &BigInt, round: Round) -> (BigInt, BigInt) {
    let (mut quotient, mut remainder) = (a / b, a % b);
    if remainder.sign() != Sign::NoSign {
        match round {
            Round::Up if remainder.sign() == b.sign() => {
                quotient += 1;
                remainder -= b;
            }
            Round::Down if remainder.sign() != b.sign() => {
                quotient -= 1;
                remainder += b;
            }
            _ => {}
        }
    }
    (quotient, remainder)
}

/// The remainder that is never negative; the divisor is not zero.
pub fn modulo(a: &BigInt, b: &BigInt) -> BigInt {
    let remainder = a % b;
    if remainder.sign() == Sign::Minus {
        remainder + BigInt::from(b.magnitude().clone())
    } else {
        remainder
    }
}

pub fn absolute(value: &BigInt) -> BigInt {
    BigInt::from(value.magnitude().clone())
}

pub fn gcd(a: &BigInt, b: &BigInt) -> BigInt {
    let (mut a, mut b) = (absolute(a), absolute(b));
    while b != zero() {
        let rest = &a % &b;
        a = std::mem::replace(&mut b, rest);
    }
    a
}

pub fn lcm(a: &BigInt, b: &BigInt) -> BigInt {
    let divisor = gcd(a, b);
    if divisor == zero() {
        return divisor;
    }
    absolute(&(a / divisor * b))
}

fn sign_of(value: &BigInt) -> BigInt {
    BigInt::from(match value.sign() {
        Sign::Minus => -1,
        Sign::NoSign => 0,
        Sign::Plus => 1,
    })
}

/// `g`, `s` and `t` with `as + bt = g`, choosing among the solutions as
/// `mpz_gcdext` does.
pub fn gcd_extended(a: &BigInt, b: &BigInt) -> (BigInt, BigInt, BigInt) {
    let (mut old_r, mut r) = (absolute(a), absolute(b));
    let (mut old_s, mut s) = (BigInt::from(1), zero());
    let (mut old_t, mut t) = (zero(), BigInt::from(1));
    while r != zero() {
        let quotient = &old_r / &r;
        let next = &old_r - &quotient * &r;
        old_r = std::mem::replace(&mut r, next);
        let next = &old_s - &quotient * &s;
        old_s = std::mem::replace(&mut s, next);
        let next = &old_t - &quotient * &t;
        old_t = std::mem::replace(&mut t, next);
    }
    let g = old_r;
    if a.magnitude() == b.magnitude() {
        return (g, zero(), sign_of(b));
    }
    let twice = &g * 2;
    if *b == zero() || absolute(b) == twice {
        let s = sign_of(a);
        let t = if *b == zero() { zero() } else { (&g - a * &s) / b };
        return (g, s, t);
    }
    if *a == zero() || absolute(a) == twice {
        let t = sign_of(b);
        let s = if *a == zero() { zero() } else { (&g - b * &t) / a };
        return (g, s, t);
    }
    (g, old_s * sign_of(a), old_t * sign_of(b))
}

/// The inverse of `a` modulo `b`, which is not zero.
pub fn invert(a: &BigInt, b: &BigInt) -> Option<BigInt> {
    let modulus = absolute(b);
    if modulus == BigInt::from(1) {
        return Some(zero());
    }
    let (g, s, _) = gcd_extended(&modulo(a, &modulus), &modulus);
    (g == BigInt::from(1)).then(|| modulo(&s, &modulus))
}

/// The Kronecker symbol, which is that of Jacobi and of Legendre where those
/// are defined.
pub fn kronecker(a: &BigInt, b: &BigInt) -> i64 {
    if *b == zero() {
        return i64::from(a.magnitude() == &BigUint::from(1u32));
    }
    let mut result = 1;
    let mut n = b.magnitude().clone();
    if b.sign() == Sign::Minus && a.sign() == Sign::Minus {
        result = -result;
    }
    let low = |value: &BigUint| value.iter_u64_digits().next().unwrap_or(0);
    let twos = n.trailing_zeros().unwrap_or(0);
    if twos > 0 {
        if !a.bit(0) {
            return 0;
        }
        n >>= twos;
        // (a/2) is -1 when a is 3 or 5 modulo 8.
        if twos % 2 == 1 && matches!(low(modulo(a, &BigInt::from(8)).magnitude()), 3 | 5) {
            result = -result;
        }
    }
    let mut a = modulo(a, &BigInt::from(n.clone())).magnitude().clone();
    while a != BigUint::from(0u32) {
        let twos = a.trailing_zeros().unwrap_or(0);
        a >>= twos;
        if twos % 2 == 1 && matches!(low(&n) % 8, 3 | 5) {
            result = -result;
        }
        if low(&a) % 4 == 3 && low(&n) % 4 == 3 {
            result = -result;
        }
        std::mem::swap(&mut a, &mut n);
        a %= &n;
    }
    if n == BigUint::from(1u32) { result } else { 0 }
}

/// 2 for a prime, 1 for a number that is probably one, 0 for a composite one.
/// The first twelve primes as witnesses decide every number below 2^64.
pub fn probable_prime(value: &BigInt, repetitions: i64) -> i64 {
    const SMALL: [u32; 25] =
        [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97];
    let n = value.magnitude();
    let one = BigUint::from(1u32);
    if *n <= one {
        return 0;
    }
    for prime in SMALL {
        if n % prime == BigUint::from(0u32) {
            return if *n == BigUint::from(prime) { 2 } else { 0 };
        }
    }
    let less = n - &one;
    let twos = less.trailing_zeros().unwrap_or(0);
    let odd = &less >> twos;
    let witnesses = usize::try_from(repetitions).unwrap_or(0).clamp(12, SMALL.len());
    for &witness in &SMALL[..witnesses] {
        let mut x = BigUint::from(witness).modpow(&odd, n);
        if x == one || x == less {
            continue;
        }
        let mut passed = false;
        for _ in 1..twos {
            x = &x * &x % n;
            if x == less {
                passed = true;
                break;
            }
        }
        if !passed {
            return 0;
        }
    }
    if n.bits() <= 64 { 2 } else { 1 }
}

/// Whether the number is a square.
pub fn is_square(value: &BigInt) -> bool {
    value.sign() != Sign::Minus && {
        let root = value.sqrt();
        &root * &root == *value
    }
}

/// Whether the number is some whole number to a power above one.
pub fn is_power(value: &BigInt) -> bool {
    if value.magnitude() <= &BigUint::from(1u32) {
        return true;
    }
    let negative = value.sign() == Sign::Minus;
    (2..=value.bits() as u32)
        .filter(|k| !negative || k % 2 == 1)
        .any(|k| value.nth_root(k).pow(k) == *value)
}

/// `n` over `k`; a negative `n` by (-n over k) = (-1)^k (n+k-1 over k).
pub fn binomial(n: &BigInt, k: u64) -> BigInt {
    if n.sign() == Sign::Minus {
        let mirrored = binomial(&(BigInt::from(k) - n - 1), k);
        return if k % 2 == 1 { -mirrored } else { mirrored };
    }
    if BigInt::from(k) > *n {
        return zero();
    }
    let other = n - BigInt::from(k);
    let steps = u64::try_from(&other).map_or(k, |other| other.min(k));
    let mut result = BigInt::from(1);
    for i in 1..=steps {
        result = result * (n - BigInt::from(steps - i)) / BigInt::from(i);
    }
    result
}
