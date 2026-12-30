//! DateTime, DateTimeImmutable and the `date_*` functions on them.
//
// The behaviour and messages follow `ext/date/php_date.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Derick Rethans.

use super::timelib::interval::{add, add_wall, difference};
use super::timelib::parse_format::{fill_holes, parse_from_format};
use super::timelib::scan::{Message, Messages};
use super::timelib::tm::{
    set_timezone, set_timezone_from_abbr, set_timezone_from_offset, unixtime2gmt, unixtime2local, update_from_sse,
    update_ts,
};
use super::timelib::{RelTime, Time, TzInfo, FIRST_DAY_OF_MONTH, UNSET, ZONETYPE_ABBR, ZONETYPE_ID, ZONETYPE_OFFSET};
use super::timezone::{ZoneState, ZoneValue};
use super::{called_object, default_zone, format, interval, state, subject, timezone};
use crate::builtin::{Args, Builtin, Handler, Table, method};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Str, Value};
use indexmap::IndexMap;
use std::cmp::Ordering;
use std::rc::Rc;

/// The time of a DateTime or DateTimeImmutable object.
pub struct DateState(pub Time);

pub fn time_of(interp: &Interp, object: &Object) -> Result<Time> {
    Ok(state::<DateState>(interp, object)?.0.clone())
}

/// Whether the constructor of a date object has run.
#[cfg(feature = "intl")]
pub(crate) fn is_initialized(object: &Object) -> bool {
    object.internal::<DateState>().is_some()
}

pub fn set_time(object: &Object, time: Time) {
    object.set_internal(Rc::new(DateState(time)));
    object.set_order(order);
}

/// Dates compare by their moment, whatever their zones and classes.
fn order(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    let (a, b) = (a.internal::<DateState>()?, b.internal::<DateState>()?);
    Some(Some((a.0.sse, a.0.us).cmp(&(b.0.sse, b.0.us))))
}

fn is_immutable(interp: &Interp, object: &Object) -> bool {
    interp.instance_of_name(object.class_id(), b"DateTimeImmutable")
}

/// A new object of a built-in class, showing `time`.
fn new_date(interp: &Interp, class: &[u8], time: Time) -> Result<Value> {
    let object = interp.new_internal_object(class)?;
    set_time(&object, time);
    Ok(Value::Object(object))
}

fn zone_argument(interp: &Interp, args: &Args, index: usize) -> Result<Option<ZoneValue>> {
    match args.object(index) {
        Some(object) => Ok(Some(state::<ZoneState>(interp, &object)?.0.clone())),
        None => Ok(None),
    }
}

/// The zone given to a constructor.
fn initial_zone(interp: &Interp, args: &Args, index: usize) -> Result<Option<ZoneValue>> {
    match args.object(index) {
        Some(object) => match object.internal::<ZoneState>() {
            Some(zone) => Ok(Some(zone.0.clone())),
            None => Err(interp.error("The DateTimeZone object has not been correctly initialized by its constructor")),
        },
        None => Ok(None),
    }
}

/// Puts a zone value into a time.
fn zone_into(time: &mut Time, zone: &ZoneValue) {
    match zone {
        ZoneValue::Id(tz) => {
            time.tz = Some(tz.clone());
            time.zone_type = ZONETYPE_ID;
        }
        ZoneValue::Offset(offset) => {
            time.z = *offset;
            time.zone_type = ZONETYPE_OFFSET;
        }
        ZoneValue::Abbreviation { offset, dst, name } => {
            time.z = *offset;
            time.dst = *dst;
            time.tz_abbr = name.clone();
            time.zone_type = ZONETYPE_ABBR;
        }
    }
}

/// Reads a time from text, filling what it does not say from the present time
/// in `zone` (else the text's own zone, else the default one). None if the
/// text has errors.
pub fn initialize(
    interp: &Interp,
    format: Option<&[u8]>,
    text: &[u8],
    zone: Option<&ZoneValue>,
) -> (Option<Time>, Messages) {
    let (mut parsed, messages) = match format {
        Some(format) => parse_from_format(format, text),
        None => super::strtotime(interp, if text.is_empty() { b"now" } else { text }),
    };
    super::set_last_errors(interp, &messages);
    if messages.error_count > 0 {
        return (None, messages);
    }
    let mut now = Time::default();
    match (zone, &parsed.tz) {
        (Some(zone), _) => zone_into(&mut now, zone),
        (None, Some(tz)) => zone_into(&mut now, &ZoneValue::Id(tz.clone())),
        (None, None) => zone_into(&mut now, &ZoneValue::Id(default_zone(interp))),
    }
    let tzi = now.tz.clone();
    let (seconds, micro) = super::now();
    unixtime2local(&mut now, seconds);
    now.us = micro;
    if format.is_none() && (text.is_empty() || text == b"now") {
        return (Some(now), messages);
    }
    fill_holes(&mut parsed, &now, format.is_some());
    update_ts(&mut parsed, tzi.as_ref());
    update_from_sse(&mut parsed);
    parsed.have_relative = false;
    (Some(parsed), messages)
}

/// "... (text) at position 3 (x): why" for the first error, after `what`.
pub fn parse_failure(what: &str, text: &[u8], messages: &Messages) -> Vec<u8> {
    let Some(error) = messages.errors.first() else {
        return Vec::new();
    };
    let character = if error.character == 0 { b' ' } else { error.character };
    let mut out = what.as_bytes().to_vec();
    out.extend_from_slice(b" (");
    out.extend_from_slice(text);
    out.extend_from_slice(format!(") at position {} (", error.position).as_bytes());
    out.push(character);
    out.extend_from_slice(format!("): {}", error.text).as_bytes());
    out
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let text = args.str(0);
    let zone = initial_zone(interp, args, 1)?;
    let (time, messages) = initialize(interp, None, &text, zone.as_ref());
    match time {
        Some(time) => set_time(&object, time),
        None => {
            let message = parse_failure("Failed to parse time string", &text, &messages);
            return Err(interp.throw_new("DateMalformedStringException", message));
        }
    }
    Ok(Value::Null)
}

/// `date_create` and `date_create_immutable`.
fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class: &[u8] = if args.function.name.contains("immutable") { b"DateTimeImmutable" } else { b"DateTime" };
    let text = if args.is_empty() { Str::default() } else { args.str(0) };
    let zone = initial_zone(interp, args, 1)?;
    match initialize(interp, None, &text, zone.as_ref()).0 {
        Some(time) => new_date(interp, class, time),
        None => Ok(Value::Bool(false)),
    }
}

fn no_null_bytes(interp: &Interp, args: &Args, index: usize, name: &str) -> Result<()> {
    if args.str(index).contains(&0) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} (${name}) must not contain any null bytes",
            args.function.name,
            index + 1
        )));
    }
    Ok(())
}

fn create_from_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = &args.function.name;
    let immutable = name.contains("immutable") || name.starts_with("DateTimeImmutable::");
    let class: &[u8] = if immutable { b"DateTimeImmutable" } else { b"DateTime" };
    no_null_bytes(interp, args, 1, "datetime")?;
    let zone = initial_zone(interp, args, 2)?;
    let Some(time) = initialize(interp, Some(&args.str(0)), &args.str(1), zone.as_ref()).0 else {
        return Ok(Value::Bool(false));
    };
    let object = called_object(interp, args, class)?;
    set_time(&object, time);
    Ok(Value::Object(object))
}

/// `createFromImmutable`, `createFromMutable` and `createFromInterface`.
fn create_from_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class: &[u8] =
        if args.function.name.starts_with("DateTimeImmutable") { b"DateTimeImmutable" } else { b"DateTime" };
    let Some(source) = args.object(0) else {
        return Ok(Value::Null);
    };
    let time = time_of(interp, &source)?;
    let object = called_object(interp, args, class)?;
    set_time(&object, time);
    Ok(Value::Object(object))
}

/// A float as `%g` writes it.
fn general(value: f64) -> String {
    if value.is_nan() {
        return "NAN".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-INF" } else { "INF" }.into();
    }
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.into() };
    if !(-4..6).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    } else {
        trim(&format!("{value:.*}", (5 - exponent) as usize))
    }
}

/// The moment `ts` in UTC, as `@ts` gives it.
fn time_from_timestamp(ts: i64, us: i64) -> Time {
    let mut time = Time { zone_type: ZONETYPE_OFFSET, ..Time::default() };
    unixtime2gmt(&mut time, ts);
    update_ts(&mut time, None);
    time.is_localtime = true;
    time.have_zone = 1;
    time.us = us;
    time
}

fn create_from_timestamp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class: &[u8] =
        if args.function.name.starts_with("DateTimeImmutable") { b"DateTimeImmutable" } else { b"DateTime" };
    let (seconds, micro) = match args.get(0) {
        Value::Float(value) => {
            let range = |interp: &Interp| {
                interp.throw_new(
                    "DateRangeError",
                    format!(
                        "{}(): Argument #1 ($timestamp) must be a finite number between {} and {}.999999, {} given",
                        args.function.name,
                        i64::MIN,
                        i64::MAX,
                        general(value)
                    ),
                )
            };
            let whole = value.trunc();
            if whole.is_nan() || whole < i64::MIN as f64 || whole >= i64::MAX as f64 {
                return Err(range(interp));
            }
            let mut seconds = whole as i64;
            let mut micro = ((value % 1.0) * 1e6).round() as i64;
            if micro.abs() == 1_000_000 {
                seconds += micro.signum();
                micro = 0;
            }
            if micro < 0 {
                seconds = match seconds.checked_sub(1) {
                    Some(seconds) => seconds,
                    None => return Err(range(interp)),
                };
                micro += 1_000_000;
            }
            (seconds, micro)
        }
        _ => (args.int(0), 0),
    };
    let object = called_object(interp, args, class)?;
    set_time(&object, time_from_timestamp(seconds, micro));
    Ok(Value::Object(object))
}

/// The properties a date shows.
pub fn properties(time: &Time) -> Array {
    let mut out = Array::new();
    out.set_str("date", Value::str(format::format(b"x-m-d H:i:s.u", time, true)));
    if time.is_localtime {
        out.set_str("timezone_type", i64::from(time.zone_type));
        let zone = match time.zone_type {
            ZONETYPE_ID => time.tz_name().to_string(),
            ZONETYPE_OFFSET => format::offset_name(time.z),
            _ => time.tz_abbr.clone(),
        };
        out.set_str("timezone", Value::from(zone));
    }
    out
}

/// The time that the shown properties describe.
fn from_properties(interp: &Interp, data: &Array) -> Option<Time> {
    let (Value::String(date), Value::Int(kind), Value::String(zone)) =
        (data.get_str("date")?, data.get_str("timezone_type")?, data.get_str("timezone")?)
    else {
        return None;
    };
    match u8::try_from(kind).ok()? {
        ZONETYPE_OFFSET | ZONETYPE_ABBR => {
            let text = [date.as_slice(), b" ", &zone].concat();
            initialize(interp, None, &text, None).0
        }
        ZONETYPE_ID => {
            let tz = TzInfo::find(&String::from_utf8_lossy(&zone))?;
            initialize(interp, None, &date, Some(&ZoneValue::Id(tz))).0
        }
        _ => None,
    }
}

fn base_name(args: &Args) -> &'static str {
    if args.function.name.starts_with("DateTimeImmutable") { "DateTimeImmutable" } else { "DateTime" }
}

fn invalid(interp: &Interp, class: &str) -> crate::control::Unwind {
    interp.error(format!("Invalid serialization data for {class} object"))
}

fn set_state(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = base_name(args);
    match from_properties(interp, &args.array(0)) {
        Some(time) => new_date(interp, class.as_bytes(), time),
        None => Err(invalid(interp, class)),
    }
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let time = time_of(interp, &object)?;
    Ok(Value::array(super::with_properties(&object, properties(&time))))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let data = args.array(0);
    match from_properties(interp, &data) {
        Some(time) => set_time(&object, time),
        None => return Err(invalid(interp, base_name(args))),
    }
    super::restore_properties(interp, &object, &data, &["date", "timezone_type", "timezone"])?;
    Ok(Value::Null)
}

fn wakeup(interp: &Interp, args: &mut Args) -> Result<Value> {
    super::deprecated_wakeup(interp, args)?;
    let (object, _) = subject(interp, args)?;
    let data = object.props.borrow().clone();
    match from_properties(interp, &data) {
        Some(time) => set_time(&object, time),
        None => return Err(invalid(interp, base_name(args))),
    }
    Ok(Value::Null)
}

fn format_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    let time = time_of(interp, &object)?;
    Ok(Value::str(format::format(&args.str(first), &time, time.is_localtime)))
}

/// The object a changing method works on: this one, or for an immutable one a
/// clone.
fn target(interp: &Interp, object: Object) -> Result<Object> {
    if !is_immutable(interp, &object) {
        return Ok(object);
    }
    let scope = Some(object.class_id());
    Ok(match interp.clone_value(Value::Object(object.clone()), None, scope)? {
        Value::Object(copy) => copy,
        _ => object,
    })
}

/// Changes the time of the subject (or of its clone) and returns that object.
fn change(interp: &Interp, args: &mut Args, apply: impl FnOnce(&mut Time, &Args, usize)) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    time_of(interp, &object)?;
    let object = target(interp, object)?;
    let mut time = time_of(interp, &object)?;
    apply(&mut time, args, first);
    set_time(&object, time);
    Ok(Value::Object(object))
}

/// Applies a text such as "+1 day" or "noon" to a time.
fn modify_time(time: &mut Time, parsed: &Time) {
    time.relative = parsed.relative.clone();
    time.have_relative = parsed.have_relative;
    let fields = [(&mut time.y, parsed.y), (&mut time.m, parsed.m), (&mut time.d, parsed.d)];
    for (field, value) in fields {
        if value != UNSET {
            *field = value;
        }
    }
    if parsed.h != UNSET {
        time.h = parsed.h;
        time.i = if parsed.i != UNSET { parsed.i } else { 0 };
        time.s = if parsed.i != UNSET && parsed.s != UNSET { parsed.s } else { 0 };
    }
    if parsed.us != UNSET {
        time.us = parsed.us;
    }
    // "@0" style texts move the time to UTC.
    let epoch = (parsed.y, parsed.m, parsed.d, parsed.h, parsed.i, parsed.s, parsed.us) == (1970, 1, 1, 0, 0, 0, 0);
    if epoch && parsed.have_zone != 0 && parsed.zone_type == ZONETYPE_OFFSET && parsed.z == 0 && parsed.dst == 0 {
        set_timezone_from_offset(time, 0);
    }
    update_ts(time, None);
    update_from_sse(time);
    time.have_relative = false;
    time.relative = RelTime::default();
}

fn modify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    time_of(interp, &object)?;
    let is_function = args.this.is_none();
    let object = target(interp, object)?;
    let text = args.str(first);
    let (parsed, messages) = super::strtotime(interp, &text);
    super::set_last_errors(interp, &messages);
    if messages.error_count > 0 {
        let what = format!("{}(): Failed to parse time string", args.function.name);
        let message = parse_failure(&what, &text, &messages);
        if is_function {
            interp.warning(message)?;
            return Ok(Value::Bool(false));
        }
        return Err(interp.throw_new("DateMalformedStringException", message));
    }
    let mut time = time_of(interp, &object)?;
    modify_time(&mut time, &parsed);
    set_time(&object, time);
    Ok(Value::Object(object))
}

/// `add` and `sub`.
fn add_or_subtract(interp: &Interp, args: &mut Args, sign: i64) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    time_of(interp, &object)?;
    let is_function = args.this.is_none();
    let object = target(interp, object)?;
    let Some(interval_object) = args.object(first) else {
        return Ok(Value::Null);
    };
    let (rel, civil) = interval::current(interp, &interval_object)?;
    if sign < 0 && (rel.have_weekday_relative || rel.have_special_relative) {
        let message = format!(
            "{}(): Only non-special relative time specifications are supported for subtraction",
            args.function.name
        );
        if is_function {
            interp.warning(message)?;
            return Ok(Value::Object(object));
        }
        return Err(interp.throw_new("DateInvalidOperationException", message));
    }
    let time = time_of(interp, &object)?;
    let changed = if civil { add(&time, &rel, sign) } else { add_wall(&time, &rel, sign) };
    set_time(&object, changed);
    Ok(Value::Object(object))
}

fn add_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    add_or_subtract(interp, args, 1)
}

fn sub_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    add_or_subtract(interp, args, -1)
}

fn get_timezone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let time = time_of(interp, &object)?;
    match ZoneValue::of(&time) {
        Some(zone) if time.is_localtime => timezone::new_zone(interp, zone),
        _ => Ok(Value::Bool(false)),
    }
}

fn set_timezone_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first) = subject(interp, args)?;
    let Some(zone) = zone_argument(interp, args, first)? else {
        return Ok(Value::Null);
    };
    change(interp, args, |time, _, _| {
        match &zone {
            ZoneValue::Offset(offset) => set_timezone_from_offset(time, *offset),
            ZoneValue::Abbreviation { offset, dst, name } => set_timezone_from_abbr(time, *offset, *dst, name),
            ZoneValue::Id(tz) => set_timezone(time, tz.clone()),
        }
        unixtime2local(time, time.sse);
    })
}

fn get_offset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let time = time_of(interp, &object)?;
    Ok(Value::Int(if time.is_localtime { format::offset_of(&time).seconds } else { 0 }))
}

fn set_time_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    change(interp, args, |time, args, first| {
        time.h = args.int(first);
        time.i = args.int(first + 1);
        time.s = args.int_or(first + 2, 0);
        time.us = args.int_or(first + 3, 0);
        update_ts(time, None);
        update_from_sse(time);
    })
}

fn set_date(interp: &Interp, args: &mut Args) -> Result<Value> {
    change(interp, args, |time, args, first| {
        time.y = args.int(first);
        time.m = args.int(first + 1);
        time.d = args.int(first + 2);
        update_ts(time, None);
        update_ts(time, None);
    })
}

fn set_iso_date(interp: &Interp, args: &mut Args) -> Result<Value> {
    change(interp, args, |time, args, first| {
        time.y = args.int(first);
        (time.m, time.d) = (1, 1);
        time.relative = RelTime {
            d: super::timelib::calendar::daynr_from_weeknr(time.y, args.int(first + 1), args.int_or(first + 2, 1)),
            ..RelTime::default()
        };
        time.have_relative = true;
        update_ts(time, None);
    })
}

fn set_timestamp(interp: &Interp, args: &mut Args) -> Result<Value> {
    change(interp, args, |time, args, first| {
        unixtime2local(time, args.int(first));
        update_ts(time, None);
        time.us = 0;
    })
}

fn set_microsecond(interp: &Interp, args: &mut Args) -> Result<Value> {
    let micro = args.int(0);
    if !(0..=999_999).contains(&micro) {
        return Err(interp.throw_new(
            "DateRangeError",
            format!("{}(): Argument #1 ($microsecond) must be between 0 and 999999, {micro} given", args.function.name),
        ));
    }
    change(interp, args, |time, _, _| time.us = micro)
}

fn get_timestamp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    Ok(Value::Int(time_of(interp, &object)?.sse))
}

fn get_microsecond(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    Ok(Value::Int(time_of(interp, &object)?.us))
}

fn diff(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    let Some(other) = args.object(first) else {
        return Ok(Value::Null);
    };
    let one = time_of(interp, &object)?;
    let two = time_of(interp, &other)?;
    let mut rel = difference(&one, &two);
    if args.bool(first + 1) {
        rel.invert = false;
    }
    interval::new_interval(interp, rel, true)
}

/// The array of `date_parse` and `date_parse_from_format`.
fn parsed_array(time: &Time, messages: &Messages) -> Value {
    let field = |value: i64| if value == UNSET { Value::Bool(false) } else { Value::Int(value) };
    let mut out = Array::new();
    out.set_str("year", field(time.y));
    out.set_str("month", field(time.m));
    out.set_str("day", field(time.d));
    out.set_str("hour", field(time.h));
    out.set_str("minute", field(time.i));
    out.set_str("second", field(time.s));
    let fraction = if time.us == UNSET { Value::Bool(false) } else { Value::Float(time.us as f64 / 1e6) };
    out.set_str("fraction", fraction);
    add_messages(&mut out, messages);
    out.set_str("is_localtime", time.is_localtime);
    if time.is_localtime {
        out.set_str("zone_type", field(i64::from(time.zone_type)));
        match time.zone_type {
            ZONETYPE_OFFSET => {
                out.set_str("zone", field(time.z));
                out.set_str("is_dst", time.dst != 0);
            }
            ZONETYPE_ID => {
                if !time.tz_abbr.is_empty() {
                    out.set_str("tz_abbr", Value::from(time.tz_abbr.clone()));
                }
                if time.tz.is_some() {
                    out.set_str("tz_id", Value::from(time.tz_name().to_string()));
                }
            }
            ZONETYPE_ABBR => {
                out.set_str("zone", field(time.z));
                out.set_str("is_dst", time.dst != 0);
                out.set_str("tz_abbr", Value::from(time.tz_abbr.clone()));
            }
            _ => {}
        }
    }
    if time.have_relative {
        let r = &time.relative;
        let mut relative = Array::new();
        for (name, value) in [("year", r.y), ("month", r.m), ("day", r.d), ("hour", r.h), ("minute", r.i), ("second", r.s)]
        {
            relative.set_str(name, value);
        }
        if r.have_weekday_relative {
            relative.set_str("weekday", r.weekday);
        }
        if r.have_special_relative && r.special_type == super::timelib::SPECIAL_WEEKDAY {
            relative.set_str("weekdays", r.special_amount);
        }
        if r.first_last_day_of != 0 {
            let name = if r.first_last_day_of == FIRST_DAY_OF_MONTH { "first_day_of_month" } else { "last_day_of_month" };
            relative.set_str(name, true);
        }
        out.set_str("relative", Value::array(relative));
    }
    Value::array(out)
}

fn add_messages(out: &mut Array, messages: &Messages) {
    let list = |messages: &[Message]| {
        let mut array = Array::new();
        for message in messages {
            array.set(Key::Int(message.position), Value::str(message.text.as_bytes()));
        }
        Value::array(array)
    };
    out.set_str("warning_count", messages.warning_count as i64);
    out.set_str("warnings", list(&messages.warnings));
    out.set_str("error_count", messages.error_count as i64);
    out.set_str("errors", list(&messages.errors));
}

fn date_parse(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (time, messages) = super::strtotime(interp, &args.str(0));
    Ok(parsed_array(&time, &messages))
}

fn date_parse_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    no_null_bytes(interp, args, 1, "datetime")?;
    let (time, messages) = parse_from_format(&args.str(0), &args.str(1));
    Ok(parsed_array(&time, &messages))
}

fn get_last_errors(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let globals = interp.state::<super::Globals>();
    Ok(match &*globals.last_errors.borrow() {
        Some(messages) => {
            let mut out = Array::new();
            add_messages(&mut out, messages);
            Value::array(out)
        }
        None => Value::Bool(false),
    })
}

pub fn functions(table: &mut Table) {
    table.add("date_create", create);
    table.add("date_create_immutable", create);
    table.add("date_create_from_format", create_from_format);
    table.add("date_create_immutable_from_format", create_from_format);
    table.add("date_parse", date_parse);
    table.add("date_parse_from_format", date_parse_format);
    table.add("date_get_last_errors", get_last_errors);
    table.add("date_format", format_method);
    table.add("date_modify", modify);
    table.add("date_add", add_method);
    table.add("date_sub", sub_method);
    table.add("date_timezone_get", get_timezone);
    table.add("date_timezone_set", set_timezone_method);
    table.add("date_offset_get", get_offset);
    table.add("date_diff", diff);
    table.add("date_time_set", set_time_method);
    table.add("date_date_set", set_date);
    table.add("date_isodate_set", set_iso_date);
    table.add("date_timestamp_set", set_timestamp);
    table.add("date_timestamp_get", get_timestamp);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let shared: [(&str, &str, usize, Handler); 24] = [
        ("__construct", "datetime:string:o;timezone:?DateTimeZone:o", 0, construct),
        ("__serialize", "", 0, serialize),
        ("__unserialize", "data:array:", 1, unserialize),
        ("__wakeup", "", 0, wakeup),
        ("__set_state", "array:array:", 1, set_state),
        ("createFromFormat", "format:string:;datetime:string:;timezone:?DateTimeZone:o", 2, create_from_format),
        ("createFromTimestamp", "timestamp:int|float:", 1, create_from_timestamp),
        ("createFromInterface", "object:DateTimeInterface:", 1, create_from_object),
        ("getLastErrors", "", 0, get_last_errors),
        ("format", "format:string:", 1, format_method),
        ("modify", "modifier:string:", 1, modify),
        ("add", "interval:DateInterval:", 1, add_method),
        ("sub", "interval:DateInterval:", 1, sub_method),
        ("getTimezone", "", 0, get_timezone),
        ("setTimezone", "timezone:DateTimeZone:", 1, set_timezone_method),
        ("getOffset", "", 0, get_offset),
        ("getMicrosecond", "", 0, get_microsecond),
        ("setTime", "hour:int:;minute:int:;second:int:o;microsecond:int:o", 2, set_time_method),
        ("setDate", "year:int:;month:int:;day:int:", 3, set_date),
        ("setISODate", "year:int:;week:int:;dayOfWeek:int:o", 2, set_iso_date),
        ("setTimestamp", "timestamp:int:", 1, set_timestamp),
        ("setMicrosecond", "microsecond:int:", 1, set_microsecond),
        ("getTimestamp", "", 0, get_timestamp),
        ("diff", "targetObject:DateTimeInterface:;absolute:bool:o", 1, diff),
    ];
    let mut insert = |name: String, params: &str, required: usize, handler: Handler| {
        table.insert(name.clone(), Rc::new(method(&name, params, required, handler)));
    };
    for class in ["DateTime", "DateTimeImmutable"] {
        for (name, params, required, handler) in shared {
            insert(format!("{class}::{name}"), params, required, handler);
        }
    }
    insert("DateTime::createFromImmutable".into(), "object:DateTimeImmutable:", 1, create_from_object);
    insert("DateTimeImmutable::createFromMutable".into(), "object:DateTime:", 1, create_from_object);
}
