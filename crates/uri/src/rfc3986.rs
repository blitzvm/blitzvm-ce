//! RFC 3986 URIs, on uriparser.

use std::ffi::{c_char, c_int};
use std::ptr::NonNull;

#[repr(C)]
struct Handle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Range {
    data: *const u8,
    length: usize,
}

#[repr(C)]
struct RawParts {
    scheme: Range,
    userinfo: Range,
    host: Range,
    port: Range,
    query: Range,
    fragment: Range,
    host_kind: c_int,
    absolute_path: c_int,
}

unsafe extern "C" {
    fn blitz_uri_new() -> *mut Handle;
    fn blitz_uri_free(uri: *mut Handle);
    fn blitz_uri_parse(uri: *mut Handle, first: *const u8, length: usize) -> c_int;
    fn blitz_uri_resolve(target: *mut Handle, reference: *const Handle, base: *const Handle) -> c_int;
    fn blitz_uri_copy(target: *mut Handle, source: *const Handle) -> c_int;
    fn blitz_uri_normalize(uri: *mut Handle) -> c_int;
    fn blitz_uri_read(uri: *const Handle, parts: *mut RawParts);
    fn blitz_uri_path(uri: *const Handle, out: *mut u8) -> usize;
    fn blitz_uri_length(uri: *const Handle) -> c_int;
    fn blitz_uri_write(uri: *const Handle, out: *mut c_char, length: c_int) -> c_int;
    fn blitz_uri_set(uri: *mut Handle, component: c_int, first: *const u8, length: usize) -> c_int;
    fn blitz_uri_well_formed(component: c_int, first: *const u8, length: usize) -> c_int;
}

/// uriparser's result codes.
const SUCCESS: c_int = 0;
const SYNTAX: c_int = 1;
const RELATIVE_BASE: c_int = 5;
const USERINFO_WITHOUT_HOST: c_int = 12;
const PORT_WITHOUT_HOST: c_int = 13;
const HOST_REMOVED_WITH_USERINFO: c_int = 14;
const HOST_REMOVED_WITH_PORT: c_int = 15;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Component {
    Scheme,
    UserInfo,
    Host,
    Port,
    Path,
    Query,
    Fragment,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Syntax,
    /// The base URI to resolve against has no scheme.
    RelativeBase,
    UserInfoWithoutHost,
    PortWithoutHost,
    HostRemovedWithUserInfo,
    HostRemovedWithPort,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HostType {
    IpV4,
    IpV6,
    IpVFuture,
    RegisteredName,
}

/// The components of a URI; one that is absent is `None`.
pub struct Parts {
    pub scheme: Option<Vec<u8>>,
    pub userinfo: Option<Vec<u8>>,
    /// Without the brackets of an IP literal.
    pub host: Option<Vec<u8>>,
    pub host_type: Option<HostType>,
    /// The digits as written.
    pub port: Option<Vec<u8>>,
    pub path: Vec<u8>,
    pub absolute_path: bool,
    pub query: Option<Vec<u8>>,
    pub fragment: Option<Vec<u8>>,
}

pub struct Uri(NonNull<Handle>);

fn check(result: c_int) -> Result<(), Error> {
    Err(match result {
        SUCCESS => return Ok(()),
        SYNTAX => Error::Syntax,
        RELATIVE_BASE => Error::RelativeBase,
        USERINFO_WITHOUT_HOST => Error::UserInfoWithoutHost,
        PORT_WITHOUT_HOST => Error::PortWithoutHost,
        HOST_REMOVED_WITH_USERINFO => Error::HostRemovedWithUserInfo,
        HOST_REMOVED_WITH_PORT => Error::HostRemovedWithPort,
        _ => Error::Other,
    })
}

impl Default for Uri {
    /// A URI with nothing in it.
    fn default() -> Uri {
        // SAFETY: allocates a zeroed URI, which uriparser takes as empty.
        let handle = unsafe { blitz_uri_new() };
        Uri(NonNull::new(handle).expect("out of memory"))
    }
}

impl Drop for Uri {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and is not used again.
        unsafe { blitz_uri_free(self.0.as_ptr()) }
    }
}

impl Uri {
    pub fn parse(input: &[u8]) -> Result<Uri, Error> {
        let uri = Uri::default();
        // SAFETY: the pointer and length are the slice's; the result owns
        // copies of what it needs.
        check(unsafe { blitz_uri_parse(uri.0.as_ptr(), input.as_ptr(), input.len()) })?;
        Ok(uri)
    }

    /// This reference resolved against a base URI.
    pub fn resolve(&self, base: &Uri) -> Result<Uri, Error> {
        let target = Uri::default();
        // SAFETY: three live handles, the target distinct from the others.
        check(unsafe { blitz_uri_resolve(target.0.as_ptr(), self.0.as_ptr(), base.0.as_ptr()) })?;
        Ok(target)
    }

    pub fn try_clone(&self) -> Result<Uri, Error> {
        let copy = Uri::default();
        // SAFETY: two live, distinct handles.
        check(unsafe { blitz_uri_copy(copy.0.as_ptr(), self.0.as_ptr()) })?;
        Ok(copy)
    }

    /// A copy in normal form.
    pub fn normalized(&self) -> Result<Uri, Error> {
        let copy = self.try_clone()?;
        // SAFETY: a live handle.
        check(unsafe { blitz_uri_normalize(copy.0.as_ptr()) })?;
        Ok(copy)
    }

    pub fn parts(&self) -> Parts {
        let absent = Range { data: std::ptr::null(), length: 0 };
        let mut raw = RawParts {
            scheme: absent,
            userinfo: absent,
            host: absent,
            port: absent,
            query: absent,
            fragment: absent,
            host_kind: 0,
            absolute_path: 0,
        };
        // SAFETY: a live handle and a structure of the shim's layout.
        unsafe { blitz_uri_read(self.0.as_ptr(), &mut raw) };
        let copy = |range: Range| {
            // SAFETY: a present range points into the URI, which is borrowed.
            (!range.data.is_null()).then(|| unsafe { std::slice::from_raw_parts(range.data, range.length) }.to_vec())
        };
        Parts {
            scheme: copy(raw.scheme),
            userinfo: copy(raw.userinfo),
            host: copy(raw.host),
            host_type: match raw.host_kind {
                1 => Some(HostType::IpV4),
                2 => Some(HostType::IpV6),
                3 => Some(HostType::IpVFuture),
                4 => Some(HostType::RegisteredName),
                _ => None,
            },
            port: copy(raw.port),
            path: self.path(),
            absolute_path: raw.absolute_path != 0,
            query: copy(raw.query),
            fragment: copy(raw.fragment),
        }
    }

    fn path(&self) -> Vec<u8> {
        // SAFETY: a live handle; without a buffer only the length is counted.
        let length = unsafe { blitz_uri_path(self.0.as_ptr(), std::ptr::null_mut()) };
        let mut path = vec![0; length];
        // SAFETY: the buffer has the length just counted.
        unsafe { blitz_uri_path(self.0.as_ptr(), path.as_mut_ptr()) };
        path
    }

    /// The URI written out.
    pub fn recompose(&self) -> Option<Vec<u8>> {
        // SAFETY: a live handle.
        let length = unsafe { blitz_uri_length(self.0.as_ptr()) };
        let mut text = vec![0; usize::try_from(length).ok()? + 1];
        // SAFETY: room for the length and the terminating zero.
        check(unsafe { blitz_uri_write(self.0.as_ptr(), text.as_mut_ptr().cast(), length) }).ok()?;
        text.pop();
        Some(text)
    }

    /// Sets or, with `None`, removes a component.
    pub fn set(&mut self, component: Component, value: Option<&[u8]>) -> Result<(), Error> {
        let (first, length) = value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        // SAFETY: a live handle, and the slice's pointer and length or NULL.
        check(unsafe { blitz_uri_set(self.0.as_ptr(), component as c_int, first, length) })
    }
}

/// Whether the text can be that component.
pub fn well_formed(component: Component, value: &[u8]) -> bool {
    // SAFETY: the slice's pointer and length.
    unsafe { blitz_uri_well_formed(component as c_int, value.as_ptr(), value.len()) != 0 }
}
