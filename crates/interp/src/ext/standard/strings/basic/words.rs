//! `ucwords`, `str_word_count`, `count_chars`.
//!
//! Follows `ext/standard/string.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::super::common::char_mask;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};

pub fn register(table: &mut Table) {
    table.add("ucwords", ucwords);
    table.add("str_word_count", str_word_count);
    table.add("count_chars", count_chars);
}

fn ucwords(interp: &Interp, args: &mut Args) -> Result<Value> {
    let delimiters = if args.len() > 1 { args.str(1).to_vec() } else { b" \t\r\n\x0c\x0b".to_vec() };
    let mask = char_mask(interp, "ucwords", &delimiters)?;
    let mut text = args.str(0).to_vec();
    let mut at_start = true;
    for byte in &mut text {
        let is_delimiter = mask[*byte as usize];
        if at_start {
            byte.make_ascii_uppercase();
        }
        at_start = is_delimiter;
    }
    Ok(Value::str(text))
}

/// A word is a run of letters, apostrophes, hyphens and the extra characters.
/// The string may not start with `'` or `-` nor end with `-`.
fn str_word_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let format = args.int(1);
    if !(0..=2).contains(&format) {
        return Err(interp.value_error("str_word_count(): Argument #2 ($format) must be a valid format value"));
    }
    let extra = match args.non_null(2) {
        Some(_) => char_mask(interp, "str_word_count", &args.str(2))?,
        None => [false; 256],
    };
    let mut start = 0;
    let mut end = text.len();
    if let Some(&first) = text.first()
        && (first == b'\'' || first == b'-')
        && !extra[first as usize]
    {
        start = 1;
    }
    if text.last() == Some(&b'-') && !extra[usize::from(b'-')] {
        end -= 1;
    }
    let in_word = |b: u8| b.is_ascii_alphabetic() || extra[b as usize] || b == b'\'' || b == b'-';

    let mut words = Array::new();
    let mut count = 0;
    let mut position = start;
    while position < end {
        let word_start = position;
        while position < end && in_word(text[position]) {
            position += 1;
        }
        if position > word_start {
            let word = Value::str(&text[word_start..position]);
            count += 1;
            match format {
                1 => _ = words.push(word),
                2 => words.set(Key::Int(word_start as i64), word),
                _ => {}
            }
        }
        position += 1;
    }
    Ok(if format == 0 { Value::Int(count) } else { Value::array(words) })
}

fn count_chars(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.int(1);
    if !(0..=4).contains(&mode) {
        return Err(interp.value_error("count_chars(): Argument #2 ($mode) must be between 0 and 4 (inclusive)"));
    }
    let mut counts = [0i64; 256];
    for &byte in args.str(0).iter() {
        counts[byte as usize] += 1;
    }
    // Modes 3 and 4 give the bytes that do and do not occur, as a string.
    if mode >= 3 {
        let bytes = (0..=255u8).filter(|&b| (counts[b as usize] > 0) == (mode == 3));
        return Ok(Value::str(bytes.collect::<Vec<_>>()));
    }
    let mut result = Array::new();
    for (byte, &count) in counts.iter().enumerate() {
        if mode == 0 || (mode == 1) == (count > 0) {
            result.set(Key::Int(byte as i64), Value::Int(count));
        }
    }
    Ok(Value::array(result))
}
