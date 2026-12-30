//! Collation.

use crate::{ffi, with_status, Status};
use std::cmp::Ordering;
use std::ffi::{c_void, CStr};

pub struct Collator(*mut c_void);

impl Drop for Collator {
    fn drop(&mut self) {
        // SAFETY: owned, closed only here.
        unsafe { ffi::ucol_close(self.0) };
    }
}

impl Collator {
    pub fn open(locale: &CStr) -> Result<Collator, Status> {
        Collator::open_with_status(locale).0
    }

    /// As `open`, with the warning a success may carry.
    pub fn open_with_status(locale: &CStr) -> (Result<Collator, Status>, Status) {
        // SAFETY: a terminated name.
        let (collator, status) = with_status(|status| unsafe { ffi::ucol_open(locale.as_ptr(), status) });
        (if status > crate::ZERO_ERROR { Err(status) } else { Ok(Collator(collator)) }, status)
    }

    pub fn attribute(&self, attribute: i32) -> (i32, Status) {
        // SAFETY: a live collator; ICU checks the number.
        with_status(|status| unsafe { ffi::ucol_getAttribute(self.0, attribute, status) })
    }

    pub fn set_attribute(&self, attribute: i32, value: i32) -> Status {
        // SAFETY: as above.
        with_status(|status| unsafe { ffi::ucol_setAttribute(self.0, attribute, value, status) }).1
    }

    pub fn strength(&self) -> i32 {
        // SAFETY: a live collator.
        unsafe { ffi::ucol_getStrength(self.0) }
    }

    pub fn set_strength(&self, strength: i32) {
        // SAFETY: as above.
        unsafe { ffi::ucol_setStrength(self.0, strength) };
    }

    /// The name of the actual or valid locale.
    pub fn locale(&self, kind: i32) -> (Option<Vec<u8>>, Status) {
        // SAFETY: ICU checks the kind.
        let (name, status) = with_status(|status| unsafe { ffi::ucol_getLocaleByType(self.0, kind, status) });
        // SAFETY: a terminated string that lives as long as the collator.
        let name = (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) }.to_bytes().to_vec());
        (name, status)
    }

    /// The bytes that compare as the string collates, without their NUL.
    pub fn sort_key(&self, text: &[u16]) -> Vec<u8> {
        let write = |out: *mut u8, capacity: i32| {
            // SAFETY: the lengths of the text and the buffer.
            unsafe { ffi::ucol_getSortKey(self.0, text.as_ptr(), text.len() as i32, out, capacity) }
        };
        let length = write(std::ptr::null_mut(), 0).max(0);
        let mut key = vec![0; length as usize];
        write(key.as_mut_ptr(), length);
        key.pop();
        key
    }

    pub fn compare(&self, a: &[u16], b: &[u16]) -> Ordering {
        // SAFETY: each with its own length.
        let order = unsafe { ffi::ucol_strcoll(self.0, a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32) };
        order.cmp(&0)
    }
}
