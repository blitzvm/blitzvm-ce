//! WHATWG URLs, on lexbor.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::ptr::NonNull;

#[repr(C)]
struct Handle {
    _private: [u8; 0],
}

#[repr(C)]
struct ParserHandle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    data: *const u8,
    length: usize,
}

#[repr(C)]
struct RawParts {
    scheme: Text,
    username: Text,
    password: Text,
    path: Text,
    query: Text,
    fragment: Text,
    host_kind: c_int,
    has_port: c_int,
    port: c_uint,
    opaque_path: c_int,
    special: c_int,
    file: c_int,
}

type Sink = unsafe extern "C" fn(*const u8, usize, *mut c_void) -> c_uint;

unsafe extern "C" {
    fn blitz_url_new() -> *mut Handle;
    fn blitz_url_free(url: *mut Handle);
    fn blitz_url_make_empty(url: *mut Handle, unknown_scheme: c_int) -> c_int;
    fn blitz_url_copy(target: *mut Handle, source: *const Handle) -> c_int;
    fn blitz_url_parser_new(url: *mut Handle) -> *mut ParserHandle;
    fn blitz_url_parser_free(parser: *mut ParserHandle);
    fn blitz_url_error_count(parser: *const ParserHandle) -> usize;
    fn blitz_url_error(parser: *const ParserHandle, index: usize, context: *mut *const c_char) -> c_int;
    fn blitz_url_parse(parser: *mut ParserHandle, url: *mut Handle, base: *const Handle, input: *const u8, length: usize) -> c_int;
    fn blitz_url_parse_from(
        parser: *mut ParserHandle,
        url: *mut Handle,
        base: *const Handle,
        input: *const u8,
        length: usize,
        state: c_int,
    ) -> c_int;
    fn blitz_url_set(parser: *mut ParserHandle, url: *mut Handle, component: c_int, data: *const u8, length: usize) -> c_int;
    fn blitz_url_remove_path(url: *mut Handle);
    fn blitz_url_remove_query(url: *mut Handle);
    fn blitz_url_remove_fragment(url: *mut Handle);
    fn blitz_url_read(url: *const Handle, parts: *mut RawParts);
    fn blitz_url_host(url: *const Handle, unicode: c_int, sink: Sink, context: *mut c_void) -> c_int;
    fn blitz_url_write(url: *const Handle, unicode: c_int, exclude_fragment: c_int, sink: Sink, context: *mut c_void) -> c_int;
    fn blitz_url_ipv6(parser: *mut ParserHandle, data: *const u8, length: usize) -> c_int;
    fn blitz_url_percent_encode(data: *const u8, length: usize, set: c_int, sink: Sink, context: *mut c_void) -> c_int;
}

unsafe extern "C" fn append(data: *const u8, length: usize, context: *mut c_void) -> c_uint {
    if !data.is_null() && length > 0 {
        // SAFETY: `context` is the vector `collect` passed, and lexbor gives
        // `length` readable bytes.
        unsafe { (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, length)) };
    }
    0
}

/// What a C function writes to the sink, or `None` when it fails.
fn collect(write: impl FnOnce(Sink, *mut c_void) -> c_int) -> Option<Vec<u8>> {
    let mut bytes = Vec::<u8>::new();
    let ok = write(append, (&raw mut bytes).cast());
    (ok != 0).then_some(bytes)
}

/// The names lexbor's error types have in PHP, in their order, and whether
/// each makes parsing fail.
const ERRORS: [(&str, bool); 29] = [
    ("DomainToAscii", true),
    ("DomainToUnicode", false),
    ("DomainInvalidCodePoint", true),
    ("HostInvalidCodePoint", true),
    ("Ipv4EmptyPart", false),
    ("Ipv4TooManyParts", true),
    ("Ipv4NonNumericPart", true),
    ("Ipv4NonDecimalPart", false),
    ("Ipv4OutOfRangePart", true),
    ("Ipv6Unclosed", true),
    ("Ipv6InvalidCompression", true),
    ("Ipv6TooManyPieces", true),
    ("Ipv6MultipleCompression", true),
    ("Ipv6InvalidCodePoint", true),
    ("Ipv6TooFewPieces", true),
    ("Ipv4InIpv6TooManyPieces", true),
    ("Ipv4InIpv6InvalidCodePoint", true),
    ("Ipv4InIpv6OutOfRangePart", true),
    ("Ipv4InIpv6TooFewParts", true),
    ("InvalidUrlUnit", false),
    ("SpecialSchemeMissingFollowingSolidus", false),
    ("MissingSchemeNonRelativeUrl", true),
    ("InvalidReverseSoldius", false),
    ("InvalidCredentials", false),
    ("HostMissing", true),
    ("PortOutOfRange", true),
    ("PortInvalid", true),
    ("FileInvalidWindowsDriveLetter", false),
    ("FileInvalidWindowsDriveLetterHost", false),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ErrorType(usize);

impl ErrorType {
    pub const HOST_INVALID_CODE_POINT: ErrorType = ErrorType(3);
    pub const INVALID_URL_UNIT: ErrorType = ErrorType(19);
    pub const MISSING_SCHEME_NON_RELATIVE_URL: ErrorType = ErrorType(21);
    pub const PORT_OUT_OF_RANGE: ErrorType = ErrorType(25);
    pub const PORT_INVALID: ErrorType = ErrorType(26);

    /// The case of `Uri\WhatWg\UrlValidationErrorType`.
    pub fn name(self) -> &'static str {
        ERRORS[self.0].0
    }

    pub fn is_failure(self) -> bool {
        ERRORS[self.0].1
    }
}

/// A validation error of the URL Standard.
#[derive(Clone, Debug)]
pub struct ValidationError {
    pub kind: ErrorType,
    /// The input from where the error is.
    pub context: Vec<u8>,
}

/// What an operation that parses did: whether it succeeded, and every
/// validation error it met.
pub struct Outcome {
    pub ok: bool,
    pub errors: Log,
}

/// The validation errors of one operation, copied out only when asked for:
/// each holds the rest of the input, which can add up to far more than it.
pub struct Log {
    parser: Parser,
    /// What the errors point into.
    _input: Vec<u8>,
}

impl Log {
    /// The bytes the contexts of all errors take.
    pub fn size(&self) -> usize {
        (0..self.parser.count()).map(|index| self.parser.error(index).1.len()).sum()
    }

    pub fn read(&self) -> Vec<ValidationError> {
        let error = |index| {
            let (kind, context) = self.parser.error(index);
            ValidationError { kind, context: context.to_vec() }
        };
        (0..self.parser.count()).map(error).collect()
    }
}

struct Parser(NonNull<ParserHandle>);

impl Parser {
    fn new(url: &Url) -> Parser {
        // SAFETY: a live URL; the parser allocates in its pool.
        let handle = unsafe { blitz_url_parser_new(url.0.as_ptr()) };
        Parser(NonNull::new(handle).expect("out of memory"))
    }

    fn count(&self) -> usize {
        // SAFETY: a live parser.
        unsafe { blitz_url_error_count(self.0.as_ptr()) }
    }

    /// The error at an index below the count: its type and context.
    fn error(&self, index: usize) -> (ErrorType, &[u8]) {
        let mut context = std::ptr::null();
        // SAFETY: the index is below the count.
        let id = unsafe { blitz_url_error(self.0.as_ptr(), index, &mut context) };
        // SAFETY: points into the input, which ends with a zero and lives as
        // long as the log, or into the parser's own copy of it, which does too.
        let context = (!context.is_null()).then(|| unsafe { CStr::from_ptr(context) }.to_bytes());
        (ErrorType(id as usize), context.unwrap_or_default())
    }
}

impl Drop for Parser {
    fn drop(&mut self) {
        // SAFETY: the parser is ours and is not used again.
        unsafe { blitz_url_parser_free(self.0.as_ptr()) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Component {
    Scheme,
    Username,
    Password,
    Host,
    Port,
    Path,
    Query,
    Fragment,
}

/// Where `parse_from` starts in the basic URL parser.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    NoScheme,
    PathStart,
    File,
    OpaquePath,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HostType {
    Domain,
    Opaque,
    IpV4,
    IpV6,
    Empty,
}

/// The components of a URL, apart from the host's text (`Url::host`).
pub struct Parts {
    pub scheme: Vec<u8>,
    pub username: Vec<u8>,
    pub password: Vec<u8>,
    pub host_type: Option<HostType>,
    pub port: Option<u16>,
    pub path: Vec<u8>,
    pub opaque_path: bool,
    pub query: Option<Vec<u8>>,
    pub fragment: Option<Vec<u8>>,
    /// The scheme is one the standard treats specially.
    pub special: bool,
    pub file: bool,
}

/// The sets of the URL Standard's percent-encoding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EncodeSet {
    UserInfo,
    C0Control,
    Path,
    PathSegment,
    Query,
    SpecialQuery,
    Form,
    Fragment,
}

pub struct Url(NonNull<Handle>);

impl Drop for Url {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and is not used again.
        unsafe { blitz_url_free(self.0.as_ptr()) }
    }
}

/// The text with a zero after it, which error contexts are read up to.
fn terminated(input: &[u8]) -> Vec<u8> {
    [input, b"\0"].concat()
}

impl Url {
    /// A pool that has no URL yet; every public constructor fills it.
    fn unfilled() -> Url {
        // SAFETY: allocates an empty pool.
        let handle = unsafe { blitz_url_new() };
        Url(NonNull::new(handle).expect("out of memory"))
    }

    /// The URL and the validation errors; no URL when parsing failed.
    pub fn parse(input: &[u8], base: Option<&Url>) -> (Option<Url>, Log) {
        let url = Url::unfilled();
        let parser = Parser::new(&url);
        let input = terminated(input);
        let base = base.map_or(std::ptr::null(), |base| base.0.as_ptr().cast_const());
        // SAFETY: live handles; the input outlives the reading of the errors.
        let ok = unsafe { blitz_url_parse(parser.0.as_ptr(), url.0.as_ptr(), base, input.as_ptr(), input.len() - 1) };
        ((ok != 0).then_some(url), Log { parser, _input: input })
    }

    /// A URL without any component, to set them one by one. A scheme that is
    /// not special has to be said beforehand.
    pub fn empty(unknown_scheme: bool) -> Url {
        let url = Url::unfilled();
        // SAFETY: a fresh pool.
        let ok = unsafe { blitz_url_make_empty(url.0.as_ptr(), c_int::from(unknown_scheme)) };
        assert!(ok != 0, "out of memory");
        url
    }

    pub fn copy(&self) -> Url {
        let copy = Url::unfilled();
        // SAFETY: two live, distinct handles.
        let ok = unsafe { blitz_url_copy(copy.0.as_ptr(), self.0.as_ptr()) };
        assert!(ok != 0, "out of memory");
        copy
    }

    /// Runs the setter of the URL API.
    pub fn set(&mut self, component: Component, value: &[u8]) -> Outcome {
        let parser = Parser::new(self);
        let value = terminated(value);
        // SAFETY: live handles and the length without the added zero.
        let ok = unsafe {
            blitz_url_set(parser.0.as_ptr(), self.0.as_ptr(), component as c_int, value.as_ptr(), value.len() - 1)
        };
        Outcome { ok: ok != 0, errors: Log { parser, _input: value } }
    }

    /// Runs the basic URL parser on this URL from a given state.
    pub fn parse_from(&mut self, input: &[u8], base: Option<&Url>, state: State) -> Outcome {
        let parser = Parser::new(self);
        let input = terminated(input);
        let base = base.map_or(std::ptr::null(), |base| base.0.as_ptr().cast_const());
        // SAFETY: live handles and the length without the added zero.
        let ok = unsafe {
            blitz_url_parse_from(parser.0.as_ptr(), self.0.as_ptr(), base, input.as_ptr(), input.len() - 1, state as c_int)
        };
        Outcome { ok: ok != 0, errors: Log { parser, _input: input } }
    }

    pub fn remove_path(&mut self) {
        // SAFETY: a live handle with a URL.
        unsafe { blitz_url_remove_path(self.0.as_ptr()) }
    }

    pub fn remove_query(&mut self) {
        // SAFETY: a live handle with a URL.
        unsafe { blitz_url_remove_query(self.0.as_ptr()) }
    }

    pub fn remove_fragment(&mut self) {
        // SAFETY: a live handle with a URL.
        unsafe { blitz_url_remove_fragment(self.0.as_ptr()) }
    }

    pub fn parts(&self) -> Parts {
        let absent = Text { data: std::ptr::null(), length: 0 };
        let mut raw = RawParts {
            scheme: absent,
            username: absent,
            password: absent,
            path: absent,
            query: absent,
            fragment: absent,
            host_kind: 0,
            has_port: 0,
            port: 0,
            opaque_path: 0,
            special: 0,
            file: 0,
        };
        // SAFETY: a live handle and a structure of the shim's layout.
        unsafe { blitz_url_read(self.0.as_ptr(), &mut raw) };
        let optional = |text: Text| {
            // SAFETY: a present text points into the URL, which is borrowed.
            (!text.data.is_null()).then(|| unsafe { std::slice::from_raw_parts(text.data, text.length) }.to_vec())
        };
        let text = |text: Text| optional(text).unwrap_or_default();
        Parts {
            scheme: text(raw.scheme),
            username: text(raw.username),
            password: text(raw.password),
            host_type: match raw.host_kind {
                1 => Some(HostType::Domain),
                2 => Some(HostType::Opaque),
                3 => Some(HostType::IpV4),
                4 => Some(HostType::IpV6),
                5 => Some(HostType::Empty),
                _ => None,
            },
            port: (raw.has_port != 0).then_some(raw.port as u16),
            path: text(raw.path),
            opaque_path: raw.opaque_path != 0,
            query: optional(raw.query),
            fragment: optional(raw.fragment),
            special: raw.special != 0,
            file: raw.file != 0,
        }
    }

    /// The host's text, a domain in Unicode when asked for.
    pub fn host(&self, unicode: bool) -> Option<Vec<u8>> {
        self.parts().host_type?;
        // SAFETY: a live handle; the sink is `collect`'s.
        collect(|sink, context| unsafe { blitz_url_host(self.0.as_ptr(), c_int::from(unicode), sink, context) })
    }

    /// The URL serialized, with its domain in Unicode when asked for.
    pub fn serialize(&self, unicode: bool, exclude_fragment: bool) -> Option<Vec<u8>> {
        // SAFETY: a live handle; the sink is `collect`'s.
        collect(|sink, context| unsafe {
            blitz_url_write(self.0.as_ptr(), c_int::from(unicode), c_int::from(exclude_fragment), sink, context)
        })
    }
}

/// Whether the text is an IPv6 address in brackets; the errors say what is
/// wrong with it.
pub fn check_ipv6(text: &[u8]) -> Outcome {
    let url = Url::unfilled();
    let parser = Parser::new(&url);
    let text = terminated(text);
    // SAFETY: a live parser and the length without the added zero.
    let ok = unsafe { blitz_url_ipv6(parser.0.as_ptr(), text.as_ptr(), text.len() - 1) };
    Outcome { ok: ok != 0, errors: Log { parser, _input: text } }
}

pub fn percent_encode(input: &[u8], set: EncodeSet) -> Option<Vec<u8>> {
    // SAFETY: the slice's pointer and length; the sink is `collect`'s.
    collect(|sink, context| unsafe { blitz_url_percent_encode(input.as_ptr(), input.len(), set as c_int, sink, context) })
}
