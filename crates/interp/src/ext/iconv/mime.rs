//! MIME header fields (RFC 2047), translated from `ext/iconv/iconv.c` of
//! php-src (Copyright The PHP Group and Contributors; authors Rui Hirokawa,
//! Stig Bakken, Moriyoshi Koizumi), Modified BSD License (BSD-3-Clause).

use super::{append, configured, encoding_argument, name_too_long, open, report, Fault, NAME_LIMIT};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::strings::encoding::decode_base64;
use crate::interp::Interp;
use blitz_iconv::{Converter, Error};
use blitz_runtime::{Array, Key, Slot, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("iconv_mime_encode", iconv_mime_encode);
    table.add("iconv_mime_decode", iconv_mime_decode);
    table.add("iconv_mime_decode_headers", iconv_mime_decode_headers);
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const STRICT: i64 = 1;
const CONTINUE_ON_ERROR: i64 = 2;

struct Options {
    base64: bool,
    input: Vec<u8>,
    output: Vec<u8>,
    line_length: i64,
    line_break: Vec<u8>,
}

/// The bytes a character takes in a `Q` word.
fn q_size(byte: u8) -> i64 {
    if (0x21..=0x7E).contains(&byte) && !matches!(byte, b'=' | b'?' | b'_') { 1 } else { 3 }
}

fn base64(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0u8; 4];
        group[1..1 + chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes(group);
        for i in 0..4 {
            out.push(if i <= chunk.len() { BASE64[(bits >> (18 - 6 * i) & 63) as usize] } else { b'=' });
        }
    }
    out
}

/// One step of an encoded word: converts what fits into `buffer`. No
/// character fitting at all is the fault `stuck`.
fn fill(
    converter: &mut Converter,
    rest: &mut &[u8],
    buffer: &mut [u8],
    stuck: Fault,
) -> std::result::Result<usize, Fault> {
    let step = converter.step(Some(rest), buffer);
    match step.result {
        Ok(()) => {}
        Err(Error::OutputFull) if step.read > 0 => {}
        Err(Error::OutputFull) => return Err(stuck),
        Err(error) => return Err(error.into()),
    }
    *rest = &rest[step.read..];
    Ok(step.written)
}

/// What ends the output; false if it does not fit.
fn flush(converter: &mut Converter, buffer: &mut [u8], written: &mut usize) -> std::result::Result<bool, Fault> {
    let step = converter.step(None, &mut buffer[*written..]);
    *written += step.written;
    match step.result {
        Ok(()) => Ok(true),
        Err(Error::OutputFull) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn encode(name: &[u8], value: &[u8], options: &Options) -> std::result::Result<Vec<u8>, Fault> {
    let max = options.line_length;
    let charset = &options.output;
    if name.len() as i64 + 2 >= max || charset.len() as i64 + 12 >= max {
        return Err(Fault::TooBig);
    }
    let mut plain = open(b"ASCII", &options.input)?;
    let mut converter = open(charset, &options.input)?;
    let mut out = Vec::new();
    // What PHP converts of the name before a fault stays.
    let _ = append(&mut plain, Some(name), &mut out);
    out.extend_from_slice(b": ");
    let mut room = max - name.len() as i64 - 2;
    let mut rest = value;
    let line_break = &options.line_break;
    loop {
        let shortest = 7 + charset.len() as i64 + if options.base64 { 4 } else { 3 };
        if room < shortest + line_break.len() as i64 + 1 {
            out.extend_from_slice(line_break);
            out.push(b' ');
            room = max - 1;
        }
        out.extend_from_slice(b"=?");
        out.extend_from_slice(charset);
        out.extend_from_slice(if options.base64 { b"?B?" } else { b"?Q?" });
        room -= 5 + charset.len() as i64;
        let start = rest;
        if options.base64 {
            let size = usize::try_from((room - 2) / 4 * 3).unwrap_or(0);
            let mut buffer = vec![0; size];
            let mut reserved = 4;
            let written = loop {
                if size <= reserved {
                    return Err(Fault::TooBig);
                }
                let mut written = fill(&mut converter, &mut rest, &mut buffer[..size - reserved], Fault::TooBig)?;
                if flush(&mut converter, &mut buffer, &mut written)? {
                    break written;
                }
                converter.reset();
                reserved += 4;
                rest = start;
            };
            let encoded = base64(&buffer[..written]);
            room -= encoded.len() as i64;
            out.extend(encoded);
        } else {
            let mut size = room - 2;
            let mut buffer = vec![0; usize::try_from(size).unwrap_or(0)];
            let mut written = 0;
            while size > 0 {
                let limit = size as usize;
                written = fill(&mut converter, &mut rest, &mut buffer[..limit], Fault::Unknown(7))?;
                flush(&mut converter, &mut buffer[..limit], &mut written)?;
                let needed: i64 = buffer[..written].iter().map(|&b| q_size(b)).sum();
                if needed <= room - 2 {
                    break;
                }
                size -= (needed - (room - 2) + 2) / 3;
                rest = start;
            }
            for &byte in &buffer[..written] {
                if q_size(byte) == 1 {
                    out.push(byte);
                } else {
                    out.extend_from_slice(format!("={byte:02X}").as_bytes());
                }
                room -= q_size(byte);
            }
            converter.reset();
        }
        out.extend_from_slice(b"?=");
        room -= 2;
        if rest.is_empty() {
            return Ok(out);
        }
    }
}

/// The bytes of a `Q` word: `_` is a space and `=` before a line end joins
/// lines; none for an `=` followed by anything else than hex digits.
fn q_decode(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    let hex = |at: usize| text.get(at).and_then(|&b| char::from(b).to_digit(16));
    while i < text.len() {
        match text[i] {
            b'_' => out.push(b' '),
            b'=' => {
                if let (Some(high), Some(low)) = (hex(i + 1), hex(i + 2)) {
                    out.push((high << 4 | low) as u8);
                    i += 2;
                } else {
                    let mut end = i + 1;
                    while matches!(text.get(end), Some(b' ' | b'\t')) {
                        end += 1;
                    }
                    match text.get(end) {
                        None => break,
                        Some(b'\r') => end += usize::from(text.get(end + 1) == Some(&b'\n')),
                        Some(b'\n') => {}
                        Some(_) => return None,
                    }
                    i = end;
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    Some(out)
}

/// Where the reader of a header is.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Any,
    /// After the `=` that may start an encoded word.
    Question,
    Charset,
    Scheme,
    SchemeEnd,
    Text,
    TextEnd,
    CarriageReturn,
    LineStart,
    AfterWord,
    Language,
    Blank,
    Plain,
}

struct Decoder<'a> {
    text: &'a [u8],
    mode: i64,
    /// Converts the parts that are not encoded.
    plain: Converter,
    out: Vec<u8>,
}

impl Decoder<'_> {
    /// Appends bytes of the input from `from` up to `to`.
    fn copy(&mut self, from: usize, to: usize) -> std::result::Result<(), Fault> {
        let part = &self.text[from..to.min(self.text.len()).max(from)];
        append(&mut self.plain, Some(part), &mut self.out)
    }

    /// The state after something that was not an encoded word.
    fn after_plain(&self) -> State {
        if self.mode & STRICT != 0 { State::Plain } else { State::Any }
    }

    /// Returns where the header ends.
    fn run(&mut self, encoding: &[u8]) -> std::result::Result<usize, Fault> {
        let text = self.text;
        let lenient = self.mode & CONTINUE_ON_ERROR != 0;
        let mut state = State::Any;
        let mut converter: Option<Converter> = None;
        let (mut charset, mut word_text, mut word_length) = (0, 0, 0);
        let mut word: Option<usize> = None;
        let mut spaces: Option<usize> = None;
        let mut base64 = true;
        let mut at = 0;
        let mut left = text.len();
        // A character put back is read again, though it counts as read.
        while left > 0 && at < text.len() {
            let c = text[at];
            let mut step = 1isize;
            let word_start = word.unwrap_or(at);
            match state {
                State::Any => match c {
                    b'\r' => state = State::CarriageReturn,
                    b'\n' => state = State::LineStart,
                    b'=' => {
                        word = Some(at);
                        state = State::Question;
                    }
                    b' ' | b'\t' => {
                        spaces = Some(at);
                        state = State::Blank;
                    }
                    _ => {
                        if let Err(fault) = self.copy(at, at + 1)
                            && !lenient
                        {
                            return Err(fault);
                        }
                        word = None;
                        state = self.after_plain();
                    }
                },
                State::Question => {
                    if c == b'?' {
                        charset = at + 1;
                        state = State::Charset;
                    } else {
                        if c == b'\r' || c == b'\n' {
                            step = 0;
                            self.copy(word_start, at)?;
                        } else {
                            self.copy(word_start, at + 1)?;
                        }
                        word = None;
                        state = self.after_plain();
                    }
                }
                State::Charset => {
                    match c {
                        b'?' => state = State::Scheme,
                        b'*' => state = State::Language,
                        b'\r' | b'\n' => {
                            self.copy(charset - 2, at)?;
                            step = 0;
                            state = self.after_plain();
                        }
                        _ => {}
                    }
                    if matches!(state, State::Scheme | State::Language) {
                        let name = &text[charset..at];
                        if name.len() >= 80 {
                            if !lenient {
                                return Err(Fault::Malformed);
                            }
                            self.copy(word_start, at + 1)?;
                            word = None;
                            state = self.after_plain();
                        } else {
                            match open(encoding, name) {
                                Ok(opened) => converter = Some(opened),
                                Err(_) if lenient => {
                                    // The word stays as it is.
                                    let mut marks = 2;
                                    while marks > 0 && left > 1 && at + 1 < text.len() {
                                        at += 1;
                                        left -= 1;
                                        marks -= usize::from(text[at] == b'?');
                                    }
                                    if text.get(at + 1) == Some(&b'=') {
                                        at += 1;
                                        if left > 1 {
                                            left -= 1;
                                        }
                                    }
                                    self.copy(word_start, at + 1)?;
                                    state = State::Plain;
                                }
                                Err(fault) => return Err(fault),
                            }
                        }
                    }
                }
                State::Scheme => match c {
                    b'b' | b'B' | b'q' | b'Q' => {
                        base64 = matches!(c, b'b' | b'B');
                        state = State::SchemeEnd;
                    }
                    _ => {
                        if !lenient {
                            return Err(Fault::Malformed);
                        }
                        self.copy(word_start, at + 1)?;
                        word = None;
                        state = self.after_plain();
                    }
                },
                State::SchemeEnd => {
                    if c == b'?' {
                        word_text = at + 1;
                        state = State::Text;
                    } else {
                        if !lenient {
                            return Err(Fault::Malformed);
                        }
                        self.copy(word_start, at + 1)?;
                        word = None;
                        state = self.after_plain();
                    }
                }
                State::Text => {
                    if c == b'?' {
                        word_length = at - word_text;
                        state = State::TextEnd;
                    }
                }
                State::CarriageReturn => {
                    if c == b'\n' {
                        state = State::LineStart;
                    } else {
                        append(&mut self.plain, Some(b"\r"), &mut self.out)?;
                        self.copy(at, at + 1)?;
                        state = State::Any;
                    }
                }
                State::LineStart => {
                    if c != b' ' && c != b'\t' {
                        // The next field starts here.
                        state = State::Any;
                        break;
                    }
                    if word.is_none() {
                        append(&mut self.plain, Some(b" "), &mut self.out)?;
                    }
                    spaces = None;
                    state = State::Blank;
                }
                State::TextEnd | State::AfterWord => {
                    let arrived = state == State::TextEnd;
                    let mut at_end = false;
                    if arrived {
                        if c != b'=' {
                            if !lenient {
                                return Err(Fault::Malformed);
                            }
                            self.copy(word_start, at + 1)?;
                            word = None;
                            state = self.after_plain();
                        } else {
                            state = State::AfterWord;
                            at_end = left == 1;
                        }
                    }
                    // The `=` that ends a word is looked at again only when
                    // nothing follows it.
                    let now = state == State::AfterWord && (!arrived || at_end);
                    if now && !at_end && !matches!(c, b'\r' | b'\n' | b' ' | b'\t') && self.mode & STRICT != 0 {
                        self.copy(word_start, at + 1)?;
                        state = State::Plain;
                    } else if now {
                        let encoded = &text[word_text..word_text + word_length];
                        let decoded = if base64 { decode_base64(encoded, false) } else { q_decode(encoded) };
                        match (decoded, converter.as_mut()) {
                            (Some(decoded), Some(converter)) => {
                                let result = append(converter, Some(&decoded), &mut self.out)
                                    .and_then(|()| append(converter, None, &mut self.out));
                                // Whether the reader goes on after this word.
                                let mut done = true;
                                if let Err(fault) = result {
                                    if !lenient {
                                        return Err(fault);
                                    }
                                    // The word stays as it is. If that cannot
                                    // be done either, the next character tries
                                    // the word again and it is left out.
                                    done = word.is_none_or(|from| self.copy(from, at).is_ok());
                                    word = None;
                                }
                                if !done {
                                } else if at_end {
                                    state = State::Any;
                                } else {
                                    state = match c {
                                        b'\r' => State::CarriageReturn,
                                        b'\n' => State::LineStart,
                                        b'=' => State::Question,
                                        b' ' | b'\t' => {
                                            spaces = Some(at);
                                            State::Blank
                                        }
                                        _ => {
                                            self.copy(at, at + 1)?;
                                            State::Plain
                                        }
                                    };
                                }
                            }
                            _ => {
                                if !lenient {
                                    return Err(Fault::Unknown(0));
                                }
                                self.copy(word_start, at + 1)?;
                                word = None;
                                state = self.after_plain();
                            }
                        }
                    }
                }
                State::Language => {
                    if c == b'?' {
                        state = State::Scheme;
                    }
                }
                State::Blank => match c {
                    b'\r' => state = State::CarriageReturn,
                    b'\n' => state = State::LineStart,
                    b'=' => {
                        if let Some(from) = spaces
                            && word.is_none()
                        {
                            self.copy(from, at)?;
                            spaces = None;
                        }
                        word = Some(at);
                        state = State::Question;
                    }
                    b' ' | b'\t' => {}
                    _ => {
                        if let Some(from) = spaces.take() {
                            self.copy(from, at)?;
                        }
                        self.copy(at, at + 1)?;
                        word = None;
                        state = self.after_plain();
                    }
                },
                State::Plain => match c {
                    b'\r' => state = State::CarriageReturn,
                    b'\n' => state = State::LineStart,
                    b' ' | b'\t' => {
                        spaces = Some(at);
                        state = State::Blank;
                    }
                    b'=' if self.mode & STRICT == 0 => {
                        word = Some(at);
                        state = State::Question;
                    }
                    _ => self.copy(at, at + 1)?,
                },
            }
            at += step as usize;
            left -= 1;
        }
        if !matches!(state, State::Any | State::LineStart | State::Blank | State::Plain) {
            if !lenient {
                return Err(Fault::Malformed);
            }
            if state == State::Question {
                append(&mut self.plain, Some(b"="), &mut self.out)?;
            }
        }
        Ok(at)
    }
}

/// One header field: its text and how much of the input it was.
fn decode(text: &[u8], encoding: &[u8], mode: i64) -> std::result::Result<(Vec<u8>, usize), Fault> {
    let mut decoder = Decoder { text, mode, plain: open(encoding, b"ASCII")?, out: Vec::new() };
    let end = decoder.run(encoding)?;
    Ok((decoder.out, end))
}

fn iconv_mime_encode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let internal = configured(interp, "internal_encoding");
    let mut options = Options {
        base64: true,
        input: internal.clone(),
        output: internal,
        line_length: 76,
        line_break: b"\r\n".to_vec(),
    };
    if let Some(Value::Array(given)) = args.non_null(2) {
        let get = |name: &str| given.get(&Key::from_bytes(name.as_bytes()));
        if let Some(Value::String(scheme)) = get("scheme") {
            match scheme.first() {
                Some(b'B' | b'b') => options.base64 = true,
                Some(b'Q' | b'q') => options.base64 = false,
                _ => {}
            }
        }
        for (name, target) in [("input-charset", &mut options.input), ("output-charset", &mut options.output)] {
            if let Some(Value::String(charset)) = get(name) {
                if charset.len() >= NAME_LIMIT {
                    name_too_long(interp, "iconv_mime_encode")?;
                    return Ok(Value::Bool(false));
                }
                if !charset.is_empty() {
                    *target = charset.to_vec();
                }
            }
        }
        if let Some(length) = get("line-length") {
            options.line_length = blitz_runtime::convert::to_int(&length);
        }
        if let Some(chars) = get("line-break-chars") {
            options.line_break = interp.to_string(&chars)?.to_vec();
        }
    }
    // A word has a buffer as long as a line.
    interp.check_allocation(usize::try_from(options.line_length).unwrap_or(0))?;
    match encode(&args.str(0), &args.str(1), &options) {
        Ok(header) => Ok(Value::str(header)),
        Err(fault) => {
            report(interp, "iconv_mime_encode", fault, &options.output, &options.input)?;
            Ok(Value::Bool(false))
        }
    }
}

fn iconv_mime_decode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(encoding) = encoding_argument(interp, args, 2)? else {
        return Ok(Value::Bool(false));
    };
    match decode(&args.str(0), &encoding, args.int(1)) {
        Ok((header, _)) => Ok(Value::str(header)),
        Err(fault) => {
            report(interp, "iconv_mime_decode", fault, &encoding, b"???")?;
            Ok(Value::Bool(false))
        }
    }
}

fn iconv_mime_decode_headers(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(encoding) = encoding_argument(interp, args, 2)? else {
        return Ok(Value::Bool(false));
    };
    let input = args.str(0);
    let mut rest = &input[..];
    let mut headers = Array::new();
    while !rest.is_empty() {
        let (header, end) = match decode(rest, &encoding, args.int(1)) {
            Ok(found) => found,
            Err(fault) => {
                report(interp, "iconv_mime_decode_headers", fault, &encoding, b"???")?;
                return Ok(Value::Bool(false));
            }
        };
        if header.is_empty() {
            break;
        }
        if let Some(colon) = header.iter().position(|&b| b == b':') {
            let value = &header[colon + 1..];
            let value = &value[value.iter().position(|&b| b != b' ' && b != b'\t').unwrap_or(value.len())..];
            add_header(&mut headers, Key::from_bytes(&header[..colon]), Value::str(value.to_vec()));
        }
        rest = &rest[end.min(rest.len())..];
    }
    interp.check_growth(input.len())?;
    Ok(Value::array(headers))
}

/// A field that comes again becomes a list.
fn add_header(headers: &mut Array, name: Key, value: Value) {
    if let Some(Slot::Value(Value::Array(list))) = headers.get_slot_mut(&name) {
        Rc::make_mut(list).push(value);
        return;
    }
    let value = match headers.get(&name) {
        None => value,
        Some(first) => Value::array(Array::from_values([first, value])),
    };
    headers.set(name, value);
}
