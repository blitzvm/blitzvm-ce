//! External resources (DTDs, entities, schema imports, included documents):
//! the library asks a function of the caller for each one.

use crate::ffi::{self, bytes, cstring};
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void};
use std::ptr::null_mut;
use std::sync::OnceLock;

thread_local! {
    /// The `&mut Loader` of the `with_process_loader` call now running.
    static CURRENT: Cell<*mut c_void> = const { Cell::new(null_mut()) };
}

static ORIGINAL: OnceLock<Option<ffi::ExternalEntityLoader>> = OnceLock::new();

unsafe extern "C" fn process_load(
    url: *const c_char,
    public_id: *const c_char,
    context: *mut c_void,
) -> *mut ffi::xmlParserInput {
    let data = CURRENT.get();
    if data.is_null() {
        // SAFETY: the library's own loader, with the arguments it was given.
        return ORIGINAL.get().copied().flatten().map_or(null_mut(), |f| unsafe { f(url, public_id, context) });
    }
    let mut input = null_mut();
    // SAFETY: `data` points to the loader of the call now running, and the
    // strings are the library's.
    unsafe { supply(data, url, public_id, true, 0, &mut input) };
    input
}

/// Runs an operation of the library that takes no loader of its own.
pub(crate) fn with_process_loader<T>(loader: &mut Loader<'_>, operation: impl FnOnce() -> T) -> T {
    ORIGINAL.get_or_init(|| {
        // SAFETY: done once; `process_load` passes on to the loader it replaces
        // whatever is not ours.
        unsafe {
            let original = ffi::xmlGetExternalEntityLoader();
            ffi::xmlSetExternalEntityLoader(process_load);
            original
        }
    });
    let mut loader: &mut Loader<'_> = loader;
    let before = CURRENT.replace((&raw mut loader).cast());
    let result = operation();
    CURRENT.set(before);
    result
}

pub struct Request<'a> {
    pub url: &'a [u8],
    pub public_id: Option<&'a [u8]>,
    /// Set while validating against a DTD, where the parser has no directory.
    pub validating: bool,
}

pub enum Resource {
    /// The library opens the URL itself.
    Default,
    /// The library opens this file instead.
    Path(Vec<u8>),
    /// The content, and the URL it is known by.
    Content { data: Vec<u8>, url: Vec<u8> },
    Refuse,
}

pub type Loader<'a> = dyn FnMut(Request<'_>) -> Resource + 'a;

const XML_ERR_NO_MEMORY: c_int = 2;
const XML_IO_ENOENT: c_int = 1524;

/// The function to install, with a pointer to a `&mut Loader` as its data.
pub(crate) unsafe extern "C" fn load(
    data: *mut c_void,
    url: *const c_char,
    public_id: *const c_char,
    _kind: c_int,
    flags: c_int,
    out: *mut *mut ffi::xmlParserInput,
) -> c_int {
    // SAFETY: as the caller promises.
    unsafe { supply(data, url, public_id, false, flags, out) }
}

unsafe fn supply(
    data: *mut c_void,
    url: *const c_char,
    public_id: *const c_char,
    validating: bool,
    flags: c_int,
    out: *mut *mut ffi::xmlParserInput,
) -> c_int {
    // SAFETY: `data` is the pointer the caller of the library installed for
    // the time of its call, and the strings are terminated or null.
    unsafe {
        let loader = &mut *data.cast::<&mut Loader<'_>>();
        let request = Request { url: bytes(url), public_id: (!public_id.is_null()).then(|| bytes(public_id)), validating };
        match loader(request) {
            Resource::Default => ffi::xmlNewInputFromUrl(url, flags, out),
            Resource::Path(path) => ffi::xmlNewInputFromUrl(cstring(&path).as_ptr(), flags, out),
            // Without XML_INPUT_BUF_STATIC the library copies the data.
            Resource::Content { data, url } => {
                *out = ffi::xmlNewInputFromMemory(cstring(&url).as_ptr(), data.as_ptr().cast(), data.len(), 0);
                if (*out).is_null() { XML_ERR_NO_MEMORY } else { 0 }
            }
            Resource::Refuse => XML_IO_ENOENT,
        }
    }
}
