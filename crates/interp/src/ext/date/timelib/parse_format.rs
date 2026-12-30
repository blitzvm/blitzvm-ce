//! `DateTime::createFromFormat`: the text read by the letters of a format.
//
// A close port of `parse_date.re` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

use super::calendar::{date_from_isodate, valid_date, valid_time};
use super::parse_date::unset_time;
use super::parse_zone::parse_zone;
use super::scan::{Cursor, Messages, Unit};
use super::tm::{normalize, update_from_sse};
use super::*;

const SEPARATORS: &[u8] = b";:/.,-()";

fn reset_all(time: &mut Time) {
    (time.y, time.m, time.d) = (1970, 1, 1);
    (time.h, time.i, time.s, time.us) = (0, 0, 0, 0);
    time.tz = None;
}

fn reset_unset(time: &mut Time) {
    let fields = [
        (&mut time.y, 1970),
        (&mut time.m, 1),
        (&mut time.d, 1),
        (&mut time.h, 0),
        (&mut time.i, 0),
        (&mut time.s, 0),
        (&mut time.us, 0),
    ];
    for (field, value) in fields {
        if *field == UNSET {
            *field = value;
        }
    }
}

struct Parser<'a> {
    time: Time,
    messages: Messages,
    text: Cursor<'a>,
    /// Where the current letter started to read.
    begin: usize,
    iso_year: i64,
    iso_week: i64,
    iso_day: i64,
    allow_extra: bool,
}

impl Parser<'_> {
    fn error_at(&mut self, at: usize, text: &'static str) {
        let character = self.text.text.get(at).copied().unwrap_or(0);
        self.messages.error(at, character, text);
    }

    fn error(&mut self, text: &'static str) {
        self.error_at(self.begin, text);
    }

    fn warning_at(&mut self, at: usize, text: &'static str) {
        let character = self.text.text.get(at).copied().unwrap_or(0);
        self.messages.warning(at, character, text);
    }

    fn check_number(&mut self) {
        if !self.text.peek().is_ascii_digit() && self.text.peek() != 0 {
            self.error("Unexpected data found.");
        }
    }

    fn check_signed_number(&mut self) {
        if !b"+-0123456789\0".contains(&self.text.peek()) {
            self.error("Unexpected data found.");
        }
    }

    fn number(&mut self, max: usize, missing: &'static str) -> Option<(i64, usize)> {
        let (value, length) = self.text.number_with_length(max);
        if value == UNSET {
            self.error(missing);
            return None;
        }
        Some((value, length))
    }

    /// Reads what one format letter stands for.
    fn letter(&mut self, letter: u8, next: Option<u8>) -> usize {
        match letter {
            b'D' | b'l' => match self.text.unit() {
                None => self.error("A textual day could not be found"),
                Some(unit) => {
                    self.time.have_relative = true;
                    self.time.relative.have_weekday_relative = true;
                    self.time.relative.weekday = match unit {
                        Unit::Weekday(day) | Unit::Day(day) | Unit::Microsecond(day) => day,
                        _ => 1,
                    };
                    self.time.relative.weekday_behavior = 1;
                }
            },
            b'j' | b'd' => {
                self.check_number();
                if let Some((value, _)) = self.number(2, "A two digit day could not be found") {
                    self.time.d = value;
                    self.time.have_date = true;
                } else {
                    self.time.d = UNSET;
                }
            }
            b'S' => self.text.skip_day_suffix(),
            b'z' => {
                self.check_number();
                if self.time.y == UNSET {
                    self.error("A 'day of year' can only come after a year has been found");
                }
                if let Some((value, _)) = self.number(3, "A three digit day-of-year could not be found")
                    && self.time.y != UNSET
                {
                    self.time.have_date = true;
                    self.time.m = 1;
                    self.time.d = value + 1;
                    normalize(&mut self.time);
                }
            }
            b'n' | b'm' => {
                self.check_number();
                match self.number(2, "A two digit month could not be found") {
                    Some((value, _)) => {
                        self.time.m = value;
                        self.time.have_date = true;
                    }
                    None => self.time.m = UNSET,
                }
            }
            b'M' | b'F' => match self.text.month_word() {
                0 => self.error("A textual month could not be found"),
                month => {
                    self.time.have_date = true;
                    self.time.m = month;
                }
            },
            b'y' => {
                self.check_number();
                match self.number(2, "A two digit year could not be found") {
                    Some((value, length)) => {
                        self.time.have_date = true;
                        self.time.y = match value {
                            0..70 if length < 4 => value + 2000,
                            70..100 if length < 4 => value + 1900,
                            _ => value,
                        };
                    }
                    None => self.time.y = UNSET,
                }
            }
            b'Y' => {
                self.check_number();
                match self.number(4, "A four digit year could not be found") {
                    Some((value, _)) => {
                        self.time.y = value;
                        self.time.have_date = true;
                    }
                    None => self.time.y = UNSET,
                }
            }
            b'x' | b'X' => {
                self.check_signed_number();
                match self.text.signed_number(19) {
                    Ok(value) => self.time.y = value,
                    Err(text) => {
                        self.error(text);
                        self.time.y = 0;
                    }
                }
                self.time.have_date = true;
            }
            b'g' | b'h' => {
                self.check_number();
                match self.number(2, "A two digit hour could not be found") {
                    None => self.time.h = UNSET,
                    Some((value, _)) => {
                        self.time.h = value;
                        if value > 12 {
                            self.error("Hour cannot be higher than 12");
                        } else {
                            self.time.have_time = 1;
                        }
                    }
                }
            }
            b'G' | b'H' => {
                self.check_number();
                match self.number(2, "A two digit hour could not be found") {
                    Some((value, _)) => {
                        self.time.h = value;
                        self.time.have_time = 1;
                    }
                    None => self.time.h = UNSET,
                }
            }
            b'a' | b'A' => {
                if self.time.h == UNSET {
                    self.error("Meridian can only come after an hour has been found");
                }
                match self.text.meridian_checked(self.time.h) {
                    None => self.error("A meridian could not be found"),
                    Some(shift) => {
                        self.time.have_time = 1;
                        if self.time.h != UNSET {
                            self.time.h += shift;
                        }
                    }
                }
            }
            b'i' | b's' => {
                self.check_number();
                let (value, length) = self.text.number_with_length(2);
                if value == UNSET || length != 2 {
                    self.error(if letter == b'i' {
                        "A two digit minute could not be found"
                    } else {
                        "A two digit second could not be found"
                    });
                } else {
                    self.time.have_time = 1;
                    let field = if letter == b'i' { &mut self.time.i } else { &mut self.time.s };
                    *field = value;
                }
            }
            b'u' | b'v' => {
                self.check_number();
                let digits = if letter == b'u' { 6 } else { 3 };
                let start = self.text.at;
                let value = self.text.number(digits);
                let read = self.text.at - start;
                if value == UNSET || read < 1 {
                    self.error(if letter == b'u' {
                        "A six digit microsecond could not be found"
                    } else {
                        "A three digit millisecond could not be found"
                    });
                } else {
                    let scale = 10f64.powi(digits as i32 - read as i32);
                    self.time.us = (value as f64 * scale) as i64 * if letter == b'u' { 1 } else { 1000 };
                }
            }
            b' ' => self.text.eat_spaces(),
            b'U' => {
                self.check_signed_number();
                let seconds = self.text.signed_number(24).unwrap_or_else(|text| {
                    self.error(text);
                    0
                });
                self.time.have_zone = 1;
                self.time.sse = seconds;
                self.time.is_localtime = true;
                self.time.zone_type = ZONETYPE_OFFSET;
                self.time.z = 0;
                self.time.dst = 0;
                update_from_sse(&mut self.time);
            }
            b'#' => {
                if SEPARATORS.contains(&self.text.peek()) {
                    self.text.advance();
                } else {
                    self.error("The separation symbol ([;:/.,-]) could not be found");
                }
            }
            b';' | b':' | b'/' | b'.' | b',' | b'-' | b'(' | b')' => {
                if self.text.peek() == letter {
                    self.text.advance();
                } else {
                    self.error("The separation symbol could not be found");
                }
            }
            b'!' => reset_all(&mut self.time),
            b'|' => reset_unset(&mut self.time),
            b'?' => self.text.advance(),
            b'\\' => match next {
                None => self.error("Escaped character expected"),
                Some(wanted) => {
                    if self.text.peek() == wanted {
                        self.text.advance();
                    } else {
                        self.error("The escaped character could not be found");
                    }
                    return 2;
                }
            },
            b'*' => {
                self.text.advance();
                while self.text.peek() != 0 && !b" \t.,:;/-0123456789".contains(&self.text.peek()) {
                    self.text.advance();
                }
            }
            b'+' => self.allow_extra = true,
            b'e' | b'P' | b'p' | b'T' | b'O' => {
                let (offset, found) = parse_zone(&mut self.text, &mut self.time);
                self.time.z = offset;
                if found {
                    self.time.have_zone = 1;
                } else {
                    self.error("The timezone could not be found in the database");
                }
            }
            _ => {
                if self.text.peek() != letter {
                    self.error("The format separator does not match");
                }
                self.text.advance();
            }
        }
        1
    }

    fn finish(&mut self) {
        let t = &mut self.time;
        if t.h != UNSET || t.i != UNSET || t.s != UNSET || t.us != UNSET {
            for field in [&mut t.h, &mut t.i, &mut t.s, &mut t.us] {
                if *field == UNSET {
                    *field = 0;
                }
            }
        }
        let at = self.text.at;
        let iso = [self.iso_year, self.iso_week, self.iso_day].iter().any(|&v| v != UNSET);
        if t.y != UNSET && iso {
            self.error_at(at, "Mixing of ISO dates with natural dates is not allowed");
        }
        if self.iso_year != UNSET {
            let week = if self.iso_week == UNSET { 1 } else { self.iso_week };
            let day = if self.iso_day == UNSET { 1 } else { self.iso_day };
            (self.time.y, self.time.m, self.time.d) = date_from_isodate(self.iso_year, week, day);
        } else if self.iso_week != UNSET || self.iso_day != UNSET {
            self.warning_at(at, "The parsed date was invalid");
        }
        let t = &self.time;
        let bad_time = t.h != UNSET && t.i != UNSET && t.s != UNSET && !valid_time(t.h, t.i, t.s);
        let bad_date = t.y != UNSET && t.m != UNSET && t.d != UNSET && !valid_date(t.y, t.m, t.d);
        if bad_time {
            self.warning_at(at, "The parsed time was invalid");
        }
        if bad_date {
            self.warning_at(at, "The parsed date was invalid");
        }
    }
}

pub fn parse_from_format(format: &[u8], text: &[u8]) -> (Time, Messages) {
    let mut parser = Parser {
        time: unset_time(),
        messages: Messages::default(),
        text: Cursor::new(text),
        begin: 0,
        iso_year: UNSET,
        iso_week: UNSET,
        iso_day: UNSET,
        allow_extra: false,
    };
    let mut at = 0;
    while at < format.len() && parser.text.at < text.len() {
        parser.begin = parser.text.at;
        at += parser.letter(format[at], format.get(at + 1).copied());
    }
    if parser.text.at < text.len() {
        let here = parser.text.at;
        if parser.allow_extra {
            parser.warning_at(here, "Trailing data");
        } else {
            parser.error_at(here, "Trailing data");
        }
    }
    while at < format.len() {
        match format[at] {
            b'!' => reset_all(&mut parser.time),
            b'|' => reset_unset(&mut parser.time),
            b'+' => {}
            _ => {
                let here = parser.text.at;
                parser.error_at(here, "Not enough data available to satisfy format");
                break;
            }
        }
        at += 1;
    }
    parser.finish();
    (parser.time, parser.messages)
}

/// Takes from `now` what `parsed` does not say. `override_time` keeps the
/// time of day of `now` for a date without one.
pub fn fill_holes(parsed: &mut Time, now: &Time, override_time: bool) {
    if !override_time && parsed.have_date && parsed.have_time == 0 {
        (parsed.h, parsed.i, parsed.s, parsed.us) = (0, 0, 0, 0);
    }
    let given = [parsed.y, parsed.m, parsed.d, parsed.h, parsed.i, parsed.s].iter().any(|&v| v != UNSET);
    let or = |value: i64, other: i64| if value != UNSET { value } else if other != UNSET { other } else { 0 };
    if parsed.us == UNSET {
        parsed.us = if given { 0 } else { or(UNSET, now.us) };
    }
    parsed.y = or(parsed.y, now.y);
    parsed.m = or(parsed.m, now.m);
    parsed.d = or(parsed.d, now.d);
    parsed.h = or(parsed.h, now.h);
    parsed.i = or(parsed.i, now.i);
    parsed.s = or(parsed.s, now.s);
    if parsed.tz.is_none() {
        parsed.tz = now.tz.clone();
        parsed.z = or(parsed.z, now.z);
        parsed.dst = or(parsed.dst, now.dst);
        if parsed.tz_abbr.is_empty() {
            parsed.tz_abbr = now.tz_abbr.clone();
        }
    }
    if parsed.zone_type == 0 && now.zone_type != 0 {
        parsed.zone_type = now.zone_type;
        parsed.is_localtime = true;
    }
}
