//! `version_compare`.
//!
//! Close translation of PHP 8.6's `ext/standard/versioning.c`. Source: php-src; authors:
//! The PHP Group and Contributors, Stig Sæther Bakken; licence: Modified BSD
//! (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("version_compare", version_compare);
}

fn version_compare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (first, second) = (args.str(0), args.str(1));
    let order = compare(until_nul(&first), until_nul(&second));
    let Some(operator) = args.non_null(2) else {
        return Ok(Value::Int(order));
    };
    let holds = match interp.to_string(&operator)?.as_slice() {
        b"<" | b"lt" => order == -1,
        b"<=" | b"le" => order != 1,
        b">" | b"gt" => order == 1,
        b">=" | b"ge" => order != -1,
        b"==" | b"=" | b"eq" => order == 0,
        b"!=" | b"<>" | b"ne" => order != 0,
        _ => {
            return Err(interp.value_error("version_compare(): Argument #3 ($operator) must be a valid comparison operator"));
        }
    };
    Ok(Value::Bool(holds))
}

fn until_nul(text: &[u8]) -> &[u8] {
    text.split(|&b| b == 0).next().unwrap_or_default()
}

/// Puts a dot between the parts: `-`, `_`, `+` and other punctuation become
/// dots, and so does the border between digits and non-digits.
fn canonicalize(version: &[u8]) -> Vec<u8> {
    let Some((&first, rest)) = version.split_first() else {
        return Vec::new();
    };
    let is_digit = |b: u8| b.is_ascii_digit();
    let is_other = |b: u8| !b.is_ascii_digit() && b != b'.';
    let mut out = vec![first];
    let mut previous = first;
    for &c in rest {
        let dot_needed = out.last() != Some(&b'.');
        let border = (is_other(previous) && is_digit(c)) || (is_digit(previous) && is_other(c));
        if matches!(c, b'-' | b'_' | b'+') {
            if dot_needed {
                out.push(b'.');
            }
        } else if border {
            if dot_needed {
                out.push(b'.');
            }
            out.push(c);
        } else if !c.is_ascii_alphanumeric() {
            if dot_needed {
                out.push(b'.');
            }
        } else {
            out.push(c);
        }
        previous = c;
    }
    if out.last() == Some(&b'.') {
        out.pop();
    }
    out
}

/// dev < alpha = a < beta = b < RC = rc < a number (`#`) < pl = p; any other
/// word is below all of them.
fn special_order(part: &[u8]) -> i32 {
    const FORMS: [(&[u8], i32); 10] = [
        (b"dev", 0),
        (b"alpha", 1),
        (b"a", 1),
        (b"beta", 2),
        (b"b", 2),
        (b"RC", 3),
        (b"rc", 3),
        (b"#", 4),
        (b"pl", 5),
        (b"p", 5),
    ];
    FORMS.iter().find(|(name, _)| part.starts_with(name)).map_or(-1, |&(_, order)| order)
}

fn starts_with_digit(part: &[u8]) -> bool {
    part.first().is_some_and(u8::is_ascii_digit)
}

/// The leading digits of a part without leading zeros. Digits of any length
/// compare as numbers: the longer is the larger.
fn number(part: &[u8]) -> (usize, &[u8]) {
    let start = part.iter().take_while(|&&b| b == b'0').count();
    let length = part[start..].iter().take_while(|b| b.is_ascii_digit()).count();
    (length, &part[start..start + length])
}

/// -1, 0 or 1.
fn compare(first: &[u8], second: &[u8]) -> i64 {
    if first.is_empty() || second.is_empty() {
        return i64::from(!first.is_empty()) - i64::from(!second.is_empty());
    }
    let prepare = |v: &[u8]| if v.starts_with(b"#") { v.to_vec() } else { canonicalize(v) };
    let (first, second) = (prepare(first), prepare(second));
    let (mut rest1, mut rest2) = (first.as_slice(), second.as_slice());
    let (mut more1, mut more2) = (true, true);
    while !rest1.is_empty() && !rest2.is_empty() && more1 && more2 {
        let dot1 = rest1.iter().position(|&b| b == b'.');
        let dot2 = rest2.iter().position(|&b| b == b'.');
        (more1, more2) = (dot1.is_some(), dot2.is_some());
        let part1 = &rest1[..dot1.unwrap_or(rest1.len())];
        let part2 = &rest2[..dot2.unwrap_or(rest2.len())];
        let order = match (starts_with_digit(part1), starts_with_digit(part2)) {
            (true, true) => number(part1).cmp(&number(part2)) as i64,
            (false, false) => special_order(part1).cmp(&special_order(part2)) as i64,
            (true, false) => special_order(b"#N#").cmp(&special_order(part2)) as i64,
            (false, true) => special_order(part1).cmp(&special_order(b"#N#")) as i64,
        };
        if order != 0 {
            return order;
        }
        if let Some(dot) = dot1 {
            rest1 = &rest1[dot + 1..];
        }
        if let Some(dot) = dot2 {
            rest2 = &rest2[dot + 1..];
        }
    }
    // All shared parts are equal: the longer version decides by its next part.
    if more1 {
        if starts_with_digit(rest1) { 1 } else { compare(rest1, b"#N#") }
    } else if more2 {
        if starts_with_digit(rest2) { -1 } else { compare(b"#N#", rest2) }
    } else {
        0
    }
}
