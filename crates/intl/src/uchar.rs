//! `uchar`: the properties of code points. Every function takes any value
//! from 0 to 0x10FFFF and, for a property or choice it does not know, answers
//! that there is nothing.

use crate::{ffi, with_status, Status, ZERO_ERROR};
use std::ffi::{c_char, c_int, c_void, CStr, CString};

macro_rules! table {
    ($table:ident: $answer:ty, |$out:ident| $convert:expr, $($method:ident = $function:ident),* $(,)?) => {
        pub const $table: &[(&str, fn(i32) -> $answer)] = &[$((stringify!($method), |code| {
            // SAFETY: see the top of the file.
            let $out = unsafe { ffi::$function(code) };
            $convert
        })),*];
    };
}

table!(PREDICATES: bool, |out| out != 0,
    isUAlphabetic = u_isUAlphabetic,
    isULowercase = u_isULowercase,
    isUUppercase = u_isUUppercase,
    isUWhiteSpace = u_isUWhiteSpace,
    islower = u_islower,
    isupper = u_isupper,
    istitle = u_istitle,
    isdigit = u_isdigit,
    isalpha = u_isalpha,
    isalnum = u_isalnum,
    isxdigit = u_isxdigit,
    ispunct = u_ispunct,
    isgraph = u_isgraph,
    isblank = u_isblank,
    isdefined = u_isdefined,
    isspace = u_isspace,
    isJavaSpaceChar = u_isJavaSpaceChar,
    isWhitespace = u_isWhitespace,
    iscntrl = u_iscntrl,
    isISOControl = u_isISOControl,
    isprint = u_isprint,
    isbase = u_isbase,
    isMirrored = u_isMirrored,
    isIDStart = u_isIDStart,
    isIDPart = u_isIDPart,
    isIDIgnorable = u_isIDIgnorable,
    isJavaIDStart = u_isJavaIDStart,
    isJavaIDPart = u_isJavaIDPart,
);

table!(NUMBERS: i64, |out| i64::from(out),
    charDirection = u_charDirection,
    charType = u_charType,
    getCombiningClass = u_getCombiningClass,
    charDigitValue = u_charDigitValue,
    getBlockCode = ublock_getCode,
);

table!(MAPPINGS: i32, |out| out,
    charMirror = u_charMirror,
    tolower = u_tolower,
    toupper = u_toupper,
    totitle = u_totitle,
    getBidiPairedBracket = u_getBidiPairedBracket,
);

pub fn has_binary_property(code: i32, property: i32) -> bool {
    // SAFETY: see the top of the file.
    unsafe { ffi::u_hasBinaryProperty(code, property) != 0 }
}

pub fn property_value(code: i32, property: i32) -> i32 {
    // SAFETY: as above.
    unsafe { ffi::u_getIntPropertyValue(code, property) }
}

pub fn property_min(property: i32) -> i32 {
    // SAFETY: as above.
    unsafe { ffi::u_getIntPropertyMinValue(property) }
}

pub fn property_max(property: i32) -> i32 {
    // SAFETY: as above.
    unsafe { ffi::u_getIntPropertyMaxValue(property) }
}

pub fn numeric_value(code: i32) -> f64 {
    // SAFETY: as above.
    unsafe { ffi::u_getNumericValue(code) }
}

pub fn fold_case(code: i32, options: u32) -> i32 {
    // SAFETY: as above.
    unsafe { ffi::u_foldCase(code, options) }
}

/// The value of a digit, negative if the code point is none.
pub fn digit(code: i32, radix: i8) -> i32 {
    // SAFETY: as above.
    unsafe { ffi::u_digit(code, radix) }
}

pub fn for_digit(digit: i32, radix: i8) -> i32 {
    // SAFETY: as above.
    unsafe { ffi::u_forDigit(digit, radix) }
}

pub fn age(code: i32) -> [u8; 4] {
    let mut version = [0; 4];
    // SAFETY: the four bytes of a version.
    unsafe { ffi::u_charAge(code, version.as_mut_ptr()) };
    version
}

pub fn unicode_version() -> [u8; 4] {
    let mut version = [0; 4];
    // SAFETY: as above.
    unsafe { ffi::u_getUnicodeVersion(version.as_mut_ptr()) };
    version
}

pub fn name(code: i32, choice: i32) -> Result<Vec<u8>, Status> {
    // SAFETY: no buffer, to learn the length.
    let (length, _) = with_status(|status| unsafe { ffi::u_charName(code, choice, std::ptr::null_mut(), 0, status) });
    let mut out = vec![0u8; usize::try_from(length).unwrap_or(0) + 1];
    // SAFETY: the buffer with its length.
    let (length, status) = with_status(|status| unsafe {
        ffi::u_charName(code, choice, out.as_mut_ptr(), out.len() as i32, status)
    });
    if status > ZERO_ERROR {
        return Err(status);
    }
    out.truncate(usize::try_from(length).unwrap_or(0));
    Ok(out)
}

/// The text up to its first NUL, as C reads it.
fn terminated(text: &[u8]) -> CString {
    let end = text.iter().position(|&byte| byte == 0).unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

pub fn from_name(choice: i32, name: &[u8]) -> Result<i32, Status> {
    let name = terminated(name);
    // SAFETY: a terminated string.
    let (code, status) = with_status(|status| unsafe { ffi::u_charFromName(choice, name.as_ptr(), status) });
    if status > ZERO_ERROR { Err(status) } else { Ok(code) }
}

fn kept(name: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: ICU answers with null or a string it keeps.
    (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) }.to_bytes().to_vec())
}

pub fn property_name(property: i32, choice: i32) -> Option<Vec<u8>> {
    // SAFETY: see the top of the file.
    kept(unsafe { ffi::u_getPropertyName(property, choice) })
}

pub fn property_value_name(property: i32, value: i32, choice: i32) -> Option<Vec<u8>> {
    // SAFETY: as above.
    kept(unsafe { ffi::u_getPropertyValueName(property, value, choice) })
}

pub fn property_enum(alias: &[u8]) -> i32 {
    let alias = terminated(alias);
    // SAFETY: a terminated string.
    unsafe { ffi::u_getPropertyEnum(alias.as_ptr()) }
}

pub fn property_value_enum(property: i32, alias: &[u8]) -> i32 {
    let alias = terminated(alias);
    // SAFETY: a terminated string.
    unsafe { ffi::u_getPropertyValueEnum(property, alias.as_ptr()) }
}

pub fn fc_nfkc_closure(code: i32) -> Result<Vec<u16>, Status> {
    // SAFETY: no buffer, to learn the length.
    let (length, _) =
        with_status(|status| unsafe { ffi::u_getFC_NFKC_Closure(code, std::ptr::null_mut(), 0, status) });
    let mut out = vec![0u16; usize::try_from(length).unwrap_or(0)];
    if out.is_empty() {
        return Ok(out);
    }
    // SAFETY: the buffer with its length.
    let (_, status) = with_status(|status| unsafe {
        ffi::u_getFC_NFKC_Closure(code, out.as_mut_ptr(), out.len() as i32, status)
    });
    if status > ZERO_ERROR { Err(status) } else { Ok(out) }
}

/// Takes the start, the limit and the type of a run of code points; answers
/// whether to go on.
type TypeVisitor<'a> = &'a mut dyn FnMut(i32, i32, i32) -> bool;

unsafe extern "C" fn visit_type(context: *const c_void, start: i32, limit: i32, category: c_int) -> i8 {
    // SAFETY: `context` is the visitor `for_each_type` passes.
    let visitor = unsafe { &mut *context.cast::<TypeVisitor>().cast_mut() };
    i8::from(visitor(start, limit, category))
}

pub fn for_each_type(mut visitor: TypeVisitor) {
    let context: *mut TypeVisitor = &mut visitor;
    // SAFETY: the visitor outlives the call.
    unsafe { ffi::u_enumCharTypes(visit_type, context.cast_const().cast()) };
}

/// Takes a code point, the choice and the name; answers whether to go on.
type NameVisitor<'a> = &'a mut dyn FnMut(i32, i32, &[u8]) -> bool;

unsafe extern "C" fn visit_name(
    context: *mut c_void,
    code: i32,
    choice: c_int,
    name: *const c_char,
    length: i32,
) -> i8 {
    // SAFETY: `context` is the visitor `for_each_name` passes, and the name
    // has the length told.
    let (visitor, name) = unsafe {
        let visitor = &mut *context.cast::<NameVisitor>();
        (visitor, std::slice::from_raw_parts(name.cast::<u8>(), length as usize))
    };
    i8::from(visitor(code, choice, name))
}

pub fn for_each_name(start: i32, limit: i32, choice: i32, mut visitor: NameVisitor) -> Status {
    let context: *mut NameVisitor = &mut visitor;
    // SAFETY: the visitor outlives the call.
    let ((), status) = with_status(|status| unsafe {
        ffi::u_enumCharNames(start, limit, visit_name, context.cast(), choice, status);
    });
    status
}
