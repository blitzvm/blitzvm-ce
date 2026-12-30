//! The C library's `gettext` family with safe faces. The bound domains and the
//! current one are the C library's, so the process has one set of them.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_ulong};

pub use libc::LC_ALL;

unsafe extern "C" {
    fn textdomain(domain: *const c_char) -> *const c_char;
    fn dcgettext(domain: *const c_char, message: *const c_char, category: c_int) -> *const c_char;
    fn dcngettext(
        domain: *const c_char,
        singular: *const c_char,
        plural: *const c_char,
        count: c_ulong,
        category: c_int,
    ) -> *const c_char;
    fn bindtextdomain(domain: *const c_char, directory: *const c_char) -> *const c_char;
    fn bind_textdomain_codeset(domain: *const c_char, codeset: *const c_char) -> *const c_char;
}

/// The category `gettext` and `dgettext` translate for.
pub const LC_MESSAGES: i32 = libc::LC_MESSAGES;

/// The text as C reads it: up to the first NUL.
fn text(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

fn pointer(text: &Option<CString>) -> *const c_char {
    text.as_ref().map_or(std::ptr::null(), |text| text.as_ptr())
}

/// A copy of a C string, unless there is none.
///
/// # Safety
/// `found` is null or ends in a NUL.
unsafe fn copy(found: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: as the caller promises.
    (!found.is_null()).then(|| unsafe { CStr::from_ptr(found) }.to_bytes().to_vec())
}

/// Sets the current domain, or asks for it with `None`.
pub fn current_domain(domain: Option<&[u8]>) -> Option<Vec<u8>> {
    let domain = domain.map(text);
    // SAFETY: a null or terminated name; the answer is copied at once.
    unsafe { copy(textdomain(pointer(&domain))) }
}

/// The translation of `message`, or `None` if there is none. A `None` domain
/// is the current one.
pub fn translate(domain: Option<&[u8]>, message: &[u8], category: i32) -> Option<Vec<u8>> {
    let (domain, message) = (domain.map(text), text(message));
    // SAFETY: terminated strings, alive during the call. What comes back is
    // the message itself or a string of the catalogue.
    unsafe {
        let found = dcgettext(pointer(&domain), message.as_ptr(), category);
        if found == message.as_ptr() { None } else { copy(found) }
    }
}

/// The form of the translation that goes with `count`.
pub fn translate_plural(domain: Option<&[u8]>, singular: &[u8], plural: &[u8], count: u64, category: i32) -> Vec<u8> {
    let (domain, singular, plural) = (domain.map(text), text(singular), text(plural));
    // SAFETY: terminated strings, alive during the call and the copy.
    unsafe { copy(dcngettext(pointer(&domain), singular.as_ptr(), plural.as_ptr(), count, category)) }.unwrap_or_default()
}

/// Says where the catalogues of a domain are, or asks with `None`.
pub fn bind_directory(domain: &[u8], directory: Option<&[u8]>) -> Option<Vec<u8>> {
    let (domain, directory) = (text(domain), directory.map(text));
    // SAFETY: a terminated name and a null or terminated directory.
    unsafe { copy(bindtextdomain(domain.as_ptr(), pointer(&directory))) }
}

/// Says which character set the translations of a domain come in, or asks.
pub fn bind_codeset(domain: &[u8], codeset: Option<&[u8]>) -> Option<Vec<u8>> {
    let (domain, codeset) = (text(domain), codeset.map(text));
    // SAFETY: a terminated name and a null or terminated character set.
    unsafe { copy(bind_textdomain_codeset(domain.as_ptr(), pointer(&codeset))) }
}
