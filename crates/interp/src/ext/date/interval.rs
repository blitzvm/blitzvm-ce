//! DateInterval. Its fields y, m, d, h, i, s, f, invert and days are ordinary
//! properties; the rest of the interval is kept inside the object.
//
// The behaviour and messages follow `ext/date/php_date.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Derick Rethans.

use super::timelib::interval::difference;
use super::timelib::scan::Messages;
use super::timelib::tm::update_ts;
use super::timelib::{RelTime, UNSET};
use super::{called_object, set_properties, state, subject};
use crate::builtin::{Args, Builtin, Handler, Table, method};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Str, Value};
use indexmap::IndexMap;
use std::rc::Rc;

const FIELDS: [&str; 9] = ["y", "m", "d", "h", "i", "s", "f", "invert", "days"];

pub struct IntervalState {
    rel: RelTime,
    /// Made from a difference or from relative words, which are added to the
    /// calendar fields; else from an ISO 8601 duration.
    civil: bool,
    /// The text of `createFromDateString`.
    from_string: Option<Str>,
}

/// Gives an object the interval.
fn set_interval(object: &Object, rel: RelTime, civil: bool, from_string: Option<Str>) {
    let days = if rel.days == UNSET { Value::Bool(false) } else { Value::Int(rel.days) };
    set_properties(
        object,
        [
            ("y", Value::Int(rel.y)),
            ("m", Value::Int(rel.m)),
            ("d", Value::Int(rel.d)),
            ("h", Value::Int(rel.h)),
            ("i", Value::Int(rel.i)),
            ("s", Value::Int(rel.s)),
            ("f", Value::Float(rel.us as f64 / 1e6)),
            ("invert", Value::Int(i64::from(rel.invert))),
            ("days", days),
            ("from_string", Value::Bool(from_string.is_some())),
        ],
    );
    if let Some(text) = &from_string {
        set_properties(object, [("date_string", Value::String(text.clone()))]);
    }
    object.set_internal(Rc::new(IntervalState { rel, civil, from_string }));
    object.set_order(order);
}

/// Intervals have no order.
fn order(a: &Object, b: &Object) -> Option<Option<std::cmp::Ordering>> {
    b.internal::<IntervalState>().and(a.internal::<IntervalState>()).map(|_| None)
}

/// An interval, too, shows what a subclass or a script added before its own
/// properties.
pub fn fields_last(object: &Object, shown: &mut Array) {
    if object.internal::<IntervalState>().is_some() {
        super::move_to_end(shown, &OWN);
    }
}

/// An interval made from words shows only those.
pub fn hide_fields(object: &Object, shown: &mut Array) {
    if object.internal::<IntervalState>().is_some_and(|s| s.from_string.is_some()) {
        for name in FIELDS {
            shown.remove(&Key::from_bytes(name.as_bytes()));
        }
    }
}

pub fn new_interval(interp: &Interp, rel: RelTime, civil: bool) -> Result<Value> {
    let object = interp.new_internal_object(b"DateInterval")?;
    set_interval(&object, rel, civil, None);
    Ok(Value::Object(object))
}

/// What a write to one of the fields stores: the fields hold numbers
/// (date_interval_write_property).
pub fn field_value(object: &Object, name: &[u8], value: Value) -> Value {
    if object.internal::<IntervalState>().is_none() {
        return value;
    }
    match name {
        b"y" | b"m" | b"d" | b"h" | b"i" | b"s" | b"invert" => Value::Int(blitz_runtime::convert::to_int(&value)),
        b"f" => Value::Float(blitz_runtime::convert::to_float(&value)),
        _ => value,
    }
}

/// The interval as the object now shows it, and whether it is civil.
pub fn current(interp: &Interp, object: &Object) -> Result<(RelTime, bool)> {
    let kept = state::<IntervalState>(interp, object)?;
    let mut rel = kept.rel.clone();
    let get = |name: &str| object.props.borrow().get_str(name);
    let int = |name: &str, old: i64| get(name).map_or(old, |v| blitz_runtime::convert::to_int(&v));
    rel.y = int("y", rel.y);
    rel.m = int("m", rel.m);
    rel.d = int("d", rel.d);
    rel.h = int("h", rel.h);
    rel.i = int("i", rel.i);
    rel.s = int("s", rel.s);
    if let Some(f) = get("f") {
        rel.us = (blitz_runtime::convert::to_float(&f) * 1_000_000.0) as i64;
    }
    rel.invert = int("invert", i64::from(rel.invert)) != 0;
    Ok((rel, kept.civil))
}

/// `P1Y2M3DT4H5M6S`, or two dates with a slash between them.
fn from_specification(interp: &Interp, text: &[u8]) -> Result<RelTime> {
    let failure = |message: &str| {
        let text = String::from_utf8_lossy(text);
        interp.throw_new("DateMalformedIntervalStringException", format!("{message} ({text})"))
    };
    let (parsed, messages) = super::iso_interval(interp, text);
    if messages.error_count > 0 {
        return Err(failure("Unknown or bad format"));
    }
    if let Some(period) = parsed.period {
        return Ok(period);
    }
    match (parsed.begin, parsed.end) {
        (Some(mut begin), Some(mut end)) => {
            update_ts(&mut begin, None);
            update_ts(&mut end, None);
            Ok(difference(&begin, &end))
        }
        _ => Err(failure("Failed to parse interval")),
    }
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let rel = from_specification(interp, &args.str(0))?;
    set_interval(&object, rel, false, None);
    Ok(Value::Null)
}

/// Why a text is no interval, if it is not.
fn from_words(interp: &Interp, text: &[u8]) -> std::result::Result<RelTime, (Vec<u8>, Messages)> {
    let (time, messages) = super::strtotime(interp, text);
    let shown = String::from_utf8_lossy(text);
    if messages.error_count > 0 {
        return Err((super::datetime::parse_failure("Unknown or bad format", text, &messages), messages));
    }
    if time.have_date || time.have_time != 0 || time.have_zone != 0 {
        return Err((format!("String '{shown}' contains non-relative elements").into_bytes(), messages));
    }
    Ok(time.relative)
}

fn create_from_date_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let is_method = args.function.name.contains("::");
    match from_words(interp, &text) {
        Ok(rel) => {
            let object = called_object(interp, args, b"DateInterval")?;
            set_interval(&object, rel, true, Some(text));
            Ok(Value::Object(object))
        }
        Err((message, _)) => {
            if is_method {
                return Err(interp.throw_new("DateMalformedIntervalStringException", message));
            }
            interp.warning([b"date_interval_create_from_date_string(): ".as_slice(), &message].concat())?;
            Ok(Value::Bool(false))
        }
    }
}

fn format_text(format: &[u8], t: &RelTime) -> Vec<u8> {
    let mut out = Vec::new();
    let mut percent = false;
    for &letter in format {
        if !percent {
            if letter == b'%' {
                percent = true;
            } else {
                out.push(letter);
            }
            continue;
        }
        percent = false;
        let text = match letter {
            b'Y' => format!("{:02}", t.y as i32),
            b'y' => format!("{}", t.y as i32),
            b'M' => format!("{:02}", t.m as i32),
            b'm' => format!("{}", t.m as i32),
            b'D' => format!("{:02}", t.d as i32),
            b'd' => format!("{}", t.d as i32),
            b'H' => format!("{:02}", t.h as i32),
            b'h' => format!("{}", t.h as i32),
            b'I' => format!("{:02}", t.i as i32),
            b'i' => format!("{}", t.i as i32),
            b'S' => format!("{:02}", t.s),
            b's' => format!("{}", t.s),
            b'F' => format!("{:06}", t.us),
            b'f' => format!("{}", t.us),
            b'a' if t.days as i32 != UNSET as i32 => format!("{}", t.days as i32),
            b'a' => "(unknown)".into(),
            b'r' => if t.invert { "-" } else { "" }.into(),
            b'R' => if t.invert { "-" } else { "+" }.into(),
            b'%' => "%".into(),
            other => {
                out.extend([b'%', other]);
                continue;
            }
        };
        out.extend_from_slice(text.as_bytes());
    }
    out
}

fn format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    let (mut rel, _) = current(interp, &object)?;
    if let Some(days) = object.props.borrow().get_str("days") {
        rel.days = if matches!(days, Value::Bool(false)) { UNSET } else { blitz_runtime::convert::to_int(&days) };
    }
    Ok(Value::str(format_text(&args.str(first), &rel)))
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    state::<IntervalState>(interp, &object)?;
    // The interval's own entries first, then what a subclass added.
    let shown = super::shown_properties(&object);
    let mut own = Array::new();
    for name in OWN {
        if let Some(value) = shown.get_str(name) {
            own.set_str(name, value);
        }
    }
    for (key, value) in shown.pairs() {
        if !OWN.iter().any(|name| key == Key::from_bytes(name.as_bytes())) {
            own.set(key, value);
        }
    }
    Ok(Value::array(own))
}

/// Restores an interval from what `__serialize` wrote.
fn from_properties(interp: &Interp, object: &Object, data: &Array) -> Result<()> {
    if let Some(Value::String(text)) = data.get_str("date_string") {
        let (time, messages) = super::strtotime(interp, &text);
        if let Some(error) = messages.errors.first() {
            let character = if error.character == 0 { ' ' } else { char::from(error.character) };
            return Err(interp.error(format!(
                "Unknown or bad format ({}) at position {} ({character}) while unserializing: {}",
                String::from_utf8_lossy(&text),
                error.position,
                error.text
            )));
        }
        set_interval(object, time.relative, true, Some(text));
        return Ok(());
    }
    let int = |name: &str, default: i64| match data.get_str(name) {
        Some(value @ (Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::String(_))) => {
            blitz_runtime::convert::to_int(&value)
        }
        _ => default,
    };
    let days = match data.get_str("days") {
        Some(Value::Bool(false)) => UNSET,
        _ => int("days", -1),
    };
    // Seconds as a float, kept as microseconds; zend_dval_to_lval warns of
    // one that no int holds.
    let us = data.get_str("f").map_or(0.0, |f| blitz_runtime::convert::to_float(&f) * 1_000_000.0);
    interp.check_int_range(us)?;
    let rel = RelTime {
        y: int("y", -1),
        m: int("m", -1),
        d: int("d", -1),
        h: int("h", -1),
        i: int("i", -1),
        s: int("s", -1),
        us: us as i64,
        weekday: int("weekday", -1),
        weekday_behavior: int("weekday_behavior", -1),
        first_last_day_of: int("first_last_day_of", -1) as u8,
        invert: int("invert", 0) != 0,
        days,
        special_type: int("special_type", 0) as u8,
        special_amount: int("special_amount", 0),
        have_weekday_relative: int("have_weekday_relative", 0) != 0,
        have_special_relative: int("have_special_relative", 0) != 0,
    };
    set_interval(object, rel, int("civil_or_wall", 1) == 1, None);
    Ok(())
}

const OWN: [&str; 17] = [
    "y", "m", "d", "h", "i", "s", "f", "invert", "days", "from_string", "date_string", "weekday",
    "weekday_behavior", "first_last_day_of", "special_type", "special_amount", "civil_or_wall",
];

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let data = args.array(0);
    from_properties(interp, &object, &data)?;
    super::restore_properties(interp, &object, &data, &OWN)?;
    Ok(Value::Null)
}

fn wakeup(interp: &Interp, args: &mut Args) -> Result<Value> {
    super::deprecated_wakeup(interp, args)?;
    let (object, _) = subject(interp, args)?;
    let data = object.props.borrow().clone();
    from_properties(interp, &object, &data)?;
    Ok(Value::Null)
}

fn set_state(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = interp.new_internal_object(b"DateInterval")?;
    from_properties(interp, &object, &args.array(0))?;
    Ok(Value::Object(object))
}

pub fn functions(table: &mut Table) {
    table.add("date_interval_create_from_date_string", create_from_date_string);
    table.add("date_interval_format", format);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, &str, usize, Handler); 7] = [
        ("__construct", "duration:string:", 1, construct),
        ("createFromDateString", "datetime:string:", 1, create_from_date_string),
        ("format", "format:string:", 1, format),
        ("__serialize", "", 0, serialize),
        ("__unserialize", "data:array:", 1, unserialize),
        ("__wakeup", "", 0, wakeup),
        ("__set_state", "array:array:", 1, set_state),
    ];
    for (name, params, required, handler) in methods {
        let name = format!("DateInterval::{name}");
        table.insert(name.clone(), Rc::new(method(&name, params, required, handler)));
    }
}
