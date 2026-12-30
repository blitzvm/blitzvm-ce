//! `IntlDateFormatter` and the `datefmt_` functions.
//!
//! Ported from php-src `ext/intl/dateformat` and the parts of `common` and `timezone` they use, in `ext/intl` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::calendar;
use super::timezone::{self, is_a};
use super::error::{check, failed, set_code, Error};
use super::object::{self, construct, default_locale, error_code, error_message, target};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::ext::date::{is_initialized, time_of, ZoneValue};
use crate::interp::Interp;
use blitz_intl::date::{Calendar, DateFormat, GREGORIAN, TRADITIONAL};
use blitz_intl::{utf16, utf8, Status, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::convert::to_int;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString};
use std::rc::Rc;

// `UDateFormatStyle`
const NONE: i64 = -1;
const MEDIUM: i64 = 2;
const RELATIVE: i64 = 128;
const PATTERN: i64 = -2;

/// The number kept for an `IntlCalendar`.
const OBJECT_CALENDAR: i64 = -1;
/// `IntlDateFormatter::PROLEPTIC_GREGORIAN`, PHP's own.
const PROLEPTIC_GREGORIAN: i64 = -16;

struct Formatter {
    format: DateFormat,
    date_type: i64,
    time_type: i64,
    calendar: Cell<i64>,
    /// As asked for: ICU's name of the format's locale drops keywords.
    locale: CString,
}

impl Formatter {
    fn duplicate(&self) -> Option<Formatter> {
        Some(Formatter {
            format: self.format.duplicate()?,
            date_type: self.date_type,
            time_type: self.time_type,
            calendar: self.calendar.clone(),
            locale: self.locale.clone(),
        })
    }
}

const SHARED: [(&str, &str, Handler); 20] = [
    ("create", "datefmt_create", create),
    ("getDateType", "datefmt_get_datetype", |interp, args| {
        Ok(Value::Int(target::<Formatter>(interp, args)?.0.value.date_type))
    }),
    ("getTimeType", "datefmt_get_timetype", |interp, args| {
        Ok(Value::Int(target::<Formatter>(interp, args)?.0.value.time_type))
    }),
    ("getCalendar", "datefmt_get_calendar", |interp, args| {
        let kind = target::<Formatter>(interp, args)?.0.value.calendar.get();
        Ok(if kind == OBJECT_CALENDAR { Value::Bool(false) } else { Value::Int(kind) })
    }),
    ("getCalendarObject", "datefmt_get_calendar_object", get_calendar_object),
    ("getTimeZone", "datefmt_get_timezone", get_time_zone),
    ("setCalendar", "datefmt_set_calendar", set_calendar),
    ("getTimeZoneId", "datefmt_get_timezone_id", get_time_zone_id),
    ("setPattern", "datefmt_set_pattern", set_pattern),
    ("getPattern", "datefmt_get_pattern", get_pattern),
    ("getLocale", "datefmt_get_locale", get_locale),
    ("setLenient", "datefmt_set_lenient", set_lenient),
    ("isLenient", "datefmt_is_lenient", |interp, args| {
        Ok(Value::Bool(target::<Formatter>(interp, args)?.0.value.format.is_lenient()))
    }),
    ("format", "datefmt_format", format),
    ("formatObject", "datefmt_format_object", format_object),
    ("parse", "datefmt_parse", |interp, args| parse(interp, args, false)),
    ("localtime", "datefmt_localtime", localtime),
    ("getErrorCode", "datefmt_get_error_code", error_code::<Formatter>),
    ("getErrorMessage", "datefmt_get_error_message", error_message::<Formatter>),
    ("setTimeZone", "datefmt_set_timezone", set_time_zone),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED {
        table.add(function, handler);
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let class = "IntlDateFormatter";
    add_methods(table, class, &SHARED.map(|(method, _, handler)| (method, handler)));
    super::add_set_time_zone(table, class, set_time_zone);
    add_methods(table, class, &[
        ("__construct", create),
        ("parseToCalendar", |interp, args| parse(interp, args, true)),
        ("__clone", |interp, args| {
            object::clone::<Formatter>(interp, args, "IntlDateFormatter", Formatter::duplicate)
        }),
    ]);
}

/// The status and words of a failure.
type Failure = (Status, String);

fn illegal(message: impl Into<String>) -> Failure {
    (ILLEGAL_ARGUMENT_ERROR, message.into())
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The id a time zone argument names; `null` is ext/date's default zone.
/// A name ICU does not know throws.
pub(super) fn zone_argument(
    interp: &Interp,
    args: &Args,
    index: usize,
    value: &Value,
) -> Result<std::result::Result<Vec<u16>, Failure>> {
    Ok(timezone::argument(interp, args, index, value)?.map(|zone| zone.id()))
}

/// What is no calendar by its type.
fn calendar_type(interp: &Interp, args: &Args, index: usize, value: &Value) -> Result<()> {
    let refused = match value {
        Value::Object(object) => !is_a(interp, object, b"IntlCalendar"),
        Value::Array(_) => true,
        Value::String(text) => numeric::parse(text).is_none(),
        _ => false,
    };
    if refused {
        let message = format!("must be of type IntlCalendar|int|null, {} given", value.type_name());
        return Err(interp.type_error(super::argument(args, index, &message)));
    }
    Ok(())
}

/// The calendar a calendar argument asks for, and the number kept for it.
fn calendar_argument(
    value: &Value,
    zone: &[u16],
    locale: &CStr,
) -> std::result::Result<(Calendar, i64), Failure> {
    let kind = match value {
        // A copy of an `IntlCalendar`, with its own zone.
        Value::Object(object) => {
            let copy = calendar::held(object).and_then(|held| held.value.duplicate());
            return Ok((copy.ok_or_else(|| illegal("Found unconstructed IntlCalendar object"))?, OBJECT_CALENDAR));
        }
        Value::Null => i64::from(GREGORIAN),
        other => to_int(other),
    };
    let traditional = i64::from(TRADITIONAL);
    if kind != traditional && kind != i64::from(GREGORIAN) && kind != PROLEPTIC_GREGORIAN {
        return Err(illegal(
            "Invalid value for calendar type; it must be one of IntlDateFormatter::TRADITIONAL (locale's default \
             calendar) or IntlDateFormatter::GREGORIAN or IntlDateFormatter::PROLEPTIC_GREGORIAN. Alternatively, it \
             can be an IntlCalendar object",
        ));
    }
    let base = if kind == traditional { TRADITIONAL } else { GREGORIAN };
    let calendar = Calendar::open(zone, locale, base).map_err(|_| illegal("Failure instantiating calendar"))?;
    if kind == PROLEPTIC_GREGORIAN {
        calendar.make_proleptic();
    }
    Ok((calendar, kind))
}

/// The locale in ICU's form.
fn canonical_locale(interp: &Interp, name: &[u8]) -> CString {
    let name = if name.is_empty() { default_locale(interp) } else { name.to_vec() };
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    let name = CString::new(&name[..end]).unwrap_or_default();
    blitz_intl::locale::canonical(&name).unwrap_or(name)
}

fn style_is_valid(style: i64) -> bool {
    matches!(style, PATTERN | NONE | 0..=3) || (RELATIVE..=RELATIVE + 3).contains(&style)
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    construct(interp, args, "IntlDateFormatter", |interp, args| {
        let date_type = args.int_or(1, 0);
        let time_type = args.int_or(2, 0);
        if !style_is_valid(date_type) {
            return Ok(Err(illegal("invalid date format style")));
        }
        if !style_is_valid(time_type) {
            return Ok(Err(illegal("invalid time format style")));
        }
        if date_type == PATTERN && time_type != PATTERN {
            return Ok(Err(illegal(
                "datefmt_create: time format must be IntlDateFormatter::PATTERN if date format is \
                 IntlDateFormatter::PATTERN",
            )));
        }
        let asked = if args.non_null(0).is_some() { args.str(0).to_vec() } else { Vec::new() };
        if asked.len() > 156 {
            return Ok(Err(illegal("Locale string too long, should be no longer than 156 characters")));
        }
        let locale = canonical_locale(interp, &asked);
        let unknown = asked.len() > 1 && !blitz_intl::locale::has_language(&locale);
        if unknown || (asked.len() == 1 && asked != b"C") {
            let message = format!("\"{}\" is invalid", String::from_utf8_lossy(&asked));
            return Err(argument_value(interp, args, 0, &message));
        }
        calendar_type(interp, args, 4, &args.get(4))?;
        let given = args.get(3);
        // A calendar object keeps its zone unless one is named.
        let zone = if matches!(given, Value::Null) && matches!(args.get(4), Value::Object(_)) {
            None
        } else {
            match zone_argument(interp, args, 3, &given)? {
                Ok(zone) => Some(zone),
                Err(failure) => return Ok(Err(failure)),
            }
        };
        let (calendar, kind) = match calendar_argument(&args.get(4), zone.as_deref().unwrap_or_default(), &locale) {
            Ok(calendar) => calendar,
            Err(failure) => return Ok(Err(failure)),
        };
        if let Some(zone) = zone.filter(|_| kind == OBJECT_CALENDAR) {
            calendar.set_time_zone(&zone);
        }
        let pattern = match args.non_null(5) {
            Some(_) => match utf16(&args.str(5)) {
                Ok(pattern) => pattern,
                Err(code) => return Ok(Err((code, "error converting pattern to UTF-16".to_string()))),
            },
            None => Vec::new(),
        };
        let (format, status) = DateFormat::open(time_type as i32, date_type as i32, &locale, &pattern);
        let Some(format) = format else {
            return Ok(Err((status, "date formatter creation failed".to_string())));
        };
        if !pattern.is_empty() {
            format.apply_pattern(true, &pattern);
        }
        format.set_calendar(&calendar);
        let calendar = Cell::new(kind);
        Ok(Ok((Formatter { format, date_type, time_type, calendar, locale }, status)))
    })
}

fn get_calendar_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, _) = target::<Formatter>(interp, args)?;
    match formatter.value.format.calendar() {
        Ok(copy) => calendar::make(interp, copy),
        Err(status) => failed(interp, args, Some(&formatter.error), status, "Out of memory when cloning calendar"),
    }
}

fn get_time_zone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, _) = target::<Formatter>(interp, args)?;
    match formatter.value.format.calendar() {
        Ok(calendar) => timezone::make(interp, calendar.zone()),
        Err(status) => failed(interp, args, Some(&formatter.error), status, "Out of memory when cloning time zone"),
    }
}

fn set_calendar(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let formatter_value = &formatter.value;
    calendar_type(interp, args, first, &args.get(first))?;
    // The zone stays.
    let zone = formatter_value.format.calendar().and_then(|calendar| calendar.time_zone()).unwrap_or_default();
    match calendar_argument(&args.get(first), &zone, &formatter_value.locale) {
        Ok((calendar, kind)) => {
            formatter_value.format.set_calendar(&calendar);
            formatter_value.calendar.set(kind);
            Ok(Value::Bool(true))
        }
        Err((code, message)) => failed(interp, args, Some(&formatter.error), code, &message),
    }
}

/// A string ICU wrote, or `false` with its failure.
fn text(
    interp: &Interp,
    args: &Args,
    error: &RefCell<Error>,
    written: std::result::Result<Vec<u16>, Status>,
    message: &str,
) -> Result<Value> {
    match written.and_then(|units| utf8(&units)) {
        Ok(bytes) => Ok(Value::str(bytes)),
        Err(code) => failed(interp, args, Some(error), code, message),
    }
}

fn get_time_zone_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, _) = target::<Formatter>(interp, args)?;
    let id = formatter.value.format.calendar().and_then(|calendar| calendar.time_zone());
    text(interp, args, &formatter.error, id, "Could not convert time zone id to UTF-8")
}

fn set_time_zone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let value = args.get(first).clone();
    let zone = match zone_argument(interp, args, first, &value)? {
        Ok(zone) => zone,
        Err((code, message)) => return failed(interp, args, Some(&formatter.error), code, &message),
    };
    let format = &formatter.value.format;
    let status = match format.calendar() {
        Ok(calendar) => {
            let status = calendar.set_time_zone(&zone);
            format.set_calendar(&calendar);
            status
        }
        Err(status) => status,
    };
    Ok(Value::Bool(check(interp, args, &formatter.error, status, "Error setting time zone")?))
}

fn get_pattern(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, _) = target::<Formatter>(interp, args)?;
    let pattern = formatter.value.format.pattern();
    text(interp, args, &formatter.error, pattern, "Error getting formatter pattern")
}

fn set_pattern(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    match utf16(&args.str(first)) {
        Ok(pattern) => {
            formatter.value.format.apply_pattern(false, &pattern);
            Ok(Value::Bool(true))
        }
        Err(code) => failed(interp, args, Some(&formatter.error), code, "Error converting pattern to UTF-16"),
    }
}

fn get_locale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let (name, status) = formatter.value.format.locale(args.int_or(first, 0) as i32);
    let fine = check(interp, args, &formatter.error, status, "Error getting locale")?;
    Ok(name.filter(|_| fine).map_or(Value::Bool(false), Value::str))
}

fn set_lenient(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    formatter.value.format.set_lenient(args.bool(first));
    Ok(Value::Null)
}

/// Milliseconds since 1970 of a date object.
/// The seconds are those `getTimestamp` answers, which a subclass may override.
fn date_millis(interp: &Interp, object: &Object) -> Result<std::result::Result<f64, Failure>> {
    let seconds = interp.call_named_method(object, "gettimestamp", Vec::new())?;
    if !is_initialized(object) {
        let class = interp.class_of(object).name_str().to_string();
        return Ok(Err(illegal(format!("the {class} object is not properly initialized"))));
    }
    let Value::Int(seconds) = seconds else {
        let class = interp.class_of(object).name_str().to_string();
        let message = format!("{class}::getTimestamp() did not return an int");
        return Ok(Err((blitz_intl::INTERNAL_PROGRAM_ERROR, message)));
    };
    Ok(Ok(seconds as f64 * 1000.0 + (time_of(interp, object)?.us / 1000) as f64))
}

fn calendar_millis(object: &Object) -> std::result::Result<f64, Failure> {
    let Some(held) = calendar::held(object) else {
        return Err(illegal("IntlCalendar object is not properly constructed"));
    };
    match held.value.time() {
        (millis, status) if status <= 0 => Ok(millis),
        (_, status) => Err((status, "call to internal Calendar::getTime() has failed".to_string())),
    }
}

/// What `format` takes for a date, other than the array of its fields.
pub(super) fn millis(interp: &Interp, value: &Value) -> Result<std::result::Result<f64, Failure>> {
    Ok(match value {
        Value::Int(seconds) => Ok(*seconds as f64 * 1000.0),
        Value::Float(seconds) => Ok(seconds * 1000.0),
        Value::String(text) => match numeric::parse(text) {
            Some(Number::Int(seconds)) => Ok(seconds as f64 * 1000.0),
            Some(Number::Float(seconds)) => Ok(seconds * 1000.0),
            None => Err(illegal(format!(
                "string '{}' is not numeric, which would be required for it to be a valid date",
                String::from_utf8_lossy(text)
            ))),
        },
        Value::Object(object) if is_a(interp, object, b"DateTimeInterface") => date_millis(interp, object)?,
        Value::Object(object) if is_a(interp, object, b"IntlCalendar") => calendar_millis(object),
        Value::Object(_) => Err(illegal(
            "invalid object type for date/time (only IntlCalendar and DateTimeInterface permitted)",
        )),
        _ => Err(illegal("invalid PHP type for date")),
    })
}

/// The instant of an array as `localtime` gives it, in the formatter's zone.
fn millis_of_fields(format: &DateFormat, fields: &Array) -> std::result::Result<f64, Status> {
    let mut numbers = [0; 6];
    let names = ["tm_year", "tm_mon", "tm_mday", "tm_hour", "tm_min", "tm_sec"];
    for (number, name) in numbers.iter_mut().zip(names) {
        *number = match fields.get_str(name) {
            None => 0,
            Some(Value::Int(value)) => i32::try_from(value).map_err(|_| ILLEGAL_ARGUMENT_ERROR)?,
            Some(_) => return Err(ILLEGAL_ARGUMENT_ERROR),
        };
    }
    numbers[0] = numbers[0].wrapping_add(1900);
    let calendar = format.calendar()?;
    calendar.set(numbers);
    match calendar.millis() {
        (millis, status) if status <= 0 => Ok(millis),
        (_, status) => Err(status),
    }
}

fn format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let error = &formatter.error;
    let value = args.get(first).clone();
    let date = match &value {
        Value::Array(fields) if fields.is_empty() => return Ok(Value::Bool(false)),
        Value::Array(fields) => match millis_of_fields(&formatter.value.format, fields) {
            Ok(date) => date,
            Err(code) => return failed(interp, args, Some(error), code, "date formatting failed"),
        },
        other => match millis(interp, other)? {
            Ok(date) => date,
            Err((code, message)) => return failed(interp, args, Some(error), code, &message),
        },
    };
    let written = formatter.value.format.format(date);
    text(interp, args, error, written, "Date formatting failed")
}

/// The styles of a format argument of `formatObject`.
fn object_style(value: &Value) -> Option<i64> {
    match value {
        Value::Int(style) if *style == NONE || (0..=3).contains(style) || (128..=131).contains(style) => Some(*style),
        _ => None,
    }
}

fn format_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    // PHP's does not forget the last error.
    let Some(object) = args.object(0) else { return Ok(Value::Bool(false)) };
    let format = args.get(1).clone();
    let locale = match args.non_null(2) {
        Some(_) => args.str(2).to_vec(),
        None => default_locale(interp),
    };
    let locale = CString::new(locale).unwrap_or_default();
    let refuse = |interp: &Interp, args: &Args, message: &str| {
        set_code(interp, ILLEGAL_ARGUMENT_ERROR);
        failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, message)
    };
    let (mut date_style, mut time_style, mut pattern) = (MEDIUM, MEDIUM, Vec::new());
    match &format {
        Value::Null => {}
        Value::Array(styles) => {
            if styles.len() != 2 {
                return refuse(interp, args, "bad format; if array, it must have two elements");
            }
            let values: Vec<Value> = styles.iter().map(|(_, slot)| slot.get()).collect();
            let Some(date) = object_style(&values[0]) else {
                let message = "bad format; the date format (first element of the array) is not valid";
                return refuse(interp, args, message);
            };
            let Some(time) = object_style(&values[1]) else {
                let message = "bad format; the time format (second element of the array) is not valid";
                return refuse(interp, args, message);
            };
            (date_style, time_style) = (date, time);
        }
        Value::Int(_) => match object_style(&format) {
            Some(style) => (date_style, time_style) = (style, style),
            None => return refuse(interp, args, "the date/time format type is invalid"),
        },
        other => {
            let text = interp.to_string(other)?;
            if text.is_empty() {
                return refuse(interp, args, "the format is empty");
            }
            pattern = String::from_utf8_lossy(&text).encode_utf16().collect();
            (date_style, time_style) = (PATTERN, PATTERN);
        }
    }
    // ICU has no relative times.
    if time_style != NONE && time_style != PATTERN {
        time_style &= !RELATIVE;
    }
    // The instant, and the calendar to count it with.
    let (date, calendar) = if is_a(interp, &object, b"IntlCalendar") {
        let Some(held) = calendar::held(&object) else {
            return refuse(interp, args, "bad IntlCalendar instance: not initialized properly");
        };
        match calendar_millis(&object) {
            Ok(date) => (date, held.value.duplicate()),
            Err((code, message)) => return failed(interp, args, None, code, &message),
        }
    } else if is_a(interp, &object, b"DateTimeInterface") {
        let date = match date_millis(interp, &object)? {
            Ok(date) => date,
            Err((code, message)) => return failed(interp, args, None, code, &message),
        };
        let time = time_of(interp, &object)?;
        let zone = match ZoneValue::of(&time) {
            Some(zone) => timezone::of_date_zone(&zone).map(|zone| zone.id()),
            None => Ok(units("GMT")),
        };
        let zone = match zone {
            Ok(zone) => zone,
            Err((code, message)) => return failed(interp, args, None, code, &message),
        };
        (date, Calendar::open(&zone, &locale, GREGORIAN).ok())
    } else {
        let message = "the passed object must be an instance of either IntlCalendar or DateTimeInterface";
        set_code(interp, 0);
        return failed(interp, args, None, 0, message);
    };
    let Some(calendar) = calendar else {
        return refuse(interp, args, "could not create GregorianCalendar");
    };
    let (made, status) = DateFormat::open(time_style as i32, date_style as i32, &locale, &pattern);
    let Some(made) = made else {
        return failed(interp, args, None, status, "could not create SimpleDateFormat");
    };
    made.set_calendar(&calendar);
    let written = made.format(date);
    match written.and_then(|units| utf8(&units)) {
        Ok(bytes) => Ok(Value::str(bytes)),
        Err(code) => failed(interp, args, None, code, "error converting result to UTF-8"),
    }
}

/// The `&$offset` argument, checked: `Err` holds what the function answers at
/// once.
fn offset(
    interp: &Interp,
    args: &mut Args,
    index: usize,
    length: usize,
) -> Result<std::result::Result<Option<i32>, Value>> {
    if args.len() <= index {
        return Ok(Ok(None));
    }
    let value = args.cell(index).borrow().clone();
    let position = match &value {
        // A variable passed in is a position, `null` for the start.
        Value::Array(_) | Value::Object(_) => None,
        Value::String(text) if numeric::parse(text).is_none() => None,
        other => Some(to_int(other)),
    };
    if let Value::Float(float) = value {
        interp.check_int_range(float)?;
    }
    let Some(position) = position else {
        let message = format!("must be of type int, {} given", value.type_name());
        return Err(interp.type_error(super::argument(args, index, &message)));
    };
    let Ok(position) = i32::try_from(position) else {
        set_code(interp, ILLEGAL_ARGUMENT_ERROR);
        let answer = failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "String index is out of valid range.")?;
        return Ok(Err(answer));
    };
    // `-1` is what `parseToCalendar` lets through.
    if position != -1 && usize::try_from(position).map_or(true, |at| at > length) {
        return Ok(Err(Value::Bool(false)));
    }
    Ok(Ok(Some(position)))
}

/// The text to parse in UTF-16, and the position in it.
struct Source {
    units: Vec<u16>,
    position: Option<i32>,
}

impl Source {
    fn read(string: &[u8], offset: Option<i32>) -> std::result::Result<Source, (Status, &'static str)> {
        let units = utf16(string).map_err(|code| (code, "Error converting timezone to UTF-16"))?;
        let position = match offset {
            Some(at) => Some(match usize::try_from(at).ok().and_then(|at| string.get(..at)) {
                Some(before) => utf16(before).map_err(|code| (code, "Invalid UTF-8 offset"))?.len() as i32,
                None => at,
            }),
            None => None,
        };
        Ok(Source { units, position })
    }

    /// The position in bytes of the string.
    fn offset(&self) -> i64 {
        let Some(position) = self.position else { return 0 };
        let Some(mut at) = usize::try_from(position).ok().filter(|&at| at <= self.units.len()) else {
            return position.into();
        };
        let units = &self.units;
        // Not between the halves of a pair.
        if at > 0 && at < units.len() && (0xD800..0xDC00).contains(&units[at - 1]) && (0xDC00..0xE000).contains(&units[at]) {
            at -= 1;
        }
        utf8(&units[..at]).map_or(position.into(), |bytes| bytes.len() as i64)
    }
}

fn assign_offset(args: &mut Args, index: usize, source: &Source) {
    if source.position.is_some() {
        let old = args.cell(index).replace(Value::Int(source.offset()));
        drop(old);
    }
}

fn parse(interp: &Interp, args: &mut Args, into_calendar: bool) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let error = &formatter.error;
    let string = args.str(first);
    let offset = match offset(interp, args, first + 1, string.len())? {
        Ok(offset) => offset,
        Err(answer) => return Ok(answer),
    };
    let mut source = match Source::read(&string, offset) {
        Ok(source) => source,
        Err((code, message)) => return failed(interp, args, Some(error), code, message),
    };
    let format = &formatter.value.format;
    let (millis, status, message) = if into_calendar {
        match format.parse_calendar(&source.units, source.position.as_mut()) {
            Ok(calendar) => {
                let (millis, status) = calendar.millis();
                (millis, status, "Date parsing failed")
            }
            Err(status) => (0.0, status, "Calendar parsing failed"),
        }
    } else {
        let (millis, status) = format.parse(&source.units, source.position.as_mut());
        (millis, status, "Date parsing failed")
    };
    assign_offset(args, first + 1, &source);
    if !check(interp, args, error, status, message)? {
        return Ok(Value::Bool(false));
    }
    let seconds = millis / 1000.0;
    Ok(if seconds > i64::MAX as f64 || seconds < i64::MIN as f64 {
        Value::Float(seconds.trunc())
    } else {
        Value::Int(seconds as i64)
    })
}

/// The keys of `localtime` and ICU's fields.
const FIELDS: [(&str, i32, i32); 8] = [
    ("tm_sec", 13, 0),
    ("tm_min", 12, 0),
    ("tm_hour", 11, 0),
    ("tm_year", 1, -1900),
    ("tm_mday", 5, 0),
    ("tm_wday", 7, -1),
    ("tm_yday", 6, 0),
    ("tm_mon", 2, 0),
];

fn localtime(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (formatter, first) = target::<Formatter>(interp, args)?;
    let error = &formatter.error;
    let string = args.str(first);
    let offset = match offset(interp, args, first + 1, string.len())? {
        Ok(offset) => offset,
        Err(answer) => return Ok(answer),
    };
    let mut source = match Source::read(&string, offset) {
        Ok(source) => source,
        Err((code, message)) => return failed(interp, args, Some(error), code, message),
    };
    let parsed = formatter.value.format.parse_calendar(&source.units, source.position.as_mut());
    assign_offset(args, first + 1, &source);
    let calendar = match parsed {
        Ok(calendar) => calendar,
        Err(code) => return failed(interp, args, Some(error), code, "Date parsing failed"),
    };
    let mut out = Array::new();
    for (name, field, shift) in FIELDS {
        let (value, status) = calendar.get(field);
        let message = "Date parsing - localtime failed : could not get a field from calendar";
        if !check(interp, args, error, status, message)? {
            return Ok(Value::Bool(false));
        }
        out.set_str(name, i64::from(value + shift));
    }
    let (daylight, status) = calendar.in_daylight_time();
    let message = "Date parsing - localtime failed : while checking if currently in DST.";
    if !check(interp, args, error, status, message)? {
        return Ok(Value::Bool(false));
    }
    out.set_str("tm_isdst", i64::from(daylight));
    Ok(Value::array(out))
}
