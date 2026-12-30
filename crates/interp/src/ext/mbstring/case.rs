//! Upper, lower and title case and case folding.
//!
//! Follows `ext/mbstring/php_unicode.c` of php-src 8.6, The PHP Group and
//! Contributors (Wez Furlong); BSD-3-Clause, see THIRD_PARTY_NOTICES.md.
//! That file is based on ucdata-2.5, Copyright 2001 Computing Research Labs,
//! New Mexico State University.

use super::case_tables as tables;
use super::codec::{decode, BAD};
use super::encoding::{self, Encoding};
use super::settings::encode_text;
use super::{argument_error, encoding_argument};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

/// The `MB_CASE_*` constants.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Upper,
    Lower,
    Title,
    Fold,
    UpperSimple,
    LowerSimple,
    TitleSimple,
    FoldSimple,
}

const MODES: [Mode; 8] = [
    Mode::Upper,
    Mode::Lower,
    Mode::Title,
    Mode::Fold,
    Mode::UpperSimple,
    Mode::LowerSimple,
    Mode::TitleSimple,
    Mode::FoldSimple,
];

fn special<T: Copy>(table: &[(u32, T)], code: u32) -> Option<T> {
    table.binary_search_by_key(&code, |&(c, _)| c).ok().map(|i| table[i].1)
}

fn in_ranges(table: &[(u32, u32)], code: u32) -> bool {
    let after = table.partition_point(|&(first, _)| first <= code);
    after > 0 && code <= table[after - 1].1
}

fn upper_simple(code: u32) -> u32 {
    special(tables::SIMPLE_UPPER, code).unwrap_or_else(|| {
        let mut upper = char::from_u32(code).into_iter().flat_map(char::to_uppercase);
        match (upper.next(), upper.next()) {
            (Some(c), None) => c.into(),
            _ => code,
        }
    })
}

fn lower_simple(code: u32) -> u32 {
    special(tables::SIMPLE_LOWER, code)
        .unwrap_or_else(|| char::from_u32(code).and_then(|c| c.to_lowercase().next()).map_or(code, u32::from))
}

pub fn fold_simple(code: u32) -> u32 {
    special(tables::SIMPLE_FOLD, code).unwrap_or_else(|| lower_simple(code))
}

fn is_cased(code: u32) -> bool {
    in_ranges(tables::CASED, code)
}

/// Between letters of one word, such as an apostrophe or an accent.
fn is_ignorable(code: u32) -> bool {
    in_ranges(tables::IN_WORD, code) && !is_cased(code)
}

/// How far back a sigma looks for a letter.
const LOOK_BACK: usize = 64;

/// A capital sigma ends a word as `ς`.
fn is_final_sigma(text: &[u32], at: usize) -> bool {
    let ignorable = |&&c: &&u32| is_ignorable(c);
    let before = text[at.saturating_sub(LOOK_BACK)..at].iter().rev().find(|c| !ignorable(c));
    let after = text[at + 1..].iter().find(|c| !ignorable(c));
    before.is_some_and(|&c| is_cased(c)) && !after.is_some_and(|&c| is_cased(c))
}

fn push_upper(code: u32, out: &mut Vec<u32>) {
    match char::from_u32(code) {
        Some(c) => out.extend(c.to_uppercase().map(u32::from)),
        None => out.push(code),
    }
}

fn push_lower(text: &[u32], at: usize, out: &mut Vec<u32>) {
    match char::from_u32(text[at]) {
        Some('Σ') if is_final_sigma(text, at) => out.push('ς'.into()),
        Some(c) => out.extend(c.to_lowercase().map(u32::from)),
        None => out.push(text[at]),
    }
}

fn push_title(code: u32, out: &mut Vec<u32>) {
    match special(tables::TITLE, code) {
        Some(title) => out.extend(title.chars().map(u32::from)),
        None => push_upper(code, out),
    }
}

/// ISO-8859-9 is Turkish: there the dotted and the dotless i are two letters.
fn turkish(code: u32, mode: Mode) -> Option<u32> {
    match (mode, char::from_u32(code)?) {
        (Mode::Upper | Mode::UpperSimple, 'i') => Some('İ'.into()),
        (Mode::Lower | Mode::LowerSimple | Mode::Fold | Mode::FoldSimple, 'I') => Some('ı'.into()),
        (Mode::Lower | Mode::LowerSimple | Mode::Fold | Mode::FoldSimple, 'İ') => Some('i'.into()),
        _ => None,
    }
}

fn convert_in(text: &[u32], mode: Mode, encoding: &Encoding) -> Vec<u32> {
    if encoding.name != encoding::ISO_8859_9.name {
        return convert(text, mode);
    }
    // Title case upper-cases the first letter of a word and lower-cases the
    // others.
    let mut in_word = false;
    let mut out = Vec::with_capacity(text.len());
    for &code in text {
        let used = match mode {
            Mode::Title | Mode::TitleSimple if in_word => Mode::Lower,
            Mode::Title | Mode::TitleSimple => Mode::Upper,
            other => other,
        };
        match turkish(code, used) {
            Some(changed) => out.push(changed),
            None => out.extend(convert(&[code], used)),
        }
        if !is_ignorable(code) {
            in_word = is_cased(code);
        }
    }
    out
}

pub fn convert(text: &[u32], mode: Mode) -> Vec<u32> {
    let mut out = Vec::with_capacity(text.len());
    let mut in_word = false;
    for (at, &code) in text.iter().enumerate() {
        if code == BAD {
            out.push(code);
            in_word = false;
            continue;
        }
        match mode {
            Mode::Upper => push_upper(code, &mut out),
            Mode::Lower => push_lower(text, at, &mut out),
            Mode::Title if in_word => push_lower(text, at, &mut out),
            Mode::Title => push_title(code, &mut out),
            Mode::Fold => match special(tables::FOLD, code) {
                Some(folded) => out.extend(folded.chars().map(u32::from)),
                None => out.extend(char::from_u32(code).into_iter().flat_map(char::to_lowercase).map(u32::from)),
            },
            Mode::UpperSimple => out.push(upper_simple(code)),
            Mode::LowerSimple => out.push(lower_simple(code)),
            Mode::TitleSimple if in_word => out.push(lower_simple(code)),
            Mode::TitleSimple => out.push(special(tables::SIMPLE_TITLE, code).unwrap_or_else(|| upper_simple(code))),
            Mode::FoldSimple => out.push(fold_simple(code)),
        }
        if !is_ignorable(code) {
            in_word = is_cased(code);
        }
    }
    out
}

pub fn register(table: &mut Table) {
    table.add("mb_strtoupper", mb_strtoupper);
    table.add("mb_strtolower", mb_strtolower);
    table.add("mb_convert_case", mb_convert_case);
    table.add("mb_ucfirst", mb_ucfirst);
    table.add("mb_lcfirst", mb_lcfirst);
}

fn converted(interp: &Interp, encoding: &Encoding, bytes: &[u8], mode: Mode) -> Value {
    // Plain ASCII is the common case and needs no tables.
    if encoding.kind == encoding::UTF_8.kind && bytes.is_ascii() {
        match mode {
            Mode::Upper | Mode::UpperSimple => return Value::str(bytes.to_ascii_uppercase()),
            Mode::Lower | Mode::LowerSimple => return Value::str(bytes.to_ascii_lowercase()),
            _ => {}
        }
    }
    let text = convert_in(&decode(encoding, bytes), mode, encoding);
    Value::str(encode_text(interp, encoding, &text))
}

fn mb_strtoupper(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    Ok(converted(interp, encoding, &args.str(0), Mode::Upper))
}

fn mb_strtolower(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    Ok(converted(interp, encoding, &args.str(0), Mode::Lower))
}

fn mb_convert_case(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 2)?;
    let Some(&mode) = usize::try_from(args.int(1)).ok().and_then(|m| MODES.get(m)) else {
        return Err(argument_error(interp, args, 1, "must be one of the MB_CASE_* constants"));
    };
    Ok(converted(interp, encoding, &args.str(0), mode))
}

/// The first character in another case, the rest as it is.
fn first_converted(interp: &Interp, args: &Args, mode: Mode) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    let mut text = decode(encoding, &args.str(0));
    let Some(&first) = text.first() else {
        return Ok(Value::str(""));
    };
    let changed = convert(&[first], mode);
    if changed == [first] {
        return Ok(Value::String(args.str(0)));
    }
    text.splice(..1, changed);
    Ok(Value::str(encode_text(interp, encoding, &text)))
}

fn mb_ucfirst(interp: &Interp, args: &mut Args) -> Result<Value> {
    first_converted(interp, args, Mode::Title)
}

fn mb_lcfirst(interp: &Interp, args: &mut Args) -> Result<Value> {
    first_converted(interp, args, Mode::Lower)
}
