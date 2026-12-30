//! The procedural functions that work on timestamps.
//
// The behaviour and messages follow `ext/date/php_date.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Derick Rethans.

use super::format::{day_name, format, month_name, offset_of, strftime, swatch};
use super::timelib::calendar::{
    day_of_week, day_of_year, days_in_month, is_leap, iso_day_of_week, iso_week,
};
use super::timelib::parse_format::fill_holes;
use super::timelib::tm::{unixtime2gmt, unixtime2local, update_ts};
use super::timelib::{Time, ZONETYPE_ID};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::cell::OnceCell;
use std::time::Instant;

/// Where `hrtime` counts from.
#[derive(Default)]
struct Start(OnceCell<Instant>);

pub fn register(table: &mut Table) {
    table.add("date", date);
    table.add("gmdate", gmdate);
    table.add("idate", idate);
    table.add("time", time);
    table.add("gettimeofday", gettimeofday);
    table.add("hrtime", hrtime);
    table.add("mktime", mktime);
    table.add("gmmktime", gmmktime);
    table.add("checkdate", checkdate);
    table.add("strtotime", strtotime);
    table.add("strftime", local_strftime);
    table.add("gmstrftime", gm_strftime);
    table.add("getdate", getdate);
    table.add("localtime", localtime);
}

/// The optional `$timestamp` argument, else now.
fn timestamp(args: &Args, index: usize) -> i64 {
    args.non_null(index).map_or_else(|| super::now().0, |_| args.int(index))
}

/// The moment `ts` in the default zone, or in GMT.
fn broken_down(interp: &Interp, ts: i64, local: bool) -> Time {
    if local {
        let mut time = Time::in_zone(super::default_zone(interp), ts);
        unixtime2local(&mut time, ts);
        time
    } else {
        let mut time = Time::default();
        unixtime2gmt(&mut time, ts);
        time
    }
}

fn date(interp: &Interp, args: &mut Args) -> Result<Value> {
    let time = broken_down(interp, timestamp(args, 1), true);
    Ok(Value::str(format(&args.str(0), &time, true)))
}

fn gmdate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let time = broken_down(interp, timestamp(args, 1), false);
    Ok(Value::str(format(&args.str(0), &time, false)))
}

fn strftime_of(interp: &Interp, args: &mut Args, local: bool) -> Result<Value> {
    let format = args.str(0);
    if format.is_empty() {
        return Ok(Value::Bool(false));
    }
    let time = broken_down(interp, timestamp(args, 1), local);
    Ok(Value::str(strftime(&format, &time, local)))
}

fn local_strftime(interp: &Interp, args: &mut Args) -> Result<Value> {
    strftime_of(interp, args, true)
}

fn gm_strftime(interp: &Interp, args: &mut Args) -> Result<Value> {
    strftime_of(interp, args, false)
}

/// One format letter as a number.
fn idate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let letter = args.str(0);
    let [letter] = letter.as_slice() else {
        interp.warning("idate(): idate format is one char")?;
        return Ok(Value::Bool(false));
    };
    let t = broken_down(interp, timestamp(args, 1), true);
    let value = match letter {
        b'd' | b'j' => t.d,
        b'N' => iso_day_of_week(t.y, t.m, t.d),
        b'w' => day_of_week(t.y, t.m, t.d),
        b'z' => day_of_year(t.y, t.m, t.d),
        b'W' => iso_week(t.y, t.m, t.d).0,
        b'o' => iso_week(t.y, t.m, t.d).1,
        b'm' | b'n' => t.m,
        b't' => days_in_month(t.y, t.m),
        b'L' => i64::from(is_leap(t.y)),
        b'y' => t.y % 100,
        b'Y' => t.y,
        b'B' => swatch(t.sse),
        b'g' | b'h' => {
            if t.h % 12 == 0 {
                12
            } else {
                t.h % 12
            }
        }
        b'G' | b'H' => t.h,
        b'i' => t.i,
        b's' => t.s,
        b'I' => i64::from(offset_of(&t).is_dst),
        b'Z' => offset_of(&t).seconds,
        b'U' => t.sse,
        _ => {
            interp.warning("idate(): Unrecognized date format token")?;
            return Ok(Value::Bool(false));
        }
    };
    // PHP returns a C int here.
    Ok(Value::Int(i64::from(value as i32)))
}

fn time(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(super::now().0))
}

fn gettimeofday(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (seconds, micro) = super::now();
    if args.bool(0) {
        return Ok(Value::Float(seconds as f64 + micro as f64 / 1e6));
    }
    let info = super::default_zone(interp).offset_info(seconds);
    let mut out = Array::new();
    out.set_str("sec", seconds);
    out.set_str("usec", micro);
    out.set_str("minuteswest", -info.offset / 60);
    out.set_str("dsttime", i64::from(info.is_dst));
    Ok(Value::array(out))
}

/// A clock that only goes forward, from an arbitrary start.
fn hrtime(interp: &Interp, args: &mut Args) -> Result<Value> {
    let start = *interp.state::<Start>().0.get_or_init(Instant::now);
    let elapsed = start.elapsed();
    Ok(if args.bool(0) {
        Value::Int(elapsed.as_nanos() as i64)
    } else {
        let parts = [elapsed.as_secs() as i64, i64::from(elapsed.subsec_nanos())];
        Value::array(Array::from_values(parts.map(Value::Int)))
    })
}

/// Missing fields come from the current time; fields out of range carry over.
fn make_time(interp: &Interp, args: &mut Args, local: bool) -> Result<Value> {
    let now = broken_down(interp, super::now().0, local);
    let mut time = now.clone();
    let fields = [&mut time.h, &mut time.i, &mut time.s, &mut time.m, &mut time.d];
    for (index, field) in fields.into_iter().enumerate() {
        if args.non_null(index).is_some() {
            *field = args.int(index);
        }
    }
    if args.non_null(5).is_some() {
        time.y = match args.int(5) {
            year @ 0..70 => year + 2000,
            year @ 70..=100 => year + 1900,
            year => year,
        };
    }
    let zone = local.then(|| super::default_zone(interp));
    update_ts(&mut time, zone.as_ref());
    // Far outside the range the arithmetic has no result.
    let limit = i64::MAX / 31_708_800;
    if [time.y, time.m].iter().any(|v| v.unsigned_abs() > limit as u64) {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Int(time.sse))
}

fn mktime(interp: &Interp, args: &mut Args) -> Result<Value> {
    make_time(interp, args, true)
}

fn gmmktime(interp: &Interp, args: &mut Args) -> Result<Value> {
    make_time(interp, args, false)
}

fn checkdate(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let (month, day, year) = (args.int(0), args.int(1), args.int(2));
    let valid = (1..=12).contains(&month) && (1..=32767).contains(&year) && day >= 1 && day <= days_in_month(year, month);
    Ok(Value::Bool(valid))
}

fn strtotime(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if text.is_empty() {
        return Ok(Value::Bool(false));
    }
    let zone = super::default_zone(interp);
    let base = timestamp(args, 1);
    let now = broken_down(interp, base, true);
    let (mut parsed, messages) = super::strtotime(interp, &text);
    if messages.error_count > 0 {
        return Ok(Value::Bool(false));
    }
    debug_assert_eq!(now.zone_type, ZONETYPE_ID);
    fill_holes(&mut parsed, &now, false);
    update_ts(&mut parsed, Some(&zone));
    Ok(Value::Int(parsed.sse))
}

fn getdate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let ts = timestamp(args, 0);
    let t = broken_down(interp, ts, true);
    let mut out = Array::new();
    out.set_str("seconds", t.s);
    out.set_str("minutes", t.i);
    out.set_str("hours", t.h);
    out.set_str("mday", t.d);
    out.set_str("wday", day_of_week(t.y, t.m, t.d));
    out.set_str("mon", t.m);
    out.set_str("year", t.y);
    out.set_str("yday", day_of_year(t.y, t.m, t.d));
    out.set_str("weekday", day_name(&t));
    out.set_str("month", month_name(&t));
    out.set(Key::Int(0), Value::Int(ts));
    Ok(Value::array(out))
}

/// The fields of C's `struct tm`.
fn localtime(interp: &Interp, args: &mut Args) -> Result<Value> {
    let t = broken_down(interp, timestamp(args, 0), true);
    let fields = [
        ("tm_sec", t.s),
        ("tm_min", t.i),
        ("tm_hour", t.h),
        ("tm_mday", t.d),
        ("tm_mon", t.m - 1),
        ("tm_year", t.y - 1900),
        ("tm_wday", day_of_week(t.y, t.m, t.d)),
        ("tm_yday", day_of_year(t.y, t.m, t.d)),
        ("tm_isdst", i64::from(offset_of(&t).is_dst)),
    ];
    let mut out = Array::new();
    for (name, value) in fields {
        if args.bool(1) {
            out.set_str(name, value);
        } else {
            out.push(Value::Int(value));
        }
    }
    Ok(Value::array(out))
}
