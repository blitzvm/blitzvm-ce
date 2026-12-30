//! Time\Duration. A duration is its three properties; here it is worked with
//! as a signed number of nanoseconds.
//
// The behaviour and messages follow `ext/date/time_duration.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md).

use super::{set_properties, subject};
use crate::builtin::{Args, Builtin, Handler, method};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Key, Object, Value};
use indexmap::IndexMap;
use std::cmp::Ordering;
use std::rc::Rc;

const SECOND: i128 = 1_000_000_000;
const MAX_SECONDS: i128 = 9_223_372_035;

/// The nanoseconds of a duration object.
fn length(object: &Object) -> i128 {
    let get = |name: &str| object.props.borrow().get_str(name);
    let number = |name: &str| match get(name) {
        Some(Value::Int(value)) => i128::from(value),
        _ => 0,
    };
    let total = number("seconds") * SECOND + number("nanoseconds");
    if matches!(get("negative"), Some(Value::Bool(true))) { -total } else { total }
}

fn order(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    Some(Some(length(a).cmp(&length(b))))
}

fn out_of_range(interp: &Interp) -> Unwind {
    interp.throw_new(
        "Time\\TimeException",
        "The maximum representable range is 9_223_372_035 seconds (roughly 292 years)",
    )
}

/// Gives an object the duration, if it is one that can be held.
fn fill(interp: &Interp, object: &Object, total: i128) -> Result<()> {
    let seconds = total.unsigned_abs() / SECOND.unsigned_abs();
    if seconds > MAX_SECONDS.unsigned_abs() {
        return Err(out_of_range(interp));
    }
    set_properties(
        object,
        [
            ("seconds", Value::Int(seconds as i64)),
            ("nanoseconds", Value::Int((total.unsigned_abs() % SECOND.unsigned_abs()) as i64)),
            ("negative", Value::Bool(total < 0)),
        ],
    );
    object.set_order(order);
    Ok(())
}

fn new_duration(interp: &Interp, total: i128) -> Result<Value> {
    let object = interp.new_internal_object(b"Time\\Duration")?;
    fill(interp, &object, total)?;
    Ok(Value::Object(object))
}

/// An argument that may not be negative.
fn natural(interp: &Interp, args: &Args, index: usize, name: &str) -> Result<i128> {
    let value = args.int_or(index, 0);
    if value < 0 {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} (${name}) must be greater than or equal to 0",
            args.function.name,
            index + 1
        )));
    }
    Ok(i128::from(value))
}

fn from_seconds(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seconds = natural(interp, args, 0, "seconds")?;
    let nanoseconds = natural(interp, args, 1, "nanoseconds")?;
    if nanoseconds >= SECOND {
        return Err(interp.value_error(format!(
            "{}(): Argument #2 ($nanoseconds) must be less than 1_000_000_000",
            args.function.name
        )));
    }
    new_duration(interp, seconds * SECOND + nanoseconds)
}

/// The factories that count in one unit.
fn from_unit(interp: &Interp, args: &mut Args, name: &str, nanoseconds: i128) -> Result<Value> {
    let count = natural(interp, args, 0, name)?;
    new_duration(interp, count * nanoseconds)
}

fn from_nanoseconds(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_unit(interp, args, "nanoseconds", 1)
}

fn from_microseconds(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_unit(interp, args, "microseconds", 1_000)
}

fn from_milliseconds(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_unit(interp, args, "milliseconds", 1_000_000)
}

fn from_minutes(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_unit(interp, args, "minutes", 60 * SECOND)
}

fn from_hours(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_unit(interp, args, "hours", 3600 * SECOND)
}

/// The numbers before each of `designators`, which may each come once and in
/// that order; also says how many there were.
fn designated(mut text: &[u8], designators: &[u8]) -> Option<(Vec<i128>, usize)> {
    let mut values = Vec::new();
    let mut count = 0;
    for &designator in designators {
        let digits = text.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && text.get(digits) == Some(&designator) {
            // Too long a number is certainly out of range.
            let value = std::str::from_utf8(&text[..digits]).ok()?.parse::<i64>().unwrap_or(i64::MAX);
            values.push(i128::from(value));
            text = &text[digits + 1..];
            count += 1;
        } else {
            values.push(0);
        }
    }
    text.is_empty().then_some((values, count))
}

/// The length of `PT1H2M3S`.
fn time_part(text: &[u8]) -> Option<i128> {
    let (values, count) = designated(text.strip_prefix(b"PT")?, b"HMS")?;
    (count > 0).then(|| values[0] * 3600 * SECOND + values[1] * 60 * SECOND + values[2] * SECOND)
}

/// Whether the text is a period with years, months, weeks or days.
fn has_date_part(text: &[u8]) -> bool {
    let Some(rest) = text.strip_prefix(b"P") else {
        return false;
    };
    let (date, time) = match rest.iter().position(|&b| b == b'T') {
        Some(at) => (&rest[..at], &rest[at + 1..]),
        None => (rest, &rest[..0]),
    };
    designated(date, b"YMWD").is_some_and(|(_, count)| count > 0) && designated(time, b"HMS").is_some()
}

/// Why a text that is no duration is none.
fn reason(interp: &Interp, text: &[u8]) -> &'static str {
    if has_date_part(text) {
        return "may only contain the time (T) aspect";
    }
    let (parsed, messages) = super::iso_interval(interp, text);
    let plain = !text.contains(&0) && messages.error_count == 0;
    match (plain && parsed.begin.is_some(), parsed.period.is_some()) {
        (true, true) => "may only contain the period (P) aspect",
        (true, false) => "is missing the period (P) aspect",
        (false, _) => "could not be parsed",
    }
}

fn from_iso8601(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    match time_part(&text) {
        Some(total) => new_duration(interp, total),
        None => {
            let message = format!("The ISO 8601 duration string {}", reason(interp, &text));
            Err(interp.throw_new("Time\\TimeException", message))
        }
    }
}

fn this(interp: &Interp, args: &Args) -> Result<(Object, i128)> {
    let (object, _) = subject(interp, args)?;
    let total = length(&object);
    Ok((object, total))
}

fn other(args: &Args, index: usize) -> i128 {
    args.object(index).map_or(0, |o| length(&o))
}

fn negate(interp: &Interp, args: &mut Args) -> Result<Value> {
    new_duration(interp, -this(interp, args)?.1)
}

fn absolute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, total) = this(interp, args)?;
    if total >= 0 { Ok(Value::Object(object)) } else { new_duration(interp, -total) }
}

fn add(interp: &Interp, args: &mut Args) -> Result<Value> {
    new_duration(interp, this(interp, args)?.1 + other(args, 0))
}

fn sub(interp: &Interp, args: &mut Args) -> Result<Value> {
    new_duration(interp, this(interp, args)?.1 - other(args, 0))
}

fn multiply(interp: &Interp, args: &mut Args) -> Result<Value> {
    let total = this(interp, args)?.1;
    let factor = natural(interp, args, 0, "factor")?;
    match total.checked_mul(factor) {
        Some(product) => new_duration(interp, product),
        None => Err(out_of_range(interp)),
    }
}

fn divide(interp: &Interp, args: &mut Args) -> Result<Value> {
    let total = this(interp, args)?.1;
    let divisor = natural(interp, args, 0, "divisor")?;
    if divisor == 0 {
        return Err(interp.throw_new("DivisionByZeroError", "Division by zero"));
    }
    new_duration(interp, total / divisor)
}

fn compare(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(match other(args, 0).cmp(&other(args, 1)) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }))
}

/// Reads back the three properties; anything unusual is refused.
fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let data = args.array(0);
    let fresh = !matches!(object.props.borrow().get_str("seconds"), Some(Value::Int(_)));
    // A readonly property takes no reference, as object_properties_load says.
    let referenced = data.iter().find_map(|(key, slot)| match key {
        Key::Str(name)
            if matches!(name.as_slice(), b"seconds" | b"nanoseconds" | b"negative") && slot.shared_cell().is_some() =>
        {
            Some(String::from_utf8_lossy(name).into_owned())
        }
        _ => None,
    });
    if let Some(name) = referenced
        && fresh
    {
        let message = "Invalid serialization data for Time\\Duration object";
        let refused = interp.throw_new("Exception", message);
        let cause = interp.error(format!("Cannot indirectly modify readonly property Time\\Duration::${name}"));
        if let (Unwind::Throw(refused), Unwind::Throw(cause)) = (&refused, cause) {
            interp.chain_previous(refused, cause);
        }
        return Err(refused);
    }
    let read = || match (data.get_str("seconds")?, data.get_str("nanoseconds")?, data.get_str("negative")?) {
        (Value::Int(s @ 0..), Value::Int(n @ 0..=999_999_999), Value::Bool(negative)) if data.len() == 3 => {
            let total = i128::from(s) * SECOND + i128::from(n);
            let possible = i128::from(s) <= MAX_SECONDS && !(negative && total == 0);
            possible.then_some(if negative { -total } else { total })
        }
        _ => None,
    };
    match read() {
        Some(total) if fresh => fill(interp, &object, total)?,
        _ => {
            let message = "Invalid serialization data for Time\\Duration object";
            return Err(interp.throw_new("Exception", message));
        }
    }
    Ok(Value::Null)
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, &str, usize, Handler); 15] = [
        ("__unserialize", "data:array:", 1, unserialize),
        ("fromSeconds", "seconds:int:;nanoseconds:int:o", 1, from_seconds),
        ("fromNanoseconds", "nanoseconds:int:", 1, from_nanoseconds),
        ("fromMicroseconds", "microseconds:int:", 1, from_microseconds),
        ("fromMilliseconds", "milliseconds:int:", 1, from_milliseconds),
        ("fromMinutes", "minutes:int:", 1, from_minutes),
        ("fromHours", "hours:int:", 1, from_hours),
        ("fromIso8601DurationString", "specification:string:", 1, from_iso8601),
        ("negate", "", 0, negate),
        ("absolute", "", 0, absolute),
        ("add", "duration:Time\\Duration:", 1, add),
        ("sub", "duration:Time\\Duration:", 1, sub),
        ("multiplyBy", "factor:int:", 1, multiply),
        ("divideBy", "divisor:int:", 1, divide),
        ("compare", "a:Time\\Duration:;b:Time\\Duration:", 2, compare),
    ];
    for (name, params, required, handler) in methods {
        let name = format!("Time\\Duration::{name}");
        table.insert(name.clone(), Rc::new(method(&name, params, required, handler)));
    }
}
