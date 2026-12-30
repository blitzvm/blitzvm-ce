//! DatePeriod: a start, an interval, and an end or a number of times.
//
// The behaviour and messages follow `ext/date/php_date.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Derick Rethans.

use super::datetime::{self, DateState};
use super::timelib::tm::{update_from_sse, update_ts};
use super::timelib::{RelTime, Time};
use super::{called_object, interval, set_properties, state, subject};
use crate::builtin::{Args, Builtin, Handler, method};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;

const EXCLUDE_START_DATE: i64 = 1;
const INCLUDE_END_DATE: i64 = 2;
const MAX_RECURRENCES: i64 = i32::MAX as i64 - 8;

#[derive(Clone)]
struct PeriodState {
    /// Missing only in a period read back from data without one.
    start: Option<Time>,
    /// The class of the dates the period gives.
    class: &'static str,
    current: RefCell<Option<Time>>,
    end: Option<Time>,
    interval: RelTime,
    /// How many dates there are without an end, the first and last included.
    recurrences: i64,
    include_start: bool,
    include_end: bool,
}

fn date_class(interp: &Interp, object: &Object) -> &'static str {
    if interp.instance_of_name(object.class_id(), b"DateTimeImmutable") { "DateTimeImmutable" } else { "DateTime" }
}

fn date_value(interp: &Interp, class: &str, time: &Time) -> Result<Value> {
    let object = interp.new_internal_object(class.as_bytes())?;
    datetime::set_time(&object, time.clone());
    Ok(Value::Object(object))
}

/// Keeps the state and writes the public properties.
fn install(interp: &Interp, object: &Object, period: PeriodState) -> Result<()> {
    let date = |time: &Option<Time>| match time {
        Some(time) => date_value(interp, period.class, time),
        None => Ok(Value::Null),
    };
    let start = date(&period.start)?;
    let current = date(&period.current.borrow())?;
    let end = date(&period.end)?;
    let interval = interval::new_interval(interp, period.interval.clone(), true)?;
    set_properties(
        object,
        [
            ("start", start),
            ("current", current),
            ("end", end),
            ("interval", interval),
            ("recurrences", Value::Int(period.recurrences)),
            ("include_start_date", Value::Bool(period.include_start)),
            ("include_end_date", Value::Bool(period.include_end)),
        ],
    );
    object.set_internal(Rc::new(period));
    Ok(())
}

fn malformed(interp: &Interp, function: &str, what: &str, text: &[u8]) -> Unwind {
    let message = format!("{function}(): ISO interval must contain {what}, \"{}\" given", String::from_utf8_lossy(text));
    interp.throw_new("DateMalformedPeriodStringException", message)
}

/// Applies the options to a period read from the arguments.
fn finish(interp: &Interp, function: &str, mut period: PeriodState, options: i64) -> Result<PeriodState> {
    let count = period.recurrences;
    if period.end.is_none() && !(1..=MAX_RECURRENCES).contains(&count) {
        let message = format!(
            "{function}(): Recurrence count must be greater or equal to 1 and lower than {}",
            MAX_RECURRENCES + 1
        );
        return Err(interp.throw_new("DateMalformedPeriodStringException", message));
    }
    period.include_start = options & EXCLUDE_START_DATE == 0;
    period.include_end = options & INCLUDE_END_DATE != 0;
    period.recurrences = count.saturating_add(i64::from(period.include_start) + i64::from(period.include_end));
    if period.recurrences > MAX_RECURRENCES {
        let message = format!(
            "{function}(): Recurrence count must be greater or equal to 1 and lower than {} (including options)",
            MAX_RECURRENCES + 1
        );
        return Err(interp.throw_new("DateMalformedStringException", message));
    }
    Ok(period)
}

fn from_string(interp: &Interp, function: &str, text: &[u8], options: i64) -> Result<PeriodState> {
    let (parsed, messages) = super::iso_interval(interp, text);
    if messages.error_count > 0 {
        let message = format!("Unknown or bad format ({})", String::from_utf8_lossy(text));
        return Err(interp.throw_new("DateMalformedPeriodStringException", message));
    }
    let Some(mut start) = parsed.begin else {
        return Err(malformed(interp, function, "a start date", text));
    };
    let Some(interval) = parsed.period else {
        return Err(malformed(interp, function, "an interval", text));
    };
    let mut end = parsed.end;
    if end.is_none() && parsed.recurrences == 0 {
        return Err(malformed(interp, function, "an end date or a recurrence count", text));
    }
    update_ts(&mut start, None);
    if let Some(end) = &mut end {
        update_ts(end, None);
    }
    let period = PeriodState {
        start: Some(start),
        class: "DateTimeImmutable",
        current: RefCell::new(None),
        end,
        interval,
        recurrences: parsed.recurrences,
        include_start: true,
        include_end: false,
    };
    finish(interp, function, period, options)
}

/// The arguments of one of the forms of the constructor.
fn from_arguments(interp: &Interp, args: &Args) -> Result<PeriodState> {
    let wrong = || {
        interp.type_error(
            "DatePeriod::__construct() accepts (DateTimeInterface, DateInterval, int [, int]), or (DateTimeInterface, DateInterval, DateTime [, int]), or (string [, int]) as arguments",
        )
    };
    let int = |value: Value| match value {
        Value::Int(_) | Value::Float(_) | Value::Bool(_) => Some(blitz_runtime::convert::to_int(&value)),
        Value::String(text) => String::from_utf8_lossy(&text).trim().parse::<i64>().ok(),
        _ => None,
    };
    let options = |index: usize| {
        if args.len() <= index { Ok(0) } else { int(args.get(index)).ok_or_else(wrong) }
    };
    let text = match args.get(0) {
        Value::String(text) if args.len() <= 2 => Some(text),
        Value::Null if (1..=2).contains(&args.len()) => {
            interp.deprecated("DatePeriod::__construct(): Passing null to parameter #1 ($start) of type string is deprecated")?;
            Some(Default::default())
        }
        _ => None,
    };
    if let Some(text) = text {
        interp.deprecated(
            "Calling DatePeriod::__construct(string $isostr, int $options = 0) is deprecated, use DatePeriod::createFromISO8601String() instead",
        )?;
        return from_string(interp, "DatePeriod::__construct", &text, options(1)?);
    }
    let (Some(start), Some(step)) = (args.object(0), args.object(1)) else {
        return Err(wrong());
    };
    let is_date = |o: &Object| interp.instance_of_name(o.class_id(), b"DateTimeInterface");
    if args.len() < 3 || args.len() > 4 || !is_date(&start) || step.internal::<interval::IntervalState>().is_none() {
        return Err(wrong());
    }
    let initialized = |date: &Object| match date.internal::<DateState>() {
        Some(state) => Ok(state.0.clone()),
        None => Err(interp.throw_new(
            "DateObjectError",
            "Object of type DateTimeInterface has not been correctly initialized by calling parent::__construct() in its constructor",
        )),
    };
    let (end, recurrences) = match args.get(2) {
        Value::Object(end) if is_date(&end) => (Some(initialized(&end)?), 0),
        value => (None, int(value).ok_or_else(wrong)?),
    };
    let options = options(3)?;
    let period = PeriodState {
        start: Some(initialized(&start)?),
        class: date_class(interp, &start),
        current: RefCell::new(None),
        end,
        interval: interval::current(interp, &step)?.0,
        recurrences,
        include_start: true,
        include_end: false,
    };
    finish(interp, "DatePeriod::__construct", period, options)
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let period = from_arguments(interp, args)?;
    install(interp, &object, period)?;
    Ok(Value::Null)
}

fn create_from_iso8601_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = called_object(interp, args, b"DatePeriod")?;
    let options = args.int_or(1, 0);
    let period = from_string(interp, "DatePeriod::createFromISO8601String", &args.str(0), options)?;
    install(interp, &object, period)?;
    Ok(Value::Object(object))
}

fn period_of(interp: &Interp, args: &Args) -> Result<(Object, Rc<PeriodState>)> {
    let (object, _) = subject(interp, args)?;
    let period = state::<PeriodState>(interp, &object)?;
    Ok((object, period))
}

fn advance(time: &mut Time, interval: &RelTime) {
    time.have_relative = true;
    time.relative = interval.clone();
    update_ts(time, None);
    update_from_sse(time);
}

/// The date of step number `$step` of an iteration, or null past the last.
fn step(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    // The iterator names the built-in class, whatever the object's is.
    let Some(period) = object.internal::<PeriodState>() else {
        return Err(interp.throw_new(
            "DateObjectError",
            "Object of type DatePeriod has not been correctly initialized by calling parent::__construct() in its constructor",
        ));
    };
    let number = args.int(0);
    let mut time = match (number, period.current.borrow().clone()) {
        (0, _) | (_, None) => {
            let Some(mut start) = period.start.clone() else {
                return Ok(Value::Null);
            };
            if !period.include_start {
                advance(&mut start, &period.interval);
            }
            start
        }
        (_, Some(mut current)) => {
            advance(&mut current, &period.interval);
            current
        }
    };
    time.have_relative = false;
    *period.current.borrow_mut() = Some(time.clone());
    let current = date_value(interp, period.class, &time)?;
    set_properties(&object, [("current", current)]);
    let more = match &period.end {
        Some(end) => {
            let order = (time.sse, time.us).cmp(&(end.sse, end.us));
            order.is_lt() || (period.include_end && order.is_eq())
        }
        None => number < period.recurrences,
    };
    if more { date_value(interp, period.class, &time) } else { Ok(Value::Null) }
}

fn get_start_date(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, period) = period_of(interp, args)?;
    match &period.start {
        Some(start) => date_value(interp, period.class, start),
        None => Ok(Value::Null),
    }
}

fn get_end_date(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let Some(period) = object.internal::<PeriodState>() else {
        return Ok(Value::Null);
    };
    match &period.end {
        Some(end) => date_value(interp, period.class, end),
        None => Ok(Value::Null),
    }
}

fn get_date_interval(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, period) = period_of(interp, args)?;
    interval::new_interval(interp, period.interval.clone(), true)
}

fn get_recurrences(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let Some(period) = object.internal::<PeriodState>() else {
        return Ok(Value::Null);
    };
    let count = period.recurrences - i64::from(period.include_start) - i64::from(period.include_end);
    Ok(if count == 0 { Value::Null } else { Value::Int(count) })
}

const OWN: [&str; 7] = ["start", "current", "end", "interval", "recurrences", "include_start_date", "include_end_date"];

/// A period shows the properties of a subclass before its own.
pub fn fields_last(object: &Object, shown: &mut Array) {
    if object.internal::<PeriodState>().is_some() {
        super::move_to_end(shown, &OWN);
    }
}

/// Reads the seven properties into `period`, one after another, and stops at
/// the first that will not do: like php_date_period_initialize_from_hash,
/// nothing is rolled back. False if it stopped.
fn read_properties(interp: &Interp, data: &Array, period: &mut PeriodState) -> bool {
    fn read(interp: &Interp, data: &Array, period: &mut PeriodState) -> Option<()> {
        let date = |name: &str| match data.get_str(name)? {
            Value::Null => Some(None),
            Value::Object(o) => {
                let time = o.internal::<DateState>()?.0.clone();
                Some(Some((time, date_class(interp, &o))))
            }
            _ => None,
        };
        if let Some((start, class)) = date("start")? {
            period.start = Some(start);
            period.class = class;
        }
        // An end or a current date needs the class of the start.
        if let Some((end, _)) = date("end")? {
            period.start.as_ref()?;
            period.end = Some(end);
        }
        if let Some((current, _)) = date("current")? {
            period.start.as_ref()?;
            *period.current.borrow_mut() = Some(current);
        }
        let Value::Object(step) = data.get_str("interval")? else {
            return None;
        };
        step.internal::<interval::IntervalState>()?;
        period.interval = interval::current(interp, &step).ok()?.0;
        let Value::Int(recurrences @ 0..=0x7fff_ffff) = data.get_str("recurrences")? else {
            return None;
        };
        period.recurrences = recurrences;
        let Value::Bool(include_start) = data.get_str("include_start_date")? else {
            return None;
        };
        period.include_start = include_start;
        let Value::Bool(include_end) = data.get_str("include_end_date")? else {
            return None;
        };
        period.include_end = include_end;
        Some(())
    }
    read(interp, data, period).is_some()
}

fn blank() -> PeriodState {
    PeriodState {
        start: None,
        class: "DateTime",
        current: RefCell::new(None),
        end: None,
        interval: RelTime::default(),
        recurrences: 0,
        include_start: false,
        include_end: false,
    }
}

fn from_properties(interp: &Interp, data: &Array) -> Option<PeriodState> {
    let mut period = blank();
    read_properties(interp, data, &mut period).then_some(period)
}

fn invalid(interp: &Interp) -> Unwind {
    interp.error("Invalid serialization data for DatePeriod object")
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = period_of(interp, args)?;
    Ok(Value::array(object.props.borrow().clone()))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let data = args.array(0);
    let old = object.internal::<PeriodState>();
    let mut period = old.as_deref().map_or_else(blank, PeriodState::clone);
    if !read_properties(interp, &data, &mut period) {
        // What was read before the failure stays.
        if old.is_some() {
            install(interp, &object, period)?;
        }
        return Err(invalid(interp));
    }
    install(interp, &object, period)?;
    super::restore_properties(interp, &object, &data, &OWN)?;
    Ok(Value::Null)
}

fn wakeup(interp: &Interp, args: &mut Args) -> Result<Value> {
    super::deprecated_wakeup(interp, args)?;
    let (object, _) = subject(interp, args)?;
    let data = object.props.borrow().clone();
    let period = from_properties(interp, &data).ok_or_else(|| invalid(interp))?;
    install(interp, &object, period)?;
    Ok(Value::Null)
}

fn set_state(interp: &Interp, args: &mut Args) -> Result<Value> {
    let period = from_properties(interp, &args.array(0)).ok_or_else(|| invalid(interp))?;
    let object = interp.new_internal_object(b"DatePeriod")?;
    install(interp, &object, period)?;
    Ok(Value::Object(object))
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, &str, usize, Handler); 11] = [
        ("__construct", "start:mixed:o;interval:mixed:o;end:mixed:o;options:mixed:o", 0, construct),
        ("createFromISO8601String", "specification:string:;options:int:o", 1, create_from_iso8601_string),
        ("__step", "step:int:", 1, step),
        ("getStartDate", "", 0, get_start_date),
        ("getEndDate", "", 0, get_end_date),
        ("getDateInterval", "", 0, get_date_interval),
        ("getRecurrences", "", 0, get_recurrences),
        ("__serialize", "", 0, serialize),
        ("__unserialize", "data:array:", 1, unserialize),
        ("__wakeup", "", 0, wakeup),
        ("__set_state", "array:array:", 1, set_state),
    ];
    for (name, params, required, handler) in methods {
        let name = format!("DatePeriod::{name}");
        table.insert(name.clone(), Rc::new(method(&name, params, required, handler)));
    }
}
