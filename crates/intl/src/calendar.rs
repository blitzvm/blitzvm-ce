//! `icu::TimeZone` and the methods of `icu::Calendar`, through
//! `calendar.cpp`. A field, a day of the week and the other numbers that name
//! a case of an ICU enumeration are ones the enumeration has.

use crate::date::Calendar;
use crate::{with_status, Status, ZERO_ERROR};
use std::ffi::{c_char, c_int, c_void, CStr};

type P = *mut c_void;

#[rustfmt::skip]
unsafe extern "C" {
    fn blitz_zone_create(id: *const u16, length: i32) -> P;
    fn blitz_zone_default() -> P;
    fn blitz_zone_gmt() -> P;
    fn blitz_zone_unknown() -> P;
    fn blitz_zone_clone(zone: P) -> P;
    fn blitz_zone_delete(zone: P);
    fn blitz_zone_equals(a: P, b: P) -> bool;
    fn blitz_zone_same_rules(a: P, b: P) -> bool;
    fn blitz_zone_id(zone: P, buffer: *mut u16, capacity: i32) -> i32;
    fn blitz_zone_offset(zone: P, date: f64, local: bool, raw: *mut i32, dst: *mut i32, status: *mut c_int);
    fn blitz_zone_raw_offset(zone: P) -> i32;
    fn blitz_zone_dst_savings(zone: P) -> i32;
    fn blitz_zone_uses_daylight(zone: P) -> bool;
    fn blitz_zone_display_name(zone: P, daylight: bool, style: i32, locale: *const c_char, buffer: *mut u16, capacity: i32) -> i32;
    fn blitz_zone_count_equivalent(id: *const u16, length: i32) -> i32;
    fn blitz_zone_equivalent(id: *const u16, length: i32, index: i32, buffer: *mut u16, capacity: i32) -> i32;
    fn blitz_zone_canonical(id: *const u16, length: i32, buffer: *mut u16, capacity: i32, system: *mut bool, status: *mut c_int) -> i32;
    fn blitz_zone_region(id: *const u16, length: i32, buffer: *mut u8, capacity: i32, status: *mut c_int) -> i32;
    fn blitz_zone_data_version(status: *mut c_int) -> *const c_char;
    fn blitz_zone_windows_id(id: *const u16, length: i32, buffer: *mut u16, capacity: i32, status: *mut c_int) -> i32;
    fn blitz_zone_for_windows_id(id: *const u16, length: i32, region: *const c_char, buffer: *mut u16, capacity: i32, status: *mut c_int) -> i32;
    fn blitz_zone_iana_id(id: *const u16, length: i32, buffer: *mut u16, capacity: i32, status: *mut c_int) -> i32;
    fn blitz_zones_all() -> P;
    fn blitz_zones_of_region(region: *const c_char) -> P;
    fn blitz_zones_of_offset(offset: i32) -> P;
    fn blitz_zones_of_type(kind: i32, region: *const c_char, offset: *const i32, status: *mut c_int) -> P;
    fn blitz_words_next(words: P, length: *mut i32, status: *mut c_int) -> *const c_char;
    fn blitz_words_reset(words: P, status: *mut c_int);
    fn blitz_words_delete(words: P);
    fn blitz_cal_create(zone: P, locale: *const c_char, status: *mut c_int) -> P;
    fn blitz_cal_gregorian(zone: P, locale: *const c_char, status: *mut c_int) -> P;
    fn blitz_cal_of_fields(fields: *const i32, count: i32, status: *mut c_int) -> P;
    fn blitz_cal_clone(calendar: P) -> P;
    fn blitz_cal_is_gregorian(calendar: P) -> bool;
    fn blitz_cal_set(calendar: P, field: i32, value: i32);
    fn blitz_cal_set_fields(calendar: P, fields: *const i32, count: i32);
    fn blitz_cal_add(calendar: P, field: i32, amount: i32, status: *mut c_int);
    fn blitz_cal_roll(calendar: P, field: i32, amount: i32, status: *mut c_int);
    fn blitz_cal_clear(calendar: P);
    fn blitz_cal_clear_field(calendar: P, field: i32);
    fn blitz_cal_is_set(calendar: P, field: i32) -> bool;
    fn blitz_cal_time(calendar: P, status: *mut c_int) -> f64;
    fn blitz_cal_set_time(calendar: P, time: f64, status: *mut c_int);
    fn blitz_cal_now() -> f64;
    fn blitz_cal_equals(a: P, b: P, status: *mut c_int) -> bool;
    fn blitz_cal_before(a: P, b: P, status: *mut c_int) -> bool;
    fn blitz_cal_after(a: P, b: P, status: *mut c_int) -> bool;
    fn blitz_cal_equivalent(a: P, b: P) -> bool;
    fn blitz_cal_difference(calendar: P, when: f64, field: i32, status: *mut c_int) -> i32;
    fn blitz_cal_limit(calendar: P, which: i32, field: i32, status: *mut c_int) -> i32;
    fn blitz_cal_day_type(calendar: P, day: i32, status: *mut c_int) -> i32;
    fn blitz_cal_weekend_transition(calendar: P, day: i32, status: *mut c_int) -> i32;
    fn blitz_cal_is_weekend(calendar: P) -> bool;
    fn blitz_cal_is_weekend_at(calendar: P, date: f64, status: *mut c_int) -> bool;
    fn blitz_cal_first_day(calendar: P, status: *mut c_int) -> i32;
    fn blitz_cal_set_first_day(calendar: P, day: i32);
    fn blitz_cal_minimal_days(calendar: P) -> i32;
    fn blitz_cal_set_minimal_days(calendar: P, days: i32);
    fn blitz_cal_is_lenient(calendar: P) -> bool;
    fn blitz_cal_set_lenient(calendar: P, lenient: bool);
    fn blitz_cal_repeated_option(calendar: P) -> i32;
    fn blitz_cal_skipped_option(calendar: P) -> i32;
    fn blitz_cal_set_repeated_option(calendar: P, option: i32);
    fn blitz_cal_set_skipped_option(calendar: P, option: i32);
    fn blitz_cal_type(calendar: P) -> *const c_char;
    fn blitz_cal_locale(calendar: P, kind: i32, buffer: *mut u8, capacity: i32, status: *mut c_int) -> i32;
    fn blitz_cal_zone(calendar: P) -> P;
    fn blitz_cal_set_zone(calendar: P, zone: P);
    fn blitz_cal_keyword_values(key: *const c_char, locale: *const c_char, common: bool, status: *mut c_int) -> P;
    fn blitz_cal_available(index: i32, count: *mut i32) -> *const c_char;
    fn blitz_cal_set_change(calendar: P, date: f64, status: *mut c_int);
    fn blitz_cal_change(calendar: P) -> f64;
    fn blitz_cal_is_leap_year(calendar: P, year: i32) -> bool;
}

/// The text a function writes into a buffer it is given.
fn written(mut call: impl FnMut(*mut u16, i32, *mut c_int) -> i32) -> (Vec<u16>, Status) {
    let mut out = vec![0u16; 128];
    loop {
        let (length, status) = with_status(|status| call(out.as_mut_ptr(), out.len() as i32, status));
        let length = usize::try_from(length).unwrap_or(0);
        if length > out.len() {
            out.resize(length, 0);
            continue;
        }
        out.truncate(length);
        return (out, status);
    }
}

fn kept(text: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: ICU answers with null or a string it keeps.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec())
}

pub struct TimeZone(P);

impl Drop for TimeZone {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { blitz_zone_delete(self.0) };
    }
}

impl Clone for TimeZone {
    fn clone(&self) -> TimeZone {
        // SAFETY: a live zone.
        TimeZone(unsafe { blitz_zone_clone(self.0) })
    }
}

impl PartialEq for TimeZone {
    fn eq(&self, other: &TimeZone) -> bool {
        // SAFETY: two live zones.
        unsafe { blitz_zone_equals(self.0, other.0) }
    }
}

// SAFETY of the methods: a live zone, names with their lengths and buffers with
// their capacities.
impl TimeZone {
    /// The zone of an ID; the unknown zone for one ICU does not know.
    pub fn new(id: &[u16]) -> TimeZone {
        TimeZone(unsafe { blitz_zone_create(id.as_ptr(), id.len() as i32) })
    }

    /// The process's zone.
    pub fn system_default() -> TimeZone {
        TimeZone(unsafe { blitz_zone_default() })
    }

    pub fn gmt() -> TimeZone {
        TimeZone(unsafe { blitz_zone_gmt() })
    }

    pub fn unknown() -> TimeZone {
        TimeZone(unsafe { blitz_zone_unknown() })
    }

    pub fn id(&self) -> Vec<u16> {
        written(|out, capacity, _| unsafe { blitz_zone_id(self.0, out, capacity) }).0
    }

    pub fn same_rules(&self, other: &TimeZone) -> bool {
        unsafe { blitz_zone_same_rules(self.0, other.0) }
    }

    /// The raw and the daylight offsets, in milliseconds.
    pub fn offset(&self, date: f64, local: bool) -> (i32, i32, Status) {
        let (mut raw, mut dst) = (0, 0);
        let ((), status) =
            with_status(|status| unsafe { blitz_zone_offset(self.0, date, local, &mut raw, &mut dst, status) });
        (raw, dst, status)
    }

    pub fn raw_offset(&self) -> i32 {
        unsafe { blitz_zone_raw_offset(self.0) }
    }

    pub fn dst_savings(&self) -> i32 {
        unsafe { blitz_zone_dst_savings(self.0) }
    }

    pub fn uses_daylight_time(&self) -> bool {
        unsafe { blitz_zone_uses_daylight(self.0) }
    }

    pub fn display_name(&self, daylight: bool, style: i32, locale: &CStr) -> Vec<u16> {
        written(|out, capacity, _| unsafe {
            blitz_zone_display_name(self.0, daylight, style, locale.as_ptr(), out, capacity)
        })
        .0
    }
}

pub fn count_equivalent_ids(id: &[u16]) -> i32 {
    // SAFETY: the name with its length.
    unsafe { blitz_zone_count_equivalent(id.as_ptr(), id.len() as i32) }
}

pub fn equivalent_id(id: &[u16], index: i32) -> Vec<u16> {
    // SAFETY: the name with its length, a buffer with its capacity.
    written(|out, capacity, _| unsafe {
        blitz_zone_equivalent(id.as_ptr(), id.len() as i32, index, out, capacity)
    })
    .0
}

/// The canonical ID, and whether the ID is one of the system's zones.
pub fn canonical_id(id: &[u16]) -> (Vec<u16>, bool, Status) {
    let mut system = false;
    // SAFETY: as above.
    let (canonical, status) = written(|out, capacity, status| unsafe {
        blitz_zone_canonical(id.as_ptr(), id.len() as i32, out, capacity, &mut system, status)
    });
    (canonical, system, status)
}

pub fn region(id: &[u16]) -> (Vec<u8>, Status) {
    let mut out = [0u8; 3];
    // SAFETY: as above.
    let (length, status) = with_status(|status| unsafe {
        blitz_zone_region(id.as_ptr(), id.len() as i32, out.as_mut_ptr(), out.len() as i32, status)
    });
    let length = usize::try_from(length).unwrap_or(0).min(out.len());
    (out[..length].to_vec(), status)
}

pub fn data_version() -> (Vec<u8>, Status) {
    // SAFETY: a status.
    let (version, status) = with_status(|status| unsafe { blitz_zone_data_version(status) });
    (kept(version).unwrap_or_default(), status)
}

pub fn windows_id(id: &[u16]) -> (Vec<u16>, Status) {
    // SAFETY: as above.
    written(|out, capacity, status| unsafe {
        blitz_zone_windows_id(id.as_ptr(), id.len() as i32, out, capacity, status)
    })
}

pub fn id_for_windows_id(id: &[u16], region: Option<&CStr>) -> (Vec<u16>, Status) {
    let region = region.map_or(std::ptr::null(), CStr::as_ptr);
    // SAFETY: as above, and a terminated region or null.
    written(|out, capacity, status| unsafe {
        blitz_zone_for_windows_id(id.as_ptr(), id.len() as i32, region, out, capacity, status)
    })
}

pub fn iana_id(id: &[u16]) -> (Vec<u16>, Status) {
    // SAFETY: as above.
    written(|out, capacity, status| unsafe {
        blitz_zone_iana_id(id.as_ptr(), id.len() as i32, out, capacity, status)
    })
}

/// A list of words ICU gives one at a time.
pub struct Words(P);

impl Drop for Words {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { blitz_words_delete(self.0) };
    }
}

fn words(list: P) -> Option<Words> {
    (!list.is_null()).then(|| Words(list))
}

impl Words {
    pub fn advance(&self) -> (Option<Vec<u8>>, Status) {
        let mut length = 0;
        // SAFETY: a live list; a word lives until the next one.
        let (word, status) = with_status(|status| unsafe { blitz_words_next(self.0, &mut length, status) });
        let word = (!word.is_null() && status <= ZERO_ERROR).then(|| {
            // SAFETY: a word of the length told.
            unsafe { std::slice::from_raw_parts(word.cast::<u8>(), length as usize) }.to_vec()
        });
        (word, status)
    }

    pub fn reset(&self) -> Status {
        // SAFETY: a live list.
        with_status(|status| unsafe { blitz_words_reset(self.0, status) }).1
    }
}

pub fn zones() -> Option<Words> {
    // SAFETY: the list is the caller's, as below.
    words(unsafe { blitz_zones_all() })
}

pub fn zones_of_region(region: &CStr) -> Option<Words> {
    // SAFETY: a terminated name.
    words(unsafe { blitz_zones_of_region(region.as_ptr()) })
}

pub fn zones_of_offset(offset: i32) -> Option<Words> {
    // SAFETY: a number.
    words(unsafe { blitz_zones_of_offset(offset) })
}

/// `kind` is a `USystemTimeZoneType`.
pub fn zones_of_type(kind: i32, region: Option<&CStr>, offset: Option<i32>) -> Result<Words, Status> {
    let region = region.map_or(std::ptr::null(), CStr::as_ptr);
    let offset = offset.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: a terminated region and a number, either may be null.
    let (list, status) = with_status(|status| unsafe { blitz_zones_of_type(kind, region, offset, status) });
    words(list).filter(|_| status <= ZERO_ERROR).ok_or(status)
}

pub fn keyword_values(key: &CStr, locale: &CStr, common: bool) -> Result<Words, Status> {
    // SAFETY: terminated names.
    let (list, status) =
        with_status(|status| unsafe { blitz_cal_keyword_values(key.as_ptr(), locale.as_ptr(), common, status) });
    words(list).ok_or(status)
}

pub fn available_locales() -> Vec<Vec<u8>> {
    let mut count = 0;
    (0..)
        // SAFETY: the function tells the count and answers null past it.
        .map_while(|index| kept(unsafe { blitz_cal_available(index, &mut count) }))
        .collect()
}

pub fn now() -> f64 {
    // SAFETY: no arguments.
    unsafe { blitz_cal_now() }
}

fn calendar((calendar, status): (P, Status)) -> Result<Calendar, Status> {
    // One made in spite of a failure is closed.
    let calendar = (!calendar.is_null()).then(|| Calendar(calendar));
    calendar.filter(|_| status <= ZERO_ERROR).ok_or(status)
}

// SAFETY of the methods: live calendars and zones, and fields with their count.
impl Calendar {
    /// The calendar of the locale.
    pub fn of_locale(zone: &TimeZone, locale: &CStr) -> Result<Calendar, Status> {
        calendar(with_status(|status| unsafe { blitz_cal_create(zone.0, locale.as_ptr(), status) }))
    }

    pub fn gregorian(zone: &TimeZone, locale: &CStr) -> Result<Calendar, Status> {
        calendar(with_status(|status| unsafe { blitz_cal_gregorian(zone.0, locale.as_ptr(), status) }))
    }

    /// A Gregorian calendar at the 3, 5 or 6 fields, year first.
    pub fn of_fields(fields: &[i32]) -> Result<Calendar, Status> {
        let count = fields.len() as i32;
        calendar(with_status(|status| unsafe { blitz_cal_of_fields(fields.as_ptr(), count, status) }))
    }

    pub fn duplicate(&self) -> Option<Calendar> {
        calendar((unsafe { blitz_cal_clone(self.0) }, ZERO_ERROR)).ok()
    }

    pub fn is_gregorian(&self) -> bool {
        unsafe { blitz_cal_is_gregorian(self.0) }
    }

    pub fn set_field(&self, field: i32, value: i32) {
        unsafe { blitz_cal_set(self.0, field, value) };
    }

    pub fn set_fields(&self, fields: &[i32]) {
        unsafe { blitz_cal_set_fields(self.0, fields.as_ptr(), fields.len() as i32) };
    }

    pub fn add(&self, field: i32, amount: i32) -> Status {
        with_status(|status| unsafe { blitz_cal_add(self.0, field, amount, status) }).1
    }

    pub fn roll(&self, field: i32, amount: i32) -> Status {
        with_status(|status| unsafe { blitz_cal_roll(self.0, field, amount, status) }).1
    }

    pub fn clear(&self, field: Option<i32>) {
        match field {
            Some(field) => unsafe { blitz_cal_clear_field(self.0, field) },
            None => unsafe { blitz_cal_clear(self.0) },
        }
    }

    pub fn is_set(&self, field: i32) -> bool {
        unsafe { blitz_cal_is_set(self.0, field) }
    }

    pub fn time(&self) -> (f64, Status) {
        with_status(|status| unsafe { blitz_cal_time(self.0, status) })
    }

    pub fn set_time(&self, time: f64) -> Status {
        with_status(|status| unsafe { blitz_cal_set_time(self.0, time, status) }).1
    }

    pub fn equals(&self, other: &Calendar) -> (bool, Status) {
        with_status(|status| unsafe { blitz_cal_equals(self.0, other.0, status) })
    }

    pub fn before(&self, other: &Calendar) -> (bool, Status) {
        with_status(|status| unsafe { blitz_cal_before(self.0, other.0, status) })
    }

    pub fn after(&self, other: &Calendar) -> (bool, Status) {
        with_status(|status| unsafe { blitz_cal_after(self.0, other.0, status) })
    }

    pub fn is_equivalent_to(&self, other: &Calendar) -> bool {
        unsafe { blitz_cal_equivalent(self.0, other.0) }
    }

    pub fn field_difference(&self, when: f64, field: i32) -> (i32, Status) {
        with_status(|status| unsafe { blitz_cal_difference(self.0, when, field, status) })
    }

    /// `which`: the actual maximum and minimum, the maximum and minimum, the
    /// greatest minimum, the least maximum.
    pub fn limit(&self, which: i32, field: i32) -> (i32, Status) {
        with_status(|status| unsafe { blitz_cal_limit(self.0, which, field, status) })
    }

    pub fn day_of_week_type(&self, day: i32) -> (i32, Status) {
        with_status(|status| unsafe { blitz_cal_day_type(self.0, day, status) })
    }

    pub fn weekend_transition(&self, day: i32) -> (i32, Status) {
        with_status(|status| unsafe { blitz_cal_weekend_transition(self.0, day, status) })
    }

    pub fn is_weekend(&self) -> bool {
        unsafe { blitz_cal_is_weekend(self.0) }
    }

    pub fn is_weekend_at(&self, date: f64) -> (bool, Status) {
        with_status(|status| unsafe { blitz_cal_is_weekend_at(self.0, date, status) })
    }

    pub fn first_day_of_week(&self) -> (i32, Status) {
        with_status(|status| unsafe { blitz_cal_first_day(self.0, status) })
    }

    pub fn set_first_day_of_week(&self, day: i32) {
        unsafe { blitz_cal_set_first_day(self.0, day) };
    }

    pub fn minimal_days_in_first_week(&self) -> i32 {
        unsafe { blitz_cal_minimal_days(self.0) }
    }

    pub fn set_minimal_days_in_first_week(&self, days: i32) {
        unsafe { blitz_cal_set_minimal_days(self.0, days) };
    }

    pub fn is_lenient(&self) -> bool {
        unsafe { blitz_cal_is_lenient(self.0) }
    }

    pub fn set_lenient(&self, lenient: bool) {
        unsafe { blitz_cal_set_lenient(self.0, lenient) };
    }

    pub fn repeated_wall_time_option(&self) -> i32 {
        unsafe { blitz_cal_repeated_option(self.0) }
    }

    pub fn skipped_wall_time_option(&self) -> i32 {
        unsafe { blitz_cal_skipped_option(self.0) }
    }

    pub fn set_repeated_wall_time_option(&self, option: i32) {
        unsafe { blitz_cal_set_repeated_option(self.0, option) };
    }

    pub fn set_skipped_wall_time_option(&self, option: i32) {
        unsafe { blitz_cal_set_skipped_option(self.0, option) };
    }

    pub fn kind(&self) -> Vec<u8> {
        kept(unsafe { blitz_cal_type(self.0) }).unwrap_or_default()
    }

    pub fn locale(&self, kind: i32) -> (Vec<u8>, Status) {
        let mut name = [0u8; 157];
        let (length, status) = with_status(|status| unsafe {
            blitz_cal_locale(self.0, kind, name.as_mut_ptr(), name.len() as i32, status)
        });
        let length = usize::try_from(length).unwrap_or(0).min(name.len());
        (name[..length].to_vec(), status)
    }

    pub fn zone(&self) -> TimeZone {
        TimeZone(unsafe { blitz_cal_zone(self.0) })
    }

    pub fn set_zone(&self, zone: &TimeZone) {
        unsafe { blitz_cal_set_zone(self.0, zone.0) };
    }

    /// Of a Gregorian calendar.
    pub fn set_gregorian_change(&self, date: f64) -> Status {
        if !self.is_gregorian() {
            return crate::ILLEGAL_ARGUMENT_ERROR;
        }
        with_status(|status| unsafe { blitz_cal_set_change(self.0, date, status) }).1
    }

    pub fn gregorian_change(&self) -> f64 {
        if !self.is_gregorian() {
            return 0.0;
        }
        unsafe { blitz_cal_change(self.0) }
    }

    pub fn is_leap_year(&self, year: i32) -> bool {
        self.is_gregorian() && unsafe { blitz_cal_is_leap_year(self.0, year) }
    }
}
