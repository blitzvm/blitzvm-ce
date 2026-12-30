//! `IntlCalendar`, `IntlGregorianCalendar` and the `intlcal_` and `intlgregcal_`
//! functions.
//!
//! Ported from php-src `ext/intl/calendar/*.cpp` (PHP 8.6). Licence: Modified BSD License
//! (BSD-3-Clause), The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md.

use super::error::{check, fail, failed, reset, set_code};
use super::iterator;
use super::object::{self, default_locale, error_code, error_message, wrap, Instance};
use super::timezone::{self, c_string};
use super::{add_methods, argument, argument_value};
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::{Result, Unwind};
use crate::ext::date::{default_zone, is_initialized, time_of, ZoneValue};
use crate::interp::Interp;
use blitz_intl::calendar::{self as icu, TimeZone};
use blitz_intl::date::Calendar;
use blitz_intl::{Status, ILLEGAL_ARGUMENT_ERROR, ZERO_ERROR};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::rc::Rc;

/// `UCAL_FIELD_COUNT`
const FIELDS: i64 = 24;

/// The object of a calendar: of `IntlGregorianCalendar` for that class
/// itself, not for the ones ICU derives from it.
pub(super) fn make(interp: &Interp, calendar: Calendar) -> Result<Value> {
    let class = if calendar.is_gregorian() { "IntlGregorianCalendar" } else { "IntlCalendar" };
    wrap(interp, class, calendar, ZERO_ERROR)
}

/// The calendar inside an `IntlCalendar` object.
pub(super) fn held(object: &Object) -> Option<Rc<Instance<Calendar>>> {
    object.internal::<Instance<Calendar>>()
}

/// The calendar a method or its function works on, and where its other
/// arguments start.
fn calendar(interp: &Interp, args: &Args) -> Result<(Rc<Instance<Calendar>>, usize)> {
    let (object, first) = match &args.this {
        Some(this) => (Some(this.clone()), 0),
        None => (args.object(0), 1),
    };
    let Some(instance) = object.as_ref().and_then(held) else {
        return Err(interp.error("Found unconstructed IntlCalendar"));
    };
    super::error::reset_object(interp, &instance.error);
    Ok((instance, first))
}

/// The other calendar of a comparison.
fn other(interp: &Interp, args: &Args, index: usize) -> Result<Rc<Instance<Calendar>>> {
    args.object(index).as_ref().and_then(held).ok_or_else(|| {
        interp.throw_new("Error", argument(args, index, "is uninitialized"))
    })
}

fn field(interp: &Interp, args: &Args, index: usize) -> Result<i32> {
    let field = args.int(index);
    if !(0..FIELDS).contains(&field) {
        return Err(argument_value(interp, args, index, "must be a valid field"));
    }
    Ok(field as i32)
}

fn day_of_week(interp: &Interp, args: &Args, index: usize) -> Result<i32> {
    let day = args.int(index);
    // Sunday to Saturday.
    if !(1..=7).contains(&day) {
        return Err(argument_value(interp, args, index, "must be a valid day of the week"));
    }
    Ok(day as i32)
}

fn int32(interp: &Interp, args: &Args, index: usize, number: i64) -> Result<i32> {
    i32::try_from(number).map_err(|_| {
        let message = format!("must be between {} and {}", i32::MIN, i32::MAX);
        argument_value(interp, args, index, &message)
    })
}

/// The arguments from `first` on, `count` of them, as ICU's numbers.
fn numbers(interp: &Interp, args: &Args, first: usize, count: usize) -> Result<Vec<i32>> {
    (first..first + count).map(|index| int32(interp, args, index, args.int(index))).collect()
}

/// What a number of an ICU call gives, or `false`.
fn number(
    interp: &Interp,
    args: &Args,
    calendar: &Instance<Calendar>,
    (value, status): (i32, Status),
    message: &str,
) -> Result<Value> {
    let fine = check(interp, args, &calendar.error, status, message)?;
    Ok(if fine { Value::Int(value.into()) } else { Value::Bool(false) })
}

fn boolean(
    interp: &Interp,
    args: &Args,
    calendar: &Instance<Calendar>,
    (value, status): (bool, Status),
    message: &str,
) -> Result<Value> {
    let fine = check(interp, args, &calendar.error, status, message)?;
    Ok(Value::Bool(fine && value))
}

fn done(interp: &Interp, args: &Args, calendar: &Instance<Calendar>, status: Status, message: &str) -> Result<Value> {
    Ok(Value::Bool(check(interp, args, &calendar.error, status, message)?))
}

/// The locale argument of the functions that make a calendar.
fn locale(interp: &Interp, args: &Args, index: usize) -> std::ffi::CString {
    match args.non_null(index) {
        Some(_) => c_string(&args.str(index)),
        None => c_string(&default_locale(interp)),
    }
}

fn create_instance(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let zone = match timezone::argument(interp, args, 0, &args.get(0))? {
        Ok(zone) => zone,
        Err((status, message)) => {
            fail(interp, args, None, status, &message)?;
            return Ok(Value::Null);
        }
    };
    match Calendar::of_locale(&zone, &locale(interp, args, 1)) {
        Ok(calendar) => make(interp, calendar),
        Err(status) => {
            fail(interp, args, None, status, "Error creating ICU Calendar object")?;
            Ok(Value::Null)
        }
    }
}

fn get_keyword_values(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let key = c_string(&args.str(0));
    match icu::keyword_values(&key, &c_string(&args.str(1)), args.bool(2)) {
        Ok(words) => iterator::over(interp, words),
        Err(status) => failed(interp, args, None, status, "error calling underlying method"),
    }
}

fn get_now(interp: &Interp, _: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(Value::Float(icu::now()))
}

fn get_available_locales(interp: &Interp, _: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(Value::array(Array::from_values(icu::available_locales().into_iter().map(Value::str))))
}

fn get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let got = calendar.value.get(field(interp, args, first)?);
    number(interp, args, &calendar, got, "Call to ICU method has failed")
}

/// The limits of a field, by `blitz-intl`'s numbers.
fn limit(interp: &Interp, args: &mut Args, which: i32) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let got = calendar.value.limit(which, field(interp, args, first)?);
    number(interp, args, &calendar, got, "Call to ICU method has failed")
}

fn get_time(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    let (time, status) = calendar.value.time();
    let fine = check(interp, args, &calendar.error, status, "error calling ICU Calendar::getTime")?;
    Ok(if fine { Value::Float(time) } else { Value::Bool(false) })
}

fn set_time(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let time = args.float(first);
    if !time.is_finite() {
        return failed(interp, args, Some(&calendar.error), ILLEGAL_ARGUMENT_ERROR, "Timestamp must be finite");
    }
    let status = calendar.value.set_time(time);
    done(interp, args, &calendar, status, "Call to underlying method failed")
}

fn add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let field = field(interp, args, first)?;
    let amount = int32(interp, args, first + 1, args.int(first + 1))?;
    let status = calendar.value.add(field, amount);
    done(interp, args, &calendar, status, "Call to underlying method failed")
}

fn set_time_zone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let value = args.get(first);
    // `null` changes nothing.
    if matches!(value, Value::Null) {
        return Ok(Value::Bool(true));
    }
    match timezone::argument(interp, args, first, &value)? {
        Ok(zone) => {
            calendar.value.set_zone(&zone);
            Ok(Value::Bool(true))
        }
        Err((status, message)) => failed(interp, args, Some(&calendar.error), status, &message),
    }
}

fn before(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let other = other(interp, args, first)?;
    boolean(interp, args, &calendar, calendar.value.before(&other.value), "Error calling ICU method")
}

fn after(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let other = other(interp, args, first)?;
    boolean(interp, args, &calendar, calendar.value.after(&other.value), "Error calling ICU method")
}

fn equals(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let other = other(interp, args, first)?;
    boolean(interp, args, &calendar, calendar.value.equals(&other.value), "error calling ICU Calendar::equals")
}

fn is_equivalent_to(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let other = other(interp, args, first)?;
    Ok(Value::Bool(calendar.value.is_equivalent_to(&other.value)))
}

fn set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = args.this.is_some();
    let count = args.len().saturating_sub(usize::from(!object));
    if object && count > 2 {
        interp.deprecated(
            "Calling IntlCalendar::set() with more than 2 arguments is deprecated, use either IntlCalendar::setDate() \
             or IntlCalendar::setDateTime() instead",
        )?;
    }
    if object && count > 6 {
        let message = format!("IntlCalendar::set() expects at most 6 arguments, {count} given");
        return Err(interp.throw_new("ArgumentCountError", message));
    }
    let (calendar, first) = calendar(interp, args)?;
    let values = numbers(interp, args, first, count)?;
    match count {
        2 => calendar.value.set_field(field(interp, args, first)?, values[1]),
        4 => {
            let message = "IntlCalendar::set() has no variant with exactly 4 parameters";
            return Err(interp.throw_new("ArgumentCountError", message));
        }
        _ => calendar.value.set_fields(&values),
    }
    Ok(Value::Bool(true))
}

fn set_date(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    calendar.value.set_fields(&numbers(interp, args, first, 3)?);
    Ok(Value::Null)
}

fn set_date_time(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let count = if args.non_null(first + 5).is_some() { 6 } else { 5 };
    calendar.value.set_fields(&numbers(interp, args, first, count)?);
    Ok(Value::Null)
}

fn roll(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let field = field(interp, args, first)?;
    let amount = match args.get(first + 1) {
        Value::Bool(up) => {
            let function = &args.function.name;
            interp.deprecated(format!("{function}(): Passing bool is deprecated, use 1 or -1 instead"))?;
            if up { 1 } else { -1 }
        }
        value => int32(interp, args, first + 1, blitz_runtime::convert::to_int(&value))?,
    };
    let status = calendar.value.roll(field, amount);
    done(interp, args, &calendar, status, "Error calling ICU Calendar::roll")
}

fn clear(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let field = match args.non_null(first) {
        Some(_) => Some(field(interp, args, first)?),
        None => None,
    };
    calendar.value.clear(field);
    Ok(Value::Bool(true))
}

fn field_difference(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let field = field(interp, args, first + 1)?;
    let got = calendar.value.field_difference(args.float(first), field);
    number(interp, args, &calendar, got, "Call to ICU method has failed")
}

fn get_day_of_week_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let got = calendar.value.day_of_week_type(day_of_week(interp, args, first)?);
    number(interp, args, &calendar, got, "Call to ICU method has failed")
}

fn get_first_day_of_week(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    let got = calendar.value.first_day_of_week();
    number(interp, args, &calendar, got, "Call to ICU method has failed")
}

fn get_locale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let kind = args.int(first);
    // The actual and the valid locale.
    if !(0..=1).contains(&kind) {
        let message = "must be either Locale::ACTUAL_LOCALE or Locale::VALID_LOCALE";
        return Err(argument_value(interp, args, first, message));
    }
    let (name, status) = calendar.value.locale(kind as i32);
    let fine = check(interp, args, &calendar.error, status, "Call to ICU method has failed")?;
    Ok(if fine { Value::str(name) } else { Value::Bool(false) })
}

fn get_minimal_days(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    Ok(Value::Int(calendar.value.minimal_days_in_first_week().into()))
}

fn set_minimal_days(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let days = args.int(first);
    if !(1..=7).contains(&days) {
        return Err(argument_value(interp, args, first, "must be between 1 and 7"));
    }
    calendar.value.set_minimal_days_in_first_week(days as i32);
    Ok(Value::Bool(true))
}

fn get_time_zone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    timezone::make(interp, calendar.value.zone())
}

fn get_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    Ok(Value::str(calendar.value.kind()))
}

fn get_weekend_transition(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let got = calendar.value.weekend_transition(day_of_week(interp, args, first)?);
    number(interp, args, &calendar, got, "Error calling ICU method")
}

fn in_daylight_time(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    let got = calendar.value.in_daylight_time();
    boolean(interp, args, &calendar, got, "Error calling ICU method")
}

fn is_lenient(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    Ok(Value::Bool(calendar.value.is_lenient()))
}

fn set_lenient(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    calendar.value.set_lenient(args.bool(first));
    Ok(Value::Bool(true))
}

fn is_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    Ok(Value::Bool(calendar.value.is_set(field(interp, args, first)?)))
}

fn is_weekend(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    if args.non_null(first).is_none() {
        return Ok(Value::Bool(calendar.value.is_weekend()));
    }
    let got = calendar.value.is_weekend_at(args.float(first));
    boolean(interp, args, &calendar, got, "Error calling ICU method")
}

fn set_first_day_of_week(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    calendar.value.set_first_day_of_week(day_of_week(interp, args, first)?);
    Ok(Value::Bool(true))
}

fn get_repeated_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    Ok(Value::Int(calendar.value.repeated_wall_time_option().into()))
}

fn get_skipped_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    Ok(Value::Int(calendar.value.skipped_wall_time_option().into()))
}

fn set_repeated_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let option = args.int(first);
    // The last and the first of the two times.
    if !(0..=1).contains(&option) {
        let message = "must be either IntlCalendar::WALLTIME_FIRST or IntlCalendar::WALLTIME_LAST";
        return Err(argument_value(interp, args, first, message));
    }
    calendar.value.set_repeated_wall_time_option(option as i32);
    Ok(Value::Bool(true))
}

fn set_skipped_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let option = args.int(first);
    if !(0..=2).contains(&option) {
        let message = "must be one of IntlCalendar::WALLTIME_FIRST, IntlCalendar::WALLTIME_LAST, or \
                       IntlCalendar::WALLTIME_NEXT_VALID";
        return Err(argument_value(interp, args, first, message));
    }
    calendar.value.set_skipped_wall_time_option(option as i32);
    Ok(Value::Bool(true))
}

/// The zone of a date object: GMT for one that is not of local time.
fn zone_of_time(interp: &Interp, object: &Object) -> Result<std::result::Result<TimeZone, timezone::Failure>> {
    let time = time_of(interp, object)?;
    Ok(match ZoneValue::of(&time) {
        Some(zone) => timezone::of_date_zone(&zone),
        None => Ok(TimeZone::gmt()),
    })
}

fn from_date_time(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let date = match args.get(0) {
        Value::Object(date) => date,
        text => {
            let class = interp.require_class(b"DateTime")?;
            interp.construct(&class, vec![text])?
        }
    };
    if !is_initialized(&date) {
        fail(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "DateTime object is unconstructed")?;
        return Ok(Value::Null);
    }
    let locale = locale(interp, args, 1);
    let made = match zone_of_time(interp, &date)? {
        Ok(zone) => Calendar::of_locale(&zone, &locale)
            .map_err(|status| (status, "error creating ICU Calendar object".to_string())),
        Err(failure) => Err(failure),
    };
    let made = match made {
        Ok(calendar) => {
            let status = calendar.set_time(time_of(interp, &date)?.sse as f64 * 1000.0);
            if status > 0 { Err((status, "error creating ICU Calendar::setTime()".to_string())) } else { Ok(calendar) }
        }
        Err(failure) => Err(failure),
    };
    match made {
        Ok(calendar) => make(interp, calendar),
        Err((status, message)) => {
            fail(interp, args, None, status, &message)?;
            Ok(Value::Null)
        }
    }
}

fn to_date_time(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    let (millis, status) = calendar.value.time();
    if !check(interp, args, &calendar.error, status, "Call to ICU method has failed")? {
        return Ok(Value::Bool(false));
    }
    let seconds = millis / 1000.0;
    if seconds > i64::MAX as f64 || seconds < i64::MIN as f64 {
        let message = "The calendar date is out of the range for a 64-bit integer";
        return failed(interp, args, Some(&calendar.error), ILLEGAL_ARGUMENT_ERROR, message);
    }
    let zone = timezone::to_date_zone(interp, &calendar.value.zone())?;
    let class = interp.require_class(b"DateTime")?;
    let date = interp.construct(&class, vec![Value::str(format!("@{}", seconds as i64)), zone.clone()])?;
    interp.call_named_method(&date, "settimezone", vec![zone])?;
    Ok(Value::Object(date))
}

fn set_gregorian_change(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let status = calendar.value.set_gregorian_change(args.float(first));
    done(interp, args, &calendar, status, "error calling ICU method")
}

fn get_gregorian_change(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, _) = calendar(interp, args)?;
    Ok(Value::Float(calendar.value.gregorian_change()))
}

fn is_leap_year(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (calendar, first) = calendar(interp, args)?;
    let year = int32(interp, args, first, args.int(first))?;
    Ok(Value::Bool(calendar.value.is_leap_year(year)))
}

/// A Gregorian calendar at the given fields, in ext/date's default zone.
fn of_fields(interp: &Interp, fields: &[i32]) -> std::result::Result<Calendar, timezone::Failure> {
    let calendar = Calendar::of_fields(fields)
        .map_err(|status| (status, "Error creating ICU GregorianCalendar from date".to_string()))?;
    let name = default_zone(interp).name.encode_utf16().collect::<Vec<_>>();
    calendar.set_zone(&TimeZone::new(&name));
    Ok(calendar)
}

/// The calendar `new IntlGregorianCalendar` and `intlgregcal_create_instance`
/// ask for: by time zone and locale, or by the fields of a date.
fn gregorian(interp: &Interp, args: &Args) -> Result<std::result::Result<Calendar, timezone::Failure>> {
    if args.len() > 6 {
        return Err(interp.throw_new("ArgumentCountError", "Too many arguments"));
    }
    let mut variant = args.len();
    while variant > 0 && args.non_null(variant - 1).is_none() {
        variant -= 1;
    }
    if variant == 4 {
        let message = "No variant with 4 arguments (excluding trailing NULLs)";
        return Err(interp.throw_new("ArgumentCountError", message));
    }
    if variant > 2 {
        for index in 0..variant {
            let value = args.get(index);
            let number = match &value {
                Value::Array(_) | Value::Object(_) => false,
                Value::String(text) => blitz_runtime::numeric::parse(text).is_some(),
                _ => true,
            };
            if !number {
                let message = format!("must be of type int, {} given", value.type_name());
                return Err(interp.type_error(argument(args, index, &message)));
            }
        }
        let fields = numbers(interp, args, 0, variant)?;
        return Ok(of_fields(interp, &fields));
    }
    let zone = match timezone::argument(interp, args, 0, &args.get(0))? {
        Ok(zone) => zone,
        Err(failure) => return Ok(Err(failure)),
    };
    let message = "error creating ICU GregorianCalendar from time zone and locale";
    Ok(Calendar::gregorian(&zone, &locale(interp, args, 1)).map_err(|status| (status, message.to_string())))
}

fn create_gregorian(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match gregorian(interp, args)? {
        Ok(calendar) => make(interp, calendar),
        Err((status, message)) => {
            fail(interp, args, None, status, &message)?;
            Ok(Value::Null)
        }
    }
}

/// A failure of a constructor, which always throws.
fn thrown(interp: &Interp, args: &Args, (status, message): timezone::Failure) -> Unwind {
    set_code(interp, status);
    interp.throw_new("IntlException", format!("{}(): {message}", args.function.name))
}

fn construct_gregorian(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    if args.len() > 2 {
        interp.deprecated(
            "Calling IntlGregorianCalendar::__construct() with more than 2 arguments is deprecated, use either \
             IntlGregorianCalendar::createFromDate() or IntlGregorianCalendar::createFromDateTime() instead",
        )?;
    }
    let Some(object) = args.this.clone() else { return Ok(Value::Null) };
    if held(&object).is_some() {
        return Err(interp.error("IntlGregorianCalendar object is already constructed"));
    }
    let calendar = gregorian(interp, args)?.map_err(|failure| thrown(interp, args, failure))?;
    object.set_internal(Rc::new(Instance { error: Default::default(), value: calendar }));
    Ok(Value::Null)
}

/// `createFromDate` and `createFromDateTime`.
fn create_from(interp: &Interp, args: &mut Args, count: usize) -> Result<Value> {
    reset(interp);
    let fields = numbers(interp, args, 0, count)?;
    let calendar = of_fields(interp, &fields).map_err(|failure| thrown(interp, args, failure))?;
    make(interp, calendar)
}

fn private_clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = "IntlCalendar";
    object::clone::<Calendar>(interp, args, class, Calendar::duplicate)
}

/// What `var_dump` shows.
pub(super) fn debug_info(calendar: &Calendar) -> Array {
    const NAMES: [&str; 23] = [
        "era", "year", "month", "week of year", "week of month", "day of month", "day of year", "day of week",
        "day of week in month", "AM/PM", "hour", "hour of day", "minute", "second", "millisecond", "zone offset",
        "DST offset", "year for week of year", "localized day of week", "extended year", "julian day",
        "milliseconds in day", "is leap month",
    ];
    // PHP lists the day of the year before the day of the month.
    const ORDER: [i32; 23] = [0, 1, 2, 3, 4, 6, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22];
    let mut shown = Array::new();
    shown.set_str("valid", true);
    shown.set_str("type", Value::str(calendar.kind()));
    shown.set_str("timeZone", Value::array(timezone::debug_info(&calendar.zone())));
    let (name, status) = calendar.locale(1);
    let name = if status <= 0 { name } else { blitz_intl::error_name(status).into_bytes() };
    shown.set_str("locale", Value::str(name));
    let mut fields = Array::new();
    for field in ORDER {
        let (value, status) = calendar.get(field);
        let value = if status <= 0 { Value::Int(value.into()) } else { Value::str(blitz_intl::error_name(status)) };
        fields.set_str(NAMES[field as usize], value);
    }
    shown.set_str("fields", Value::array(fields));
    shown
}

/// Methods and their functions.
const SHARED: [(&str, &str, Handler); 45] = [
    ("createInstance", "intlcal_create_instance", create_instance),
    ("getKeywordValuesForLocale", "intlcal_get_keyword_values_for_locale", get_keyword_values),
    ("getNow", "intlcal_get_now", get_now),
    ("getAvailableLocales", "intlcal_get_available_locales", get_available_locales),
    ("get", "intlcal_get", get),
    ("getTime", "intlcal_get_time", get_time),
    ("setTime", "intlcal_set_time", set_time),
    ("add", "intlcal_add", add),
    ("setTimeZone", "intlcal_set_time_zone", set_time_zone),
    ("after", "intlcal_after", after),
    ("before", "intlcal_before", before),
    ("set", "intlcal_set", set),
    ("roll", "intlcal_roll", roll),
    ("clear", "intlcal_clear", clear),
    ("fieldDifference", "intlcal_field_difference", field_difference),
    ("getActualMaximum", "intlcal_get_actual_maximum", |i, a| limit(i, a, 0)),
    ("getActualMinimum", "intlcal_get_actual_minimum", |i, a| limit(i, a, 1)),
    ("getDayOfWeekType", "intlcal_get_day_of_week_type", get_day_of_week_type),
    ("getFirstDayOfWeek", "intlcal_get_first_day_of_week", get_first_day_of_week),
    ("getGreatestMinimum", "intlcal_get_greatest_minimum", |i, a| limit(i, a, 4)),
    ("getLeastMaximum", "intlcal_get_least_maximum", |i, a| limit(i, a, 5)),
    ("getLocale", "intlcal_get_locale", get_locale),
    ("getMaximum", "intlcal_get_maximum", |i, a| limit(i, a, 2)),
    ("getMinimalDaysInFirstWeek", "intlcal_get_minimal_days_in_first_week", get_minimal_days),
    ("setMinimalDaysInFirstWeek", "intlcal_set_minimal_days_in_first_week", set_minimal_days),
    ("getMinimum", "intlcal_get_minimum", |i, a| limit(i, a, 3)),
    ("getTimeZone", "intlcal_get_time_zone", get_time_zone),
    ("getType", "intlcal_get_type", get_type),
    ("getWeekendTransition", "intlcal_get_weekend_transition", get_weekend_transition),
    ("inDaylightTime", "intlcal_in_daylight_time", in_daylight_time),
    ("isEquivalentTo", "intlcal_is_equivalent_to", is_equivalent_to),
    ("isLenient", "intlcal_is_lenient", is_lenient),
    ("isSet", "intlcal_is_set", is_set),
    ("isWeekend", "intlcal_is_weekend", is_weekend),
    ("setFirstDayOfWeek", "intlcal_set_first_day_of_week", set_first_day_of_week),
    ("setLenient", "intlcal_set_lenient", set_lenient),
    ("equals", "intlcal_equals", equals),
    ("getRepeatedWallTimeOption", "intlcal_get_repeated_wall_time_option", get_repeated_option),
    ("getSkippedWallTimeOption", "intlcal_get_skipped_wall_time_option", get_skipped_option),
    ("setRepeatedWallTimeOption", "intlcal_set_repeated_wall_time_option", set_repeated_option),
    ("setSkippedWallTimeOption", "intlcal_set_skipped_wall_time_option", set_skipped_option),
    ("fromDateTime", "intlcal_from_date_time", from_date_time),
    ("toDateTime", "intlcal_to_date_time", to_date_time),
    ("getErrorCode", "intlcal_get_error_code", error_code::<Calendar>),
    ("getErrorMessage", "intlcal_get_error_message", error_message::<Calendar>),
];

const GREGORIAN_SHARED: [(&str, &str, Handler); 3] = [
    ("setGregorianChange", "intlgregcal_set_gregorian_change", set_gregorian_change),
    ("getGregorianChange", "intlgregcal_get_gregorian_change", get_gregorian_change),
    ("isLeapYear", "intlgregcal_is_leap_year", is_leap_year),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED.into_iter().chain(GREGORIAN_SHARED) {
        table.add(function, handler);
    }
    table.add("intlgregcal_create_instance", create_gregorian);
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, "IntlCalendar", &SHARED.map(|(method, _, handler)| (method, handler)));
    super::add_set_time_zone(table, "IntlCalendar", set_time_zone);
    add_methods(table, "IntlCalendar", &[
        ("setDate", set_date),
        ("setDateTime", set_date_time),
        ("__clone", private_clone),
    ]);
    let class = "IntlGregorianCalendar";
    add_methods(table, class, &GREGORIAN_SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, class, &[
        ("__construct", construct_gregorian),
        ("createFromDate", |i, a| create_from(i, a, 3)),
        ("createFromDateTime", |i, a| {
            let count = if a.non_null(5).is_some() { 6 } else { 5 };
            create_from(i, a, count)
        }),
    ]);
}
