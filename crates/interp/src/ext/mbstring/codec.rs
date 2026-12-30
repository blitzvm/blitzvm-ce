//! Text in each encoding to code points and back.
//!
//! A malformed sequence becomes one `BAD` in the code points; how many bytes go
//! into one is as in PHP, told for each encoding where it is read.

use super::encoding::{Encoding, Kind, Order};
use super::{byte_tables, code_page, stateful, transfer, utf7};

/// What stands for bytes that are no character.
pub const BAD: u32 = u32::MAX;

/// What is written for bad input and for characters an encoding has not
/// (`mb_substitute_character`). Each holds the character chosen last.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Substitute {
    Char(u32),
    Nothing,
    /// `U+XXXX`.
    Long(u32),
    /// `&#xXXXX;`.
    Entity(u32),
}

pub fn decode(encoding: &Encoding, bytes: &[u8]) -> Vec<u32> {
    let byte = |b: &u8| u32::from(*b);
    let ascii = |&b: &u8| if b < 0x80 { u32::from(b) } else { BAD };
    match encoding.kind {
        Kind::Base64 => base64(bytes),
        Kind::Uuencode => transfer::uudecode(bytes).iter().map(byte).collect(),
        Kind::QuotedPrintable => transfer::quoted_printable_decode(bytes).iter().map(byte).collect(),
        Kind::HtmlEntities => transfer::entities_decode(bytes),
        Kind::Latin1 | Kind::EightBit => bytes.iter().map(byte).collect(),
        Kind::Ascii | Kind::SevenBit => bytes.iter().map(ascii).collect(),
        Kind::Table(upper) => bytes
            .iter()
            .map(|&b| match b.checked_sub(0x80) {
                None => u32::from(b),
                Some(at) => match upper[usize::from(at)] {
                    0 => BAD,
                    code => code.into(),
                },
            })
            .collect(),
        Kind::CodePage(page) => code_page::decode(page, bytes),
        Kind::Stateful(scheme) => stateful::decode(scheme, bytes).0,
        Kind::Ucs2(order) => units(bytes, order, 2, |_| true),
        Kind::Ucs4(order) => units(bytes, order, 4, |_| true),
        Kind::Utf32(order) => units(bytes, order, 4, |code| char::from_u32(code).is_some()),
        Kind::Utf16(order) => utf16(bytes, order),
        Kind::Utf8 => utf8(bytes),
        Kind::Utf7 => utf7::decode(bytes, false).0,
        Kind::Utf7Imap => utf7::decode(bytes, true).0,
    }
}

/// Whether `mb_check_encoding` accepts the bytes.
pub fn is_valid(encoding: &Encoding, bytes: &[u8]) -> bool {
    // The encodings with modes are stricter than their reading.
    let (text, strict) = match encoding.kind {
        Kind::Uuencode | Kind::QuotedPrintable | Kind::HtmlEntities => return true,
        Kind::Utf8 => return std::str::from_utf8(bytes).is_ok(),
        Kind::Stateful(scheme) => stateful::decode(scheme, bytes),
        Kind::Utf7 => utf7::decode(bytes, false),
        Kind::Utf7Imap => utf7::decode(bytes, true),
        _ => (decode(encoding, bytes), true),
    };
    strict && !text.contains(&BAD)
}

/// Base64 in groups of four characters; blanks and `=` are passed over, and
/// any other character outside the alphabet is bad where it stands.
fn base64(bytes: &[u8]) -> Vec<u32> {
    let mut out = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for &byte in bytes {
        if matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'=') {
            continue;
        }
        let Some(value) = transfer::base64_value(byte) else {
            out.push(BAD);
            continue;
        };
        bits = bits << 6 | u32::from(value);
        count += 1;
        if count == 4 {
            out.extend([bits >> 16, bits >> 8, bits].map(|b| b & 0xFF));
            (bits, count) = (0, 0);
        }
    }
    match count {
        2 => out.push(bits >> 4),
        3 => out.extend([bits >> 10, bits >> 2 & 0xFF]),
        _ => {}
    }
    out
}

/// Each maximal start of a sequence that goes wrong is one bad character, as
/// the WHATWG Encoding Standard has it.
fn utf8(bytes: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.extend(chunk.valid().chars().map(u32::from));
        if !chunk.invalid().is_empty() {
            out.push(BAD);
        }
    }
    out
}

/// The number in up to four bytes.
fn number(unit: &[u8], little: bool) -> u32 {
    let add = |n: u32, &b: &u8| n << 8 | u32::from(b);
    if little {
        unit.iter().rev().fold(0, add)
    } else {
        unit.iter().fold(0, add)
    }
}

/// Without the byte order mark where the order is told by one, and whether it
/// is the little end that comes first.
fn byte_order(bytes: &[u8], order: Order, width: usize) -> (&[u8], bool) {
    if order != Order::Marked {
        return (bytes, order == Order::Little);
    }
    if let Some((first, rest)) = bytes.split_at_checked(width) {
        if number(first, false) == 0xFEFF {
            return (rest, false);
        }
        if number(first, true) == 0xFEFF {
            return (rest, true);
        }
    }
    (bytes, false)
}

/// Units of one width, each a character; a cut off one is bad.
fn units(bytes: &[u8], order: Order, width: usize, is_character: fn(u32) -> bool) -> Vec<u32> {
    let (bytes, little) = byte_order(bytes, order, width);
    bytes
        .chunks(width)
        .map(|unit| {
            let code = number(unit, little);
            if unit.len() == width && is_character(code) {
                code
            } else {
                BAD
            }
        })
        .collect()
}

/// A surrogate without its other half is bad, and so is an odd last byte.
fn utf16(bytes: &[u8], order: Order) -> Vec<u32> {
    let (bytes, little) = byte_order(bytes, order, 2);
    let units = bytes.chunks_exact(2).map(|unit| number(unit, little) as u16);
    let mut out: Vec<u32> = char::decode_utf16(units).map(|c| c.map_or(BAD, u32::from)).collect();
    if bytes.len() % 2 != 0 {
        out.push(BAD);
    }
    out
}

/// Writes one character after another; some encodings keep a mode between them.
struct Writer {
    kind: Kind,
    out: Vec<u8>,
    state: State,
}

enum State {
    None,
    Stateful(stateful::Writer),
    Utf7(utf7::Writer),
}

impl Writer {
    fn new(encoding: &Encoding) -> Writer {
        let state = match encoding.kind {
            Kind::Stateful(scheme) => State::Stateful(stateful::Writer::new(scheme)),
            Kind::Utf7 => State::Utf7(utf7::Writer::new(false)),
            Kind::Utf7Imap => State::Utf7(utf7::Writer::new(true)),
            _ => State::None,
        };
        Writer { kind: encoding.kind, out: Vec::new(), state }
    }

    /// Writes the character; `false` if the encoding has not got it.
    fn put(&mut self, code: u32) -> bool {
        let out = &mut self.out;
        match &mut self.state {
            State::Stateful(writer) => return writer.put(code, out),
            State::Utf7(writer) => return writer.put(code, out),
            State::None => {}
        }
        // The low byte of anything goes into a transfer encoding.
        let fits = match self.kind {
            Kind::Base64 | Kind::Uuencode | Kind::QuotedPrintable => true,
            Kind::Latin1 | Kind::EightBit => code < 0x100,
            Kind::Ascii | Kind::SevenBit => code < 0x80,
            Kind::Table(upper) => match table_byte(upper, code) {
                Some(byte) => {
                    out.push(byte);
                    return true;
                }
                None => false,
            },
            Kind::CodePage(page) => return code_page::encode(page, code, out),
            Kind::HtmlEntities => {
                transfer::entity_encode(code, out);
                return true;
            }
            Kind::Ucs2(order) => return push_unit(out, code, 2, order, code <= 0xFFFF),
            Kind::Ucs4(order) => return push_unit(out, code, 4, order, code != BAD),
            Kind::Utf32(order) => return push_unit(out, code, 4, order, code <= 0x10FFFF),
            Kind::Utf16(order) => {
                if let Some(above) = code.checked_sub(0x10000) {
                    let fits = code <= 0x10FFFF;
                    return push_unit(out, 0xD800 | above >> 10, 2, order, fits)
                        && push_unit(out, 0xDC00 | above & 0x3FF, 2, order, fits);
                }
                return push_unit(out, code, 2, order, true);
            }
            Kind::Utf8 => {
                let Some(c) = char::from_u32(code) else { return false };
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                return true;
            }
            Kind::Stateful(_) | Kind::Utf7 | Kind::Utf7Imap => false,
        };
        if fits {
            out.push(code as u8);
        }
        fits
    }

    /// Closes what is open and, for a transfer encoding, encodes the bytes.
    fn finish(mut self) -> Vec<u8> {
        match &mut self.state {
            State::Stateful(writer) => writer.finish(&mut self.out),
            State::Utf7(writer) => writer.finish(&mut self.out),
            State::None => {}
        }
        match self.kind {
            Kind::Base64 => transfer::base64_lines(&self.out),
            Kind::Uuencode => transfer::uuencode(&self.out),
            Kind::QuotedPrintable => transfer::quoted_printable_encode(&self.out),
            _ => self.out,
        }
    }
}

fn push_unit(out: &mut Vec<u8>, value: u32, width: usize, order: Order, fits: bool) -> bool {
    if fits {
        match order {
            Order::Little => out.extend_from_slice(&value.to_le_bytes()[..width]),
            _ => out.extend_from_slice(&value.to_be_bytes()[4 - width..]),
        }
    }
    fits
}

/// The byte of a character in a single-byte set.
fn table_byte(upper: &'static [u16; 128], code: u32) -> Option<u8> {
    // ArmSCII-8 has a few ASCII characters twice, and writes the upper one.
    let upper_first = matches!(code, 0x28 | 0x29 | 0x2C..=0x2E) && *upper == byte_tables::ARMSCII_8;
    if code < 0x80 && !upper_first {
        return Some(code as u8);
    }
    let at = upper.iter().position(|&c| c != 0 && u32::from(c) == code)?;
    Some(0x80 + at as u8)
}

/// Encodes the text. `illegal` counts what was bad or could not be written, a
/// substitute that cannot be written either included.
pub fn encode(encoding: &Encoding, text: &[u32], substitute: Substitute, illegal: &mut usize) -> Vec<u8> {
    let mut writer = Writer::new(encoding);
    for &code in text {
        if writer.put(code) {
            continue;
        }
        *illegal += 1;
        let spelled = match substitute {
            Substitute::Nothing => continue,
            Substitute::Char(c) => {
                if !writer.put(c) {
                    *illegal += 1;
                    writer.put(u32::from('?'));
                }
                continue;
            }
            // Bad input has no number to spell out.
            Substitute::Long(c) | Substitute::Entity(c) if code == BAD => {
                if !writer.put(c) {
                    *illegal += 1;
                }
                continue;
            }
            Substitute::Long(_) => format!("U+{code:X}"),
            Substitute::Entity(_) => format!("&#x{code:X};"),
        };
        for c in spelled.bytes() {
            writer.put(c.into());
        }
    }
    writer.finish()
}
