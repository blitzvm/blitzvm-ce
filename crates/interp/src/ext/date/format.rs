//! The format letters of `date()` and `DateTime::format`, and `strftime`.
//
// A close port of date_format() in `ext/date/php_date.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Derick Rethans.

use super::timelib::calendar::{day_of_week, day_of_year, days_in_month, is_leap, iso_day_of_week, iso_week};
use super::timelib::{Time, ZONETYPE_ABBR, ZONETYPE_ID, ZONETYPE_OFFSET};
use std::io::Write;

pub const DAY_NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

pub fn day_name(t: &Time) -> &'static str {
    DAY_NAMES[day_of_week(t.y, t.m, t.d) as usize]
}

pub fn month_name(t: &Time) -> &'static str {
    MONTH_NAMES.get((t.m - 1) as usize).copied().unwrap_or("Unknown")
}

/// What the zone of a time does at its moment.
pub struct Offset {
    pub seconds: i64,
    pub is_dst: bool,
    pub abbr: String,
}

/// `+hh:mm`, with the seconds if there are any, as zone names are written.
pub fn offset_name(seconds: i64) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let s = seconds.unsigned_abs();
    match s % 60 {
        0 => format!("{sign}{:02}:{:02}", s / 3600, s % 3600 / 60),
        rest => format!("{sign}{:02}:{:02}:{rest:02}", s / 3600, s % 3600 / 60),
    }
}

pub fn offset_of(t: &Time) -> Offset {
    match t.zone_type {
        ZONETYPE_ABBR => Offset { seconds: t.z + t.dst * 3600, is_dst: t.dst != 0, abbr: t.tz_abbr.clone() },
        ZONETYPE_OFFSET => {
            let sign = if t.z < 0 { '-' } else { '+' };
            let abbr = format!("GMT{sign}{:02}{:02}", (t.z / 3600).abs(), (t.z % 3600 / 60).abs());
            Offset { seconds: t.z, is_dst: false, abbr }
        }
        ZONETYPE_ID => match &t.tz {
            Some(tz) => {
                let info = tz.offset_info(t.sse);
                Offset { seconds: info.offset, is_dst: info.is_dst, abbr: info.abbr }
            }
            None => Offset { seconds: 0, is_dst: false, abbr: String::new() },
        },
        _ => Offset { seconds: 0, is_dst: false, abbr: String::new() },
    }
}

fn suffix(day: i64) -> &'static str {
    match (day, day % 10) {
        (10..=19, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

fn hour12(hour: i64) -> i64 {
    if hour % 12 == 0 { 12 } else { hour % 12 }
}

/// Swatch time: thousandths of a day at UTC+1.
pub fn swatch(sse: i64) -> i64 {
    let mut value = (3600 + sse % 86_400) % 86_400 * 10;
    if value < 0 {
        value += 864_000;
    }
    value / 864 % 1000
}

fn year(y: i64, sign: &str) -> String {
    format!("{sign}{:04}", y.unsigned_abs())
}

/// `local` is false for `gmdate`, which shows the fields as GMT.
pub fn format(format: &[u8], t: &Time, local: bool) -> Vec<u8> {
    let offset = local.then(|| offset_of(t));
    let seconds = offset.as_ref().map_or(0, |o| o.seconds);
    let sign = if seconds < 0 { '-' } else { '+' };
    let (hours, minutes) = ((seconds / 3600).abs(), (seconds % 3600 / 60).abs());
    let mut out = Vec::new();
    let mut index = 0;
    while index < format.len() {
        let letter = format[index];
        // Writing to a vector cannot fail.
        let _ = match letter {
            b'd' => write!(out, "{:02}", t.d),
            b'D' => write!(out, "{}", &day_name(t)[..3]),
            b'j' => write!(out, "{}", t.d),
            b'l' => write!(out, "{}", day_name(t)),
            b'S' => write!(out, "{}", suffix(t.d)),
            b'w' => write!(out, "{}", day_of_week(t.y, t.m, t.d)),
            b'N' => write!(out, "{}", iso_day_of_week(t.y, t.m, t.d)),
            b'z' => write!(out, "{}", day_of_year(t.y, t.m, t.d)),
            b'W' => write!(out, "{:02}", iso_week(t.y, t.m, t.d).0),
            b'o' => write!(out, "{}", iso_week(t.y, t.m, t.d).1),
            b'F' => write!(out, "{}", month_name(t)),
            b'm' => write!(out, "{:02}", t.m),
            b'M' => write!(out, "{:.3}", month_name(t)),
            b'n' => write!(out, "{}", t.m),
            b't' => write!(out, "{}", days_in_month(t.y, t.m)),
            b'L' => write!(out, "{}", i64::from(is_leap(t.y))),
            b'y' => write!(out, "{:02}", t.y % 100),
            b'Y' => write!(out, "{}", year(t.y, if t.y < 0 { "-" } else { "" })),
            // Expanded years: X always has a sign, x past 9999 or below 0.
            b'x' => write!(out, "{}", year(t.y, if t.y < 0 { "-" } else if t.y >= 10_000 { "+" } else { "" })),
            b'X' => write!(out, "{}", year(t.y, if t.y < 0 { "-" } else { "+" })),
            b'a' => write!(out, "{}", if t.h >= 12 { "pm" } else { "am" }),
            b'A' => write!(out, "{}", if t.h >= 12 { "PM" } else { "AM" }),
            b'B' => write!(out, "{:03}", swatch(t.sse)),
            b'g' => write!(out, "{}", hour12(t.h)),
            b'G' => write!(out, "{}", t.h),
            b'h' => write!(out, "{:02}", hour12(t.h)),
            b'H' => write!(out, "{:02}", t.h),
            b'i' => write!(out, "{:02}", t.i),
            b's' => write!(out, "{:02}", t.s),
            b'u' => write!(out, "{:06}", t.us),
            b'v' => write!(out, "{:03}", t.us / 1000),
            b'I' => write!(out, "{}", i64::from(offset.as_ref().is_some_and(|o| o.is_dst))),
            b'p' if offset.as_ref().is_none_or(|o| matches!(o.abbr.as_str(), "UTC" | "Z" | "GMT+0000")) => {
                write!(out, "Z")
            }
            b'p' | b'P' => write!(out, "{sign}{hours:02}:{minutes:02}"),
            b'O' => write!(out, "{sign}{hours:02}{minutes:02}"),
            b'T' => write!(out, "{}", offset.as_ref().map_or("GMT", |o| &o.abbr)),
            b'e' => match (&offset, t.zone_type) {
                (None, _) => write!(out, "UTC"),
                (Some(_), ZONETYPE_ID) => write!(out, "{}", t.tz_name()),
                (Some(o), ZONETYPE_ABBR) => write!(out, "{}", o.abbr),
                (Some(o), _) => write!(out, "{}", offset_name(o.seconds)),
            },
            b'Z' => write!(out, "{seconds}"),
            b'c' => write!(
                out,
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{hours:02}:{minutes:02}",
                t.y, t.m, t.d, t.h, t.i, t.s
            ),
            b'r' => write!(
                out,
                "{:>3}, {:02} {:>3} {:04} {:02}:{:02}:{:02} {sign}{hours:02}{minutes:02}",
                &day_name(t)[..3],
                t.d,
                &month_name(t)[..3],
                t.y,
                t.h,
                t.i,
                t.s
            ),
            b'U' => write!(out, "{}", t.sse),
            // A backslash keeps the next character as it is.
            b'\\' => {
                index += 1;
                out.write_all(&[format.get(index).copied().unwrap_or(0)])
            }
            other => out.write_all(&[other]),
        };
        index += 1;
    }
    out
}

/// What one conversion of `strftime` writes, and whether it is a number.
fn conversion(letter: u8, t: &Time, offset: Option<&Offset>) -> Option<(Vec<u8>, bool)> {
    let weekday = day_of_week(t.y, t.m, t.d);
    let yday = day_of_year(t.y, t.m, t.d);
    let (week, week_year) = iso_week(t.y, t.m, t.d);
    let seconds = offset.map_or(0, |o| o.seconds);
    let composite = match letter {
        b'c' => "%a %b %e %H:%M:%S %Y",
        b'D' | b'x' => "%m/%d/%y",
        b'F' => "%Y-%m-%d",
        b'r' => "%I:%M:%S %p",
        b'R' => "%H:%M",
        b'T' | b'X' => "%H:%M:%S",
        _ => "",
    };
    if !composite.is_empty() {
        let text = composite.bytes().filter(|&b| b != b'%').flat_map(|b| {
            conversion(b, t, offset).map_or_else(|| vec![b], |(text, _)| text)
        });
        return Some((text.collect(), false));
    }
    let number = |text: String| Some((text.into_bytes(), true));
    let word = |text: &str| Some((text.as_bytes().to_vec(), false));
    match letter {
        b'a' => word(&day_name(t)[..3]),
        b'A' => word(day_name(t)),
        b'b' | b'h' => word(&month_name(t)[..3]),
        b'B' => word(month_name(t)),
        b'C' => number(format!("{:02}", t.y / 100)),
        b'd' => number(format!("{:02}", t.d)),
        b'e' => number(format!("{:2}", t.d)),
        b'g' => number(format!("{:02}", week_year % 100)),
        b'G' => number(format!("{week_year}")),
        b'H' => number(format!("{:02}", t.h)),
        b'I' => number(format!("{:02}", hour12(t.h))),
        b'j' => number(format!("{:03}", yday + 1)),
        b'k' => number(format!("{:2}", t.h)),
        b'l' => number(format!("{:2}", hour12(t.h))),
        b'm' => number(format!("{:02}", t.m)),
        b'M' => number(format!("{:02}", t.i)),
        b'n' => word("\n"),
        b'p' => word(if t.h >= 12 { "PM" } else { "AM" }),
        b'P' => word(if t.h >= 12 { "pm" } else { "am" }),
        // C reads the fields as UTC, less the hour of daylight saving.
        b's' => {
            let saving = if offset.is_some_and(|o| o.is_dst) { 3600 } else { 0 };
            number(format!("{}", t.sse.wrapping_add(seconds - saving)))
        }
        b'S' => number(format!("{:02}", t.s)),
        b't' => word("\t"),
        b'u' => number(format!("{}", iso_day_of_week(t.y, t.m, t.d))),
        b'U' => number(format!("{:02}", (yday + 7 - weekday) / 7)),
        b'V' => number(format!("{week:02}")),
        b'w' => number(format!("{weekday}")),
        b'W' => number(format!("{:02}", (yday + 7 - (weekday + 6) % 7) / 7)),
        b'y' => number(format!("{:02}", t.y.rem_euclid(100))),
        b'Y' => number(format!("{}", t.y)),
        b'z' => {
            let sign = if seconds < 0 { '-' } else { '+' };
            word(&format!("{sign}{:02}{:02}", (seconds / 3600).abs(), (seconds % 3600 / 60).abs()))
        }
        b'Z' => word(offset.map_or("GMT", |o| &o.abbr)),
        b'%' => word("%"),
        _ => None,
    }
}

/// `strftime` of the C library in the C locale, with its flags and widths.
pub fn strftime(format: &[u8], t: &Time, local: bool) -> Vec<u8> {
    let offset = local.then(|| offset_of(t));
    let mut out = Vec::new();
    let mut at = 0;
    while at < format.len() {
        if format[at] != b'%' {
            out.push(format[at]);
            at += 1;
            continue;
        }
        let start = at;
        at += 1;
        let mut flag = 0;
        while at < format.len() && b"_-0^#".contains(&format[at]) {
            flag = format[at];
            at += 1;
        }
        let mut width = 0;
        while at < format.len() && format[at].is_ascii_digit() {
            width = (width * 10 + usize::from(format[at] - b'0')).min(1024);
            at += 1;
        }
        // The alternative forms are the plain ones here, where C has them.
        let mut modifier = 0;
        if at < format.len() && matches!(format[at], b'E' | b'O') {
            modifier = format[at];
            at += 1;
        }
        let found = format.get(at).and_then(|&letter| {
            let allowed = match modifier {
                b'E' => !b"aAbBdDeFgGhHIjklmMSUVwW".contains(&letter),
                b'O' => !b"aAcDFxXY".contains(&letter),
                _ => true,
            };
            conversion(letter, t, offset.as_ref()).filter(|_| allowed)
        });
        at = (at + 1).min(format.len());
        let Some((mut text, numeric)) = found else {
            out.extend_from_slice(&format[start..at]);
            continue;
        };
        match flag {
            // %P is small letters whatever the flag.
            _ if format.get(at - 1) == Some(&b'P') => {}
            b'^' => text.make_ascii_uppercase(),
            // "Change case": capitals for names, small letters for AM and zones.
            b'#' if matches!(format.get(at - 1), Some(b'p' | b'Z')) => text.make_ascii_lowercase(),
            b'#' if matches!(format.get(at - 1), Some(b'a' | b'A' | b'b' | b'B' | b'h')) => text.make_ascii_uppercase(),
            _ => {}
        }
        if numeric && (matches!(flag, b'-' | b'_' | b'0') || width > 0) {
            let natural = text.len();
            let spaced = matches!(format.get(at - 1), Some(b'e' | b'k' | b'l'));
            let padded_with = if spaced { b' ' } else { b'0' };
            let digits = text.iter().position(|&b| b != b' ' && b != b'0').unwrap_or(natural - 1);
            text.drain(..digits.min(natural - 1));
            let (pad, width) = match flag {
                b'-' => (b' ', width),
                b'_' => (b' ', width.max(natural)),
                b'0' => (b'0', width.max(natural)),
                _ => (padded_with, width.max(natural)),
            };
            out.extend(std::iter::repeat_n(pad, width.saturating_sub(text.len())));
        } else {
            let pad = if flag == b'0' { b'0' } else { b' ' };
            out.extend(std::iter::repeat_n(pad, width.saturating_sub(text.len())));
        }
        out.extend(text);
    }
    out
}
