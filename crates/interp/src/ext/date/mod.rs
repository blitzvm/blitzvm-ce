//! The date extension: DateTime and its companions (declared in `date.php`),
//! the procedural functions, and over them the date library in `timelib`.

mod datetime;
mod duration;
mod format;
mod functions;
pub(crate) mod interval;
mod period;
mod sun;
mod timelib;
mod timezone;

use crate::builtin::{Args, Builtin, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cell::{OnceCell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};
use timelib::TzInfo;
use timelib::scan::{Grammar, Messages};

/// What the extension keeps during a request.
#[derive(Default)]
struct Globals {
    /// What `date_default_timezone_set` chose.
    zone: RefCell<Option<String>>,
    /// What the last parse had to say, if anything.
    last_errors: RefCell<Option<Messages>>,
    date_grammar: OnceCell<Grammar>,
    iso_grammar: OnceCell<Grammar>,
}

/// The zone `date_default_timezone_set` chose, for a worker to put back
/// after a request.
pub(crate) fn save_zone(interp: &Interp) -> Option<String> {
    interp.state::<Globals>().zone.borrow().clone()
}

pub(crate) fn put_back_zone(interp: &Interp, zone: Option<String>) {
    interp.state::<Globals>().zone.replace(zone);
}

pub fn functions(table: &mut Table) {
    functions::register(table);
    datetime::functions(table);
    timezone::functions(table);
    interval::functions(table);
    sun::functions(table);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    datetime::methods(table);
    timezone::methods(table);
    interval::methods(table);
    period::methods(table);
    duration::methods(table);
}

pub fn preludes() -> Vec<&'static str> {
    vec![include_str!("date.php"), include_str!("duration.php")]
}

fn invalid_setting(value: &[u8], used: &[u8]) -> Vec<u8> {
    [b"Invalid date.timezone value '".as_slice(), value, b"', using '", used, b"' instead"].concat()
}

fn names_a_zone(value: &[u8]) -> bool {
    TzInfo::find(&String::from_utf8_lossy(value)).is_some()
}

/// Warns, before the script runs, of a `date.timezone` that names no zone.
pub fn check_setting(interp: &Interp) -> Result<()> {
    match interp.ini.get("date.timezone") {
        Some(value) if !names_a_zone(&value) => {
            interp.ini.set("date.timezone", b"UTC".to_vec());
            interp.warning([b"PHP Startup: ".as_slice(), &invalid_setting(&value, b"UTC")].concat())
        }
        _ => Ok(()),
    }
}

/// The same check for `ini_set`; false if the value is refused.
pub fn check_new_setting(interp: &Interp, value: &[u8]) -> Result<bool> {
    if names_a_zone(value) {
        return Ok(true);
    }
    let old = interp.ini.get("date.timezone").unwrap_or_else(|| b"UTC".to_vec());
    interp.warning([b"ini_set(): ".as_slice(), &invalid_setting(value, &old)].concat())?;
    Ok(false)
}

#[cfg(feature = "intl")]
pub(crate) use datetime::{is_initialized, time_of};
#[cfg(feature = "intl")]
pub(crate) use timezone::{new_zone, zone_of, ZoneValue};

/// The zone set by the script, else `date.timezone`, else UTC.
pub(crate) fn default_zone(interp: &Interp) -> Rc<TzInfo> {
    let chosen = interp.state::<Globals>().zone.borrow().clone();
    let name = chosen.or_else(|| interp.ini.get("date.timezone").map(|v| String::from_utf8_lossy(&v).into_owned()));
    name.and_then(|name| TzInfo::find(&name)).unwrap_or_else(TzInfo::utc)
}

/// A timestamp written in the zone the C library would take: that of `TZ`,
/// else the machine's.
#[cfg(feature = "soap")]
pub(crate) fn format_in_system_zone(interp: &Interp, format: &[u8], timestamp: i64) -> Vec<u8> {
    let named = crate::ext::standard::file::environment_value(interp, b"TZ")
        .map(|name| String::from_utf8_lossy(&name).trim_start_matches(':').to_string())
        .or_else(|| {
            let link = std::fs::read_link("/etc/localtime").ok()?;
            link.to_str()?.split_once("zoneinfo/").map(|(_, name)| name.to_string())
        });
    let zone = named.and_then(|name| TzInfo::find(&name)).unwrap_or_else(TzInfo::utc);
    let mut time = timelib::Time::in_zone(zone, timestamp);
    timelib::tm::unixtime2local(&mut time, timestamp);
    format::format(format, &time, true)
}

fn strtotime(interp: &Interp, text: &[u8]) -> (timelib::Time, Messages) {
    let globals = interp.state::<Globals>();
    let grammar = globals.date_grammar.get_or_init(timelib::parse_date::grammar);
    timelib::parse_date::strtotime(grammar, text)
}

fn iso_interval(interp: &Interp, text: &[u8]) -> (timelib::iso_interval::IsoInterval, Messages) {
    let globals = interp.state::<Globals>();
    let grammar = globals.iso_grammar.get_or_init(timelib::iso_interval::grammar);
    timelib::iso_interval::parse(grammar, text)
}

/// Keeps what a parse said for `date_get_last_errors`.
fn set_last_errors(interp: &Interp, messages: &Messages) {
    let kept = (!messages.is_empty()).then(|| messages.clone());
    *interp.state::<Globals>().last_errors.borrow_mut() = kept;
}

fn deprecated_wakeup(interp: &Interp, args: &Args) -> Result<()> {
    interp.deprecated(format!(
        "Method {}() is deprecated since 8.5, this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()",
        args.function.name
    ))
}

/// Seconds and microseconds since 1970.
fn now() -> (i64, i64) {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (since.as_secs() as i64, i64::from(since.subsec_micros()))
}

/// The object a function or method works on, and the index of the first
/// argument after it: the same code serves `date_add($d, $i)` and
/// `$d->add($i)`.
fn subject(interp: &Interp, args: &Args) -> Result<(Object, usize)> {
    if let Some(this) = &args.this {
        return Ok((this.clone(), 0));
    }
    match args.object(0) {
        Some(object) => Ok((object, 1)),
        None => Err(interp.error(format!("Non-static method {}() cannot be called statically", args.function.name))),
    }
}

/// The built-in state of a date object, or PHP's error for one whose
/// constructor did not run.
fn state<T: 'static>(interp: &Interp, object: &Object) -> Result<Rc<T>> {
    match object.internal::<T>() {
        Some(state) => Ok(state),
        None => Err(uninitialized(interp, object)),
    }
}

fn uninitialized(interp: &Interp, object: &Object) -> crate::control::Unwind {
    let class = interp.class_of(object);
    let mut base = class.clone();
    while !base.internal
        && let Some(parent) = &base.parent
    {
        base = parent.clone();
    }
    let name = class.name_str();
    let inherited = if base.name == class.name { String::new() } else { format!(" (inheriting {})", base.name_str()) };
    interp.throw_new(
        "DateObjectError",
        format!("Object of type {name}{inherited} has not been correctly initialized by calling parent::__construct() in its constructor"),
    )
}

/// An object of the class a static factory was called on, else of `fallback`.
fn called_object(interp: &Interp, args: &Args, fallback: &[u8]) -> Result<Object> {
    let class = match interp.called_class.get() {
        Some(id) if args.function.name.contains("::") => interp.class(id),
        _ => interp.require_class(fallback)?,
    };
    interp.instantiate(&class)
}

fn set_properties(object: &Object, values: impl IntoIterator<Item = (&'static str, Value)>) {
    for (name, value) in values {
        let old = object.props.borrow().get_str(name);
        object.props.borrow_mut().set_str(name, value);
        drop(old);
    }
}

/// Restores the properties a subclass added, as `__unserialize` does.
fn restore_properties(interp: &Interp, object: &Object, data: &Array, own: &[&str]) -> Result<()> {
    for (key, value) in data.pairs() {
        if let blitz_runtime::Key::Str(name) = key
            && !own.iter().any(|o| o.as_bytes() == name.as_slice())
        {
            match blitz_runtime::object::unmangle(&name) {
                (None, _) => interp.write_property(object, &name, value)?,
                // A private property of a class that is not there is dropped.
                (Some(class), _) if class != b"*" && interp.find_class(class).is_none() => {}
                _ => object.props.borrow_mut().set(blitz_runtime::Key::Str(name.clone()), value),
            }
        }
    }
    Ok(())
}

/// Leaves out and orders the properties of a period or an interval as they are
/// listed.
pub fn arrange_properties(object: &Object, listed: &mut Array) {
    period::fields_last(object, listed);
    interval::hide_fields(object, listed);
    interval::fields_last(object, listed);
}

/// Moves those of `names` the list holds behind the rest, in the order given.
fn move_to_end(list: &mut Array, names: &[&str]) {
    for name in names {
        if let Some(value) = list.get_str(name) {
            let key = blitz_runtime::Key::from_bytes(name.as_bytes());
            list.remove(&key);
            list.set(key, value);
        }
    }
}

/// The object's own properties followed by `extra`: what `__serialize` returns.
fn with_properties(object: &Object, extra: Array) -> Array {
    let mut out = extra;
    for (key, slot) in object.props.borrow().iter() {
        if !out.contains_key(key) && !matches!(slot.get(), Value::Uninit) {
            out.set(key.clone(), slot.get());
        }
    }
    out
}

/// The properties that dumps, `var_export`, array casts and JSON show: the
/// stored ones and those a date object makes up from its state.
pub fn shown_properties(object: &Object) -> Array {
    let mut shown = object.props.borrow().clone();
    let extra = if let Some(state) = object.internal::<datetime::DateState>() {
        datetime::properties(&state.0)
    } else if let Some(state) = object.internal::<timezone::ZoneState>() {
        timezone::properties(&state.0)
    } else {
        arrange_properties(object, &mut shown);
        return shown;
    };
    for (key, value) in extra.pairs() {
        shown.set(key, value);
    }
    shown
}

/// Whether the properties of the object are made up from its state.
pub(crate) fn makes_properties(object: &Object) -> bool {
    object.internal::<datetime::DateState>().is_some()
        || object.internal::<timezone::ZoneState>().is_some()
        || object.internal::<interval::IntervalState>().is_some()
}

/// How two objects compare if either is a date object with an order of its
/// own; `None` if the usual comparison applies.
pub fn compare(interp: &Interp, a: &Object, b: &Object) -> Result<Option<Option<Ordering>>> {
    if a.ptr_eq(b) {
        return Ok(None);
    }
    let both = |name: &[u8]| {
        interp.instance_of_name(a.class_id(), name) && interp.instance_of_name(b.class_id(), name)
    };
    if both(b"DateTimeInterface")
        && (a.internal::<datetime::DateState>().is_none() || b.internal::<datetime::DateState>().is_none())
    {
        let message = "Trying to compare an incomplete DateTime or DateTimeImmutable object";
        return Err(interp.throw_new("DateObjectError", message));
    }
    if both(b"DateTimeZone")
        && (a.internal::<timezone::ZoneState>().is_none() || b.internal::<timezone::ZoneState>().is_none())
    {
        return Err(interp.throw_new("DateObjectError", "Trying to compare uninitialized DateTimeZone objects"));
    }
    if a.internal::<interval::IntervalState>().is_some() && b.internal::<interval::IntervalState>().is_some() {
        interp.warning("Cannot compare DateInterval objects")?;
        return Ok(Some(None));
    }
    if let (Some(x), Some(y)) = (a.internal::<timezone::ZoneState>(), b.internal::<timezone::ZoneState>()) {
        return match x.0.equals(&y.0) {
            Some(equal) => Ok(Some(Some(if equal { Ordering::Equal } else { Ordering::Greater }))),
            None => Err(interp.throw_new("DateException", "Cannot compare two different kinds of DateTimeZone objects")),
        };
    }
    Ok(None)
}
