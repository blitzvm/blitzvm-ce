//! The part of Oniguruma that mbstring's regular expressions use, with safe
//! faces.

use std::os::raw::{c_int, c_uint, c_ulong, c_void};
use std::sync::Once;

use onig_sys as sys;

pub const IGNORECASE: u32 = sys::ONIG_OPTION_IGNORECASE;
pub const EXTEND: u32 = sys::ONIG_OPTION_EXTEND;
pub const MULTILINE: u32 = sys::ONIG_OPTION_MULTILINE;
pub const SINGLELINE: u32 = sys::ONIG_OPTION_SINGLELINE;
pub const FIND_LONGEST: u32 = sys::ONIG_OPTION_FIND_LONGEST;
pub const FIND_NOT_EMPTY: u32 = sys::ONIG_OPTION_FIND_NOT_EMPTY;

macro_rules! encodings {
    ($($name:ident = $symbol:ident),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Encoding { $($name),* }

        impl Encoding {
            fn raw(self) -> sys::OnigEncoding {
                // Taking the address of the library's table; nothing is read.
                match self {
                    $(Encoding::$name => &raw mut sys::$symbol),*
                }
            }
        }

        const ALL_ENCODINGS: &[Encoding] = &[$(Encoding::$name),*];
    };
}

encodings! {
    Ascii = OnigEncodingASCII,
    Utf8 = OnigEncodingUTF8,
    Utf16Be = OnigEncodingUTF16_BE,
    Utf16Le = OnigEncodingUTF16_LE,
    Utf32Be = OnigEncodingUTF32_BE,
    Utf32Le = OnigEncodingUTF32_LE,
    Iso88591 = OnigEncodingISO_8859_1,
    Iso88592 = OnigEncodingISO_8859_2,
    Iso88593 = OnigEncodingISO_8859_3,
    Iso88594 = OnigEncodingISO_8859_4,
    Iso88595 = OnigEncodingISO_8859_5,
    Iso88596 = OnigEncodingISO_8859_6,
    Iso88597 = OnigEncodingISO_8859_7,
    Iso88598 = OnigEncodingISO_8859_8,
    Iso88599 = OnigEncodingISO_8859_9,
    Iso885910 = OnigEncodingISO_8859_10,
    Iso885911 = OnigEncodingISO_8859_11,
    Iso885913 = OnigEncodingISO_8859_13,
    Iso885914 = OnigEncodingISO_8859_14,
    Iso885915 = OnigEncodingISO_8859_15,
    Iso885916 = OnigEncodingISO_8859_16,
    EucJp = OnigEncodingEUC_JP,
    EucTw = OnigEncodingEUC_TW,
    EucKr = OnigEncodingEUC_KR,
    EucCn = OnigEncodingEUC_CN,
    Sjis = OnigEncodingSJIS,
    Koi8R = OnigEncodingKOI8_R,
    Big5 = OnigEncodingBIG5,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syntax {
    Ruby,
    Java,
    GnuRegex,
    Grep,
    Emacs,
    Perl,
    PosixBasic,
    PosixExtended,
}

impl Syntax {
    fn raw(self) -> *mut sys::OnigSyntaxType {
        match self {
            Syntax::Ruby => &raw mut sys::OnigSyntaxRuby,
            Syntax::Java => &raw mut sys::OnigSyntaxJava,
            Syntax::GnuRegex => &raw mut sys::OnigSyntaxGnuRegex,
            Syntax::Grep => &raw mut sys::OnigSyntaxGrep,
            Syntax::Emacs => &raw mut sys::OnigSyntaxEmacs,
            Syntax::Perl => &raw mut sys::OnigSyntaxPerl,
            Syntax::PosixBasic => &raw mut sys::OnigSyntaxPosixBasic,
            Syntax::PosixExtended => &raw mut sys::OnigSyntaxPosixExtended,
        }
    }
}

/// The library's version, as `major.minor.teeny`.
pub fn version() -> String {
    // SAFETY: a static, NUL-terminated string.
    let text = unsafe { std::ffi::CStr::from_ptr(sys::onig_version()) };
    text.to_string_lossy().into_owned()
}

fn initialize() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut all: Vec<sys::OnigEncoding> = ALL_ENCODINGS.iter().map(|e| e.raw()).collect();
        // SAFETY: the array holds that many encoding tables.
        unsafe { sys::onig_initialize(all.as_mut_ptr(), all.len() as c_int) };
    });
}

/// A string to search. The library may look past the end of a character cut
/// short, so the bytes are followed by zeros.
pub struct Text {
    bytes: Vec<u8>,
    len: usize,
}

const PADDING: usize = 8;

impl Text {
    pub fn new(subject: &[u8]) -> Self {
        let mut bytes = Vec::with_capacity(subject.len() + PADDING);
        bytes.extend_from_slice(subject);
        bytes.resize(subject.len() + PADDING, 0);
        Self { bytes, len: subject.len() }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// What a search may spend; `None` leaves the library's own limit.
#[derive(Clone, Copy, Default)]
pub struct Limits {
    pub stack: Option<u32>,
    pub retry: Option<u32>,
}

/// The byte ranges of the groups of one match; group 0 is the whole match.
pub type Groups = Vec<Option<(usize, usize)>>;

/// The library's message for a failed compilation or search.
#[derive(Debug)]
pub struct Error(pub String);

/// The library's text for one of its error codes.
pub fn describe(code: i32) -> String {
    message(code, None).0
}

/// The message for a code; `info` carries the name a compile error is about.
fn message(code: c_int, info: Option<&sys::OnigErrorInfo>) -> Error {
    let mut buffer = [0u8; sys::ONIG_MAX_ERROR_MESSAGE_LEN as usize];
    // SAFETY: the buffer has the size the library asks for, and the extra
    // argument is passed exactly when there is one.
    let length = unsafe {
        match info {
            Some(info) => sys::onig_error_code_to_str(
                buffer.as_mut_ptr(),
                code,
                std::ptr::from_ref(info),
            ),
            None => sys::onig_error_code_to_str(buffer.as_mut_ptr(), code),
        }
    };
    let length = usize::try_from(length).unwrap_or(0).min(buffer.len());
    Error(String::from_utf8_lossy(&buffer[..length]).into_owned())
}

pub struct Regex {
    raw: sys::OnigRegex,
    options: u32,
    encoding: Encoding,
    syntax: Syntax,
}

impl Drop for Regex {
    fn drop(&mut self) {
        // SAFETY: `raw` came from onig_new and is freed once.
        unsafe { sys::onig_free(self.raw) };
    }
}

/// A region the library fills with the groups of a match.
struct Region(*mut sys::OnigRegion);

impl Region {
    fn new() -> Self {
        // SAFETY: allocation only.
        Region(unsafe { sys::onig_region_new() })
    }

    fn groups(&self, len: usize) -> Groups {
        // SAFETY: after a match `beg` and `end` hold `num_regs` offsets.
        unsafe {
            let region = &*self.0;
            (0..region.num_regs.max(0) as usize)
                .map(|i| {
                    let (beg, end) = (*region.beg.add(i), *region.end.add(i));
                    let (beg, end) = (usize::try_from(beg).ok()?, usize::try_from(end).ok()?);
                    (beg <= end && end <= len).then_some((beg, end))
                })
                .collect()
        }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: from onig_region_new, freed once with its contents.
        unsafe { sys::onig_region_free(self.0, 1) };
    }
}

/// The limits of one search, in the library's form.
struct MatchParam(*mut sys::OnigMatchParam);

impl MatchParam {
    fn new(limits: Limits) -> Self {
        // SAFETY: the parameter block is initialised before it is changed.
        unsafe {
            let raw = sys::onig_new_match_param();
            sys::onig_initialize_match_param(raw);
            if let Some(stack) = limits.stack {
                sys::onig_set_match_stack_limit_size_of_match_param(raw, stack as c_uint);
            }
            if let Some(retry) = limits.retry {
                sys::onig_set_retry_limit_in_match_of_match_param(raw, c_ulong::from(retry));
            }
            MatchParam(raw)
        }
    }
}

impl Drop for MatchParam {
    fn drop(&mut self) {
        // SAFETY: from onig_new_match_param, freed once.
        unsafe { sys::onig_free_match_param(self.0) };
    }
}

/// Collects the group names onig_foreach_name hands out.
unsafe extern "C" fn collect_name(
    name: *const sys::OnigUChar,
    name_end: *const sys::OnigUChar,
    _groups: c_int,
    _numbers: *mut c_int,
    _regex: sys::OnigRegex,
    names: *mut c_void,
) -> c_int {
    // SAFETY: the name lies between the two pointers, and `names` is the
    // vector `group_names` passed in.
    unsafe {
        let length = name_end.offset_from(name) as usize;
        let names = &mut *names.cast::<Vec<Vec<u8>>>();
        names.push(std::slice::from_raw_parts(name, length).to_vec());
    }
    0
}

impl Regex {
    /// Compiles a pattern that is valid in `encoding`.
    pub fn new(
        pattern: &[u8],
        options: u32,
        encoding: Encoding,
        syntax: Syntax,
    ) -> Result<Self, Error> {
        initialize();
        let pattern = Text::new(pattern);
        let mut raw: sys::OnigRegex = std::ptr::null_mut();
        // SAFETY: the pattern lies in `pattern`; the error info is filled
        // only on failure and read only then.
        unsafe {
            let mut info: sys::OnigErrorInfo = std::mem::zeroed();
            let start = pattern.bytes.as_ptr();
            let code = sys::onig_new(
                &raw mut raw,
                start,
                start.add(pattern.len),
                options as sys::OnigOptionType,
                encoding.raw(),
                syntax.raw(),
                &raw mut info,
            );
            if code != sys::ONIG_NORMAL as c_int {
                // The name the error is about points into `pattern`.
                return Err(message(code, Some(&info)));
            }
        }
        Ok(Self { raw, options, encoding, syntax })
    }

    /// Whether both were compiled with the same settings.
    pub fn is_like(&self, other: &Regex) -> bool {
        self.options == other.options && self.encoding == other.encoding && self.syntax == other.syntax
    }

    /// The first match at or after byte `start`.
    pub fn search(
        &self,
        text: &Text,
        start: usize,
        limits: Limits,
    ) -> Result<Option<Groups>, Error> {
        let region = Region::new();
        let param = MatchParam::new(limits);
        // SAFETY: every pointer lies in `text`; `start` is kept within it.
        let code = unsafe {
            let base = text.bytes.as_ptr();
            let end = base.add(text.len);
            sys::onig_search_with_param(
                self.raw,
                base,
                end,
                base.add(start.min(text.len)),
                end,
                region.0,
                0,
                param.0,
            )
        };
        self.outcome(code, &region, text)
    }

    /// The match that starts at byte `at`, if there is one.
    pub fn match_at(
        &self,
        text: &Text,
        at: usize,
        limits: Limits,
    ) -> Result<Option<Groups>, Error> {
        let region = Region::new();
        let param = MatchParam::new(limits);
        // SAFETY: as in `search`.
        let code = unsafe {
            let base = text.bytes.as_ptr();
            sys::onig_match_with_param(
                self.raw,
                base,
                base.add(text.len),
                base.add(at.min(text.len)),
                region.0,
                0,
                param.0,
            )
        };
        self.outcome(code, &region, text)
    }

    fn outcome(
        &self,
        code: c_int,
        region: &Region,
        text: &Text,
    ) -> Result<Option<Groups>, Error> {
        match code {
            code if code >= 0 => Ok(Some(region.groups(text.len))),
            sys::ONIG_MISMATCH => Ok(None),
            code => Err(message(code, None)),
        }
    }

    pub fn group_names(&self) -> Vec<Vec<u8>> {
        let mut names: Vec<Vec<u8>> = Vec::new();
        // SAFETY: the callback gets back the vector passed here.
        unsafe {
            sys::onig_foreach_name(self.raw, Some(collect_name), (&raw mut names).cast());
        }
        names
    }

    /// The group a name stands for in a match: of several with that name, the
    /// last that took part.
    pub fn named_group(&self, name: &[u8], groups: &Groups) -> Option<usize> {
        let mut beg: Vec<c_int> = Vec::new();
        let mut end: Vec<c_int> = Vec::new();
        for group in groups {
            let (from, to) = match group {
                Some((from, to)) => (*from as c_int, *to as c_int),
                None => (-1, -1),
            };
            beg.push(from);
            end.push(to);
        }
        let name = Text::new(name);
        // SAFETY: the region is a view of the two vectors, which the call only
        // reads; the name lies in `name`.
        let number = unsafe {
            let mut region: sys::OnigRegion = std::mem::zeroed();
            region.allocated = groups.len() as c_int;
            region.num_regs = groups.len() as c_int;
            region.beg = beg.as_mut_ptr();
            region.end = end.as_mut_ptr();
            let start = name.bytes.as_ptr();
            sys::onig_name_to_backref_number(
                self.raw,
                start,
                start.add(name.len),
                &raw mut region,
            )
        };
        usize::try_from(number).ok()
    }

    /// Whether groups without names capture, so that `\1` can mean one.
    pub fn numbered_groups_capture(&self) -> bool {
        // SAFETY: a query of a live regex.
        unsafe { sys::onig_noname_group_capture_is_active(self.raw) != 0 }
    }
}
