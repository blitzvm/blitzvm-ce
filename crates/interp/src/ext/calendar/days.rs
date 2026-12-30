//! The Gregorian, Julian and French Republican calendars, each to and from
//! the number of a day in the Julian period.
//!
//! Ported from php-src `ext/calendar` (PHP 8.6). The conversions are the work
//! of Scott E. Lee:
//!
//! Copyright 1993-1995, Scott E. Lee, all rights reserved.
//! Permission granted to use, copy, modify, distribute and sell so long as
//! the above copyright and this permission statement are retained in all
//! copies.  THERE IS NO WARRANTY - USE AT YOUR OWN RISK.

/// A date; all zero for a day the calendar does not have.
#[derive(Clone, Copy, Default)]
pub struct Date {
    pub year: i64,
    pub month: i64,
    pub day: i64,
}

pub const MONTHS_SHORT: [&str; 13] =
    ["", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub const MONTHS: [&str; 13] = [
    "", "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

pub const FRENCH_MONTHS: [&str; 14] = [
    "", "Vendemiaire", "Brumaire", "Frimaire", "Nivose", "Pluviose", "Ventose", "Germinal", "Floreal",
    "Prairial", "Messidor", "Thermidor", "Fructidor", "Extra",
];

pub const WEEKDAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

const GREGORIAN_OFFSET: i64 = 32045;
const JULIAN_OFFSET: i64 = 32083;
const FRENCH_OFFSET: i64 = 2375474;
const DAYS_PER_5_MONTHS: i64 = 153;
const DAYS_PER_4_YEARS: i64 = 1461;
const DAYS_PER_400_YEARS: i64 = 146097;

pub fn weekday(day: i64) -> usize {
    ((day % 7 + 8) % 7) as usize
}

/// The date of a year that starts in March, `day_of_year` counted from 1.
fn from_march(year: i64, day_of_year: i64) -> Date {
    let temp = day_of_year * 5 - 3;
    let mut month = temp / DAYS_PER_5_MONTHS;
    let day = (temp % DAYS_PER_5_MONTHS) / 5 + 1;
    let mut year = year;
    if month < 10 {
        month += 3;
    } else {
        year += 1;
        month -= 9;
    }
    // There is no year zero.
    year -= 4800;
    if year <= 0 {
        year -= 1;
    }
    Date { year, month, day }
}

/// The year counted from 4801 BC and the month counted from March.
fn to_march(year: i64, month: i64) -> (i64, i64) {
    let year = if year < 0 { year + 4801 } else { year + 4800 };
    if month > 2 { (year, month - 3) } else { (year - 1, month + 9) }
}

pub fn gregorian(number: i64) -> Date {
    if number <= 0 || number > (i64::MAX - 4 * GREGORIAN_OFFSET) / 4 {
        return Date::default();
    }
    let temp = (number + GREGORIAN_OFFSET) * 4 - 1;
    let century = temp / DAYS_PER_400_YEARS;
    let temp = ((temp % DAYS_PER_400_YEARS) / 4) * 4 + 3;
    if century > i64::from(i32::MAX) / 100 - temp / DAYS_PER_4_YEARS {
        return Date::default();
    }
    from_march(century * 100 + temp / DAYS_PER_4_YEARS, (temp % DAYS_PER_4_YEARS) / 4 + 1)
}

/// Whether a date can be one of a calendar that starts in `first`.
fn possible(year: i64, month: i64, day: i64, first: i64) -> bool {
    year != 0 && year >= first && year <= i64::from(i32::MAX) - 4800 && (1..=12).contains(&month) && (1..=31).contains(&day)
}

pub fn from_gregorian(year: i64, month: i64, day: i64) -> i64 {
    if !possible(year, month, day, -4714) || year == -4714 && (month < 11 || month == 11 && day < 25) {
        return 0;
    }
    let (year, month) = to_march(year, month);
    ((year / 100) * DAYS_PER_400_YEARS) / 4
        + ((year % 100) * DAYS_PER_4_YEARS) / 4
        + (month * DAYS_PER_5_MONTHS + 2) / 5
        + day
        - GREGORIAN_OFFSET
}

pub fn julian(number: i64) -> Date {
    if number <= 0 || number > (i64::MAX - JULIAN_OFFSET * 4 + 1) / 4 {
        return Date::default();
    }
    let temp = number * 4 + (JULIAN_OFFSET * 4 - 1);
    let year = temp / DAYS_PER_4_YEARS;
    if year > i64::from(i32::MAX) {
        return Date::default();
    }
    from_march(year, (temp % DAYS_PER_4_YEARS) / 4 + 1)
}

pub fn from_julian(year: i64, month: i64, day: i64) -> i64 {
    if !possible(year, month, day, -4713) || year == -4713 && month == 1 && day == 1 {
        return 0;
    }
    let (year, month) = to_march(year, month);
    (year * DAYS_PER_4_YEARS) / 4 + (month * DAYS_PER_5_MONTHS + 2) / 5 + day - JULIAN_OFFSET
}

pub fn french(number: i64) -> Date {
    if !(2375840..=2380952).contains(&number) {
        return Date::default();
    }
    let temp = (number - FRENCH_OFFSET) * 4 - 1;
    let day_of_year = (temp % DAYS_PER_4_YEARS) / 4;
    Date { year: temp / DAYS_PER_4_YEARS, month: day_of_year / 30 + 1, day: day_of_year % 30 + 1 }
}

pub fn from_french(year: i64, month: i64, day: i64) -> i64 {
    if !(1..=14).contains(&year) || !(1..=13).contains(&month) || !(1..=30).contains(&day) {
        return 0;
    }
    (year * DAYS_PER_4_YEARS) / 4 + (month - 1) * 30 + day + FRENCH_OFFSET
}
