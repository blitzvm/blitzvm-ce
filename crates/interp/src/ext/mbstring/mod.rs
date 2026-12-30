//! PHP's mbstring extension: text in the Unicode encodings, the single-byte
//! character sets, the East Asian sets and the transfer encodings. The
//! `mb_ereg` functions are in `regex`, on Oniguruma.
//!
//! The behaviour and the messages follow `ext/mbstring/mbstring.c` of php-src
//! (Copyright The PHP Group and Contributors), Modified BSD License
//! (BSD-3-Clause). The library libmbfl is not part of the program. How
//! a script's own encoding is found follows `zend_multibyte_*` of
//! the language scanner, `Zend/zend_language_scanner.l`
//! (Zend Technologies; BSD-3-Clause).

pub use settings::{check_given_settings, check_setting};

mod byte_tables;
mod case;
mod case_tables;
mod code_page;
mod code_page_tables;
mod codec;
mod convert;
mod cut;
mod detect;
mod encoding;
mod kana;
mod mail;
mod mime;
#[cfg(feature = "mbregex")]
mod regex;
mod request;
pub(crate) use request::{start_output_handler, translate_input, translate_pairs, translates_input};
mod settings;
mod stateful;
pub(crate) use settings::Source;
mod strings;
mod transfer;
#[cfg(feature = "soap")]
pub(crate) use transfer::base64_encode;
mod utf7;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use encoding::Encoding;


/// What `zend.multibyte` compiles instead of the file: the script converted to
/// the internal encoding, from the encoding it declares, or else the one its
/// byte order mark or zero bytes tell, or else `zend.script_encoding`; `None`
/// if that is the file as it is. (`zend_multibyte_find_script_encoding` and
/// `zend_multibyte_set_filter` of php-src.)
pub(crate) fn script_source(interp: &Interp, declared: Option<&[u8]>, source: &[u8]) -> Option<Vec<u8>> {
    let detected = if interp.ini.get_bool("zend.detect_unicode") { detect_unicode(source) } else { None };
    // A byte order mark is no part of the script.
    let (found, bom) = detected.unwrap_or((None, 0));
    let script = &source[bom..];
    let from = match declared {
        Some(name) => encoding::find(name),
        None => found.or_else(|| {
            let setting = interp.ini.get("zend.script_encoding").unwrap_or_default();
            encoding::find(setting.split(|&b| b == b',').next()?.trim_ascii())
        }),
    };
    let to = settings::internal_encoding(interp);
    // Code can only be read in an encoding that keeps ASCII as it is.
    match from.filter(|from| from.name != to.name && to.width().is_none_or(|width| width == 1)) {
        Some(from) => Some(convert::convert(interp, to, from, script)),
        None => (bom > 0).then(|| script.to_vec()),
    }
}

/// The encoding a byte order mark tells, with the mark's length, or the one of
/// UTF-16 and UTF-32 the places of zero bytes tell.
/// (`zend_multibyte_detect_unicode` of php-src.)
fn detect_unicode(script: &[u8]) -> Option<(Option<&'static Encoding>, usize)> {
    const MARKS: [(&[u8], &str); 5] = [
        (b"\0\0\xFE\xFF", "UTF-32BE"),
        (b"\xFF\xFE\0\0", "UTF-32LE"),
        (b"\xFE\xFF", "UTF-16BE"),
        (b"\xFF\xFE", "UTF-16LE"),
        (b"\xEF\xBB\xBF", "UTF-8"),
    ];
    if script.len() < 4 {
        return None;
    }
    if let Some((mark, name)) = MARKS.iter().find(|(mark, _)| script.starts_with(mark)) {
        return Some((encoding::find(name.as_bytes()), mark.len()));
    }
    // Zero bytes after `__halt_compiler();` are data.
    let zero = script.iter().position(|&b| b == 0)?;
    if halts_compiler(&script[..zero]) {
        return None;
    }
    let wide = script.windows(3).any(|three| three == [0, 0, 0]);
    let width = if wide { 4 } else { 2 };
    let little = script
        .chunks_exact(width)
        .find_map(|unit| match (unit[0], unit[width - 1]) {
            (0, last) if last != 0 => Some(false),
            (first, 0) if first != 0 => Some(true),
            _ => None,
        })
        .unwrap_or(false);
    let name = match (wide, little) {
        (false, false) => "UTF-16BE",
        (false, true) => "UTF-16LE",
        (true, false) => "UTF-32BE",
        (true, true) => "UTF-32LE",
    };
    Some((encoding::find(name.as_bytes()), 0))
}

/// Whether `__halt_compiler();` stands in the text.
fn halts_compiler(text: &[u8]) -> bool {
    const WORD: &[u8] = b"__halt_compiler";
    let next = |rest: &mut &[u8], byte: u8| match rest.trim_ascii_start().split_first() {
        Some((&first, after)) if first == byte => {
            *rest = after;
            true
        }
        _ => false,
    };
    text.windows(WORD.len()).enumerate().any(|(at, word)| {
        let mut rest = &text[at + WORD.len()..];
        word.eq_ignore_ascii_case(WORD) && next(&mut rest, b'(') && next(&mut rest, b')') && next(&mut rest, b';')
    })
}

/// Whether `name` is one of the encodings.
pub(crate) fn is_encoding(name: &[u8]) -> bool {
    encoding::find(name).is_some()
}

/// The text converted as `mb_convert_encoding` does; `None` if one of the
/// encodings is not known.
#[cfg(feature = "exif")]
pub(crate) fn transcode(interp: &Interp, bytes: &[u8], from: &[u8], to: &[u8]) -> Option<Vec<u8>> {
    Some(convert::convert(interp, encoding::find(to)?, encoding::find(from)?, bytes))
}

pub fn register(table: &mut Table) {
    settings::register(table);
    strings::register(table);
    case::register(table);
    convert::register(table);
    detect::register(table);
    mime::register(table);
    mail::register(table);
    kana::register(table);
    #[cfg(feature = "mbregex")]
    regex::register(table);
}

/// The encoding of that name, with PHP's deprecation for the ones that are
/// not character sets.
fn lookup(interp: &Interp, name: &[u8]) -> Result<Option<&'static Encoding>> {
    // One name alone ends at a zero byte, as a C string does.
    let found = encoding::find(name.split(|&b| b == 0).next().unwrap_or_default());
    if let Some(message) = found.and_then(Encoding::deprecation) {
        interp.deprecated(format!("{}(): {message}", function_name(interp)))?;
    }
    Ok(found)
}

fn function_name(interp: &Interp) -> String {
    let stack = interp.stack.borrow();
    stack.last().map_or_else(String::new, |entry| String::from_utf8_lossy(&entry.function).into_owned())
}

/// A ValueError about one argument, naming it.
fn argument_error(interp: &Interp, args: &Args, index: usize, text: impl AsRef<[u8]>) -> crate::control::Unwind {
    let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
    let mut message = format!("{}(): Argument #{} (${parameter}) ", args.function.name, index + 1).into_bytes();
    message.extend_from_slice(text.as_ref());
    interp.value_error(message)
}

fn invalid_encoding(interp: &Interp, args: &Args, index: usize, name: &[u8]) -> crate::control::Unwind {
    let mut text = b"must be a valid encoding, \"".to_vec();
    text.extend_from_slice(name);
    text.extend_from_slice(b"\" given");
    argument_error(interp, args, index, text)
}

/// The encoding named by a `?string $encoding` argument, else the internal one.
fn encoding_argument(interp: &Interp, args: &Args, index: usize) -> Result<&'static Encoding> {
    if args.non_null(index).is_none() {
        return Ok(settings::internal_encoding(interp));
    }
    let name = args.str(index);
    match lookup(interp, &name)? {
        Some(encoding) => Ok(encoding),
        None => Err(invalid_encoding(interp, args, index, &name)),
    }
}
