//! Days, weeks and months of the proleptic Gregorian calendar.
//
// A close port of `dow.c`, `unixtime2tm.c` and `tm2unixtime.c` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

const DAYS_PER_ERA: i64 = 146_097;
const EPOCH_SHIFT: i64 = 719_468;

pub fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

pub fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        13.. => 0,
        // Month 0 is the December before.
        _ => 31,
    }
}

/// Days since 1970-01-01. The month is 1 to 12; the day may be any number.
pub fn epoch_days(y: i64, m: i64, d: i64) -> i64 {
    let y = y.wrapping_sub(i64::from(m <= 2));
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let month_from_march = if m > 2 { m - 3 } else { m + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + d - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era.wrapping_mul(DAYS_PER_ERA).wrapping_add(day_of_era - EPOCH_SHIFT)
}

/// The year, month and day of a day number.
pub fn date_from_epoch_days(days: i64) -> (i64, i64, i64) {
    let days = days.wrapping_add(EPOCH_SHIFT);
    let era = days.div_euclid(DAYS_PER_ERA);
    let day_of_era = days.rem_euclid(DAYS_PER_ERA);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_portion = (5 * day_of_year + 2) / 153;
    let d = day_of_year - (153 * month_portion + 2) / 5 + 1;
    let m = if month_portion < 10 { month_portion + 3 } else { month_portion - 9 };
    let y = year_of_era.wrapping_add(era.wrapping_mul(400)) + i64::from(m <= 2);
    (y, m, d)
}

/// 0 for Sunday.
pub fn day_of_week(y: i64, m: i64, d: i64) -> i64 {
    let century = 6 - (y.rem_euclid(400) / 100) * 2;
    let year = y.rem_euclid(100);
    let table: [i64; 13] = if is_leap(y) {
        [-1, 6, 2, 3, 6, 1, 4, 6, 2, 5, 0, 3, 5]
    } else {
        [-1, 0, 3, 3, 6, 1, 4, 6, 2, 5, 0, 3, 5]
    };
    let month = table.get(m as usize).copied().unwrap_or(0);
    (century + year + month + year / 4).wrapping_add(d).rem_euclid(7)
}

/// 1 for Monday, 7 for Sunday.
pub fn iso_day_of_week(y: i64, m: i64, d: i64) -> i64 {
    match day_of_week(y, m, d) {
        0 => 7,
        day => day,
    }
}

/// Days since the first of January.
pub fn day_of_year(y: i64, m: i64, d: i64) -> i64 {
    let before = [0, 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = i64::from(is_leap(y) && m > 2);
    before.get(m as usize).copied().unwrap_or(0) + leap + d - 1
}

/// The ISO 8601 week and the year it belongs to.
pub fn iso_week(y: i64, m: i64, d: i64) -> (i64, i64) {
    let leap = is_leap(y);
    // timelib counts the leap day a second time after February.
    let doy = day_of_year(y, m, d) + 1 + i64::from(leap && m > 2);
    let jan1 = iso_day_of_week(y, 1, 1);
    let weekday = iso_day_of_week(y, m, d);
    if doy <= 8 - jan1 && jan1 > 4 {
        let week = if jan1 == 5 || (jan1 == 6 && is_leap(y.wrapping_sub(1))) { 53 } else { 52 };
        return (week, y.wrapping_sub(1));
    }
    let days = if leap { 366 } else { 365 };
    if days - (doy - i64::from(leap)) < 4 - weekday {
        return (1, y.wrapping_add(1));
    }
    let mut week = (doy + (7 - weekday) + (jan1 - 1)) / 7;
    if jan1 > 4 {
        week -= 1;
    }
    (week, y)
}

/// The day of the year, counted from 0, of a day in an ISO week.
pub fn daynr_from_weeknr(year: i64, week: i64, day: i64) -> i64 {
    let first = day_of_week(year, 1, 1);
    let start = -(if first > 4 { first - 7 } else { first });
    start + (week.wrapping_sub(1)).wrapping_mul(7).wrapping_add(day)
}

pub fn date_from_isodate(year: i64, week: i64, day: i64) -> (i64, i64, i64) {
    let days = epoch_days(year, 1, 1).wrapping_add(daynr_from_weeknr(year, week, day));
    date_from_epoch_days(days)
}

pub fn valid_time(h: i64, i: i64, s: i64) -> bool {
    (0..=23).contains(&h) && (0..=59).contains(&i) && (0..=59).contains(&s)
}

pub fn valid_date(y: i64, m: i64, d: i64) -> bool {
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}
