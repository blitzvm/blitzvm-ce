//! "Natural order" comparison, where `img2` comes before `img10`.
//!
//! Ported from php-src `ext/standard/strnatcmp.c` (PHP 8.6), which is Martin
//! Pool's strnatcmp as modified for PHP by Andrei Zmievski.
//! Copyright (C) 2000 by Martin Pool. Licence: zlib-style, see
//! THIRD_PARTY_NOTICES.md. This is an altered version (translated to Rust).

use std::cmp::Ordering;

pub fn compare_natural(a: &[u8], b: &[u8], fold_case: bool) -> Ordering {
    if a.is_empty() || b.is_empty() {
        return a.len().cmp(&b.len());
    }
    // Past the end reads as NUL, as in the C string.
    let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
    let is_space = |c: u8| matches!(c, b' ' | 0x09..=0x0d);
    let (mut i, mut j) = (0, 0);
    // Leading zeros do not count.
    while a[i] == b'0' && i + 1 < a.len() && a[i + 1].is_ascii_digit() {
        i += 1;
    }
    while b[j] == b'0' && j + 1 < b.len() && b[j + 1].is_ascii_digit() {
        j += 1;
    }
    loop {
        while is_space(at(a, i)) {
            i += 1;
        }
        while is_space(at(b, j)) {
            j += 1;
        }
        let (mut ca, mut cb) = (at(a, i), at(b, j));
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            // A run starting with 0 is read like decimals after a point.
            let result = if ca == b'0' || cb == b'0' {
                compare_left(a, &mut i, b, &mut j)
            } else {
                compare_right(a, &mut i, b, &mut j)
            };
            if result != Ordering::Equal {
                return result;
            }
            match (i >= a.len(), j >= b.len()) {
                (true, true) => return Ordering::Equal,
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                (false, false) => (ca, cb) = (a[i], b[j]),
            }
        }
        if fold_case {
            (ca, cb) = (ca.to_ascii_uppercase(), cb.to_ascii_uppercase());
        }
        if ca != cb {
            return ca.cmp(&cb);
        }
        i += 1;
        j += 1;
        match (i >= a.len(), j >= b.len()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (false, false) => {}
        }
    }
}

fn digit_at(s: &[u8], i: usize) -> Option<u8> {
    s.get(i).copied().filter(u8::is_ascii_digit)
}

/// Right-aligned numbers: the longer run of digits is greater, otherwise the
/// first difference decides.
fn compare_right(a: &[u8], i: &mut usize, b: &[u8], j: &mut usize) -> Ordering {
    let mut bias = Ordering::Equal;
    loop {
        match (digit_at(a, *i), digit_at(b, *j)) {
            (None, None) => return bias,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => bias = bias.then(x.cmp(&y)),
        }
        *i += 1;
        *j += 1;
    }
}

/// Left-aligned numbers: the first different digit decides.
fn compare_left(a: &[u8], i: &mut usize, b: &[u8], j: &mut usize) -> Ordering {
    loop {
        match (digit_at(a, *i), digit_at(b, *j)) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x != y => return x.cmp(&y),
            _ => {}
        }
        *i += 1;
        *j += 1;
    }
}
