//! `IntlTimeZone` and the `intltz_` functions.
//!
//! Ported from php-src `ext/intl/timezone/*.cpp` (PHP 8.6). Licence: Modified BSD License
//! (BSD-3-Clause), The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md.

use super::error::{check, fail, failed, reset, set_code};
use super::iterator;
use super::object::{self, error_code, error_message, target, wrap, Instance};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::{Result, Unwind};
use crate::ext::date::{default_zone, new_zone, zone_of, ZoneValue};
use crate::interp::Interp;
use blitz_intl::calendar::{self as icu, TimeZone, Words};
use blitz_intl::{utf16, utf8, Status, ILLEGAL_ARGUMENT_ERROR, ZERO_ERROR};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cmp::Ordering;
use std::ffi::CString;
use std::rc::Rc;

pub(super) type Failure = (Status, String);

pub(super) fn text(units: &[u16]) -> Value {
    Value::str(utf8(units).unwrap_or_default())
}

pub(super) fn c_string(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

pub(super) fn make(interp: &Interp, zone: TimeZone) -> Result<Value> {
    wrap(interp, "IntlTimeZone", zone, ZERO_ERROR)
}

/// The zone inside an `IntlTimeZone` object.
pub(super) fn held(object: &Object) -> Option<Rc<Instance<TimeZone>>> {
    object.internal::<Instance<TimeZone>>()
}

pub(super) fn is_a(interp: &Interp, object: &Object, class: &[u8]) -> bool {
    interp.instance_of_name(interp.class_of(object).id, class)
}

/// The zone of a date object's zone. What ext/date writes as an offset is a
/// custom zone of ICU's.
pub(super) fn of_date_zone(zone: &ZoneValue) -> std::result::Result<TimeZone, Failure> {
    let id = match zone {
        ZoneValue::Offset(offset) => {
            let minutes = offset / 60;
            if minutes.abs() >= 24 * 60 {
                let message = "object has a time zone offset that is too large";
                return Err((ILLEGAL_ARGUMENT_ERROR, message.to_string()));
            }
            let sign = if minutes < 0 { '-' } else { '+' };
            format!("GMT{sign}{:02}:{:02}", minutes.abs() / 60, minutes.abs() % 60)
        }
        other => other.name(),
    };
    let found = TimeZone::new(&id.encode_utf16().collect::<Vec<_>>());
    if found == TimeZone::unknown() {
        let message = format!("time zone id '{id}' extracted from ext/date DateTimeZone not recognized");
        return Err((ILLEGAL_ARGUMENT_ERROR, message));
    }
    Ok(found)
}

/// The zone a time zone argument names; `null` is ext/date's default one. A
/// name ICU does not know throws.
pub(super) fn argument(
    interp: &Interp,
    args: &Args,
    index: usize,
    value: &Value,
) -> Result<std::result::Result<TimeZone, Failure>> {
    let name = match value {
        Value::Null => default_zone(interp).name.clone().into_bytes(),
        Value::Array(_) => {
            let message = "must be of type object|string|null, array given";
            return Err(interp.type_error(super::argument(args, index, message)));
        }
        Value::Object(object) => match held(object) {
            Some(zone) => return Ok(Ok(zone.value.clone())),
            None if is_a(interp, object, b"DateTimeZone") => return Ok(of_date_zone(&zone_of(interp, object)?)),
            None if is_a(interp, object, b"IntlTimeZone") => {
                let message = "passed IntlTimeZone is not properly constructed";
                return Err(interp.throw_new("IntlException", format!("{}(): {message}", args.function.name)));
            }
            None if interp.class_of(object).method(b"__tostring").is_none() => {
                let class = interp.class_of(object).name_str().to_string();
                let message = format!("Object of class {class} could not be converted to string");
                return Err(interp.type_error(super::argument(args, index, &message)));
            }
            None => interp.to_string(value)?.to_vec(),
        },
        other => interp.to_string(other)?.to_vec(),
    };
    let message = match utf16(&name) {
        Ok(id) => {
            let zone = TimeZone::new(&id);
            if zone != TimeZone::unknown() {
                return Ok(Ok(zone));
            }
            format!("No such time zone: \"{}\"", String::from_utf8_lossy(&name))
        }
        Err(_) => "Time zone identifier given is not a valid UTF-8 string".to_string(),
    };
    Err(interp.throw_new("IntlException", format!("{}(): {message}", args.function.name)))
}

/// The `DateTimeZone` of a zone: an offset for the zones whose ids start with
/// "GMT", else the zone of the id.
pub(super) fn to_date_zone(interp: &Interp, zone: &TimeZone) -> Result<Value> {
    let id = utf8(&zone.id()).unwrap_or_default();
    if id.starts_with(b"GMT") {
        return new_zone(interp, ZoneValue::Offset((zone.raw_offset() / 1000).into()));
    }
    let class = interp.require_class(b"DateTimeZone")?;
    match interp.construct(&class, vec![Value::str(id)]) {
        Ok(zone) => Ok(Value::Object(zone)),
        // As timezone_convert_to_datetimezone does.
        Err(Unwind::Throw(cause)) => {
            let failure = interp.throw_new("IntlException", "DateTimeZone constructor threw exception");
            if let Unwind::Throw(failure) = &failure {
                interp.chain_previous(failure, cause);
            }
            Err(failure)
        }
        Err(other) => Err(other),
    }
}

fn zone(interp: &Interp, args: &Args) -> Result<(Rc<Instance<TimeZone>>, usize)> {
    target::<TimeZone>(interp, args)
}

/// An id argument as UTF-16; the failure is reported.
fn id_argument(interp: &Interp, args: &Args, index: usize) -> Result<Option<Vec<u16>>> {
    match utf16(&args.str(index)) {
        Ok(id) => Ok(Some(id)),
        Err(status) => {
            fail(interp, args, None, status, "could not convert time zone id to UTF-16")?;
            Ok(None)
        }
    }
}

/// Reports the status of a call that is on no object.
fn global(interp: &Interp, args: &Args, status: Status, message: &str) -> Result<bool> {
    set_code(interp, status);
    if status > 0 {
        fail(interp, args, None, status, message)?;
    }
    Ok(status <= 0)
}

fn int32(interp: &Interp, args: &Args, index: usize, number: i64) -> Result<i32> {
    i32::try_from(number).map_err(|_| {
        let message = format!("must be between {} and {}", i32::MIN, i32::MAX);
        argument_value(interp, args, index, &message)
    })
}

fn create_time_zone(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match id_argument(interp, args, 0)? {
        Some(id) => make(interp, TimeZone::new(&id)),
        None => Ok(Value::Null),
    }
}

fn from_date_time_zone(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some(object) = args.object(0) else {
        return Ok(Value::Null);
    };
    match of_date_zone(&zone_of(interp, &object)?) {
        Ok(zone) => make(interp, zone),
        Err((status, message)) => {
            fail(interp, args, None, status, &message)?;
            Ok(Value::Null)
        }
    }
}

fn create_default(interp: &Interp, _: &mut Args) -> Result<Value> {
    reset(interp);
    make(interp, TimeZone::system_default())
}

fn get_gmt(interp: &Interp, _: &mut Args) -> Result<Value> {
    reset(interp);
    make(interp, TimeZone::gmt())
}

fn get_unknown(interp: &Interp, _: &mut Args) -> Result<Value> {
    reset(interp);
    make(interp, TimeZone::unknown())
}

fn enumeration(interp: &Interp, args: &Args, words: Option<Words>) -> Result<Value> {
    match words {
        Some(words) => iterator::over(interp, words),
        None => failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "error obtaining enumeration"),
    }
}

fn create_enumeration(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let words = match args.get(0) {
        Value::Null => icu::zones(),
        Value::Int(offset) => icu::zones_of_offset(int32(interp, args, 0, offset)?),
        Value::Float(offset) => icu::zones_of_offset(int32(interp, args, 0, offset as i64)?),
        region => icu::zones_of_region(&c_string(&interp.to_string(&region)?)),
    };
    enumeration(interp, args, words)
}

fn create_id_enumeration(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let kind = args.int(0);
    if !(0..=2).contains(&kind) {
        let message = "must be one of IntlTimeZone::TYPE_ANY, IntlTimeZone::TYPE_CANONICAL, or \
                       IntlTimeZone::TYPE_CANONICAL_LOCATION";
        return Err(argument_value(interp, args, 0, message));
    }
    let region = args.non_null(1).map(|_| c_string(&args.str(1)));
    let offset = match args.non_null(2) {
        Some(_) => Some(int32(interp, args, 2, args.int(2))?),
        None => None,
    };
    match icu::zones_of_type(kind as i32, region.as_deref(), offset) {
        Ok(words) => iterator::over(interp, words),
        Err(status) => failed(interp, args, None, status, "error obtaining time zone id enumeration"),
    }
}

fn count_equivalent_ids(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match id_argument(interp, args, 0)? {
        Some(id) => Ok(Value::Int(icu::count_equivalent_ids(&id).into())),
        None => Ok(Value::Bool(false)),
    }
}

fn get_equivalent_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let index = int32(interp, args, 1, args.int(1))?;
    match id_argument(interp, args, 0)? {
        Some(id) => Ok(text(&icu::equivalent_id(&id, index))),
        None => Ok(Value::Bool(false)),
    }
}

fn get_canonical_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some(id) = id_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let (canonical, system, status) = icu::canonical_id(&id);
    if !global(interp, args, status, "error obtaining canonical ID")? {
        return Ok(Value::Bool(false));
    }
    if args.len() > 1 {
        *args.cell(1).borrow_mut() = Value::Bool(system);
    }
    Ok(text(&canonical))
}

fn get_region(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some(id) = id_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let (region, status) = icu::region(&id);
    Ok(if global(interp, args, status, "error obtaining region")? { Value::str(region) } else { Value::Bool(false) })
}

fn get_tz_data_version(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let (version, status) = icu::data_version();
    let ok = global(interp, args, status, "error obtaining time zone data version")?;
    Ok(if ok { Value::str(version) } else { Value::Bool(false) })
}

fn get_iana_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some(id) = id_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let (iana, status) = icu::iana_id(&id);
    Ok(if global(interp, args, status, "error obtaining IANA ID")? { text(&iana) } else { Value::Bool(false) })
}

fn get_windows_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some(id) = id_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let (found, status) = icu::windows_id(&id);
    if !global(interp, args, status, "Unable to get timezone from windows ID")? {
        return Ok(Value::Bool(false));
    }
    if found.is_empty() {
        return failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "unknown system timezone");
    }
    Ok(text(&found))
}

fn get_id_for_windows_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some(id) = id_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let region = args.non_null(1).map(|_| c_string(&args.str(1)));
    let (found, status) = icu::id_for_windows_id(&id, region.as_deref());
    if !global(interp, args, status, "unable to get windows ID for timezone")? {
        return Ok(Value::Bool(false));
    }
    if found.is_empty() {
        return failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "unknown windows timezone");
    }
    Ok(text(&found))
}

fn get_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, _) = zone(interp, args)?;
    Ok(text(&zone.value.id()))
}

fn use_daylight_time(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, _) = zone(interp, args)?;
    Ok(Value::Bool(zone.value.uses_daylight_time()))
}

fn get_offset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, first) = zone(interp, args)?;
    let (raw, dst, status) = zone.value.offset(args.float(first), args.bool(first + 1));
    if !check(interp, args, &zone.error, status, "error obtaining offset")? {
        return Ok(Value::Bool(false));
    }
    *args.cell(first + 2).borrow_mut() = Value::Int(raw.into());
    *args.cell(first + 3).borrow_mut() = Value::Int(dst.into());
    Ok(Value::Bool(true))
}

fn get_raw_offset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, _) = zone(interp, args)?;
    Ok(Value::Int(zone.value.raw_offset().into()))
}

fn get_dst_savings(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, _) = zone(interp, args)?;
    Ok(Value::Int(zone.value.dst_savings().into()))
}

fn has_same_rules(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, first) = zone(interp, args)?;
    match args.object(first).as_ref().and_then(held) {
        Some(other) => Ok(Value::Bool(zone.value.same_rules(&other.value))),
        None => {
            let message = "The second IntlTimeZone is unconstructed";
            failed(interp, args, Some(&zone.error), ILLEGAL_ARGUMENT_ERROR, message)
        }
    }
}

fn get_display_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, first) = zone(interp, args)?;
    let daylight = args.len() > first && args.bool(first);
    // LONG.
    let style = args.int_or(first + 1, 2);
    if !(1..=8).contains(&style) {
        return failed(interp, args, Some(&zone.error), ILLEGAL_ARGUMENT_ERROR, "wrong display type");
    }
    let locale = match args.non_null(first + 2) {
        Some(_) => c_string(&args.str(first + 2)),
        None => c_string(&object::default_locale(interp)),
    };
    Ok(text(&zone.value.display_name(daylight, style as i32, &locale)))
}

fn to_date_time_zone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (zone, _) = zone(interp, args)?;
    to_date_zone(interp, &zone.value)
}

fn clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    object::clone::<TimeZone>(interp, args, "IntlTimeZone", |zone| Some(zone.clone()))
}

/// What `var_dump` shows.
pub(super) fn debug_info(zone: &TimeZone) -> Array {
    let mut shown = Array::new();
    shown.set_str("valid", true);
    shown.set_str("id", text(&zone.id()));
    let (raw, dst, status) = zone.offset(icu::now(), false);
    if status <= 0 {
        shown.set_str("rawOffset", i64::from(raw));
        shown.set_str("currentOffset", i64::from(raw) + i64::from(dst));
    }
    shown
}

/// Two zones are equal or uncomparable.
pub(super) fn order(interp: &Interp, a: &Object, b: &Object) -> Result<Option<Option<Ordering>>> {
    if !is_a(interp, a, b"IntlTimeZone") || !is_a(interp, b, b"IntlTimeZone") {
        return Ok(None);
    }
    let (Some(a), Some(b)) = (held(a), held(b)) else {
        let message = "Comparison with at least one unconstructed IntlTimeZone operand";
        return Err(interp.throw_new("Exception", message));
    };
    Ok(Some((a.value == b.value).then_some(Ordering::Equal)))
}

/// Methods and their functions.
const SHARED: [(&str, &str, Handler); 25] = [
    ("countEquivalentIDs", "intltz_count_equivalent_ids", count_equivalent_ids),
    ("createDefault", "intltz_create_default", create_default),
    ("createEnumeration", "intltz_create_enumeration", create_enumeration),
    ("createTimeZone", "intltz_create_time_zone", create_time_zone),
    ("createTimeZoneIDEnumeration", "intltz_create_time_zone_id_enumeration", create_id_enumeration),
    ("fromDateTimeZone", "intltz_from_date_time_zone", from_date_time_zone),
    ("getCanonicalID", "intltz_get_canonical_id", get_canonical_id),
    ("getDisplayName", "intltz_get_display_name", get_display_name),
    ("getDSTSavings", "intltz_get_dst_savings", get_dst_savings),
    ("getEquivalentID", "intltz_get_equivalent_id", get_equivalent_id),
    ("getErrorCode", "intltz_get_error_code", error_code::<TimeZone>),
    ("getErrorMessage", "intltz_get_error_message", error_message::<TimeZone>),
    ("getGMT", "intltz_get_gmt", get_gmt),
    ("getIanaID", "intltz_get_iana_id", get_iana_id),
    ("getID", "intltz_get_id", get_id),
    ("getOffset", "intltz_get_offset", get_offset),
    ("getRawOffset", "intltz_get_raw_offset", get_raw_offset),
    ("getRegion", "intltz_get_region", get_region),
    ("getTZDataVersion", "intltz_get_tz_data_version", get_tz_data_version),
    ("getUnknown", "intltz_get_unknown", get_unknown),
    ("getWindowsID", "intltz_get_windows_id", get_windows_id),
    ("getIDForWindowsID", "intltz_get_id_for_windows_id", get_id_for_windows_id),
    ("hasSameRules", "intltz_has_same_rules", has_same_rules),
    ("toDateTimeZone", "intltz_to_date_time_zone", to_date_time_zone),
    ("useDaylightTime", "intltz_use_daylight_time", use_daylight_time),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED {
        table.add(function, handler);
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, "IntlTimeZone", &SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, "IntlTimeZone", &[("__clone", clone)]);
}
