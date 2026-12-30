//! `strnatcmp` and `strnatcasecmp`: "img12" sorts after "img2".
//!
//! Follows ext/standard/strnatcmp.c of php-src, which is
//! Copyright (C) 2000, 2004 by Martin Pool, under the zlib licence.
//! This is an altered version, rewritten in Rust; the licence text is in
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cmp::Ordering;

pub fn register(table: &mut Table) {
    table.add("strnatcmp", |_: &Interp, args: &mut Args| -> Result<Value> {
        Ok(Value::Int(natural_order(&args.str(0), &args.str(1), false) as i64))
    });
    table.add("strnatcasecmp", |_: &Interp, args: &mut Args| -> Result<Value> {
        Ok(Value::Int(natural_order(&args.str(0), &args.str(1), true) as i64))
    });
}

/// The natural order of two strings, also used for natural sorting.
pub fn natural_order(a: &[u8], b: &[u8], fold_case: bool) -> Ordering {
    if a.is_empty() || b.is_empty() {
        return a.len().cmp(&b.len());
    }
    let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
    let (mut i, mut j) = (0, 0);
    let mut leading = true;
    loop {
        let (mut x, mut y) = (at(a, i), at(b, j));
        // Zeros before a number do not count at the start of the string.
        while leading && x == b'0' && at(a, i + 1).is_ascii_digit() {
            i += 1;
            x = at(a, i);
        }
        while leading && y == b'0' && at(b, j + 1).is_ascii_digit() {
            j += 1;
            y = at(b, j);
        }
        leading = false;
        while is_space(x) {
            i += 1;
            x = at(a, i);
        }
        while is_space(y) {
            j += 1;
            y = at(b, j);
        }
        if x.is_ascii_digit() && y.is_ascii_digit() {
            // Numbers starting with 0 are fractions, compared digit by digit.
            let order = if x == b'0' || y == b'0' {
                compare_left(a, b, &mut i, &mut j)
            } else {
                compare_right(a, b, &mut i, &mut j)
            };
            if order != Ordering::Equal {
                return order;
            }
            match (i >= a.len(), j >= b.len()) {
                (true, true) => return Ordering::Equal,
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                (false, false) => (x, y) = (a[i], b[j]),
            }
        }
        if fold_case {
            x = x.to_ascii_uppercase();
            y = y.to_ascii_uppercase();
        }
        if x != y {
            return x.cmp(&y);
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

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 11 | 12 | b'\r')
}

/// Two numbers of equal weight per position: the first difference decides.
fn compare_left(a: &[u8], b: &[u8], i: &mut usize, j: &mut usize) -> Ordering {
    loop {
        let x = a.get(*i).filter(|c| c.is_ascii_digit());
        let y = b.get(*j).filter(|c| c.is_ascii_digit());
        match (x, y) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x != y => return x.cmp(y),
            _ => {}
        }
        *i += 1;
        *j += 1;
    }
}

/// Two whole numbers: the longer run wins, else the first difference.
fn compare_right(a: &[u8], b: &[u8], i: &mut usize, j: &mut usize) -> Ordering {
    let mut bias = Ordering::Equal;
    loop {
        let x = a.get(*i).filter(|c| c.is_ascii_digit());
        let y = b.get(*j).filter(|c| c.is_ascii_digit());
        match (x, y) {
            (None, None) => return bias,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) => bias = bias.then(x.cmp(y)),
        }
        *i += 1;
        *j += 1;
    }
}
