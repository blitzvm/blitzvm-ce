// From libmagic's softmagic.c and print.c:
//
// Copyright (c) Ian F. Darwin 1986-1995.
// Software written by Ian F. Darwin and others;
// maintained 1995-present by Christos Zoulas and others.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice immediately at the beginning of the file, without modification,
//    this list of conditions, and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
// ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE FOR
// ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
// DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
// OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
// HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
// LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
// OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
// SUCH DAMAGE.

// From libmagic's funcs.c:
//
// Copyright (c) Christos Zoulas 2003.
// All Rights Reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice immediately at the beginning of the file, without modification,
//    this list of conditions, and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
// ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE FOR
// ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
// DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
// OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
// HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
// LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
// OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
// SUCH DAMAGE.

//! Writing what a matched rule says: the one conversion a description may
//! hold, and the values it takes.
//!
//! Follows `mprint` of libmagic's `softmagic.c`, `file_printable` and
//! `file_getbuffer` of `funcs.c` and `print.c` (BSD-2-Clause; see
//! THIRD_PARTY_NOTICES.md).

use super::parse::Order;
use std::borrow::Cow;

const RAW: i64 = 256;

pub enum Argument<'a> {
    /// The value, its size in bytes and whether it is unsigned.
    Integer(u64, u8, bool),
    Float(f64),
    String(&'a [u8]),
    None,
}

/// `${x?executable:not}`: what is looked at has no permissions, so the second.
pub fn expand(description: &[u8]) -> Cow<'_, [u8]> {
    let Some(start) = description.windows(4).position(|w| w == b"${x?") else {
        return description.into();
    };
    let rest = &description[start + 4..];
    let (Some(colon), Some(close)) = (rest.iter().position(|&b| b == b':'), rest.iter().position(|&b| b == b'}')) else {
        return description.into();
    };
    if close < colon {
        return description.into();
    }
    [&description[..start], &rest[colon + 1..close], &rest[close + 1..]].concat().into()
}

/// What does not print, in octal (`file_printable`), in the 511 bytes that
/// `mprint` has room for.
pub fn printable(value: &[u8], flags: i64) -> Vec<u8> {
    const ROOM: usize = 511;
    let mut text = Vec::new();
    for &byte in value {
        if text.len() >= ROOM {
            break;
        }
        if flags & RAW != 0 || (0x20..0x7f).contains(&byte) {
            text.push(byte);
        } else if text.len() + 3 >= ROOM {
            break;
        } else {
            text.extend(format!("\\{byte:03o}").bytes());
        }
    }
    text
}

/// The whole answer as it is given out: control characters and what is not
/// UTF-8 in octal (`file_getbuffer`).
pub fn answer(text: &[u8], flags: i64) -> Vec<u8> {
    if flags & RAW != 0 {
        return text.to_vec();
    }
    let mut out = Vec::new();
    for chunk in text.utf8_chunks() {
        for c in chunk.valid().chars() {
            if c.is_control() {
                out.extend(format!("\\{:03o}", u32::from(c)).bytes());
            } else {
                out.extend(c.to_string().bytes());
            }
        }
        for byte in chunk.invalid() {
            out.extend(format!("\\{byte:03o}").bytes());
        }
    }
    out
}

struct Conversion {
    left: bool,
    zero: bool,
    plus: bool,
    alternate: bool,
    width: usize,
    precision: Option<usize>,
    letter: u8,
}

/// The conversion starting after a `%`, and how long it is.
fn conversion(text: &[u8]) -> Option<(Conversion, usize)> {
    let mut at = 0;
    let mut found =
        Conversion { left: false, zero: false, plus: false, alternate: false, width: 0, precision: None, letter: 0 };
    while let Some(&flag) = text.get(at).filter(|b| b"-0+ #".contains(b)) {
        found.left |= flag == b'-';
        found.zero |= flag == b'0';
        found.plus |= flag == b'+';
        found.alternate |= flag == b'#';
        at += 1;
    }
    let number = |at: &mut usize| {
        let mut value: usize = 0;
        while let Some(digit) = text.get(*at).filter(|b| b.is_ascii_digit()) {
            value = (value * 10 + usize::from(digit - b'0')).min(1024);
            *at += 1;
        }
        value
    };
    found.width = number(&mut at);
    if text.get(at) == Some(&b'.') {
        at += 1;
        found.precision = Some(number(&mut at));
    }
    while text.get(at).is_some_and(|b| b"hljzq".contains(b)) {
        at += 1;
    }
    found.letter = *text.get(at)?;
    b"diouxXcseEfFgG".contains(&found.letter).then_some((found, at + 1))
}

/// `printf` of a description with one argument.
pub fn format(description: &[u8], argument: Argument) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < description.len() {
        let byte = description[at];
        at += 1;
        if byte != b'%' {
            out.push(byte);
        } else if description.get(at) == Some(&b'%') {
            out.push(b'%');
            at += 1;
        } else if let Some((found, length)) = conversion(&description[at..]) {
            out.extend(convert(&found, &argument));
            at += length;
        } else {
            out.push(b'%');
        }
    }
    out
}

fn convert(found: &Conversion, argument: &Argument) -> Vec<u8> {
    let mut sign = "";
    let mut body: Vec<u8> = match *argument {
        Argument::None => Vec::new(),
        Argument::String(value) => value[..value.len().min(found.precision.unwrap_or(usize::MAX))].to_vec(),
        Argument::Float(value) => {
            let precision = found.precision.unwrap_or(6);
            let text = match found.letter {
                b'f' | b'F' => format!("{value:.precision$}"),
                b'e' | b'E' => format!("{value:.precision$e}"),
                _ => shortest(value, precision),
            };
            text.into_bytes()
        }
        Argument::Integer(value, size, unsigned) => {
            let signed = if size == 8 { value as i64 } else { i64::from(value as u32 as i32) };
            let bits = if size == 8 { value } else { u64::from(value as u32) };
            let text = match found.letter {
                b'c' => return pad(found, "", vec![value as u8]),
                // A conversion to a string of a number writes it out first.
                b's' if unsigned => value.to_string(),
                b's' => (value as i64).to_string(),
                b'd' | b'i' => {
                    if signed < 0 {
                        sign = "-";
                    } else if found.plus {
                        sign = "+";
                    }
                    signed.unsigned_abs().to_string()
                }
                b'u' => bits.to_string(),
                b'o' => format!("{bits:o}"),
                b'x' => format!("{bits:x}"),
                b'X' => format!("{bits:X}"),
                _ => shortest(value as f64, 6),
            };
            let mut text = text.into_bytes();
            if let Some(precision) = found.precision.filter(|_| found.letter != b's') {
                while text.len() < precision {
                    text.insert(0, b'0');
                }
            }
            if found.alternate && bits != 0 {
                match found.letter {
                    b'x' => sign = "0x",
                    b'X' => sign = "0X",
                    b'o' => sign = "0",
                    _ => {}
                }
            }
            text
        }
        };
    if found.letter == b's'
        && let Some(precision) = found.precision
    {
        body.truncate(precision);
    }
    pad(found, sign, body)
}

fn pad(found: &Conversion, sign: &str, body: Vec<u8>) -> Vec<u8> {
    let missing = found.width.saturating_sub(sign.len() + body.len());
    let mut out = Vec::new();
    let zeros = found.zero && !found.left && found.letter != b's';
    if !found.left && !zeros {
        out.resize(missing, b' ');
    }
    out.extend(sign.bytes());
    if zeros {
        out.extend(std::iter::repeat_n(b'0', missing));
    }
    out.extend(body);
    if found.left {
        out.extend(std::iter::repeat_n(b' ', missing));
    }
    out
}

/// `%g`.
fn shortest(value: f64, precision: usize) -> String {
    let precision = precision.max(1);
    if value == 0.0 || !value.is_finite() {
        return value.to_string().to_ascii_lowercase();
    }
    let places = precision - 1;
    let written = format!("{value:.places$e}");
    let (digits, exponent) = written.split_once('e').unwrap_or((&written, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trim = |text: &str| match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text.to_string(),
    };
    if exponent < -4 || exponent >= precision as i32 {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(digits), exponent.abs())
    } else {
        let places = (precision as i32 - 1 - exponent).max(0) as usize;
        trim(&format!("{value:.places$}"))
    }
}

/// The day, month and year that are `days` after the first of January 1970.
fn civil(days: i64) -> (i64, usize, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = (if shifted < 10 { shifted + 3 } else { shifted - 9 }) as usize;
    (day, month - 1, year + era * 400 + i64::from(month <= 2))
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

/// Seconds since 1970 as `asctime` writes them, in UTC.
pub fn date(seconds: i64) -> String {
    // The last second of the year 9999.
    if seconds > 253_402_300_799 || seconds < -62_135_596_800 {
        return "*Invalid datetime*".to_string();
    }
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (day, month, year) = civil(days);
    let weekday = DAYS[days.rem_euclid(7) as usize];
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{weekday} {} {day:2} {hour:02}:{minute:02}:{second:02} {year}", MONTHS[month])
}

/// A date of MS-DOS (`file_fmtdate`).
pub fn dos_date(value: u64) -> String {
    let (day, month, year) = (value & 0x1f, (value >> 5) & 0xf, 1980 + ((value >> 9) & 0x7f));
    if day == 0 || !(1..=12).contains(&month) {
        return "*Invalid date*".to_string();
    }
    format!("{} {day:02} {year}", MONTHS[month as usize - 1])
}

/// A time of MS-DOS (`file_fmttime`).
pub fn dos_time(value: u64) -> String {
    format!("{:02}:{:02}:{:02}", (value >> 11) & 0x1f, (value >> 5) & 0x3f, (value & 0x1f) * 2)
}

/// A GUID, its first three parts in the order given.
pub fn guid(bytes: &[u8], order: Order) -> String {
    let mut parts = [0u8; 16];
    parts.copy_from_slice(&bytes[..16]);
    if order == Order::Little {
        parts[..4].reverse();
        parts[4..6].reverse();
        parts[6..8].reverse();
    }
    let mut text = String::new();
    for (at, byte) in parts.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02X}"));
    }
    text
}
