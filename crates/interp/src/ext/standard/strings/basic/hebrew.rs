//! `hebrev`: logical Hebrew text (ISO-8859-8) to visual order.
//!
//! A translation of `PHP_FUNCTION(hebrev)` in ext/standard/string.c of
//! php-src (Copyright The PHP Group and Contributors, Rasmus Lerdorf, Stig
//! Sæther Bakken, Zeev Suraski and others), Modified BSD License (BSD-3-Clause).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("hebrev", hebrev);
}

fn hebrev(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if text.is_empty() {
        return Ok(Value::from(""));
    }
    let visual = reorder(&text);
    Ok(Value::str(wrap_lines(visual, args.int(1))))
}

fn is_hebrew(byte: u8) -> bool {
    (224..=250).contains(&byte)
}

fn is_blank(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

fn is_newline(byte: u8) -> bool {
    byte == b'\n' || byte == b'\r'
}

/// Writes the blocks from the end: Hebrew ones mirrored, the others as they are.
fn reorder(text: &[u8]) -> Vec<u8> {
    let last = text.len() - 1;
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    let mut reversed = Vec::new();
    let mut hebrew = is_hebrew(text[0]);
    let (mut start, mut end) = (0, 0);
    loop {
        if hebrew {
            while end < last && {
                let next = at(end + 1);
                is_hebrew(next) || is_blank(next) || next.is_ascii_punctuation() || next == b'\n'
            } {
                end += 1;
            }
            reversed.extend((start..=end).map(|i| mirrored(at(i))));
        } else {
            while end < last && !is_hebrew(at(end + 1)) && at(end + 1) != b'\n' {
                end += 1;
            }
            // Trailing blanks and punctuation belong to the Hebrew that follows.
            while end > start
                && (is_blank(at(end)) || at(end).is_ascii_punctuation())
                && !matches!(at(end), b'/' | b'-')
            {
                end -= 1;
            }
            reversed.extend((start..=end).rev().map(at));
        }
        hebrew = !hebrew;
        start = end + 1;
        if end >= last {
            break;
        }
    }
    reversed.resize(text.len(), 0);
    reversed.reverse();
    reversed
}

fn mirrored(byte: u8) -> u8 {
    match byte {
        b'(' => b')',
        b')' => b'(',
        b'[' => b']',
        b']' => b'[',
        b'{' => b'}',
        b'}' => b'{',
        b'<' => b'>',
        b'>' => b'<',
        b'\\' => b'/',
        b'/' => b'\\',
        other => other,
    }
}

/// Takes the lines from the end of the reordered text, breaking those longer
/// than `most` characters (0: no limit).
fn wrap_lines(mut text: Vec<u8>, most: i64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut end = text.len() - 1;
    let mut begin = end;
    loop {
        let mut count = 0;
        while (most == 0 || count < most) && begin > 0 {
            count += 1;
            begin -= 1;
            if is_newline(text[begin]) {
                while begin > 0 && is_newline(text[begin - 1]) {
                    begin -= 1;
                    count += 1;
                }
                break;
            }
        }
        // Avoid breaking a word.
        if most >= 0 && count == most {
            let (mut remaining, mut new_begin) = (count, begin);
            while remaining > 0 && !is_blank(text[new_begin]) && !is_newline(text[new_begin]) {
                new_begin += 1;
                remaining -= 1;
            }
            if remaining > 0 {
                begin = new_begin;
            }
        }
        let line_start = begin;
        if is_blank(text[begin]) {
            text[begin] = b'\n';
        }
        while begin <= end && is_newline(text[begin]) {
            begin += 1;
        }
        if begin <= end {
            out.extend_from_slice(&text[begin..=end]);
        }
        let mut i = line_start;
        while i <= end && is_newline(text[i]) {
            out.push(text[i]);
            i += 1;
        }
        if line_start == 0 {
            break;
        }
        begin = line_start - 1;
        end = begin;
    }
    out
}
