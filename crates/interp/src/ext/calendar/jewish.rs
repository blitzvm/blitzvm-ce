//! The Jewish calendar, to and from the number of a day in the Julian period,
//! and numbers written with Hebrew letters in ISO-8859-8.
//!
//! Ported from php-src `ext/calendar` (PHP 8.6): `jewish.c` by Scott E. Lee and
//! `heb_number_to_chars` of `calendar.c` (BSD-3-Clause, The PHP Group).
//!
//! Copyright 1993-1995, Scott E. Lee, all rights reserved.
//! Permission granted to use, copy, modify, distribute and sell so long as
//! the above copyright and this permission statement are retained in all
//! copies.  THERE IS NO WARRANTY - USE AT YOUR OWN RISK.

use super::days::Date;

const HALAKIM_PER_HOUR: i64 = 1080;
const HALAKIM_PER_DAY: i64 = 25920;
const HALAKIM_PER_LUNAR_CYCLE: i64 = 29 * HALAKIM_PER_DAY + 13753;
const HALAKIM_PER_METONIC_CYCLE: i64 = HALAKIM_PER_LUNAR_CYCLE * (12 * 19 + 7);
const OFFSET: i64 = 347997;
/// 12/13/887605.
const LAST: i64 = 324542846;
const NEW_MOON_OF_CREATION: i64 = 31524;

const MONTHS_PER_YEAR: [i64; 19] = [12, 12, 13, 12, 12, 13, 12, 13, 12, 12, 13, 12, 12, 13, 12, 12, 13, 12, 13];
const YEAR_OFFSET: [i64; 19] = [0, 12, 24, 37, 49, 61, 74, 86, 99, 111, 123, 136, 148, 160, 173, 185, 197, 210, 222];

pub const MONTHS_LEAP: [&str; 14] = [
    "", "Tishri", "Heshvan", "Kislev", "Tevet", "Shevat", "Adar I", "Adar II", "Nisan", "Iyyar", "Sivan",
    "Tammuz", "Av", "Elul",
];
const MONTHS: [&str; 14] = [
    "", "Tishri", "Heshvan", "Kislev", "Tevet", "Shevat", "", "Adar", "Nisan", "Iyyar", "Sivan", "Tammuz", "Av",
    "Elul",
];
const HEBREW_MONTHS_LEAP: [&[u8]; 14] = [
    b"",
    b"\xFA\xF9\xF8\xE9",
    b"\xE7\xF9\xE5\xEF",
    b"\xEB\xF1\xEC\xE5",
    b"\xE8\xE1\xFA",
    b"\xF9\xE1\xE8",
    b"\xE0\xE3\xF8 \xE0'",
    b"\xE0\xE3\xF8 \xE1'",
    b"\xF0\xE9\xF1\xEF",
    b"\xE0\xE9\xE9\xF8",
    b"\xF1\xE9\xE5\xEF",
    b"\xFA\xEE\xE5\xE6",
    b"\xE0\xE1",
    b"\xE0\xEC\xE5\xEC",
];

fn is_leap(year: i64) -> bool {
    MONTHS_PER_YEAR[((year - 1) % 19) as usize] == 13
}

/// The English name of a month of `year`, empty outside the calendar.
pub fn month_name(year: i64, month: i64) -> &'static str {
    if year <= 0 {
        return "";
    }
    let names = if is_leap(year) { &MONTHS_LEAP } else { &MONTHS };
    names[month as usize]
}

pub fn hebrew_month_name(year: i64, month: i64) -> &'static [u8] {
    match month {
        6 if !is_leap(year) => b"",
        7 if !is_leap(year) => b"\xE0\xE3\xF8",
        _ => HEBREW_MONTHS_LEAP[month as usize],
    }
}

/// The moment of a new moon.
#[derive(Clone, Copy)]
struct Molad {
    day: i64,
    halakim: i64,
}

impl Molad {
    fn advance(&mut self, halakim: i64) {
        self.halakim += halakim;
        self.day += self.halakim / HALAKIM_PER_DAY;
        self.halakim %= HALAKIM_PER_DAY;
    }

    fn of_cycle(cycle: i64) -> Molad {
        let mut molad = Molad { day: 0, halakim: 0 };
        molad.advance(NEW_MOON_OF_CREATION + cycle * HALAKIM_PER_METONIC_CYCLE);
        molad
    }

    /// The first day of the year that starts with this new moon.
    fn first_of_tishri(self, year_of_cycle: i64) -> i64 {
        let mut first = self.day;
        let mut weekday = first % 7;
        let leap = matches!(year_of_cycle, 2 | 5 | 7 | 10 | 13 | 16 | 18);
        let after_leap = matches!(year_of_cycle, 3 | 6 | 8 | 11 | 14 | 17 | 0);
        let (monday, tuesday) = (1, 2);
        if self.halakim >= 18 * HALAKIM_PER_HOUR
            || !leap && weekday == tuesday && self.halakim >= 9 * HALAKIM_PER_HOUR + 204
            || after_leap && weekday == monday && self.halakim >= 15 * HALAKIM_PER_HOUR + 589
        {
            first += 1;
            weekday = (weekday + 1) % 7;
        }
        // Not on a Sunday, Wednesday or Friday.
        if matches!(weekday, 0 | 3 | 5) {
            first += 1;
        }
        i64::from(first as i32)
    }
}

/// The new moon of Tishri closest to a day: cycle, year in it and moment.
fn closest_tishri(day: i64) -> (i64, i64, Molad) {
    let mut cycle = (day + 310) / 6940;
    let mut molad = Molad::of_cycle(cycle);
    while molad.day < day - 6940 + 310 {
        cycle += 1;
        molad.advance(HALAKIM_PER_METONIC_CYCLE);
    }
    let mut year = 0;
    while year < 18 && molad.day <= day - 74 {
        molad.advance(HALAKIM_PER_LUNAR_CYCLE * MONTHS_PER_YEAR[year]);
        year += 1;
    }
    (cycle, year as i64, molad)
}

/// The new moon that starts `year`, its place in the cycle and its first day.
fn start_of_year(year: i64) -> (i64, Molad, i64) {
    let year_of_cycle = (year - 1) % 19;
    let mut molad = Molad::of_cycle((year - 1) / 19);
    molad.advance(HALAKIM_PER_LUNAR_CYCLE * YEAR_OFFSET[year_of_cycle as usize]);
    (year_of_cycle, molad, molad.first_of_tishri(year_of_cycle))
}

/// The first day of the year after the one of `molad`.
fn next_year(year_of_cycle: i64, mut molad: Molad) -> i64 {
    molad.advance(HALAKIM_PER_LUNAR_CYCLE * MONTHS_PER_YEAR[year_of_cycle as usize]);
    molad.first_of_tishri((year_of_cycle + 1) % 19)
}

pub fn jewish(number: i64) -> Date {
    if number <= OFFSET || number > LAST {
        return Date::default();
    }
    let input = number - OFFSET;
    let (cycle, year_of_cycle, mut molad) = closest_tishri(input);
    let mut first = molad.first_of_tishri(year_of_cycle);
    let year;
    let following;
    if input >= first {
        year = cycle * 19 + year_of_cycle + 1;
        if input < first + 30 {
            return Date { year, month: 1, day: input - first + 1 };
        }
        if input < first + 59 {
            return Date { year, month: 2, day: input - first - 29 };
        }
        following = next_year(year_of_cycle, molad);
    } else {
        year = cycle * 19 + year_of_cycle;
        let date = |month, day| Date { year, month, day };
        if input >= first - 177 {
            // One of the last six months.
            return match first - input {
                ..30 => date(13, input - first + 30),
                30..60 => date(12, input - first + 60),
                60..89 => date(11, input - first + 89),
                89..119 => date(10, input - first + 119),
                119..148 => date(9, input - first + 148),
                _ => date(8, input - first + 178),
            };
        }
        let mut month = 7;
        let mut day = input - first + 207;
        if day > 0 {
            return date(month, day);
        }
        if is_leap(year) {
            month -= 1;
            day += 30;
            if day > 0 {
                return date(month, day);
            }
            month -= 1;
            day += 30;
        } else {
            month -= 2;
            day += 30;
        }
        if day > 0 {
            return date(month, day);
        }
        month -= 1;
        day += 29;
        if day > 0 {
            return date(month, day);
        }
        // The length of this year is needed.
        following = first;
        let (_, year_of_cycle, found) = closest_tishri(molad.day - 365);
        molad = found;
        first = molad.first_of_tishri(year_of_cycle);
    }
    let length = following - first;
    let heshvan = if length == 355 || length == 385 { 30 } else { 29 };
    let day = input - first - 29;
    if day <= heshvan {
        Date { year, month: 2, day }
    } else {
        Date { year, month: 3, day: day - heshvan }
    }
}

pub fn from_jewish(year: i64, month: i64, day: i64) -> i64 {
    if year <= 0 || year >= i64::from(i32::MAX) - 1 || !(1..=30).contains(&day) {
        return 0;
    }
    let number = match month {
        1 => start_of_year(year).2 + day - 1,
        2 => start_of_year(year).2 + day + 29,
        3 => {
            let (year_of_cycle, molad, first) = start_of_year(year);
            let length = next_year(year_of_cycle, molad) - first;
            first + day + if length == 355 || length == 385 { 59 } else { 58 }
        }
        4..=6 => {
            let next = start_of_year(year + 1).2;
            let adar = if is_leap(year) { 59 } else { 29 };
            next + day - adar - [237, 208, 178][(month - 4) as usize]
        }
        7..=13 => start_of_year(year + 1).2 + day - [207, 178, 148, 119, 89, 60, 30][(month - 7) as usize],
        _ => return 0,
    };
    number + OFFSET
}

/// `number`, from 1 to 9999, in Hebrew letters.
pub fn hebrew_number(number: i64, flags: i64) -> Vec<u8> {
    const LETTERS: &[u8] =
        b"0\xE0\xE1\xE2\xE3\xE4\xE5\xE6\xE7\xE8\xE9\xEB\xEC\xEE\xF0\xF1\xF2\xF4\xF6\xF7\xF8\xF9\xFA";
    let (add_geresh, add_word, add_gershayim) = (flags & 2 != 0, flags & 4 != 0, flags & 8 != 0);
    let mut out = Vec::new();
    let mut n = number as usize;
    let mut after_thousands = 0;
    if n / 1000 != 0 {
        out.push(LETTERS[n / 1000]);
        if add_geresh {
            out.push(b'\'');
        }
        if add_word {
            out.extend_from_slice(b" \xE0\xEC\xF4\xE9\xED ");
        }
        after_thousands = out.len();
        n %= 1000;
    }
    while n >= 400 {
        out.push(LETTERS[22]);
        n -= 400;
    }
    if n >= 100 {
        out.push(LETTERS[18 + n / 100]);
        n %= 100;
    }
    // 15 and 16 are written as 9 and the rest.
    if n == 15 || n == 16 {
        out.push(LETTERS[9]);
        out.push(LETTERS[n - 9]);
    } else {
        if n >= 10 {
            out.push(LETTERS[9 + n / 10]);
            n %= 10;
        }
        if n > 0 {
            out.push(LETTERS[n]);
        }
    }
    if add_gershayim {
        match out.len() - after_thousands {
            0 => {}
            1 => out.push(b'\''),
            _ => out.insert(out.len() - 1, b'"'),
        }
    }
    out
}
