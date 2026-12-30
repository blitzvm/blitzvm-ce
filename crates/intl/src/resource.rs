//! `ures`: ICU's resource bundles.

use crate::{ffi, with_status, Status, ZERO_ERROR};
use std::ffi::{c_void, CStr};

pub struct Bundle(*mut c_void);

impl Drop for Bundle {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::ures_close(self.0) };
    }
}

/// What a resource holds.
pub enum Resource {
    String(Vec<u16>),
    Binary(Vec<u8>),
    Int(i32),
    Ints(Vec<i32>),
    /// A table or an array, which is a bundle of its own.
    Bundle,
}

/// `URES_TABLE`.
const TABLE: i32 = 2;

fn bundle((bundle, status): (*mut c_void, Status)) -> (Option<Bundle>, Status) {
    // A failed call may still have made one, which is closed.
    let bundle = (!bundle.is_null()).then(|| Bundle(bundle));
    (bundle.filter(|_| status <= ZERO_ERROR), status)
}

/// The items of a C array.
///
/// # Safety
/// `items` is null or has `length` of them.
unsafe fn copied<T: Clone>(items: *const T, length: i32) -> Vec<T> {
    if items.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller's.
    unsafe { std::slice::from_raw_parts(items, length as usize) }.to_vec()
}

impl Bundle {
    /// The bundle of a locale; `direct` leaves out the locales it falls back
    /// to.
    pub fn open(name: Option<&CStr>, locale: &CStr, direct: bool) -> (Option<Bundle>, Status) {
        let name = name.map_or(std::ptr::null(), CStr::as_ptr);
        let open = if direct { ffi::ures_openDirect } else { ffi::ures_open };
        // SAFETY: terminated strings.
        bundle(with_status(|status| unsafe { open(name, locale.as_ptr(), status) }))
    }

    pub fn by_key(&self, key: &CStr) -> (Option<Bundle>, Status) {
        // SAFETY: a live bundle and a terminated string.
        bundle(with_status(|status| unsafe {
            ffi::ures_getByKey(self.0, key.as_ptr(), std::ptr::null_mut(), status)
        }))
    }

    pub fn by_index(&self, index: i32) -> (Option<Bundle>, Status) {
        // SAFETY: a live bundle.
        bundle(with_status(|status| unsafe { ffi::ures_getByIndex(self.0, index, std::ptr::null_mut(), status) }))
    }

    pub fn len(&self) -> i32 {
        // SAFETY: as above.
        unsafe { ffi::ures_getSize(self.0) }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_table(&self) -> bool {
        // SAFETY: as above.
        unsafe { ffi::ures_getType(self.0) == TABLE }
    }

    /// The key it has in its table.
    pub fn key(&self) -> Vec<u8> {
        // SAFETY: the key lives as long as the bundle.
        unsafe {
            let key = ffi::ures_getKey(self.0);
            if key.is_null() { Vec::new() } else { CStr::from_ptr(key).to_bytes().to_vec() }
        }
    }

    /// The locale the data really comes from.
    pub fn actual_locale(&self) -> Vec<u8> {
        // SAFETY: a live bundle; the name is a string ICU keeps, or null.
        unsafe {
            let mut status = ZERO_ERROR;
            let name = ffi::ures_getLocaleByType(self.0, 0, &mut status);
            if name.is_null() { Vec::new() } else { CStr::from_ptr(name).to_bytes().to_vec() }
        }
    }

    /// What it holds, and the status, which starts as `status`.
    pub fn resource(&self, mut status: Status) -> (Resource, Status) {
        let mut length = 0;
        // SAFETY: a live bundle, asked for what its type says it has; the
        // arrays live as long as it does.
        let resource = unsafe {
            match ffi::ures_getType(self.0) {
                0 => {
                    let text = ffi::ures_getString(self.0, &mut length, &mut status);
                    Resource::String(copied(text, length))
                }
                1 => {
                    let bytes = ffi::ures_getBinary(self.0, &mut length, &mut status);
                    Resource::Binary(copied(bytes, length))
                }
                7 => Resource::Int(ffi::ures_getInt(self.0, &mut status)),
                14 => {
                    let numbers = ffi::ures_getIntVector(self.0, &mut length, &mut status);
                    Resource::Ints(copied(numbers, length))
                }
                _ => Resource::Bundle,
            }
        };
        (resource, status)
    }
}

/// The locales a bundle has data for.
pub fn locales(name: Option<&CStr>) -> Result<Vec<Vec<u8>>, Status> {
    let name = name.map_or(std::ptr::null(), CStr::as_ptr);
    // SAFETY: a terminated string or null; the list is closed below.
    let (list, status) = with_status(|status| unsafe { ffi::ures_openAvailableLocales(name, status) });
    if status > ZERO_ERROR {
        return Err(status);
    }
    Ok(crate::words(list))
}
