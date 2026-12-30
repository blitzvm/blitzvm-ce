//! The difference of two times, and adding and subtracting one.
//
// A close port of `interval.c` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

use super::calendar::{days_in_month, epoch_days};
use super::tm::{normalize, range_limit, set_timezone, update_from_sse, update_ts};
use super::*;

/// Both in the same named zone.
fn same_named_zone(one: &Time, two: &Time) -> bool {
    one.zone_type == ZONETYPE_ID && two.zone_type == ZONETYPE_ID && one.tz_name() == two.tz_name()
}

fn same_timezone(one: &Time, two: &Time) -> bool {
    if one.zone_type != two.zone_type {
        return false;
    }
    match one.zone_type {
        ZONETYPE_ABBR | ZONETYPE_OFFSET => one.z == two.z && one.dst == two.dst,
        ZONETYPE_ID => one.tz_name() == two.tz_name(),
        _ => false,
    }
}

/// Normalizes a difference; days are borrowed from the months after (or, for
/// an inverted one, before) the base.
fn normalize_difference(base: &Time, rt: &mut RelTime) {
    range_limit(0, 1_000_000, 1_000_000, &mut rt.us, &mut rt.s);
    range_limit(0, 60, 60, &mut rt.s, &mut rt.i);
    range_limit(0, 60, 60, &mut rt.i, &mut rt.h);
    range_limit(0, 24, 24, &mut rt.h, &mut rt.d);
    range_limit(0, 12, 12, &mut rt.m, &mut rt.y);
    let (mut year, mut month) = (base.y, base.m);
    range_limit(1, 13, 12, &mut month, &mut year);
    while rt.d < 0 {
        if rt.invert {
            rt.d += days_in_month(year, month);
            month += 1;
            if month > 12 {
                month = 1;
                year = year.wrapping_add(1);
            }
        } else {
            month -= 1;
            if month < 1 {
                month = 12;
                year = year.wrapping_sub(1);
            }
            rt.d += days_in_month(year, month);
        }
        rt.m -= 1;
    }
    range_limit(0, 12, 12, &mut rt.m, &mut rt.y);
}

/// Seconds since midnight and the microseconds, for ordering times of day.
fn time_of_day(t: &Time) -> (i64, i64) {
    (t.h.wrapping_mul(3600).wrapping_add(t.i * 60 + t.s), t.us)
}

fn difference_days(one: &Time, two: &Time) -> i64 {
    if same_timezone(one, two) {
        let (earliest, latest) = if one.compare(two).is_lt() { (one, two) } else { (two, one) };
        let apart = epoch_days(one.y, one.m, one.d).wrapping_sub(epoch_days(two.y, two.m, two.d));
        let mut days = apart.wrapping_abs();
        if time_of_day(latest) < time_of_day(earliest) && days > 0 {
            days -= 1;
        }
        days
    } else {
        let days = (one.sse.wrapping_sub(two.sse) as f64 / 86_400.0).abs();
        days.min(f64::from(i32::MAX)) as i64
    }
}

/// The difference of two times in the same named zone.
fn difference_in_zone(one: &Time, two: &Time, rt: &mut RelTime) {
    let fields = |t: &Time| (t.y, t.m, t.d, t.h, t.i, t.s, t.us);
    let (one, two) = if fields(one) > fields(two) {
        rt.invert = true;
        (two, one)
    } else {
        (one, two)
    };
    let mut dst_corr = two.z - one.z;
    let (dst_hours, dst_minutes) = (dst_corr / 3600, dst_corr % 3600 / 60);
    rt.days = difference_days(one, two);
    // The clock went back between the two.
    if two.sse < one.sse {
        let flipped = (rt.i * 60 + rt.s - dst_corr).abs();
        rt.h = flipped / 3600;
        rt.i = (flipped - rt.h * 3600) / 60;
        rt.s = flipped % 60;
        rt.invert = !rt.invert;
    }
    let base = if rt.invert { one } else { two };
    normalize_difference(base, rt);
    let Some(tz) = two.tz.clone() else {
        return;
    };
    let apart = two.sse.wrapping_sub(one.sse);
    if one.dst == 1 && two.dst == 0 {
        if apart.wrapping_add(dst_corr) < 86_400 {
            rt.h -= dst_hours;
            rt.i -= dst_minutes;
        }
    } else if one.dst == 0 && two.dst == 1 {
        let transition = tz.offset_info(two.sse).transition;
        let next_day = one.sse.wrapping_add(86_400);
        if !(next_day > transition && next_day <= transition.saturating_add(dst_corr))
            && two.sse >= transition
            && apart.wrapping_add(dst_corr) % 86_400 > two.sse.wrapping_sub(transition)
        {
            rt.h -= dst_hours;
            rt.i -= dst_minutes;
        }
    } else if apart >= 86_400 {
        let info = tz.offset_info(two.sse.wrapping_sub(two.z));
        dst_corr = one.z - info.offset;
        if two.sse >= info.transition.saturating_sub(dst_corr) && two.sse < info.transition {
            rt.d -= 1;
            rt.h = 24;
        }
    }
}

/// What to add to `one` to get `two`.
pub fn difference(one: &Time, two: &Time) -> RelTime {
    let mut rt = RelTime::default();
    let in_zone = same_named_zone(one, two);
    let (from, to) = if !in_zone && (one.sse, one.us) > (two.sse, two.us) {
        rt.invert = true;
        (two, one)
    } else {
        (one, two)
    };
    // The fields of the later one in time less those of the earlier.
    let (early, late) = if in_zone {
        let fields = |t: &Time| (t.y, t.m, t.d, t.h, t.i, t.s, t.us);
        if fields(one) > fields(two) { (two, one) } else { (one, two) }
    } else {
        (from, to)
    };
    rt.y = late.y.wrapping_sub(early.y);
    rt.m = late.m - early.m;
    rt.d = late.d - early.d;
    rt.h = late.h - early.h;
    rt.i = late.i - early.i;
    rt.s = late.s - early.s;
    rt.us = late.us - early.us;
    if in_zone {
        difference_in_zone(one, two, &mut rt);
        return rt;
    }
    if from.zone_type != ZONETYPE_ID {
        rt.h += from.dst;
    }
    if to.zone_type != ZONETYPE_ID {
        rt.h -= to.dst;
    }
    rt.s = rt.s.wrapping_sub(to.z).wrapping_add(from.z);
    rt.days = difference_days(from, to);
    let base = if rt.invert { from } else { to };
    normalize_difference(base, &mut rt);
    rt
}

fn scaled(interval: &RelTime, bias: i64) -> RelTime {
    RelTime {
        y: interval.y.wrapping_mul(bias),
        m: interval.m.wrapping_mul(bias),
        d: interval.d.wrapping_mul(bias),
        h: interval.h.wrapping_mul(bias),
        i: interval.i.wrapping_mul(bias),
        s: interval.s.wrapping_mul(bias),
        us: interval.us.wrapping_mul(bias),
        ..RelTime::default()
    }
}

fn is_special(interval: &RelTime) -> bool {
    interval.have_weekday_relative || interval.have_special_relative
}

/// Adds (`sign` 1) or subtracts (-1) an interval that was made from relative
/// words or as a difference.
pub fn add(old: &Time, interval: &RelTime, sign: i64) -> Time {
    let mut time = old.clone();
    time.relative = if sign > 0 && is_special(interval) {
        interval.clone()
    } else {
        scaled(interval, if interval.invert { -sign } else { sign })
    };
    time.have_relative = true;
    update_ts(&mut time, None);
    update_from_sse(&mut time);
    time.have_relative = false;
    time
}

/// The same for an interval written as an ISO 8601 duration: days and longer
/// move the calendar, hours and shorter move the clock.
pub fn add_wall(old: &Time, interval: &RelTime, sign: i64) -> Time {
    let mut time = old.clone();
    time.have_relative = true;
    if is_special(interval) {
        time.relative = interval.clone();
        update_ts(&mut time, None);
        update_from_sse(&mut time);
    } else {
        let bias = if interval.invert { -sign } else { sign };
        let calendar = scaled(interval, bias);
        time.relative = RelTime { y: calendar.y, m: calendar.m, d: calendar.d, ..RelTime::default() };
        if calendar.y != 0 || calendar.m != 0 || calendar.d != 0 {
            update_ts(&mut time, None);
        }
        let (mut us, mut s) = (interval.us, interval.s);
        if interval.us != 0 {
            range_limit(0, 1_000_000, 1_000_000, &mut us, &mut s);
        }
        let seconds = interval.h.wrapping_mul(3600).wrapping_add(interval.i.wrapping_mul(60)).wrapping_add(s);
        time.sse = time.sse.wrapping_add(seconds.wrapping_mul(bias));
        update_from_sse(&mut time);
        if interval.us != 0 {
            time.us = time.us.wrapping_add(us.wrapping_mul(bias));
            normalize(&mut time);
            update_ts(&mut time, None);
        }
        normalize(&mut time);
    }
    if time.zone_type == ZONETYPE_ID
        && let Some(tz) = time.tz.clone()
    {
        set_timezone(&mut time, tz);
    }
    time.have_relative = false;
    time
}
