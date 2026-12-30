//! `uspoof`: checks for strings that look like others. As in ICU, every
//! function takes the status and does nothing once it tells of a failure.

use crate::{ffi, Status, ZERO_ERROR};
use std::ffi::{c_void, CStr};

pub struct Checker {
    checker: *mut c_void,
    result: *mut c_void,
}

impl Drop for Checker {
    fn drop(&mut self) {
        // SAFETY: both are owned by this value alone; either may be null.
        unsafe {
            ffi::uspoof_closeCheckResult(self.result);
            ffi::uspoof_close(self.checker);
        }
    }
}

/// `USPOOF_HIGHLY_RESTRICTIVE`.
const HIGHLY_RESTRICTIVE: i32 = 0x3000_0000;

impl Checker {
    pub fn open(status: &mut Status) -> Option<Checker> {
        // SAFETY: the value made closes it.
        let checker = unsafe { ffi::uspoof_open(status) };
        if *status > ZERO_ERROR || checker.is_null() {
            return None;
        }
        // SAFETY: a live checker.
        let result = unsafe {
            ffi::uspoof_setRestrictionLevel(checker, HIGHLY_RESTRICTIVE);
            ffi::uspoof_openCheckResult(status)
        };
        Some(Checker { checker, result })
    }

    pub fn duplicate(&self) -> Option<Checker> {
        let mut status = ZERO_ERROR;
        // SAFETY: a live checker; the value made closes both.
        let (checker, result) = unsafe {
            let checker = ffi::uspoof_clone(self.checker, &mut status);
            (checker, ffi::uspoof_openCheckResult(&mut status))
        };
        let copy = Checker { checker, result };
        (status <= ZERO_ERROR && !checker.is_null()).then_some(copy)
    }

    /// The checks that failed, as bits. The text is shorter than 2 GiB.
    pub fn check(&self, text: &[u8], status: &mut Status) -> i32 {
        // SAFETY: a live checker and the text with its length.
        unsafe { ffi::uspoof_check2UTF8(self.checker, text.as_ptr(), text.len() as i32, self.result, status) }
    }

    pub fn confusable(&self, first: &[u8], second: &[u8], status: &mut Status) -> i32 {
        // SAFETY: as above.
        unsafe {
            let (a, a_length) = (first.as_ptr(), first.len() as i32);
            let (b, b_length) = (second.as_ptr(), second.len() as i32);
            ffi::uspoof_areConfusableUTF8(self.checker, a, a_length, b, b_length, status)
        }
    }

    pub fn bidi_confusable(&self, direction: i32, first: &[u8], second: &[u8], status: &mut Status) -> u32 {
        // SAFETY: as above.
        unsafe {
            let (a, a_length) = (first.as_ptr(), first.len() as i32);
            let (b, b_length) = (second.as_ptr(), second.len() as i32);
            ffi::uspoof_areBidiConfusableUTF8(self.checker, direction, a, a_length, b, b_length, status)
        }
    }

    pub fn set_allowed_locales(&self, locales: &CStr, status: &mut Status) {
        // SAFETY: a terminated string.
        unsafe { ffi::uspoof_setAllowedLocales(self.checker, locales.as_ptr(), status) };
    }

    pub fn set_checks(&self, checks: i32, status: &mut Status) {
        // SAFETY: a live checker.
        unsafe { ffi::uspoof_setChecks(self.checker, checks, status) };
    }

    /// The level is one of `USPOOF_*_RESTRICTIVE`.
    pub fn set_restriction_level(&self, level: i32) {
        // SAFETY: as above.
        unsafe { ffi::uspoof_setRestrictionLevel(self.checker, level) };
    }

    /// Allows the characters of a set pattern. `Err` if the pattern is wrong.
    pub fn set_allowed_chars(&self, pattern: &[u16], options: u32, status: &mut Status) -> Result<(), Status> {
        // SAFETY: the set is closed below; the pattern with its length.
        unsafe {
            let set = ffi::uset_openEmpty();
            ffi::uset_applyPattern(set, pattern.as_ptr(), pattern.len() as i32, options, status);
            if *status > ZERO_ERROR {
                ffi::uset_close(set);
                return Err(*status);
            }
            ffi::uset_compact(set);
            ffi::uspoof_setAllowedChars(self.checker, set, status);
            ffi::uset_close(set);
        }
        Ok(())
    }

    /// The skeleton of a text, with a direction its bidirectional one.
    pub fn skeleton(&self, text: &[u8], direction: Option<i32>, status: &mut Status) -> Vec<u8> {
        let (text, length) = (text.as_ptr(), text.len() as i32);
        let call = |out: *mut u8, capacity: i32, status: &mut Status| {
            // SAFETY: the text with its length, the buffer with its capacity.
            unsafe {
                match direction {
                    None => ffi::uspoof_getSkeletonUTF8(self.checker, 0, text, length, out, capacity, status),
                    Some(direction) => {
                        ffi::uspoof_getBidiSkeletonUTF8(self.checker, direction, text, length, out, capacity, status)
                    }
                }
            }
        };
        let mut counted = ZERO_ERROR;
        let size = call(std::ptr::null_mut(), 0, &mut counted);
        let mut out = vec![0u8; usize::try_from(size).unwrap_or(0) + 1];
        let written = call(out.as_mut_ptr(), out.len() as i32, status);
        out.truncate(usize::try_from(written).unwrap_or(0));
        out
    }
}
