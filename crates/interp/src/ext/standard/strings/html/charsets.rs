//! The character sets the HTML functions understand.
//!
//! Translated from php-src 8.6 ext/standard/html.c
//! (Copyright The PHP Group and Contributors; authors Rasmus Lerdorf, Jaakko Hyvatti, Wez Furlong, Gustavo Lopes),
//! Modified BSD License (BSD-3-Clause).

use super::charset_tables as tables;

#[derive(Clone, Copy, PartialEq)]
pub enum Charset {
    Utf8,
    Iso88591,
    Cp1252,
    Iso885915,
    Cp1251,
    Iso88595,
    Cp866,
    MacRoman,
    Koi8R,
    Big5,
    Gb2312,
    Big5Hkscs,
    ShiftJis,
    EucJp,
}

/// The names PHP knows, matched without regard to case.
const NAMES: &[(&str, Charset)] = &[
    ("ISO-8859-1", Charset::Iso88591),
    ("ISO8859-1", Charset::Iso88591),
    ("ISO-8859-15", Charset::Iso885915),
    ("ISO8859-15", Charset::Iso885915),
    ("utf-8", Charset::Utf8),
    ("cp1252", Charset::Cp1252),
    ("Windows-1252", Charset::Cp1252),
    ("1252", Charset::Cp1252),
    ("BIG5", Charset::Big5),
    ("950", Charset::Big5),
    ("GB2312", Charset::Gb2312),
    ("936", Charset::Gb2312),
    ("BIG5-HKSCS", Charset::Big5Hkscs),
    ("Shift_JIS", Charset::ShiftJis),
    ("SJIS", Charset::ShiftJis),
    ("932", Charset::ShiftJis),
    ("SJIS-win", Charset::ShiftJis),
    ("CP932", Charset::ShiftJis),
    ("EUCJP", Charset::EucJp),
    ("EUC-JP", Charset::EucJp),
    ("eucJP-win", Charset::EucJp),
    ("KOI8-R", Charset::Koi8R),
    ("koi8-ru", Charset::Koi8R),
    ("koi8r", Charset::Koi8R),
    ("cp1251", Charset::Cp1251),
    ("Windows-1251", Charset::Cp1251),
    ("win-1251", Charset::Cp1251),
    ("iso8859-5", Charset::Iso88595),
    ("iso-8859-5", Charset::Iso88595),
    ("cp866", Charset::Cp866),
    ("866", Charset::Cp866),
    ("ibm866", Charset::Cp866),
    ("MacRoman", Charset::MacRoman),
];

impl Charset {
    pub fn from_name(name: &[u8]) -> Option<Charset> {
        NAMES.iter().find(|(known, _)| known.as_bytes().eq_ignore_ascii_case(name)).map(|(_, charset)| *charset)
    }

    /// Code points and bytes of these are the same as Unicode's.
    pub fn is_unicode_compatible(self) -> bool {
        matches!(self, Charset::Utf8 | Charset::Iso88591)
    }

    /// The multi-byte sets other than UTF-8: only the basic entities work.
    pub fn is_partially_supported(self) -> bool {
        matches!(self, Charset::Big5 | Charset::Gb2312 | Charset::Big5Hkscs | Charset::ShiftJis | Charset::EucJp)
    }

    fn upper_half(self) -> Option<&'static [u16; 128]> {
        match self {
            Charset::Iso88595 => Some(&tables::ISO_8859_5),
            Charset::Iso885915 => Some(&tables::ISO_8859_15),
            Charset::Cp1252 => Some(&tables::CP1252),
            Charset::Cp1251 => Some(&tables::CP1251),
            Charset::Koi8R => Some(&tables::KOI8_R),
            Charset::Cp866 => Some(&tables::CP866),
            Charset::MacRoman => Some(&tables::MAC_ROMAN),
            _ => None,
        }
    }

    /// The code point of a byte of a single-byte set; 0xFFFF for none.
    pub fn to_unicode(self, byte: u32) -> u32 {
        // Apple's mapping of MacRoman leaves the control characters out.
        if self == Charset::MacRoman && (byte < 0x20 || byte == 0x7F) {
            return 0xFFFF;
        }
        match self.upper_half() {
            Some(table) if (0x80..=0xFF).contains(&byte) => u32::from(table[byte as usize - 0x80]),
            _ => byte,
        }
    }

    /// The value in this set of a Unicode code point.
    pub fn from_unicode(self, code: u32) -> Option<u32> {
        match self {
            Charset::Utf8 => Some(code),
            Charset::Iso88591 => (code <= 0xFF).then_some(code),
            // For the Japanese sets 0x5C is the yen sign, not a backslash.
            Charset::ShiftJis | Charset::EucJp => ((0x20..=0x7D).contains(&code) && code != 0x5C).then_some(code),
            Charset::Big5 | Charset::Big5Hkscs | Charset::Gb2312 => (0x20..=0x7D).contains(&code).then_some(code),
            Charset::MacRoman if code == 0x7F => None,
            _ if code <= 0x7F => Some(code),
            _ if code >= 0xFFFF => None,
            _ => {
                let table = self.upper_half()?;
                table.iter().position(|&c| u32::from(c) == code).map(|i| i as u32 + 0x80)
            }
        }
    }

    /// Appends one character. Anything but UTF-8 writes a single byte.
    pub fn write(self, out: &mut Vec<u8>, code: u32) {
        match self {
            Charset::Utf8 => {
                if let Some(c) = char::from_u32(code) {
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                } else {
                    // Surrogates, which a numeric entity of HTML 4.01 cannot
                    // name but HTML 5's rules would.
                    out.extend([0xE0 | (code >> 12) as u8, 0x80 | ((code >> 6) & 0x3F) as u8, 0x80 | (code & 0x3F) as u8]);
                }
            }
            _ => out.push(code as u8),
        }
    }

    /// Reads the character at `*pos` and moves past it. For a malformed
    /// sequence the error is returned with `*pos` moved past the bad bytes.
    pub fn next(self, s: &[u8], pos: &mut usize) -> Option<u32> {
        let rest = &s[*pos..];
        let (length, value) = match self {
            Charset::Utf8 => next_utf8(rest),
            Charset::Big5 => two_byte(rest, |c| (0x81..=0xFE).contains(&c), |n| match n {
                0x40..=0x7E | 0xA1..=0xFE => Ok(()),
                _ => Err(1),
            }),
            Charset::Big5Hkscs => two_byte(rest, |c| (0x81..=0xFE).contains(&c), |n| match n {
                0x40..=0x7E | 0xA1..=0xFE => Ok(()),
                0x80 | 0xFF => Err(2),
                _ => Err(1),
            }),
            Charset::Gb2312 => match rest[0] {
                0x8E | 0x8F | 0xA0 | 0xFF => (1, None),
                _ => two_byte(rest, |c| (0xA1..=0xFE).contains(&c), |n| match n {
                    0xA1..=0xFE => Ok(()),
                    0x8E | 0x8F | 0xA0 | 0xFF => Err(2),
                    _ => Err(1),
                }),
            },
            Charset::ShiftJis => match rest[0] {
                0x80 | 0xA0 | 0xFD..=0xFF => (1, None),
                _ => two_byte(rest, |c| matches!(c, 0x81..=0x9F | 0xE0..=0xFC), |n| match n {
                    0x40..=0x7E | 0x80..=0xFC => Ok(()),
                    0xFD..=0xFF => Err(2),
                    _ => Err(1),
                }),
            },
            Charset::EucJp => next_euc_jp(rest),
            _ => (1, Some(u32::from(rest[0]))),
        };
        *pos += length;
        value
    }
}

/// A lead byte followed by one trail byte, or a single byte. `check` gives the
/// number of bytes to skip when the trail byte is wrong.
fn two_byte(rest: &[u8], is_lead: fn(u8) -> bool, check: fn(u8) -> Result<(), usize>) -> (usize, Option<u32>) {
    let first = rest[0];
    if !is_lead(first) {
        return (1, Some(u32::from(first)));
    }
    let Some(&second) = rest.get(1) else {
        return (1, None);
    };
    match check(second) {
        Ok(()) => (2, Some(u32::from(first) << 8 | u32::from(second))),
        Err(skip) => (skip, None),
    }
}

fn next_euc_jp(rest: &[u8]) -> (usize, Option<u32>) {
    let c = rest[0];
    let at = |i: usize| rest.get(i).copied().unwrap_or(0);
    match c {
        0xA1..=0xFE | 0x8E => {
            let Some(&n) = rest.get(1) else {
                return (1, None);
            };
            let top = if c == 0x8E { 0xDF } else { 0xFE };
            if (0xA1..=top).contains(&n) {
                (2, Some(u32::from(c) << 8 | u32::from(n)))
            } else {
                (if n != 0xA0 && n != 0xFF { 1 } else { 2 }, None)
            }
        }
        0x8F => {
            let good = |i: usize| (0xA1..=0xFE).contains(&at(i));
            if rest.len() >= 3 && good(1) && good(2) {
                (3, Some(u32::from(c) << 16 | u32::from(at(1)) << 8 | u32::from(at(2))))
            } else if rest.len() < 2 || (at(1) != 0xA0 && at(1) != 0xFF) {
                (1, None)
            } else if rest.len() < 3 || (at(2) != 0xA0 && at(2) != 0xFF) {
                (2, None)
            } else {
                (3, None)
            }
        }
        0xA0 | 0xFF => (1, None),
        _ => (1, Some(u32::from(c))),
    }
}

/// UTF-8 with PHP's rule for how far to skip over a bad sequence: a byte that
/// could start a valid character is never skipped.
fn next_utf8(rest: &[u8]) -> (usize, Option<u32>) {
    let c = rest[0];
    let needed = match c {
        0x00..=0x7F => return (1, Some(u32::from(c))),
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (1, None),
    };
    let is_trail = |b: u8| (0x80..=0xBF).contains(&b);
    let is_lead = |b: u8| b < 0x80 || (0xC2..=0xF4).contains(&b);
    if rest.len() < needed || !rest[1..needed].iter().all(|&b| is_trail(b)) {
        for i in 1..needed {
            if rest.len() <= i || is_lead(rest[i]) {
                return (i, None);
            }
        }
        return (needed, None);
    }
    let mut value = u32::from(c) & (0x7F >> needed);
    for &b in &rest[1..needed] {
        value = value << 6 | u32::from(b & 0x3F);
    }
    let smallest = [0, 0, 0x80, 0x800, 0x10000][needed];
    if value < smallest || value > 0x10FFFF || (0xD800..=0xDFFF).contains(&value) {
        return (needed, None);
    }
    (needed, Some(value))
}
