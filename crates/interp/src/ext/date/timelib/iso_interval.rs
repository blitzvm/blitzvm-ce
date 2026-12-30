//! ISO 8601 durations, repeated intervals and their ends.
//
// A close port of `parse_iso_intervals.re` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

use super::scan::{Cursor, Grammar, Messages};
use super::*;

const DEFINITIONS: &[(&str, &str)] = &[
    ("number", r"[0-9]+"),
    ("hour24lz", r"[01][0-9]|2[0-4]"),
    ("minutelz", r"[0-5][0-9]"),
    ("monthlz", r"0[1-9]|1[0-2]"),
    ("monthlzz", r"0[0-9]|1[0-2]"),
    ("daylz", r"0[1-9]|[1-2][0-9]|3[01]"),
    ("daylzz", r"0[0-9]|[1-2][0-9]|3[01]"),
    ("year4", r"[0-9]{4}"),
];

const RULES: &[&str] = &[
    // 0: recurrences
    r"R{number}",
    // 1: a date and time
    r"{year4}{monthlz}{daylz}T{hour24lz}{minutelz}{minutelz}Z|{year4}-{monthlz}-{daylz}T{hour24lz}:{minutelz}:{minutelz}Z",
    // 2: a period
    r"P(?:{number}Y)?(?:{number}M)?(?:{number}W)?(?:{number}D)?(?:T(?:{number}H)?(?:{number}M)?(?:{number}S)?)?",
    // 3: a period written as a date
    r"P{year4}-{monthlzz}-{daylzz}T{hour24lz}:{minutelz}:{minutelz}",
    r"[ .,\t/]|\x00|\n",
    r"(?s-u:.)",
];

pub fn grammar() -> Grammar {
    Grammar::new(DEFINITIONS, RULES)
}

#[derive(Default)]
pub struct IsoInterval {
    pub begin: Option<Time>,
    pub end: Option<Time>,
    pub period: Option<RelTime>,
    pub recurrences: i64,
}

fn unsigned(cursor: &mut Cursor, max: usize) -> i64 {
    let value = cursor.number(max);
    if value == UNSET { 0 } else { value }
}

pub fn parse(grammar: &Grammar, text: &[u8]) -> (IsoInterval, Messages) {
    let mut result = IsoInterval::default();
    let mut messages = Messages::default();
    let text = text.trim_ascii();
    if text.is_empty() {
        messages.error(0, 0, "Empty string");
        return (result, messages);
    }
    let mut input = text.to_vec();
    input.resize(text.len() + 4, 0);
    let mut cache = grammar.cache();
    let mut period = RelTime { days: UNSET, ..RelTime::default() };
    let mut have_period = false;
    let mut have_date = false;
    let mut position = 0;
    while position < text.len() {
        let Some((rule, size)) = grammar.longest(&mut cache, &input[position..]) else {
            break;
        };
        let mut c = Cursor::new(&input[position..position + size]);
        match rule {
            0 => {
                c.advance();
                result.recurrences = unsigned(&mut c, 9);
            }
            1 => {
                let mut time = Time { zone_type: ZONETYPE_OFFSET, ..Time::default() };
                time.y = c.number(4);
                time.m = c.number(2);
                time.d = c.number(2);
                time.h = c.number(2);
                time.i = c.number(2);
                time.s = c.number(2);
                if have_date || have_period {
                    result.end = Some(time);
                } else {
                    result.begin = Some(time);
                }
                have_date = true;
            }
            2 => {
                let mut in_time = false;
                c.advance();
                loop {
                    if c.peek() == b'T' {
                        in_time = true;
                        c.advance();
                    }
                    if c.peek() == 0 {
                        messages.error(position, input[position], "Missing expected time part");
                        break;
                    }
                    let number = unsigned(&mut c, 12);
                    match c.peek() {
                        b'Y' => period.y = number,
                        b'W' => period.d += number * 7,
                        b'D' => period.d += number,
                        b'H' => period.h = number,
                        b'S' => period.s = number,
                        b'M' if in_time => period.i = number,
                        b'M' => period.m = number,
                        _ => messages.error(position, input[position], "Undefined period specifier"),
                    }
                    c.advance();
                    if messages.error_count > 0 || c.peek() == 0 {
                        break;
                    }
                }
                have_period = true;
            }
            3 => {
                period.y = unsigned(&mut c, 4);
                for field in [&mut period.m, &mut period.d, &mut period.h, &mut period.i, &mut period.s] {
                    c.advance();
                    *field = unsigned(&mut c, 2);
                }
                have_period = true;
            }
            4 => {}
            _ => messages.error(position, input[position], "Unexpected character"),
        }
        position += size.max(1);
    }
    if have_period {
        result.period = Some(period);
    }
    (result, messages)
}
