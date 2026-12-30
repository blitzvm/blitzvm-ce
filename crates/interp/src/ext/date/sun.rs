//! `date_sunrise`, `date_sunset` and `date_sun_info`.
//
// A port of these functions of `ext/date/php_date.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Derick Rethans.

use super::timelib::Time;
use super::timelib::astro::{Sun, rise_set};
use super::timelib::tm::unixtime2local;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

const AS_TIMESTAMP: i64 = 0;
const AS_STRING: i64 = 1;
const AS_DOUBLE: i64 = 2;

/// The moment `ts` in the default zone.
fn local(interp: &Interp, ts: i64) -> Time {
    let mut time = Time::in_zone(super::default_zone(interp), ts);
    unixtime2local(&mut time, ts);
    time
}

fn rise_or_set(interp: &Interp, args: &mut Args, set: bool) -> Result<Value> {
    let setting = |name: &str, default: f64| {
        interp.ini.get(name).and_then(|v| String::from_utf8_lossy(&v).parse().ok()).unwrap_or(default)
    };
    let given = |index: usize, default: f64| args.non_null(index).map_or(default, |_| args.float(index));
    let at = args.int(0);
    let kind = args.int_or(1, AS_STRING);
    let latitude = given(2, setting("date.default_latitude", 31.7667));
    let longitude = given(3, setting("date.default_longitude", 35.2333));
    let name = if set { "date.sunset_zenith" } else { "date.sunrise_zenith" };
    let zenith = given(4, setting(name, 90.833333));
    if ![AS_TIMESTAMP, AS_STRING, AS_DOUBLE].contains(&kind) {
        return Err(interp.value_error(format!(
            "{}(): Argument #2 ($returnFormat) must be one of SUNFUNCS_RET_TIMESTAMP, SUNFUNCS_RET_STRING, or SUNFUNCS_RET_DOUBLE",
            args.function.name
        )));
    }
    if !latitude.is_finite() || !longitude.is_finite() {
        return Ok(Value::Bool(false));
    }
    let time = local(interp, at);
    // The offset of the default zone at time 0.
    let offset = given(5, super::default_zone(interp).offset(0) as f64 / 3600.0);
    let sun = rise_set(&time, longitude, latitude, 90.0 - zenith, true);
    if sun.state != 0 {
        return Ok(Value::Bool(false));
    }
    if kind == AS_TIMESTAMP {
        return Ok(Value::Int(if set { sun.set } else { sun.rise }));
    }
    let mut hours = if set { sun.set_hours } else { sun.rise_hours } + offset;
    if !(0.0..=24.0).contains(&hours) {
        hours -= (hours / 24.0).floor() * 24.0;
    }
    if !(0.0..=24.0).contains(&hours) {
        return Ok(Value::Bool(false));
    }
    Ok(if kind == AS_STRING {
        let minutes = (60.0 * (hours - hours.trunc())) as i64;
        Value::from(format!("{:02}:{minutes:02}", hours as i64))
    } else {
        Value::Float(hours)
    })
}

fn sunrise(interp: &Interp, args: &mut Args) -> Result<Value> {
    rise_or_set(interp, args, false)
}

fn sunset(interp: &Interp, args: &mut Args) -> Result<Value> {
    rise_or_set(interp, args, true)
}

/// Adds the two entries for one altitude.
fn pair(out: &mut Array, sun: &Sun, begin: &str, end: &str) {
    let (rise, set) = match sun.state {
        -1 => (Value::Bool(false), Value::Bool(false)),
        1 => (Value::Bool(true), Value::Bool(true)),
        _ => (Value::Int(sun.rise), Value::Int(sun.set)),
    };
    out.set_str(begin, rise);
    out.set_str(end, set);
}

fn sun_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (at, latitude, longitude) = (args.int(0), args.float(1), args.float(2));
    for (value, argument) in [(latitude, "#2 ($latitude)"), (longitude, "#3 ($longitude)")] {
        if !value.is_finite() {
            return Err(interp.value_error(format!("date_sun_info(): Argument {argument} must be finite")));
        }
    }
    let time = local(interp, at);
    let mut out = Array::new();
    let day = rise_set(&time, longitude, latitude, -35.0 / 60.0, true);
    pair(&mut out, &day, "sunrise", "sunset");
    out.set_str("transit", day.transit);
    for (altitude, name) in [(-6.0, "civil"), (-12.0, "nautical"), (-18.0, "astronomical")] {
        let sun = rise_set(&time, longitude, latitude, altitude, false);
        pair(&mut out, &sun, &format!("{name}_twilight_begin"), &format!("{name}_twilight_end"));
    }
    Ok(Value::array(out))
}

pub fn functions(table: &mut Table) {
    table.add("date_sunrise", sunrise);
    table.add("date_sunset", sunset);
    table.add("date_sun_info", sun_info);
}
