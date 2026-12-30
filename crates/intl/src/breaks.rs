//! Break iterators and the searches over them.

use crate::{checked, ffi, Status};
use std::ffi::{c_void, CStr};
use std::ptr::null_mut;

/// What `next` and its kin answer past the ends.
pub const DONE: i32 = -1;

/// The boundaries between the characters (grapheme clusters) of a text, which
/// it holds.
pub struct Characters {
    iterator: *mut c_void,
    utext: *mut c_void,
    utf16: Vec<u16>,
    utf8: Vec<u8>,
}

impl Drop for Characters {
    fn drop(&mut self) {
        // SAFETY: both owned, the iterator closed before its text.
        unsafe {
            ffi::ubrk_close(self.iterator);
            if !self.utext.is_null() {
                ffi::utext_close(self.utext);
            }
        }
    }
}

impl Characters {
    fn open() -> Result<Characters, Status> {
        // UBRK_CHARACTER, of the default locale, which makes no difference.
        // SAFETY: no text yet.
        let iterator = checked(|status| unsafe { ffi::ubrk_open(0, std::ptr::null(), std::ptr::null(), 0, status) })?;
        Ok(Characters { iterator, utext: null_mut(), utf16: Vec::new(), utf8: Vec::new() })
    }

    /// Positions are those of UTF-16 units.
    pub fn of_utf16(text: Vec<u16>) -> Result<Characters, Status> {
        let mut it = Characters::open()?;
        it.utf16 = text;
        // SAFETY: the text stays where it is as long as the iterator.
        checked(|status| unsafe { ffi::ubrk_setText(it.iterator, it.utf16.as_ptr(), it.utf16.len() as i32, status) })?;
        Ok(it)
    }

    /// Positions are those of bytes; ill-formed UTF-8 reads as U+FFFD.
    pub fn of_utf8(text: &[u8]) -> Result<Characters, Status> {
        let mut it = Characters::open()?;
        it.utf8 = text.to_vec();
        // SAFETY: as above.
        it.utext = checked(|status| unsafe {
            ffi::utext_openUTF8(null_mut(), it.utf8.as_ptr(), it.utf8.len() as i64, status)
        })?;
        // SAFETY: as above.
        checked(|status| unsafe { ffi::ubrk_setUText(it.iterator, it.utext, status) })?;
        Ok(it)
    }

    pub fn units(&self) -> &[u16] {
        &self.utf16
    }

    pub fn current(&self) -> i32 {
        // SAFETY: a live iterator, here and below.
        unsafe { ffi::ubrk_current(self.iterator) }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> i32 {
        // SAFETY: as above.
        unsafe { ffi::ubrk_next(self.iterator) }
    }

    pub fn previous(&mut self) -> i32 {
        // SAFETY: as above.
        unsafe { ffi::ubrk_previous(self.iterator) }
    }

    pub fn first(&mut self) -> i32 {
        // SAFETY: as above.
        unsafe { ffi::ubrk_first(self.iterator) }
    }

    pub fn last(&mut self) -> i32 {
        // SAFETY: as above.
        unsafe { ffi::ubrk_last(self.iterator) }
    }

    pub fn following(&mut self, offset: i32) -> i32 {
        // SAFETY: as above.
        unsafe { ffi::ubrk_following(self.iterator, offset) }
    }

    pub fn is_boundary(&mut self, offset: i32) -> bool {
        // SAFETY: as above.
        unsafe { ffi::ubrk_isBoundary(self.iterator, offset) != 0 }
    }
}

/// A search for a string in the text of a [`Characters`], by the rules of a
/// locale's collation. ICU moves the iterator as it searches.
pub struct Search<'a> {
    search: *mut c_void,
    needle: Vec<u16>,
    pub characters: &'a mut Characters,
}

impl Drop for Search<'_> {
    fn drop(&mut self) {
        // SAFETY: owned; the needle and the text are still there.
        unsafe { ffi::usearch_close(self.search) };
    }
}

impl<'a> Search<'a> {
    /// The needle must not be empty.
    pub fn new(needle: Vec<u16>, locale: &CStr, characters: &'a mut Characters) -> Result<Search<'a>, Status> {
        // SAFETY: the needle and the text outlive the search.
        let search = checked(|status| unsafe {
            ffi::usearch_open(
                needle.as_ptr(),
                needle.len() as i32,
                characters.utf16.as_ptr(),
                characters.utf16.len() as i32,
                locale.as_ptr(),
                characters.iterator,
                status,
            )
        })?;
        Ok(Search { search, needle, characters })
    }

    pub fn needle(&self) -> &[u16] {
        &self.needle
    }

    /// Makes case count for nothing.
    pub fn ignore_case(&mut self) -> Result<(), Status> {
        // UCOL_STRENGTH, UCOL_SECONDARY.
        // SAFETY: the search's own collator.
        checked(|status| unsafe {
            ffi::ucol_setAttribute(ffi::usearch_getCollator(self.search), 5, 1, status);
        })?;
        // SAFETY: a live search.
        unsafe { ffi::usearch_reset(self.search) };
        Ok(())
    }

    pub fn set_offset(&mut self, offset: i32) -> Result<(), Status> {
        // SAFETY: ICU checks the offset.
        checked(|status| unsafe { ffi::usearch_setOffset(self.search, offset, status) })
    }

    /// Where the next match starts, or [`DONE`].
    pub fn next_match(&mut self) -> Result<i32, Status> {
        // SAFETY: a live search.
        checked(|status| unsafe { ffi::usearch_next(self.search, status) })
    }

    pub fn last_match(&mut self) -> Result<i32, Status> {
        // SAFETY: a live search.
        checked(|status| unsafe { ffi::usearch_last(self.search, status) })
    }
}

/// How many code points the units hold.
pub fn count_code_points(text: &[u16]) -> i32 {
    // SAFETY: the text's own length.
    unsafe { ffi::u_countChar32(text.as_ptr(), text.len() as i32) }
}
