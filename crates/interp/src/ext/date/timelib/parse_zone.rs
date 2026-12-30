//! The zone part of a date text: an offset, an abbreviation or a name.
//
// A close port of `parse_date.re` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

use super::scan::Cursor;
use super::zone::TzInfo;
use super::*;

/// Hours, `H:MM`, `HHMM`, `HHMMSS` and `HH:MM:SS`, in seconds.
fn correction(cursor: &mut Cursor) -> Option<i64> {
    let text = cursor.take_while(|c| c.is_ascii_digit() || c == b':');
    // The number that starts at `from`.
    let number = |from: usize| {
        let digits = text.get(from..).unwrap_or_default().iter().take_while(|c| c.is_ascii_digit());
        digits.fold(0i64, |n, &c| n.saturating_mul(10).saturating_add(i64::from(c - b'0')))
    };
    let colon = |at: usize| text.get(at) == Some(&b':');
    Some(match text.len() {
        1 | 2 => number(0) * 3600,
        3 | 4 if colon(1) => number(0) * 3600 + number(2) * 60,
        3 | 4 if colon(2) => number(0) * 3600 + number(3) * 60,
        3 | 4 => number(0) / 100 * 3600 + number(0) % 100 * 60,
        5 if colon(2) => number(0) * 3600 + number(3) * 60,
        6 => number(0) / 10_000 * 3600 + number(0) / 100 % 100 * 60 + number(0) % 100,
        8 if colon(2) && colon(5) => number(0) * 3600 + number(3) * 60 + number(6),
        _ => return None,
    })
}

/// Reads a zone into `time` and returns its offset; false if there is no such
/// zone. `time.z` is left to the caller.
pub fn parse_zone(cursor: &mut Cursor, time: &mut Time) -> (i64, bool) {
    let mut parentheses = 0;
    while matches!(cursor.peek(), b' ' | b'\t' | b'(') {
        parentheses += i64::from(cursor.peek() == b'(');
        cursor.advance();
    }
    if cursor.rest().starts_with(b"GMT") && matches!(cursor.peek_at(3), b'+' | b'-') {
        cursor.at += 3;
    }
    let offset;
    let found;
    time.is_localtime = true;
    if matches!(cursor.peek(), b'+' | b'-') {
        let sign = if cursor.peek() == b'-' { -1 } else { 1 };
        cursor.advance();
        time.zone_type = ZONETYPE_OFFSET;
        time.dst = 0;
        let seconds = correction(cursor);
        found = seconds.is_some();
        offset = sign * seconds.unwrap_or(0);
    } else {
        let word = cursor.take_while(|c| c.is_ascii_alphanumeric() || b"/_-+".contains(&c));
        let entry = if word.len() < 6 { abbr::search(word, -1, 0) } else { None };
        let mut known = entry.is_some();
        offset = entry.map_or(0, |e| e.offset - e.dst * 3600);
        if let Some(entry) = entry {
            time.zone_type = ZONETYPE_ABBR;
            time.dst = entry.dst;
            time.tz_abbr = String::from_utf8_lossy(word).to_ascii_uppercase();
        }
        if (!known || word == b"UTC")
            && let Some(tz) = TzInfo::find(&String::from_utf8_lossy(word))
        {
            time.tz = Some(tz);
            time.zone_type = ZONETYPE_ID;
            known = true;
        }
        found = known;
    }
    while parentheses > 0 && cursor.peek() == b')' {
        cursor.advance();
        parentheses -= 1;
    }
    (offset, found)
}
