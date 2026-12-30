//! `uloc`: locale names, their parts and what they are called.

use crate::{ffi, text_of, with_status, Status, BUFFER_OVERFLOW_ERROR, ZERO_ERROR};
use std::ffi::{c_char, c_int, CStr, CString};

/// The text a call writes in bytes, asked again if the buffer was short.
fn chars_of(mut call: impl FnMut(*mut c_char, i32, *mut c_int) -> i32) -> Result<Vec<u8>, Status> {
    let mut buffer = vec![0u8; 157];
    loop {
        let mut status = ZERO_ERROR;
        let length = call(buffer.as_mut_ptr().cast(), buffer.len() as i32, &mut status);
        let wanted = usize::try_from(length).unwrap_or(0);
        if status == BUFFER_OVERFLOW_ERROR && wanted >= buffer.len() {
            buffer = vec![0; wanted + 1];
            continue;
        }
        if status > ZERO_ERROR {
            return Err(status);
        }
        buffer.truncate(wanted);
        return Ok(buffer);
    }
}

/// A part of a name.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Language,
    Script,
    Region,
    Variant,
}

/// The part, empty where the name has none.
pub fn part(name: &CStr, part: Part) -> Result<Vec<u8>, Status> {
    let function = match part {
        Part::Language => ffi::uloc_getLanguage,
        Part::Script => ffi::uloc_getScript,
        Part::Region => ffi::uloc_getCountry,
        Part::Variant => ffi::uloc_getVariant,
    };
    // SAFETY: a terminated name; `chars_of` gives a buffer and its size.
    chars_of(|out, capacity, status| unsafe { function(name.as_ptr(), out, capacity, status) })
}

/// The name in ICU's form, or `None` where it has none.
pub fn canonical(name: &CStr) -> Option<CString> {
    CString::new(canonical_bytes(name).ok().filter(|bytes| !bytes.is_empty())?).ok()
}

pub fn canonical_bytes(name: &CStr) -> Result<Vec<u8>, Status> {
    // SAFETY: as `part`.
    chars_of(|out, capacity, status| unsafe { ffi::uloc_canonicalize(name.as_ptr(), out, capacity, status) })
}

pub fn add_likely_subtags(name: &CStr) -> Result<Vec<u8>, Status> {
    // SAFETY: as `part`.
    chars_of(|out, capacity, status| unsafe { ffi::uloc_addLikelySubtags(name.as_ptr(), out, capacity, status) })
}

pub fn minimize_subtags(name: &CStr) -> Result<Vec<u8>, Status> {
    // SAFETY: as `part`.
    chars_of(|out, capacity, status| unsafe { ffi::uloc_minimizeSubtags(name.as_ptr(), out, capacity, status) })
}

/// What a part of the name, or with `None` the whole of it, is called in the
/// language of `display`.
pub fn display(name: &CStr, of: Option<Part>, display: &CStr) -> Result<Vec<u16>, Status> {
    let function = match of {
        None => ffi::uloc_getDisplayName,
        Some(Part::Language) => ffi::uloc_getDisplayLanguage,
        Some(Part::Script) => ffi::uloc_getDisplayScript,
        Some(Part::Region) => ffi::uloc_getDisplayCountry,
        Some(Part::Variant) => ffi::uloc_getDisplayVariant,
    };
    // SAFETY: terminated names; `text_of` gives a buffer and its size.
    text_of(|out, capacity, status| unsafe { function(name.as_ptr(), display.as_ptr(), out, capacity, status) })
}

pub fn display_keyword(keyword: &CStr, display: &CStr) -> Result<Vec<u16>, Status> {
    // SAFETY: as `display`.
    text_of(|out, capacity, status| unsafe {
        ffi::uloc_getDisplayKeyword(keyword.as_ptr(), display.as_ptr(), out, capacity, status)
    })
}

pub fn display_keyword_value(name: &CStr, keyword: &CStr, display: &CStr) -> Result<Vec<u16>, Status> {
    // SAFETY: as `display`.
    text_of(|out, capacity, status| unsafe {
        ffi::uloc_getDisplayKeywordValue(name.as_ptr(), keyword.as_ptr(), display.as_ptr(), out, capacity, status)
    })
}

/// The keywords after `@` and their values, or `None` if the name has none.
pub fn keywords(name: &CStr) -> Result<Option<Vec<(Vec<u8>, Vec<u8>)>>, Status> {
    // SAFETY: a terminated name; the result is closed below.
    let (list, status) = with_status(|status| unsafe { ffi::uloc_openKeywords(name.as_ptr(), status) });
    if list.is_null() {
        return Ok(None);
    }
    let mut found = Vec::new();
    let mut failure = (status > ZERO_ERROR).then_some(status);
    while failure.is_none() {
        // SAFETY: a live list; its words live until the next one.
        let (keyword, status) = with_status(|status| unsafe { ffi::uenum_next(list, std::ptr::null_mut(), status) });
        if keyword.is_null() || status > ZERO_ERROR {
            break;
        }
        // SAFETY: a terminated word.
        let keyword = unsafe { CStr::from_ptr(keyword) }.to_owned();
        // SAFETY: terminated names; `chars_of` gives a buffer and its size.
        let value = chars_of(|out, capacity, status| unsafe {
            ffi::uloc_getKeywordValue(name.as_ptr(), keyword.as_ptr(), out, capacity, status)
        });
        match value {
            Ok(value) => found.push((keyword.into_bytes(), value)),
            Err(code) => failure = Some(code),
        }
    }
    // SAFETY: opened above.
    unsafe { ffi::uenum_close(list) };
    failure.map_or(Ok(Some(found)), Err)
}

/// The installed locale that serves an `Accept-Language` header best.
pub fn accept_from_http(header: &CStr) -> Result<Option<Vec<u8>>, Status> {
    // SAFETY: the default data; the result is closed below.
    let (available, status) =
        with_status(|status| unsafe { ffi::ures_openAvailableLocales(std::ptr::null(), status) });
    if status > ZERO_ERROR {
        return Err(status);
    }
    let mut outcome = 0;
    // SAFETY: a terminated header and a live list; `chars_of` gives a buffer.
    let found = chars_of(|out, capacity, status| unsafe {
        ffi::uloc_acceptLanguageFromHTTP(out, capacity, &mut outcome, header.as_ptr(), available, status)
    });
    // SAFETY: opened above.
    unsafe { ffi::uenum_close(available) };
    // `ULOC_ACCEPT_FAILED` is 0.
    Ok(Some(found?).filter(|_| outcome != 0))
}

pub fn is_right_to_left(name: &CStr) -> bool {
    // SAFETY: a terminated name.
    unsafe { ffi::uloc_isRightToLeft(name.as_ptr()) != 0 }
}

/// Whether the name has a language ICU knows a three letter code for.
pub fn has_language(name: &CStr) -> bool {
    // SAFETY: a terminated name; the answer is a static terminated string.
    !unsafe { CStr::from_ptr(ffi::uloc_getISO3Language(name.as_ptr())) }.is_empty()
}
