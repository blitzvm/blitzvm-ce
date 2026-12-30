//! `similar_text`, `levenshtein`, `soundex` and `metaphone`.
//!
//! Close translation of PHP 8.6's `ext/standard/string.c` (similar_text), `levenshtein.c`, `soundex.c` and `metaphone.c`. Source: php-src; authors:
//! The PHP Group and Contributors, Hartmut Holzgraefe, Bjørn Borud, Thies C. Arntzen; licence: Modified BSD
//! (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.
//! Metaphone itself is based on CPAN's Text-Metaphone by Michael G. Schwern.

mod metaphone;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("similar_text", similar_text);
    table.add("levenshtein", levenshtein);
    table.add("soundex", soundex);
    table.add("metaphone", metaphone_function);
}

fn similar_text(_: &Interp, args: &mut Args) -> Result<Value> {
    let (first, second) = (args.str(0), args.str(1));
    let total = first.len() + second.len();
    let similar = common_characters(&first, &second);
    if args.len() >= 3 {
        let percent = if total == 0 { 0.0 } else { similar as f64 * 200.0 / total as f64 };
        args.cell(2).replace(Value::Float(percent));
    }
    Ok(Value::Int(similar as i64))
}

/// The length of the longest common substring, plus the same for what is left
/// of it and right of it.
fn common_characters(first: &[u8], second: &[u8]) -> usize {
    let (mut max, mut count, mut at1, mut at2) = (0, 0, 0, 0);
    for p in 0..first.len() {
        for q in 0..second.len() {
            let length = first[p..].iter().zip(&second[q..]).take_while(|(a, b)| a == b).count();
            if length > max {
                (max, count, at1, at2) = (length, count + 1, p, q);
            }
        }
    }
    if max == 0 {
        return 0;
    }
    let mut sum = max;
    // PHP looks left only when a longer match replaced an earlier one.
    if at1 > 0 && at2 > 0 && count > 1 {
        sum += common_characters(&first[..at1], &second[..at2]);
    }
    if at1 + max < first.len() && at2 + max < second.len() {
        sum += common_characters(&first[at1 + max..], &second[at2 + max..]);
    }
    sum
}

fn levenshtein(_: &Interp, args: &mut Args) -> Result<Value> {
    let (first, second) = (args.str(0), args.str(1));
    let insertion = args.int_or(2, 1);
    let replacement = args.int_or(3, 1);
    let deletion = args.int_or(4, 1);
    Ok(Value::Int(distance(&first, &second, insertion, replacement, deletion)))
}

/// The cheapest way to turn `first` into `second`, one row at a time.
fn distance(first: &[u8], second: &[u8], insertion: i64, replacement: i64, deletion: i64) -> i64 {
    let mut previous: Vec<i64> = (0..=second.len()).map(|i| (i as i64).wrapping_mul(insertion)).collect();
    let mut current = vec![0; second.len() + 1];
    if first.is_empty() {
        return previous[second.len()];
    }
    if second.is_empty() {
        return (first.len() as i64).wrapping_mul(deletion);
    }
    for &a in first {
        current[0] = previous[0].wrapping_add(deletion);
        for (i, &b) in second.iter().enumerate() {
            let replace = previous[i].wrapping_add(if a == b { 0 } else { replacement });
            let delete = previous[i + 1].wrapping_add(deletion);
            let insert = current[i].wrapping_add(insertion);
            current[i + 1] = replace.min(delete).min(insert);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[second.len()]
}

/// The digit of each letter; 0 for the letters that have none.
const SOUNDEX_CODES: &[u8; 26] = b"01230120022455012623010202";

fn soundex(_: &Interp, args: &mut Args) -> Result<Value> {
    let mut key = Vec::new();
    let mut last = 0;
    for letter in args.str(0).iter().map(u8::to_ascii_uppercase).filter(u8::is_ascii_uppercase) {
        let code = SOUNDEX_CODES[usize::from(letter - b'A')];
        if key.is_empty() {
            key.push(letter);
            last = code;
        } else if code != last {
            // Vowels are not written, but separate equal consonant codes.
            if code != b'0' {
                key.push(code);
            }
            last = code;
        }
        if key.len() == 4 {
            break;
        }
    }
    key.resize(4, b'0');
    Ok(Value::str(key))
}

fn metaphone_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Ok(max_phonemes) = usize::try_from(args.int(1)) else {
        return Err(interp.value_error("metaphone(): Argument #2 ($max_phonemes) must be greater than or equal to 0"));
    };
    Ok(Value::str(metaphone::metaphone(&args.str(0), max_phonemes)))
}
