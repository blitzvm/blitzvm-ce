//! `udat` and `ucal`: date formats and the calendars they count with.

use crate::{ffi, text_of, with_status, Status, ZERO_ERROR};
use std::ffi::{c_void, CStr};

pub struct DateFormat(*mut c_void);

impl Drop for DateFormat {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::udat_close(self.0) };
    }
}

pub struct Calendar(pub(crate) *mut c_void);

impl Drop for Calendar {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::ucal_close(self.0) };
    }
}

/// `UCAL_*` calendar types.
pub const TRADITIONAL: i32 = 0;
pub const GREGORIAN: i32 = 1;

/// Whether ICU knows the zone.
pub fn known_zone(id: &[u16]) -> bool {
    let mut system = 0i8;
    // SAFETY: the name with its length; `text_of` gives a buffer and its size.
    let found = text_of(|out, capacity, status| unsafe {
        ffi::ucal_getCanonicalTimeZoneID(id.as_ptr(), id.len() as i32, out, capacity, &mut system, status)
    });
    found.is_ok()
}

impl Calendar {
    pub fn open(zone: &[u16], locale: &CStr, kind: i32) -> Result<Calendar, Status> {
        // SAFETY: the zone with its length, a terminated name.
        let (calendar, status) = with_status(|status| unsafe {
            ffi::ucal_open(zone.as_ptr(), zone.len() as i32, locale.as_ptr(), kind, status)
        });
        if status > ZERO_ERROR || calendar.is_null() { Err(status) } else { Ok(Calendar(calendar)) }
    }

    /// Counts every date in the Gregorian way.
    pub fn make_proleptic(&self) {
        // SAFETY: a live calendar.
        with_status(|status| unsafe { ffi::ucal_setGregorianChange(self.0, f64::NEG_INFINITY, status) });
    }

    pub fn set_time_zone(&self, zone: &[u16]) -> Status {
        // SAFETY: the zone with its length.
        with_status(|status| unsafe { ffi::ucal_setTimeZone(self.0, zone.as_ptr(), zone.len() as i32, status) }).1
    }

    pub fn time_zone(&self) -> Result<Vec<u16>, Status> {
        // SAFETY: `text_of` gives a buffer and its size.
        text_of(|out, capacity, status| unsafe { ffi::ucal_getTimeZoneID(self.0, out, capacity, status) })
    }

    /// The month counts from zero.
    pub fn set(&self, [year, month, day, hour, minute, second]: [i32; 6]) -> Status {
        // SAFETY: a live calendar.
        with_status(|status| unsafe {
            ffi::ucal_setDateTime(self.0, year, month, day, hour, minute, second, status)
        })
        .1
    }

    pub fn millis(&self) -> (f64, Status) {
        // SAFETY: a live calendar.
        with_status(|status| unsafe { ffi::ucal_getMillis(self.0, status) })
    }

    /// `field` is a `UCalendarDateFields` below their count.
    pub fn get(&self, field: i32) -> (i32, Status) {
        // SAFETY: a live calendar.
        with_status(|status| unsafe { ffi::ucal_get(self.0, field, status) })
    }

    pub fn in_daylight_time(&self) -> (bool, Status) {
        // SAFETY: a live calendar.
        with_status(|status| unsafe { ffi::ucal_inDaylightTime(self.0, status) != 0 })
    }
}

impl DateFormat {
    /// The styles are `UDateFormatStyle`s; the pattern counts when both are
    /// `UDAT_PATTERN`.
    pub fn open(time_style: i32, date_style: i32, locale: &CStr, pattern: &[u16]) -> (Option<DateFormat>, Status) {
        // SAFETY: a terminated name, the pattern with its length, no zone.
        let (format, status) = with_status(|status| unsafe {
            let pattern_at = if pattern.is_empty() { std::ptr::null() } else { pattern.as_ptr() };
            let (locale, length) = (locale.as_ptr(), pattern.len() as i32);
            ffi::udat_open(time_style, date_style, locale, std::ptr::null(), 0, pattern_at, length, status)
        });
        let format = (!format.is_null()).then(|| DateFormat(format));
        (format.filter(|_| status <= ZERO_ERROR), status)
    }

    pub fn duplicate(&self) -> Option<DateFormat> {
        // SAFETY: a live format; the result is a new one or null.
        let (copy, status) = with_status(|status| unsafe { ffi::udat_clone(self.0, status) });
        (!copy.is_null() && status <= ZERO_ERROR).then(|| DateFormat(copy))
    }

    /// A copy of the calendar it counts with.
    pub fn calendar(&self) -> Result<Calendar, Status> {
        // SAFETY: the format's calendar lives as long as it.
        let (copy, status) =
            with_status(|status| unsafe { ffi::ucal_clone(ffi::udat_getCalendar(self.0), status) });
        if status > ZERO_ERROR || copy.is_null() { Err(status) } else { Ok(Calendar(copy)) }
    }

    /// The format takes a copy of the calendar.
    pub fn set_calendar(&self, calendar: &Calendar) {
        // SAFETY: both live.
        unsafe { ffi::udat_setCalendar(self.0, calendar.0) };
    }

    /// `date` is in milliseconds since 1970.
    pub fn format(&self, date: f64) -> Result<Vec<u16>, Status> {
        // SAFETY: `text_of` gives a buffer and its size; no position is asked.
        text_of(|out, capacity, status| unsafe {
            ffi::udat_format(self.0, date, out, capacity, std::ptr::null_mut(), status)
        })
    }

    /// The instant the text names, from `position`, which moves past it.
    pub fn parse(&self, text: &[u16], position: Option<&mut i32>) -> (f64, Status) {
        let position = position.map_or(std::ptr::null_mut(), std::ptr::from_mut);
        // SAFETY: the text with its length; ICU checks the position.
        with_status(|status| unsafe {
            ffi::udat_parse(self.0, text.as_ptr(), text.len() as i32, position, status)
        })
    }

    /// As `parse`, into the format's own calendar, which keeps the fields.
    /// The result is a copy of it.
    pub fn parse_calendar(&self, text: &[u16], position: Option<&mut i32>) -> Result<Calendar, Status> {
        let position = position.map_or(std::ptr::null_mut(), std::ptr::from_mut);
        // SAFETY: the format's calendar, the text with its length.
        let ((), status) = with_status(|status| unsafe {
            let calendar = ffi::udat_getCalendar(self.0);
            ffi::udat_parseCalendar(self.0, calendar, text.as_ptr(), text.len() as i32, position, status);
        });
        if status > ZERO_ERROR {
            return Err(status);
        }
        self.calendar()
    }

    pub fn pattern(&self) -> Result<Vec<u16>, Status> {
        // SAFETY: `text_of` gives a buffer and its size.
        text_of(|out, capacity, status| unsafe { ffi::udat_toPattern(self.0, 0, out, capacity, status) })
    }

    pub fn apply_pattern(&self, localized: bool, pattern: &[u16]) {
        // SAFETY: the pattern with its length.
        unsafe { ffi::udat_applyPattern(self.0, localized.into(), pattern.as_ptr(), pattern.len() as i32) };
    }

    pub fn locale(&self, kind: i32) -> (Option<Vec<u8>>, Status) {
        // SAFETY: ICU checks the kind.
        let (name, status) = with_status(|status| unsafe { ffi::udat_getLocaleByType(self.0, kind, status) });
        // SAFETY: a terminated string that lives as long as the format.
        let name = (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) }.to_bytes().to_vec());
        (name, status)
    }

    pub fn is_lenient(&self) -> bool {
        // SAFETY: a live format.
        unsafe { ffi::udat_isLenient(self.0) != 0 }
    }

    pub fn set_lenient(&self, lenient: bool) {
        // SAFETY: a live format.
        unsafe { ffi::udat_setLenient(self.0, lenient.into()) };
    }
}
