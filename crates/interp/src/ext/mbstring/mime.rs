//! `mb_encode_mimeheader` and `mb_decode_mimeheader` (RFC 2047), translated
//! from `ext/mbstring/mbstring.c` of php-src (Copyright The PHP Group and
//! Contributors), Modified BSD License (BSD-3-Clause).

use super::codec::{decode, encode, Substitute, BAD};
use super::encoding::{self, Encoding, Kind};
use super::settings::internal_encoding;
use super::{argument_error, lookup, transfer};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("mb_encode_mimeheader", mb_encode_mimeheader);
    table.add("mb_decode_mimeheader", mb_decode_mimeheader);
}

fn to_bytes(encoding: &Encoding, text: &[u32]) -> Vec<u8> {
    encode(encoding, text, Substitute::Char(u32::from('?')), &mut 0)
}

/// Written as itself inside a `Q` word.
fn is_q_literal(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || b"!*+-/".contains(&byte)
}

fn encoded_size(bytes: &[u8], base64: bool) -> usize {
    if base64 {
        bytes.len().div_ceil(3) * 4
    } else {
        bytes.iter().map(|&b| if is_q_literal(b) { 1 } else { 3 }).sum()
    }
}

fn transfer_encode(bytes: &[u8], base64: bool, out: &mut Vec<u8>) {
    if base64 {
        for group in bytes.chunks(3) {
            out.extend_from_slice(&transfer::base64_group(group));
        }
    } else {
        for &b in bytes {
            if is_q_literal(b) {
                out.push(b);
            } else {
                out.extend_from_slice(format!("={b:02X}").as_bytes());
            }
        }
    }
}

struct Header<'a> {
    charset: &'static Encoding,
    base64: bool,
    linefeed: &'a [u8],
    out: Vec<u8>,
    line_start: usize,
    indent: usize,
}

impl Header<'_> {
    fn column(&self) -> usize {
        self.out.len() - self.line_start + self.indent
    }

    fn new_line(&mut self) {
        self.out.extend_from_slice(self.linefeed);
        self.out.push(b' ');
        self.indent = 0;
        self.line_start = self.out.len();
    }

    /// A new line if the current one is over the limit, else a space after
    /// what is already there.
    fn separate(&mut self, over: bool) {
        if over {
            self.new_line();
        } else if !self.out.is_empty() {
            self.out.push(b' ');
        }
    }

    /// Plain ASCII words up to the first that needs encoding; returns where
    /// that one starts.
    fn plain_words(&mut self, text: &[u32]) -> Option<usize> {
        let space = u32::from(' ');
        let mut word = 0;
        let mut p = 0;
        while p < text.len() && text[p] == space && p <= 74 {
            p += 1;
        }
        while p < text.len() {
            let c = text[p];
            p += 1;
            let special = !(0x20..=0x7E).contains(&c) || matches!(u8::try_from(c), Ok(b'?' | b'=' | b'_'));
            if special || (c == space && p - word > 74) {
                let over = self.column() + self.charset.mime.len() > 55;
                self.separate(over);
                return Some(word);
            }
            if c == space {
                self.separate(self.column() + (p - word) > 75);
                self.out.extend(text[word..p - 1].iter().map(|&c| c as u8));
                word = p;
                while p < text.len() && text[p] == space {
                    p += 1;
                }
            }
        }
        if word < text.len() && !self.out.is_empty() {
            self.separate(self.column() + (p - word) > 74);
        }
        self.out.extend(text[word..].iter().map(|&c| c as u8));
        None
    }

    /// Encoded words, one a line, each as long as fits.
    fn encoded_words(&mut self, text: &[u32]) {
        let mut rest = text;
        loop {
            self.out.extend_from_slice(b"=?");
            self.out.extend_from_slice(self.charset.mime.as_bytes());
            self.out.extend_from_slice(if self.base64 { b"?B?" } else { b"?Q?" });
            let room = 73usize.saturating_sub(self.column());
            let mut count = 1;
            while count < rest.len()
                && encoded_size(&to_bytes(self.charset, &rest[..count + 1]), self.base64) <= room
            {
                count += 1;
            }
            transfer_encode(&to_bytes(self.charset, &rest[..count]), self.base64, &mut self.out);
            self.out.extend_from_slice(b"?=");
            self.indent = 0;
            rest = &rest[count..];
            if rest.is_empty() {
                return;
            }
            self.new_line();
        }
    }
}

fn mb_encode_mimeheader(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut charset = &encoding::UTF_8;
    if args.non_null(1).is_some() {
        let name = args.str(1);
        let found = lookup(interp, &name)?.ok_or_else(|| super::invalid_encoding(interp, args, 1, &name))?;
        if found.mime.is_empty() || found.kind == Kind::QuotedPrintable {
            let mut text = b"\"".to_vec();
            text.extend_from_slice(&name);
            text.extend_from_slice(b"\" cannot be used for MIME header encoding");
            return Err(argument_error(interp, args, 1, text));
        }
        charset = found;
    }
    let base64 = args.non_null(2).is_none() || !matches!(args.str(2).first(), Some(b'Q' | b'q'));
    let linefeed = match args.non_null(3) {
        Some(_) => args.str(3),
        None => std::rc::Rc::new(b"\r\n".to_vec()),
    };
    let linefeed = &linefeed[..linefeed.len().min(8)];
    let linefeed = &linefeed[..linefeed.iter().position(|&b| b == 0).unwrap_or(linefeed.len())];
    let indent = usize::try_from(args.int(4)).ok().filter(|&i| i < 74).unwrap_or(0);

    let input = args.str(0);
    let from = internal_encoding(interp);
    Ok(Value::str(header_value(&input, from, charset, base64, linefeed, indent)))
}

/// `input` as a header value in `charset`, encoded words and line breaks as
/// they are needed.
pub(super) fn header_value(
    input: &[u8],
    from: &Encoding,
    charset: &'static Encoding,
    base64: bool,
    linefeed: &[u8],
    indent: usize,
) -> Vec<u8> {
    let text = decode(from, input);
    let needs_nothing = text
        .iter()
        .skip_while(|&&c| c == u32::from(' '))
        .all(|&c| (0x21..=0x7E).contains(&c) && !matches!(u8::try_from(c), Ok(b'=' | b'?' | b'_')));
    if needs_nothing {
        return input.to_vec();
    }
    let mut header = Header { charset, base64, linefeed, out: Vec::new(), line_start: 0, indent };
    if let Some(start) = header.plain_words(&text) {
        header.encoded_words(&text[start..]);
    }
    header.out
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | b'\t' | b' ')
}

/// The bytes of a `Q` or `B` encoded word.
fn decode_transfer(text: &[u8], base64: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if base64 {
        let (mut bits, mut count) = (0u32, 0);
        for &c in text.iter().filter(|&&c| !is_blank(c) && c != b'=') {
            if !c.is_ascii_alphanumeric() && c != b'+' && c != b'/' {
                out.push(b'?');
                continue;
            }
            bits = bits << 6 | u32::from(transfer::base64_value(c).unwrap_or(0));
            count += 6;
            if count == 24 {
                out.extend_from_slice(&bits.to_be_bytes()[1..]);
                (bits, count) = (0, 0);
            }
        }
        if count == 18 {
            out.extend_from_slice(&[(bits >> 10) as u8, (bits >> 2) as u8]);
        } else if count == 12 {
            out.push((bits >> 4) as u8);
        }
        return out;
    }
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        i += 1;
        if c == b'_' {
            out.push(b' ');
        } else if c == b'=' && text.len() - i >= 2 {
            let (first, second) = (text[i], text[i + 1]);
            let hex = |b: u8| char::from(b).to_digit(16);
            i += 2;
            if let (Some(high), Some(low)) = (hex(first), hex(second)) {
                out.push((high << 4 | low) as u8);
            } else if first == b'\r' {
                if second != b'\n' {
                    i -= 1;
                }
            } else if first == b'\n' {
                i -= 1;
            } else {
                out.push(c);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// An encoded word at the start of `text`: its characters and its length.
fn encoded_word(text: &[u8]) -> Option<(Vec<u32>, usize)> {
    if text.len() < 6 || !text.starts_with(b"=?") {
        return None;
    }
    let charset_end = 2 + text[2..].iter().position(|&b| b == b'?')?;
    let kind = *text.get(charset_end + 1)?;
    if text.get(charset_end + 2) != Some(&b'?') {
        return None;
    }
    let charset = encoding::find(&text[2..charset_end])?;
    let start = charset_end + 3;
    let (end, after) = match text[start..].windows(2).position(|w| w == b"?=") {
        Some(at) => (start + at, start + at + 2),
        None if text.len() > start && text.ends_with(b"?") => (text.len() - 1, text.len()),
        None => (text.len(), text.len()),
    };
    let base64 = match kind {
        b'B' | b'b' => true,
        b'Q' | b'q' => false,
        _ => return None,
    };
    Some((decode(charset, &decode_transfer(&text[start..end], base64)), after))
}

fn mb_decode_mimeheader(interp: &Interp, args: &mut Args) -> Result<Value> {
    let input = args.str(0);
    let space = u32::from(' ');
    let mut out = Vec::new();
    let mut space_pending = false;
    let mut p = 0;
    let skip_blanks = |p: &mut usize| {
        while input.get(*p).is_some_and(|&b| is_blank(b)) {
            *p += 1;
        }
    };
    while p < input.len() {
        if let Some((text, length)) = encoded_word(&input[p..]) {
            out.extend(text);
            p += length;
            // Blanks between two encoded words are dropped.
            space_pending = input.get(p).is_some_and(|&b| is_blank(b));
            skip_blanks(&mut p);
            continue;
        }
        if space_pending {
            out.push(space);
            space_pending = false;
        }
        let c = input[p];
        if c != b'\n' && c != b'\r' {
            let end = input[p + 1..].iter().position(|&b| matches!(b, b'=' | b'\n' | b'\r'));
            let end = end.map_or(input.len(), |at| p + 1 + at);
            out.extend(input[p..end].iter().map(|&b| if b < 0x80 { u32::from(b) } else { BAD }));
            p = end;
        }
        if input.get(p).is_some_and(|&b| b == b'\n' || b == b'\r') {
            skip_blanks(&mut p);
            if p < input.len() {
                out.push(space);
            }
        }
    }
    Ok(Value::str(to_bytes(internal_encoding(interp), &out)))
}
