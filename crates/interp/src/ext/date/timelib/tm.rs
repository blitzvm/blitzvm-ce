//! From the fields of a time to its timestamp and back.
//
// A close port of `tm2unixtime.c` and `unixtime2tm.c` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

use super::calendar::{date_from_epoch_days, day_of_week, days_in_month, epoch_days};
use super::zone::TzInfo;
use super::*;
use std::rc::Rc;

/// Carries `a` into `b` until it lies in `start..end`; `adj` is the width.
pub fn range_limit(start: i64, end: i64, adj: i64, a: &mut i64, b: &mut i64) {
    if *a < start {
        // Written so that the smallest integer does not overflow.
        let above = a.wrapping_add(1);
        *b = b.wrapping_sub((start - above) / adj + 1);
        *a += adj * ((start - above) / adj);
        *a += adj;
    }
    if *a >= end {
        *b = b.wrapping_add(*a / adj);
        *a -= adj * (*a / adj);
    }
}

/// Brings a day of month into range; true if the month changed.
fn range_limit_days(y: &mut i64, m: &mut i64, d: &mut i64) -> bool {
    const PER_ERA: i64 = 146_097;
    if *d >= PER_ERA || *d <= -PER_ERA {
        *y = y.wrapping_add(400 * (*d / PER_ERA));
        *d -= PER_ERA * (*d / PER_ERA);
    }
    range_limit(1, 13, 12, m, y);
    let year = *y;
    let mut changed = false;
    while *d <= 0 && *m > 0 {
        let (month, its_year) = if *m > 1 { (*m - 1, *y) } else { (12, y.wrapping_sub(1)) };
        *d += days_in_month(its_year, month);
        *m -= 1;
        changed = true;
    }
    while *d > 0 && *m <= 12 && *d > days_in_month(year, *m) {
        *d -= days_in_month(year, *m);
        *m += 1;
        changed = true;
    }
    changed
}

/// Brings every field into its range.
pub fn normalize(time: &mut Time) {
    if time.us != UNSET {
        range_limit(0, 1_000_000, 1_000_000, &mut time.us, &mut time.s);
    }
    if time.s != UNSET {
        range_limit(0, 60, 60, &mut time.s, &mut time.i);
        range_limit(0, 60, 60, &mut time.i, &mut time.h);
        range_limit(0, 24, 24, &mut time.h, &mut time.d);
    }
    range_limit(1, 13, 12, &mut time.m, &mut time.y);
    if time.y == 1970 && time.m == 1 {
        (time.y, time.m, time.d) = date_from_epoch_days(time.d.wrapping_sub(1));
        return;
    }
    while range_limit_days(&mut time.y, &mut time.m, &mut time.d) {}
    range_limit(1, 13, 12, &mut time.m, &mut time.y);
}

fn adjust_for_weekday(time: &mut Time) {
    let current = day_of_week(time.y, time.m, time.d);
    let relative = &mut time.relative;
    if relative.weekday_behavior == 2 {
        // "this week": the week runs from Monday to Sunday.
        if current == 0 && relative.weekday != 0 {
            relative.weekday -= 7;
        }
        if relative.weekday == 0 && current != 0 {
            relative.weekday = 7;
        }
        time.d = time.d.wrapping_sub(current).wrapping_add(relative.weekday);
        return;
    }
    let mut difference = relative.weekday.wrapping_sub(current);
    if (relative.d < 0 && difference < 0) || (relative.d >= 0 && difference <= -relative.weekday_behavior) {
        difference += 7;
    }
    if relative.weekday >= 0 {
        time.d = time.d.wrapping_add(difference);
    } else {
        time.d = time.d.wrapping_sub(7 - (relative.weekday.wrapping_abs() - current));
    }
    relative.have_weekday_relative = false;
}

fn adjust_relative(time: &mut Time) {
    if time.relative.have_weekday_relative {
        adjust_for_weekday(time);
    }
    normalize(time);
    if time.have_relative {
        let r = &time.relative;
        time.us = time.us.wrapping_add(r.us);
        time.s = time.s.wrapping_add(r.s);
        time.i = time.i.wrapping_add(r.i);
        time.h = time.h.wrapping_add(r.h);
        time.d = time.d.wrapping_add(r.d);
        time.m = time.m.wrapping_add(r.m);
        time.y = time.y.wrapping_add(r.y);
    }
    first_or_last_day(time);
    normalize(time);
}

fn first_or_last_day(time: &mut Time) {
    match time.relative.first_last_day_of {
        FIRST_DAY_OF_MONTH => time.d = 1,
        LAST_DAY_OF_MONTH => {
            time.d = 0;
            time.m = time.m.wrapping_add(1);
        }
        _ => {}
    }
}

/// "+3 weekdays".
fn adjust_weekdays(time: &mut Time) {
    let count = time.relative.special_amount;
    let dow = day_of_week(time.y, time.m, time.d);
    // Five weekdays are one week.
    time.d = time.d.wrapping_add((count / 5).wrapping_mul(7));
    let rem = count % 5;
    if count > 0 {
        if rem == 0 {
            if dow == 0 {
                time.d -= 2;
            } else if dow == 6 {
                time.d -= 1;
            }
        } else if dow == 6 {
            time.d += 1;
        } else if dow + rem > 5 {
            time.d += 2;
        }
    } else if rem == 0 {
        if dow == 6 {
            time.d += 2;
        } else if dow == 0 {
            time.d += 1;
        }
    } else if dow == 0 {
        time.d -= 1;
    } else if dow + rem < 1 {
        time.d -= 2;
    }
    time.d = time.d.wrapping_add(rem);
}

fn adjust_special(time: &mut Time) {
    if time.relative.have_special_relative && time.relative.special_type == SPECIAL_WEEKDAY {
        adjust_weekdays(time);
    }
    normalize(time);
    time.relative.special_type = 0;
    time.relative.special_amount = 0;
}

/// What has to happen before the relative fields are added.
fn adjust_special_early(time: &mut Time) {
    if time.relative.have_special_relative {
        let months = match time.relative.special_type {
            SPECIAL_DAY_OF_WEEK_IN_MONTH => Some(time.relative.m),
            SPECIAL_LAST_DAY_OF_WEEK_IN_MONTH => Some(time.relative.m.wrapping_add(1)),
            _ => None,
        };
        if let Some(months) = months {
            time.d = 1;
            time.m = time.m.wrapping_add(months);
            time.relative.m = 0;
        }
    }
    first_or_last_day(time);
    normalize(time);
}

/// `sse` holds the wall clock time as if it were UTC; moves it to UTC.
fn adjust_timezone(time: &mut Time, tzi: Option<&Rc<TzInfo>>) {
    let zone = match time.zone_type {
        ZONETYPE_OFFSET => {
            time.is_localtime = true;
            time.sse = time.sse.wrapping_sub(time.z);
            return;
        }
        ZONETYPE_ABBR => {
            time.is_localtime = true;
            time.sse = time.sse.wrapping_sub(time.z + time.dst * 3600);
            return;
        }
        ZONETYPE_ID => time.tz.clone(),
        _ => tzi.cloned(),
    };
    let Some(zone) = zone else {
        return;
    };
    let sse = time.sse;
    let current = zone.offset_info(sse);
    let after = zone.offset_info(sse.wrapping_sub(current.offset));
    let mut actual_offset = after.offset;
    let mut transition = after.transition;
    if current.offset == after.offset && time.have_zone != 0 {
        // The time may have been given as the other side of a change.
        if current.offset >= 0 && time.dst != 0 && !current.is_dst {
            let earlier = zone.offset_info(sse.wrapping_sub(current.offset + 7200));
            if earlier.offset != after.offset && sse.wrapping_sub(earlier.offset) < after.transition {
                actual_offset = earlier.offset;
                transition = earlier.transition;
            }
        } else if current.offset <= 0 && current.is_dst && time.dst == 0 {
            let later = zone.offset_info(sse.wrapping_sub(current.offset) + 7200);
            if later.offset != after.offset && sse.wrapping_sub(later.offset) >= later.transition {
                actual_offset = later.offset;
                transition = later.transition;
            }
        }
    }
    time.is_localtime = true;
    let in_transition = transition != i64::MIN
        && sse.wrapping_sub(actual_offset) >= transition.saturating_add(current.offset - actual_offset)
        && sse.wrapping_sub(actual_offset) < transition;
    let adjustment = if current.offset != actual_offset && !in_transition { actual_offset } else { current.offset };
    time.sse = sse.wrapping_sub(adjustment);
    set_timezone(time, zone);
}

/// Applies the relative fields and computes the timestamp.
pub fn update_ts(time: &mut Time, tzi: Option<&Rc<TzInfo>>) {
    adjust_special_early(time);
    adjust_relative(time);
    adjust_special(time);
    let seconds = time.h.wrapping_mul(3600).wrapping_add(time.i.wrapping_mul(60)).wrapping_add(time.s);
    let days = epoch_days(time.y, time.m, time.d);
    time.sse = seconds.wrapping_add(days.wrapping_mul(86_400));
    adjust_timezone(time, tzi);
    time.have_relative = false;
    time.relative.have_weekday_relative = false;
    time.relative.have_special_relative = false;
    time.relative.first_last_day_of = 0;
}

/// The fields of `ts` in UTC.
pub fn unixtime2gmt(time: &mut Time, ts: i64) {
    let days = ts.div_euclid(86_400);
    let seconds = ts.rem_euclid(86_400);
    (time.y, time.m, time.d) = date_from_epoch_days(days);
    time.h = seconds / 3600;
    time.i = seconds % 3600 / 60;
    time.s = seconds % 60;
    time.z = 0;
    time.dst = 0;
    time.sse = ts;
    time.is_localtime = false;
}

/// Makes the fields show the timestamp again, in the zone of the time.
pub fn update_from_sse(time: &mut Time) {
    let (sse, z, dst) = (time.sse, time.z, time.dst);
    let shift = match time.zone_type {
        ZONETYPE_ABBR | ZONETYPE_OFFSET => time.z + time.dst * 3600,
        ZONETYPE_ID => time.tz.as_ref().map_or(0, |tz| tz.offset_info(sse).offset),
        _ => 0,
    };
    unixtime2gmt(time, sse.wrapping_add(shift));
    time.sse = sse;
    time.is_localtime = true;
    time.have_zone = 1;
    time.z = z;
    time.dst = dst;
}

/// Sets the time to the moment `ts`, in its own zone.
pub fn unixtime2local(time: &mut Time, ts: i64) {
    match time.zone_type {
        ZONETYPE_ABBR | ZONETYPE_OFFSET => {
            let (z, dst) = (time.z, time.dst);
            unixtime2gmt(time, ts.wrapping_add(z + dst * 3600));
            time.sse = ts;
            time.z = z;
            time.dst = dst;
        }
        ZONETYPE_ID => {
            let Some(tz) = time.tz.clone() else {
                return;
            };
            let info = tz.offset_info(ts);
            unixtime2gmt(time, ts.wrapping_add(info.offset));
            time.sse = ts;
            time.dst = i64::from(info.is_dst);
            time.z = info.offset;
            time.tz_abbr = info.abbr;
        }
        _ => {
            time.is_localtime = false;
            time.have_zone = 0;
            return;
        }
    }
    time.is_localtime = true;
    time.have_zone = 1;
}

pub fn set_timezone_from_offset(time: &mut Time, offset: i64) {
    time.tz_abbr.clear();
    time.z = offset;
    time.have_zone = 1;
    time.zone_type = ZONETYPE_OFFSET;
    time.dst = 0;
    time.tz = None;
}

pub fn set_timezone_from_abbr(time: &mut Time, offset: i64, dst: i64, abbr: &str) {
    time.tz_abbr = abbr.to_string();
    time.z = offset;
    time.have_zone = 1;
    time.zone_type = ZONETYPE_ABBR;
    time.dst = dst;
    time.tz = None;
}

/// A named zone, as it is at the time's timestamp.
pub fn set_timezone(time: &mut Time, tz: Rc<TzInfo>) {
    let info = tz.offset_info(time.sse);
    time.z = info.offset;
    time.dst = i64::from(info.is_dst);
    time.tz = Some(tz);
    time.tz_abbr = info.abbr;
    time.have_zone = 1;
    time.zone_type = ZONETYPE_ID;
}
