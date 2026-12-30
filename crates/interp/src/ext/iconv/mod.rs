//! PHP's iconv extension over the C library's conversions.
//!
//! Translated from `ext/iconv/iconv.c` of php-src (Copyright The PHP Group and
//! Contributors; authors Rui Hirokawa, Stig Bakken, Moriyoshi Koizumi),
//! Modified BSD License (BSD-3-Clause).

mod mime;
mod streams;

pub use streams::{filter, OutputHandler};

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use crate::output::{Buffer, Handled, Handler, HANDLER_CLEAN, HANDLER_FINAL, HANDLER_START};
use crate::web::response::add_line;
use blitz_iconv::{Converter, Error};
use blitz_runtime::{Array, Value};
use std::cell::RefCell;
use std::ffi::CString;
use std::rc::Rc;

/// Character set names are shorter than this.
const NAME_LIMIT: usize = 64;

/// The encoding in which characters are counted and compared, four bytes each.
const WIDE: &[u8] = b"UCS-4LE";

pub fn register(table: &mut Table) {
    table.add("iconv", iconv);
    table.add("iconv_strlen", iconv_strlen);
    table.add("iconv_substr", iconv_substr);
    table.add("iconv_strpos", iconv_strpos);
    table.add("iconv_strrpos", iconv_strrpos);
    table.add("iconv_get_encoding", iconv_get_encoding);
    table.add("iconv_set_encoding", iconv_set_encoding);
    mime::register(table);
}

/// What PHP reports about a failed conversion.
#[derive(Clone, Copy)]
enum Fault {
    UnknownCharset,
    Converter,
    Incomplete,
    Illegal,
    TooBig,
    Malformed,
    Unknown(i32),
}

impl From<Error> for Fault {
    fn from(error: Error) -> Fault {
        match error {
            Error::OutputFull => Fault::TooBig,
            Error::Incomplete => Fault::Incomplete,
            Error::Illegal => Fault::Illegal,
            Error::Other(number) => Fault::Unknown(number),
        }
    }
}

fn report(interp: &Interp, function: &str, fault: Fault, to: &[u8], from: &[u8]) -> Result<()> {
    let message = |text: &str| format!("{function}(): {text}");
    match fault {
        Fault::UnknownCharset => {
            let mut text = message("Wrong encoding, conversion from \"").into_bytes();
            text.extend_from_slice(from);
            text.extend_from_slice(b"\" to \"");
            text.extend_from_slice(to);
            text.extend_from_slice(b"\" is not allowed");
            interp.warning(text)
        }
        Fault::Converter => interp.warning(message("Cannot open converter")),
        Fault::Incomplete => interp.notice(message("Detected an incomplete multibyte character in input string")),
        Fault::Illegal => interp.notice(message("Detected an illegal character in input string")),
        Fault::TooBig => interp.warning(message("Buffer length exceeded")),
        Fault::Malformed => interp.warning(message("Malformed string")),
        Fault::Unknown(number) => interp.notice(message(&format!("Unknown error ({number})"))),
    }
}

/// A name as the C library reads it: up to the first NUL.
fn c_name(name: &[u8]) -> CString {
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    CString::new(&name[..end]).unwrap_or_default()
}

fn open(to: &[u8], from: &[u8]) -> std::result::Result<Converter, Fault> {
    Converter::open(&c_name(to), &c_name(from))
        .map_err(|unknown| if unknown { Fault::UnknownCharset } else { Fault::Converter })
}

/// Converts `input` to the end of `output`, growing it; without input, writes
/// what ends the output.
fn append(converter: &mut Converter, input: Option<&[u8]>, output: &mut Vec<u8>) -> std::result::Result<(), Fault> {
    let mut rest = input;
    let mut buffer = vec![0; input.map_or(0, <[u8]>::len) + 64];
    loop {
        let step = converter.step(rest, &mut buffer);
        rest = rest.map(|r| &r[step.read..]);
        // Nothing of a step that fails is kept.
        match step.result {
            Ok(()) => {
                output.extend_from_slice(&buffer[..step.written]);
                return Ok(());
            }
            Err(Error::OutputFull) => {
                output.extend_from_slice(&buffer[..step.written]);
                buffer.resize(buffer.len() * 2, 0);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// A whole string, and what went wrong on the way. With `//IGNORE` at the end
/// of the target's name illegal input is skipped.
fn convert(input: &[u8], to: &[u8], from: &[u8]) -> (Vec<u8>, Option<Fault>) {
    let ignore = to.ends_with(b"//IGNORE") || to.ends_with(b"//IGNORE//TRANSLIT");
    let mut converter = match open(to, from) {
        Ok(converter) => converter,
        Err(fault) => return (Vec::new(), Some(fault)),
    };
    let mut output = Vec::new();
    let mut buffer = vec![0; input.len() + 32];
    let mut rest = input;
    while !rest.is_empty() {
        let step = converter.step(Some(rest), &mut buffer);
        output.extend_from_slice(&buffer[..step.written]);
        rest = &rest[step.read..];
        match step.result {
            Ok(()) => {}
            Err(Error::OutputFull) if !rest.is_empty() => buffer.resize(buffer.len() * 2, 0),
            // glibc also reports what it has ignored.
            Err(Error::Illegal) if ignore => {
                if rest.len() <= 1 {
                    break;
                }
                rest = &rest[1..];
            }
            Err(error) => return (output, Some(error.into())),
        }
    }
    let fault = append(&mut converter, None, &mut output).err();
    (output, fault)
}

/// The characters of a string as far as it can be read.
fn characters(input: &[u8], encoding: &[u8]) -> (Vec<[u8; 4]>, Option<Fault>) {
    let (bytes, fault) = convert(input, WIDE, encoding);
    let characters = bytes.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    (characters, fault)
}

/// An internal setting of iconv, else PHP's own for it.
fn configured(interp: &Interp, kind: &str) -> Vec<u8> {
    let names = [format!("iconv.{kind}"), kind.to_string(), "default_charset".to_string()];
    names.iter().filter_map(|name| interp.ini.get(name)).find(|v| !v.is_empty()).unwrap_or_default()
}

fn name_too_long(interp: &Interp, function: &str) -> Result<()> {
    interp.warning(format!(
        "{function}(): Encoding parameter exceeds the maximum allowed length of {NAME_LIMIT} characters"
    ))
}

/// A `?string $encoding` argument, else the internal encoding; `None` after the
/// warning about a name too long.
fn encoding_argument(interp: &Interp, args: &Args, index: usize) -> Result<Option<Vec<u8>>> {
    if args.non_null(index).is_none() {
        return Ok(Some(configured(interp, "internal_encoding")));
    }
    let name = args.str(index);
    if name.len() >= NAME_LIMIT {
        name_too_long(interp, &args.function.name)?;
        return Ok(None);
    }
    Ok(Some(name.to_vec()))
}

fn iconv(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (from, to, input) = (args.str(0), args.str(1), args.str(2));
    if from.len() >= NAME_LIMIT || to.len() >= NAME_LIMIT {
        name_too_long(interp, "iconv")?;
        return Ok(Value::Bool(false));
    }
    interp.check_allocation(input.len())?;
    match convert(&input, &to, &from) {
        (output, None) => Ok(Value::str(output)),
        (_, Some(fault)) => {
            report(interp, "iconv", fault, &to, &from)?;
            Ok(Value::Bool(false))
        }
    }
}

/// The characters of a whole string, or the report of why not.
fn all_characters(interp: &Interp, function: &str, input: &[u8], encoding: &[u8]) -> Result<Option<Vec<[u8; 4]>>> {
    match characters(input, encoding) {
        (characters, None) => Ok(Some(characters)),
        (_, Some(fault)) => {
            report(interp, function, fault, WIDE, encoding)?;
            Ok(None)
        }
    }
}

fn iconv_strlen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(encoding) = encoding_argument(interp, args, 1)? else {
        return Ok(Value::Bool(false));
    };
    let found = all_characters(interp, "iconv_strlen", &args.str(0), &encoding)?;
    Ok(found.map_or(Value::Bool(false), |c| Value::Int(c.len() as i64)))
}

fn iconv_substr(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(encoding) = encoding_argument(interp, args, 3)? else {
        return Ok(Value::Bool(false));
    };
    let Some(characters) = all_characters(interp, "iconv_substr", &args.str(0), &encoding)? else {
        return Ok(Value::Bool(false));
    };
    let total = characters.len() as i64;
    let offset = args.int(1);
    let offset = if offset < 0 { (total + offset).max(0) } else { offset.min(total) };
    let length = match args.non_null(2) {
        None => total,
        Some(_) if args.int(2) < 0 => (args.int(2) + total - offset).max(0),
        Some(_) => args.int(2),
    };
    let length = length.min(total - offset);
    let part = characters[offset as usize..(offset + length) as usize].concat();
    if part.is_empty() {
        return Ok(Value::str(""));
    }
    let (output, fault) = convert(&part, &encoding, WIDE);
    match fault {
        None => Ok(Value::str(output)),
        Some(fault) => {
            report(interp, "iconv_substr", fault, &encoding, WIDE)?;
            Ok(Value::Bool(false))
        }
    }
}

fn out_of_bounds(interp: &Interp, function: &str) -> Unwind {
    interp.value_error(format!("{function}(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"))
}

/// The first match at or after `offset`, or the last one.
fn search(interp: &Interp, args: &Args, offset: i64, encoding: &[u8], last: bool) -> Result<Value> {
    let function = args.function.name.as_str();
    let (needle, fault) = characters(&args.str(1), encoding);
    if let Some(fault) = fault {
        report(interp, function, fault, WIDE, encoding)?;
        return Ok(Value::Bool(false));
    }
    let (haystack, fault) = characters(&args.str(0), encoding);
    let mut matches = haystack
        .windows(needle.len().max(1))
        .enumerate()
        .skip(usize::try_from(offset).unwrap_or(0))
        .filter(|(_, window)| *window == needle.as_slice())
        .map(|(at, _)| at);
    let found = if last { matches.next_back() } else { matches.next() };
    // A search forwards ends at its match and does not see what follows.
    if let Some(fault) = fault.filter(|_| last || found.is_none()) {
        report(interp, function, fault, WIDE, encoding)?;
        return Ok(Value::Bool(false));
    }
    if found.is_none() && offset > haystack.len() as i64 {
        return Err(out_of_bounds(interp, function));
    }
    Ok(found.map_or(Value::Bool(false), |at| Value::Int(at as i64)))
}

fn iconv_strpos(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(encoding) = encoding_argument(interp, args, 3)? else {
        return Ok(Value::Bool(false));
    };
    let mut offset = args.int(2);
    if offset < 0 {
        let Some(haystack) = all_characters(interp, "iconv_strpos", &args.str(0), &encoding)? else {
            return Ok(Value::Bool(false));
        };
        offset += haystack.len() as i64;
        if offset < 0 {
            return Err(out_of_bounds(interp, "iconv_strpos"));
        }
    }
    if args.str(1).is_empty() {
        return Ok(Value::Bool(false));
    }
    search(interp, args, offset, &encoding, false)
}

fn iconv_strrpos(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.str(1).is_empty() {
        return Ok(Value::Bool(false));
    }
    let Some(encoding) = encoding_argument(interp, args, 2)? else {
        return Ok(Value::Bool(false));
    };
    search(interp, args, 0, &encoding, true)
}

const KINDS: [&str; 3] = ["input_encoding", "output_encoding", "internal_encoding"];

/// The buffer of `ob_start('ob_iconv_handler')`, from the internal encoding to
/// the output encoding (`php_iconv_output_handler`).
pub(crate) fn start_handler(interp: &Interp, chunk_size: usize, flags: i64) {
    let name = b"ob_iconv_handler".to_vec();
    let native: Option<Rc<RefCell<dyn Handler>>> = Some(Rc::new(RefCell::new(IconvHandler)));
    let buffer = Buffer { data: Vec::new(), handler: None, rewriter: None, native, name, chunk_size, flags };
    interp.output.buffers.borrow_mut().push(buffer);
}

struct IconvHandler;

impl Handler for IconvHandler {
    fn handle(&mut self, interp: &Interp, data: &[u8], mode: i64) -> Result<Option<Handled>> {
        let (to, from) = (configured(interp, "output_encoding"), configured(interp, "internal_encoding"));
        let mut immutable = false;
        if mode & HANDLER_START != 0 {
            // Too late to say what the response is in: the data passes as it is.
            if interp.output.sent.get() {
                return Ok(None);
            }
            if mode & HANDLER_CLEAN == 0 || mode & HANDLER_FINAL == 0 {
                immutable = say_charset(interp, &to);
            }
        }
        let (out, fault) = convert(data, &to, &from);
        if let Some(fault) = fault {
            report(interp, "ob_iconv_handler", fault, &to, &from)?;
        }
        Ok(Some(Handled { out, immutable }))
    }
}

/// Gives a response of a text type the `Content-Type` that names the output
/// encoding; false for a response of another type.
fn say_charset(interp: &Interp, encoding: &[u8]) -> bool {
    let given = interp.output.headers.borrow().iter().rev().find_map(|line| {
        let colon = line.iter().position(|&b| b == b':')?;
        line[..colon].eq_ignore_ascii_case(b"content-type").then(|| line[colon + 1..].trim_ascii().to_vec())
    });
    let mimetype = match given {
        Some(given) if given.len() >= 5 && given[..5].eq_ignore_ascii_case(b"text/") => {
            given.split(|&b| b == b';').next().unwrap_or_default().to_vec()
        }
        Some(_) => return false,
        None => interp.ini.get("default_mimetype").unwrap_or_default(),
    };
    let end = encoding.windows(2).position(|pair| pair == b"//").unwrap_or(encoding.len());
    let line = [b"Content-Type:".as_slice(), &mimetype, b"; charset=", &encoding[..end]].concat();
    add_line(interp, line, true);
    interp.output.default_type.set(false);
    true
}

fn iconv_get_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    let wanted = args.non_null(0).map_or_else(|| b"all".to_vec(), |_| args.str(0).to_ascii_lowercase());
    if wanted == b"all" {
        let mut all = Array::new();
        for kind in KINDS {
            all.set_str(kind, Value::str(configured(interp, kind)));
        }
        return Ok(Value::array(all));
    }
    let kind = KINDS.iter().find(|k| k.as_bytes() == wanted);
    Ok(kind.map_or(Value::Bool(false), |kind| Value::str(configured(interp, kind))))
}

fn iconv_set_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (kind, name) = (args.str(0).to_ascii_lowercase(), args.str(1));
    if name.len() >= NAME_LIMIT {
        name_too_long(interp, "iconv_set_encoding")?;
        return Ok(Value::Bool(false));
    }
    let Some(kind) = KINDS.iter().find(|k| k.as_bytes() == kind) else {
        return Ok(Value::Bool(false));
    };
    interp.deprecated(format!("iconv_set_encoding(): Use of iconv.{kind} is deprecated"))?;
    Ok(Value::Bool(interp.ini.set(&format!("iconv.{kind}"), name.to_vec()).is_some()))
}
