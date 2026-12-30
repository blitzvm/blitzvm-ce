//! The byte conversions of the `convert.*` and `dechunk` filters, which may
//! hold back input until more arrives. Follows php-src
//! `ext/standard/filters.c` (BSD-3-Clause, The PHP Group and Contributors;
//! see THIRD_PARTY_NOTICES.md).

use super::filter::Seekable;
use blitz_runtime::{convert, Key, Value};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

enum Way {
    Base64Encode,
    Base64Decode,
    QuotedEncode,
    QuotedDecode,
    Dechunk,
}

pub struct Convert {
    way: Way,
    /// Input that does not yet make a whole unit.
    held: Vec<u8>,
    /// `base64-decode`: the bits of a byte not yet whole, how far into a
    /// group of four they are, and whether a `=` has been read.
    bits: u32,
    quantum: u8,
    padded: bool,
    /// The longest output line, 0 for one line only.
    line_length: usize,
    line_break: Vec<u8>,
    /// `line-break-chars` was given.
    breaks: bool,
    /// What the current output line has.
    column: usize,
    /// For `quoted-printable-encode`: line breaks are not text.
    binary: bool,
    /// `dechunk`: what is left of the current chunk, and whether the last
    /// chunk has been read.
    left: usize,
    done: bool,
    /// What a seek does to what a writing filter holds (`write_seek_mode`).
    pub write_seekable: Seekable,
}

impl Convert {
    fn new(way: Way) -> Convert {
        Convert {
            way,
            held: Vec::new(),
            bits: 0,
            quantum: 0,
            padded: false,
            line_length: 0,
            line_break: b"\r\n".to_vec(),
            breaks: false,
            column: 0,
            binary: false,
            left: 0,
            done: false,
            write_seekable: Seekable::Always,
        }
    }

    /// Starts over with the same options (`strfilter_convert_seek`).
    pub fn reset(&mut self) {
        self.held.clear();
        self.bits = 0;
        self.quantum = 0;
        self.padded = false;
        self.column = 0;
        self.left = 0;
        self.done = false;
    }

    pub fn dechunk() -> Convert {
        Convert::new(Way::Dechunk)
    }

    /// The conversion called `convert.<name>`.
    pub fn named(name: &[u8], params: &Value) -> Option<Convert> {
        let way = match name {
            b"base64-encode" => Way::Base64Encode,
            b"base64-decode" => Way::Base64Decode,
            b"quoted-printable-encode" => Way::QuotedEncode,
            b"quoted-printable-decode" => Way::QuotedDecode,
            _ => return None,
        };
        let mut made = Convert::new(way);
        if let Value::Array(options) = params {
            let option = |name: &str| options.get(&Key::from(name));
            if let Some(length) = option("line-length") {
                made.line_length = usize::try_from(convert::to_int(&length)).unwrap_or(0);
            }
            if let Some(Value::String(chars)) = option("line-break-chars") {
                made.line_break = chars.to_vec();
                made.breaks = true;
            }
            made.binary = option("binary").is_some_and(|v| convert::to_bool(&v));
        }
        Some(made)
    }

    /// Appends `unit` to an encoded line, breaking the line before it if the
    /// unit does not fit.
    fn put(&mut self, out: &mut Vec<u8>, unit: &[u8], soft: &[u8]) {
        if self.line_length > 0 && self.column + unit.len() + soft.len() > self.line_length {
            out.extend_from_slice(soft);
            out.extend_from_slice(&self.line_break);
            self.column = 0;
        }
        out.extend_from_slice(unit);
        self.column += unit.len();
    }

    pub fn convert(&mut self, input: &[u8], closing: bool) -> Result<Vec<u8>, String> {
        let mut data = std::mem::take(&mut self.held);
        data.extend_from_slice(input);
        let mut out = Vec::new();
        match self.way {
            Way::Base64Encode => {
                let whole = if closing { data.len() } else { data.len() / 3 * 3 };
                for group in data[..whole].chunks(3) {
                    let bits = (0..3).fold(0u32, |bits, i| bits << 8 | u32::from(*group.get(i).unwrap_or(&0)));
                    for i in 0..4 {
                        let sign = if i <= group.len() { ALPHABET[(bits >> (18 - 6 * i) & 63) as usize] } else { b'=' };
                        self.put(&mut out, &[sign], b"");
                    }
                }
                self.held = data.split_off(whole);
            }
            // What is not of the alphabet is passed over until a `=`, after
            // which no more of it may come (`php_conv_base64_decode_convert`).
            Way::Base64Decode => {
                let invalid = || "Stream filter (convert.base64-decode): invalid byte sequence".to_string();
                for byte in data {
                    let value = ALPHABET.iter().position(|&a| a == byte);
                    self.padded |= byte == b'=';
                    let Some(value) = value else {
                        if self.padded && self.quantum < 2 {
                            return Err(invalid());
                        }
                        continue;
                    };
                    if self.padded {
                        return Err(invalid());
                    }
                    self.bits = self.bits << 6 | value as u32;
                    // Each sign after the first of a group completes a byte.
                    if self.quantum > 0 {
                        out.push((self.bits >> (6 - 2 * self.quantum)) as u8);
                    }
                    self.quantum = (self.quantum + 1) % 4;
                }
                if closing && self.quantum != 0 && !self.padded {
                    return Err("Stream filter (convert.base64-decode): unexpected end of stream".to_string());
                }
            }
            Way::QuotedEncode => {
                // Line breaks are known only if lines were asked for.
                let breaks = if self.breaks || self.line_length > 0 { self.line_break.clone() } else { Vec::new() };
                let mut at = 0;
                while at < data.len() {
                    let byte = data[at];
                    let rest = &data[at..];
                    if !self.binary && !breaks.is_empty() && rest.starts_with(&breaks) {
                        out.extend_from_slice(&breaks);
                        self.column = 0;
                        at += breaks.len();
                        continue;
                    }
                    let blank = matches!(byte, b' ' | b'\t') && !self.binary;
                    // Blanks at the end of a line are encoded.
                    let trailing = blank && !breaks.is_empty() && {
                        let after = rest.iter().position(|&b| b != b' ' && b != b'\t').map(|i| &rest[i..]);
                        after.is_none_or(|after| after.starts_with(&breaks))
                    };
                    let plain = matches!(byte, 33..=60 | 62..=126) || (blank && !trailing);
                    if plain {
                        self.put(&mut out, &[byte], b"=");
                    } else {
                        self.put(&mut out, format!("={byte:02X}").as_bytes(), b"=");
                    }
                    at += 1;
                }
            }
            Way::QuotedDecode => {
                let mut at = 0;
                while at < data.len() {
                    if data[at] != b'=' {
                        out.push(data[at]);
                        at += 1;
                        continue;
                    }
                    let rest = &data[at + 1..];
                    if rest.starts_with(b"\r\n") {
                        at += 3;
                    } else if rest.first() == Some(&b'\n') {
                        at += 2;
                    } else if rest.len() < 2 && !closing {
                        break;
                    } else if rest.first() == Some(&b'\r') {
                        // A lone carriage return ends the line too.
                        at += 2;
                    } else {
                        let hex = rest.get(..2).and_then(|h| std::str::from_utf8(h).ok());
                        let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) else {
                            // The decoder stays behind the "=", as PHP's does.
                            self.held = vec![b'='];
                            return Err(
                                "Stream filter (convert.quoted-printable-decode): invalid byte sequence".to_string()
                            );
                        };
                        out.push(byte);
                        at += 3;
                    }
                }
                self.held = data.split_off(at.min(data.len()));
            }
            Way::Dechunk => self.dechunk_into(data, &mut out),
        }
        Ok(out)
    }

    /// The content of HTTP's chunked coding. What does not look chunked passes
    /// as it is.
    fn dechunk_into(&mut self, data: Vec<u8>, out: &mut Vec<u8>) {
        let mut rest = data.as_slice();
        while !rest.is_empty() && !self.done {
            if self.left > 0 {
                let count = self.left.min(rest.len());
                out.extend_from_slice(&rest[..count]);
                self.left -= count;
                rest = &rest[count..];
                continue;
            }
            // The line break after a chunk.
            if let Some(after) = rest.strip_prefix(b"\r\n").or_else(|| rest.strip_prefix(b"\n")) {
                rest = after;
                continue;
            }
            let Some(end) = rest.iter().position(|&b| b == b'\n') else {
                self.held = rest.to_vec();
                return;
            };
            let digits: Vec<u8> = rest[..end].iter().copied().take_while(u8::is_ascii_hexdigit).collect();
            let size = std::str::from_utf8(&digits).ok().and_then(|d| usize::from_str_radix(d, 16).ok());
            match size {
                Some(0) => self.done = true,
                Some(size) => self.left = size,
                None => {
                    out.extend_from_slice(rest);
                    return;
                }
            }
            rest = &rest[end + 1..];
        }
    }
}
