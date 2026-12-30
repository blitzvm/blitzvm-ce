//! The date library behind the extension: parsing of date texts, calendar
//! arithmetic, time zones and differences.
//
// A close port of `timelib.h` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

pub mod abbr;
pub mod astro;
pub mod calendar;
pub mod interval;
pub mod iso_interval;
pub mod parse_date;
pub mod parse_format;
pub mod parse_zone;
pub mod scan;
pub mod tm;
pub mod zone;

use std::rc::Rc;
pub use zone::TzInfo;

/// A field that a text did not give.
pub const UNSET: i64 = -9_999_999;

/// The kinds of zone a time can carry; `0` is none.
pub const ZONETYPE_OFFSET: u8 = 1;
pub const ZONETYPE_ABBR: u8 = 2;
pub const ZONETYPE_ID: u8 = 3;

pub const SPECIAL_WEEKDAY: u8 = 1;
pub const SPECIAL_DAY_OF_WEEK_IN_MONTH: u8 = 2;
pub const SPECIAL_LAST_DAY_OF_WEEK_IN_MONTH: u8 = 3;

pub const FIRST_DAY_OF_MONTH: u8 = 1;
pub const LAST_DAY_OF_MONTH: u8 = 2;

/// An amount of time: what relative words say, and what a difference is.
#[derive(Clone, Default, Debug)]
pub struct RelTime {
    pub y: i64,
    pub m: i64,
    pub d: i64,
    pub h: i64,
    pub i: i64,
    pub s: i64,
    pub us: i64,
    pub weekday: i64,
    pub weekday_behavior: i64,
    pub first_last_day_of: u8,
    pub invert: bool,
    /// Whole days of a difference, or `UNSET`.
    pub days: i64,
    pub special_type: u8,
    pub special_amount: i64,
    pub have_weekday_relative: bool,
    pub have_special_relative: bool,
}

/// A date and time with its zone, and the timestamp that goes with them.
#[derive(Clone, Default, Debug)]
pub struct Time {
    pub y: i64,
    pub m: i64,
    pub d: i64,
    pub h: i64,
    pub i: i64,
    pub s: i64,
    pub us: i64,
    /// Offset from UTC in seconds, without daylight saving for abbreviations.
    pub z: i64,
    pub tz_abbr: String,
    pub tz: Option<Rc<TzInfo>>,
    pub dst: i64,
    pub relative: RelTime,
    /// Seconds since 1970 in UTC.
    pub sse: i64,
    pub have_time: u32,
    pub have_date: bool,
    pub have_zone: u32,
    pub have_relative: bool,
    pub is_localtime: bool,
    pub zone_type: u8,
}

impl Time {
    /// A time in a named zone, showing the moment `ts`.
    pub fn in_zone(tz: Rc<TzInfo>, ts: i64) -> Time {
        let mut time = Time { tz: Some(tz), zone_type: ZONETYPE_ID, ..Time::default() };
        tm::unixtime2local(&mut time, ts);
        time
    }


    pub fn tz_name(&self) -> &str {
        self.tz.as_ref().map_or("", |tz| tz.name.as_str())
    }

    /// Order of two moments.
    pub fn compare(&self, other: &Time) -> std::cmp::Ordering {
        (self.sse, self.us).cmp(&(other.sse, other.us))
    }
}
