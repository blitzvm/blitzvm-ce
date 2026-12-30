//! DateTimeZone and the `timezone_*` functions.
//
// The behaviour and messages follow `ext/date/php_date.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Derick Rethans.

use super::timelib::parse_zone::parse_zone;
use super::timelib::scan::Cursor;
use super::timelib::tm::update_ts;
use super::timelib::{abbr, Time, TzInfo, ZONETYPE_ABBR, ZONETYPE_ID, ZONETYPE_OFFSET};
use super::{format, state, subject};
use crate::builtin::{Args, Builtin, Handler, Table, method};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cmp::Ordering;
use std::io::BufRead;
use std::rc::Rc;

const ZONE_TAB: &str = "/usr/share/zoneinfo/zone.tab";
/// The same file of the time zone database (public domain), for a system
/// without one, as many container images are.
const CARRIED_ZONE_TAB: &str = include_str!("zone.tab");
const TZDATA: &str = "/usr/share/zoneinfo/tzdata.zi";

#[derive(Clone)]
pub enum ZoneValue {
    Offset(i64),
    Abbreviation { offset: i64, dst: i64, name: String },
    Id(Rc<TzInfo>),
}

impl ZoneValue {
    /// The zone a time is in.
    pub fn of(time: &Time) -> Option<ZoneValue> {
        match time.zone_type {
            ZONETYPE_OFFSET => Some(ZoneValue::Offset(time.z)),
            ZONETYPE_ABBR => Some(ZoneValue::Abbreviation { offset: time.z, dst: time.dst, name: time.tz_abbr.clone() }),
            ZONETYPE_ID => time.tz.clone().map(ZoneValue::Id),
            _ => None,
        }
    }

    fn kind(&self) -> u8 {
        match self {
            ZoneValue::Offset(_) => ZONETYPE_OFFSET,
            ZoneValue::Abbreviation { .. } => ZONETYPE_ABBR,
            ZoneValue::Id(_) => ZONETYPE_ID,
        }
    }

    pub fn name(&self) -> String {
        match self {
            ZoneValue::Offset(offset) => format::offset_name(*offset),
            ZoneValue::Abbreviation { name, .. } => name.clone(),
            ZoneValue::Id(tz) => tz.name.clone(),
        }
    }

    /// None if the two are of different kinds.
    pub fn equals(&self, other: &ZoneValue) -> Option<bool> {
        match (self, other) {
            (ZoneValue::Offset(a), ZoneValue::Offset(b)) => Some(a == b),
            (
                ZoneValue::Abbreviation { offset, dst, name },
                ZoneValue::Abbreviation { offset: o, dst: d, name: n },
            ) => Some(offset == o && dst == d && name == n),
            (ZoneValue::Id(a), ZoneValue::Id(b)) => Some(a.name == b.name),
            _ => None,
        }
    }
}

fn list(values: Vec<Value>) -> Value {
    Value::array(Array::from_values(values))
}

/// The zone of a DateTimeZone object.
pub struct ZoneState(pub ZoneValue);

fn set_zone(object: &Object, zone: ZoneValue) {
    object.set_internal(Rc::new(ZoneState(zone)));
    object.set_order(order);
}

fn order(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    let (a, b) = (a.internal::<ZoneState>()?, b.internal::<ZoneState>()?);
    let equal = a.0.equals(&b.0) == Some(true);
    Some(Some(if equal { Ordering::Equal } else { Ordering::Greater }))
}

pub(crate) fn zone_of(interp: &Interp, object: &Object) -> Result<ZoneValue> {
    Ok(state::<ZoneState>(interp, object)?.0.clone())
}

pub(crate) fn new_zone(interp: &Interp, zone: ZoneValue) -> Result<Value> {
    let object = interp.new_internal_object(b"DateTimeZone")?;
    set_zone(&object, zone);
    Ok(Value::Object(object))
}

pub fn properties(zone: &ZoneValue) -> Array {
    let mut out = Array::new();
    out.set_str("timezone_type", i64::from(zone.kind()));
    out.set_str("timezone", Value::from(zone.name()));
    out
}

/// Reads an offset, an abbreviation or a zone name; the error says why not.
fn parse(text: &[u8]) -> std::result::Result<ZoneValue, String> {
    let shown = String::from_utf8_lossy(text);
    let mut time = Time::default();
    let mut cursor = Cursor::new(text);
    let (offset, found) = parse_zone(&mut cursor, &mut time);
    if offset.unsigned_abs() >= 100 * 60 * 60 {
        return Err(format!("Timezone offset is out of range ({shown})"));
    }
    time.z = offset;
    match ZoneValue::of(&time) {
        Some(zone) if found && cursor.at >= text.len() => Ok(zone),
        _ => Err(format!("Unknown or bad timezone ({shown})")),
    }
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let text = args.str(0);
    if text.contains(&0) {
        return Err(interp.value_error("DateTimeZone::__construct(): Argument #1 ($timezone) must not contain any null bytes"));
    }
    match parse(&text) {
        Ok(zone) => set_zone(&object, zone),
        Err(message) => {
            return Err(interp.throw_new("DateInvalidTimeZoneException", format!("DateTimeZone::__construct(): {message}")));
        }
    }
    Ok(Value::Null)
}

fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if text.contains(&0) {
        return Err(interp.value_error("timezone_open(): Argument #1 ($timezone) must not contain any null bytes"));
    }
    match parse(&text) {
        Ok(zone) => new_zone(interp, zone),
        Err(message) => {
            interp.warning(format!("timezone_open(): {message}"))?;
            Ok(Value::Bool(false))
        }
    }
}

fn get_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    Ok(Value::from(zone_of(interp, &object)?.name()))
}

fn get_offset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    let zone = zone_of(interp, &object)?;
    let Some(date) = args.object(first) else {
        return Ok(Value::Null);
    };
    let time = super::datetime::time_of(interp, &date)?;
    Ok(Value::Int(match zone {
        ZoneValue::Id(tz) => tz.offset(time.sse),
        ZoneValue::Offset(offset) => offset,
        ZoneValue::Abbreviation { offset, dst, .. } => offset + dst * 3600,
    }))
}

/// One entry of `getTransitions`.
fn transition(tz: &TzInfo, at: i64, shown: i64) -> Value {
    let info = tz.offset_info(at);
    let mut utc = Time { zone_type: ZONETYPE_OFFSET, ..Time::default() };
    super::timelib::tm::unixtime2gmt(&mut utc, shown);
    update_ts(&mut utc, None);
    utc.is_localtime = true;
    let mut out = Array::new();
    out.set_str("ts", shown);
    out.set_str("time", Value::str(format::format(b"x-m-d\\TH:i:sP", &utc, true)));
    out.set_str("offset", info.offset);
    out.set_str("isdst", info.is_dst);
    out.set_str("abbr", Value::from(info.abbr));
    Value::array(out)
}

fn get_transitions(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = subject(interp, args)?;
    let ZoneValue::Id(tz) = zone_of(interp, &object)? else {
        return Ok(Value::Bool(false));
    };
    let begin = args.int_or(first, i64::MIN);
    let end = args.int_or(first + 1, i64::from(i32::MAX));
    // The first entry describes the moment asked for; before all transitions
    // that is local mean time.
    let mut out = vec![transition(&tz, if begin == i64::MIN { i64::from(i32::MIN) * 4 } else { begin }, begin)];
    // Zone files list changes from the nineteenth century on.
    let from = begin.max(i64::from(i32::MIN) * 4);
    for at in tz.transitions_after(from) {
        if at >= end {
            break;
        }
        out.push(transition(&tz, at, at));
        interp.check_memory_now_and_then()?;
    }
    Ok(list(out))
}

/// The country code, place and comment of a zone in `zone.tab`.
struct Location {
    country: String,
    latitude: f64,
    longitude: f64,
    name: String,
    comments: String,
}

/// `+ddmm` or `+ddmmss`, cut to five decimal places.
fn coordinate(text: &str, degree_digits: usize) -> Option<f64> {
    let sign = if text.starts_with('-') { -1.0 } else { 1.0 };
    let digits = text.get(1..)?;
    let degrees: f64 = digits.get(..degree_digits)?.parse().ok()?;
    let minutes: f64 = digits.get(degree_digits..degree_digits + 2)?.parse().ok()?;
    let seconds: f64 = digits.get(degree_digits + 2..).and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let value = sign * (degrees + minutes / 60.0 + seconds / 3600.0);
    Some((value * 100_000.0).trunc() / 100_000.0)
}

fn locations() -> Vec<Location> {
    let text = std::fs::read_to_string(ZONE_TAB).unwrap_or_else(|_| CARRIED_ZONE_TAB.to_string());
    let read = |line: &str| {
        let mut fields = line.split('\t');
        let country = fields.next()?.to_string();
        let position = fields.next()?;
        let name = fields.next()?.to_string();
        let split = position.get(1..)?.find(['+', '-'])? + 1;
        Some(Location {
            country,
            latitude: coordinate(&position[..split], 2)?,
            longitude: coordinate(&position[split..], 3)?,
            name,
            comments: fields.next().unwrap_or_default().to_string(),
        })
    };
    text.lines().filter(|l| !l.starts_with('#')).filter_map(read).collect()
}

fn get_location(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let ZoneValue::Id(tz) = zone_of(interp, &object)? else {
        return Ok(Value::Bool(false));
    };
    let mut out = Array::new();
    match locations().into_iter().find(|l| l.name.eq_ignore_ascii_case(&tz.name)) {
        Some(l) => {
            out.set_str("country_code", Value::from(l.country));
            out.set_str("latitude", Value::Float(l.latitude));
            out.set_str("longitude", Value::Float(l.longitude));
            out.set_str("comments", Value::from(l.comments));
        }
        None => {
            out.set_str("country_code", Value::from("??"));
            out.set_str("latitude", Value::Float(0.0));
            out.set_str("longitude", Value::Float(0.0));
            out.set_str("comments", Value::from("?"));
        }
    }
    Ok(Value::array(out))
}

const GROUPS: [&str; 11] = [
    "Africa/", "America/", "Antarctica/", "Arctic/", "Asia/", "Atlantic/", "Australia/", "Europe/", "Indian/",
    "Pacific/", "UTC",
];
const ALL: i64 = 0x07FF;
const ALL_WITH_BC: i64 = 0x0FFF;
const PER_COUNTRY: i64 = 0x1000;

fn list_identifiers(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = args.int_or(0, ALL);
    let country = if args.len() > 1 && !matches!(args.get(1), Value::Null) { args.str(1).to_vec() } else { Vec::new() };
    if group == PER_COUNTRY && country.len() != 2 {
        return Err(interp.value_error(format!(
            "{}(): Argument #2 ($countryCode) must be a two-letter ISO 3166-1 compatible country code when argument #1 ($timezoneGroup) is DateTimeZone::PER_COUNTRY",
            args.function.name
        )));
    }
    let mut names: Vec<String> = match group {
        // With the old names, the system's and the bundled ones together.
        ALL_WITH_BC => {
            let carried = jiff::tz::TimeZoneDatabase::bundled();
            let system = jiff::tz::db().available();
            let bundled = carried.available();
            system.chain(bundled).map(|n| n.as_str().to_string()).collect()
        }
        _ => {
            let listed = locations().into_iter();
            if group == PER_COUNTRY {
                listed.filter(|l| l.country.as_bytes() == country).map(|l| l.name).collect()
            } else {
                let wanted = |name: &str| {
                    GROUPS.iter().enumerate().any(|(bit, prefix)| group & (1 << bit) != 0 && name.starts_with(prefix))
                };
                listed.map(|l| l.name).chain(["UTC".to_string()]).filter(|n| wanted(n)).collect()
            }
        }
    };
    names.sort();
    names.dedup();
    Ok(list(names.into_iter().map(Value::from).collect()))
}

fn list_abbreviations(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let mut by_name: IndexMap<&str, Vec<Value>> = IndexMap::new();
    for a in abbr::all() {
        let mut entry = Array::new();
        entry.set_str("dst", a.dst != 0);
        entry.set_str("offset", a.offset);
        entry.set_str("timezone_id", if a.zone.is_empty() { Value::Null } else { Value::from(a.zone.to_string()) });
        by_name.entry(a.name).or_default().push(Value::array(entry));
    }
    let mut out = Array::new();
    for (name, entries) in by_name {
        out.set_str(name, list(entries));
    }
    Ok(Value::array(out))
}

fn name_from_abbr(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let found = abbr::search(&args.str(0), args.int_or(1, -1), args.int_or(2, -1));
    Ok(match found {
        Some(a) if !a.zone.is_empty() => Value::from(a.zone.to_string()),
        _ => Value::Bool(false),
    })
}

/// The release of the system's database, "2025b", written as the version of
/// timelib's own copy is: "2025.2". "0.system" if the database does not say.
fn version(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let release = || {
        let file = std::fs::File::open(TZDATA).ok()?;
        let mut first = String::new();
        std::io::BufReader::new(file).read_line(&mut first).ok()?;
        let release = first.trim().strip_prefix("# version ")?;
        let (year, letter) = release.split_at_checked(4)?;
        let letter = *letter.as_bytes().first()?;
        (year.parse::<u16>().is_ok() && letter.is_ascii_lowercase()).then(|| format!("{year}.{}", letter - b'a' + 1))
    };
    Ok(Value::from(release().unwrap_or_else(|| "0.system".to_string())))
}

fn default_get(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::from(super::default_zone(interp).name.clone()))
}

fn default_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let text = String::from_utf8_lossy(&name);
    if TzInfo::find(&text).is_none() {
        interp.notice(format!("date_default_timezone_set(): Timezone ID '{text}' is invalid"))?;
        return Ok(Value::Bool(false));
    }
    *interp.state::<super::Globals>().zone.borrow_mut() = Some(text.into_owned());
    Ok(Value::Bool(true))
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let zone = zone_of(interp, &object)?;
    Ok(Value::array(super::with_properties(&object, properties(&zone))))
}

fn from_properties(data: &Array) -> Option<ZoneValue> {
    let (Value::Int(kind), Value::String(name)) = (data.get_str("timezone_type")?, data.get_str("timezone")?) else {
        return None;
    };
    if !(1..=3).contains(&kind) || name.contains(&0) {
        return None;
    }
    parse(&name).ok()
}

fn invalid(interp: &Interp) -> crate::control::Unwind {
    interp.error("Invalid serialization data for DateTimeZone object")
}

fn set_state(interp: &Interp, args: &mut Args) -> Result<Value> {
    let zone = from_properties(&args.array(0)).ok_or_else(|| invalid(interp))?;
    new_zone(interp, zone)
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = subject(interp, args)?;
    let data = args.array(0);
    let zone = from_properties(&data).ok_or_else(|| invalid(interp))?;
    set_zone(&object, zone);
    super::restore_properties(interp, &object, &data, &["timezone_type", "timezone"])?;
    Ok(Value::Null)
}

fn wakeup(interp: &Interp, args: &mut Args) -> Result<Value> {
    super::deprecated_wakeup(interp, args)?;
    let (object, _) = subject(interp, args)?;
    let data = object.props.borrow().clone();
    let zone = from_properties(&data).ok_or_else(|| invalid(interp))?;
    set_zone(&object, zone);
    Ok(Value::Null)
}

pub fn functions(table: &mut Table) {
    table.add("timezone_open", open);
    table.add("timezone_name_get", get_name);
    table.add("timezone_offset_get", get_offset);
    table.add("timezone_transitions_get", get_transitions);
    table.add("timezone_location_get", get_location);
    table.add("timezone_identifiers_list", list_identifiers);
    table.add("timezone_abbreviations_list", list_abbreviations);
    table.add("timezone_name_from_abbr", name_from_abbr);
    table.add("timezone_version_get", version);
    table.add("date_default_timezone_get", default_get);
    table.add("date_default_timezone_set", default_set);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, &str, usize, Handler); 11] = [
        ("__construct", "timezone:string:", 1, construct),
        ("getName", "", 0, get_name),
        ("getOffset", "datetime:DateTimeInterface:", 1, get_offset),
        ("getTransitions", "timestampBegin:int:o;timestampEnd:int:o", 0, get_transitions),
        ("getLocation", "", 0, get_location),
        ("listIdentifiers", "timezoneGroup:int:o;countryCode:?string:o", 0, list_identifiers),
        ("listAbbreviations", "", 0, list_abbreviations),
        ("__serialize", "", 0, serialize),
        ("__unserialize", "data:array:", 1, unserialize),
        ("__wakeup", "", 0, wakeup),
        ("__set_state", "array:array:", 1, set_state),
    ];
    for (name, params, required, handler) in methods {
        let name = format!("DateTimeZone::{name}");
        table.insert(name.clone(), Rc::new(method(&name, params, required, handler)));
    }
}
