//! `utrans`: transliterators.

use crate::message::PatternError;
use crate::{ffi, with_status, Status, BUFFER_OVERFLOW_ERROR, ZERO_ERROR};
use std::ffi::c_void;

pub struct Transliterator(*mut c_void);

impl Drop for Transliterator {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::utrans_close(self.0) };
    }
}

fn made((transliterator, status): (*mut c_void, Status)) -> Result<Transliterator, Status> {
    if status > ZERO_ERROR || transliterator.is_null() {
        return Err(status);
    }
    Ok(Transliterator(transliterator))
}

impl Transliterator {
    /// The transliterator of the ID, or with rules one made from them. The
    /// direction is 0 or, for the reverse, 1.
    pub fn open(id: &[u16], direction: i32, rules: Option<&[u16]>) -> Result<Transliterator, PatternError> {
        let mut error = ffi::ParseError { line: 0, offset: 0, pre_context: [0; 16], post_context: [0; 16] };
        let (rules, length) = rules.map_or((std::ptr::null(), -1), |rules| (rules.as_ptr(), rules.len() as i32));
        // SAFETY: the ID and the rules with their lengths.
        let opened = with_status(|status| unsafe {
            ffi::utrans_openU(id.as_ptr(), id.len() as i32, direction, rules, length, &mut error, status)
        });
        made(opened).map_err(|status| crate::message::pattern_error(&error, status))
    }

    pub fn duplicate(&self) -> Option<Transliterator> {
        // SAFETY: a live transliterator.
        made(with_status(|status| unsafe { ffi::utrans_clone(self.0, status) })).ok()
    }

    pub fn inverse(&self) -> Result<Transliterator, Status> {
        // SAFETY: as above.
        made(with_status(|status| unsafe { ffi::utrans_openInverse(self.0, status) }))
    }

    pub fn id(&self) -> Vec<u16> {
        let mut length = 0;
        // SAFETY: the ID lives as long as the transliterator and has the length
        // told.
        unsafe {
            let id = ffi::utrans_getUnicodeID(self.0, &mut length);
            std::slice::from_raw_parts(id, length as usize).to_vec()
        }
    }

    /// The text with the units from `start` to `end` changed. Neither is past
    /// the text.
    pub fn transliterate(&self, text: &[u16], start: usize, end: usize) -> Result<Vec<u16>, Status> {
        let end = end.min(text.len());
        let start = start.min(end);
        let mut capacity = text.len() + 1;
        loop {
            let mut buffer = text.to_vec();
            buffer.resize(capacity, 0);
            let mut length = text.len() as i32;
            let mut limit = end as i32;
            // SAFETY: the buffer with its capacity, positions within the text.
            let ((), status) = with_status(|status| unsafe {
                let out = buffer.as_mut_ptr();
                let size = capacity as i32;
                ffi::utrans_transUChars(self.0, out, &mut length, size, start as i32, &mut limit, status);
            });
            if status == BUFFER_OVERFLOW_ERROR && length as usize >= capacity {
                capacity = length as usize + 1;
                continue;
            }
            if status > ZERO_ERROR {
                return Err(status);
            }
            buffer.truncate(length as usize);
            return Ok(buffer);
        }
    }
}

/// The IDs of the transliterators ICU has.
pub fn ids() -> Result<Vec<Vec<u16>>, Status> {
    // SAFETY: the list is closed below.
    let (list, status) = with_status(|status| unsafe { ffi::utrans_openIDs(status) });
    if status > ZERO_ERROR {
        return Err(status);
    }
    let mut ids = Vec::new();
    loop {
        let mut length = 0;
        // SAFETY: a live list; its words live until the next one.
        let (id, status) = with_status(|status| unsafe { ffi::uenum_unext(list, &mut length, status) });
        if id.is_null() || status > ZERO_ERROR {
            break;
        }
        // SAFETY: a word of the length told.
        ids.push(unsafe { std::slice::from_raw_parts(id, length as usize) }.to_vec());
    }
    // SAFETY: opened above.
    unsafe { ffi::uenum_close(list) };
    Ok(ids)
}
