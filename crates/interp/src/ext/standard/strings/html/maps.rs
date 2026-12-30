//! The flags, which code points a document may contain, and the maps between
//! characters and entity names.
//!
//! Translated from php-src 8.6 ext/standard/html.c and html_tables/html_table_gen.php
//! (Copyright The PHP Group and Contributors; authors Rasmus Lerdorf, Gustavo Lopes and others),
//! Modified BSD License (BSD-3-Clause).

use super::charsets::Charset;
use super::entities;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

/// `ENT_QUOTES | ENT_SUBSTITUTE | ENT_HTML401`.
pub const DEFAULT_FLAGS: i64 = 3 | 8;

#[derive(Clone, Copy, PartialEq)]
pub enum Doctype {
    Html401,
    Xml1,
    Xhtml,
    Html5,
}

/// The `ENT_*` bits.
#[derive(Clone, Copy)]
pub struct Flags(pub i64);

impl Flags {
    pub fn single_quotes(self) -> bool {
        self.0 & 1 != 0
    }

    pub fn double_quotes(self) -> bool {
        self.0 & 2 != 0
    }

    /// `ENT_IGNORE`
    pub fn ignore_errors(self) -> bool {
        self.0 & 4 != 0
    }

    /// `ENT_SUBSTITUTE`
    pub fn substitute_errors(self) -> bool {
        self.0 & 8 != 0
    }

    /// `ENT_DISALLOWED`
    pub fn substitute_disallowed(self) -> bool {
        self.0 & 128 != 0
    }

    pub fn doctype(self) -> Doctype {
        match self.0 & 48 {
            0 => Doctype::Html401,
            16 => Doctype::Xml1,
            32 => Doctype::Xhtml,
            _ => Doctype::Html5,
        }
    }

    /// Whether this quote character is left alone.
    pub fn keeps_quote(self, code: u32) -> bool {
        (code == u32::from(b'\'') && !self.single_quotes()) || (code == u32::from(b'"') && !self.double_quotes())
    }

    /// XML has only the five special entities, and so have the character sets
    /// that are not fully supported.
    pub fn can_use_all_entities(self, charset: Charset) -> bool {
        !charset.is_partially_supported() && self.doctype() != Doctype::Xml1
    }
}

/// The five special characters. HTML 4.01 has no `&apos;`.
pub fn basic_entity(code: u32, doctype: Doctype) -> Option<&'static str> {
    match code {
        34 => Some("quot"),
        38 => Some("amp"),
        39 if doctype == Doctype::Html401 => Some("#039"),
        39 => Some("apos"),
        60 => Some("lt"),
        62 => Some("gt"),
        _ => None,
    }
}

/// What a code point is written as: alone, or together with the next one.
#[derive(Default)]
pub struct Encoding {
    pub single: Option<&'static str>,
    pub pairs: BTreeMap<u32, &'static str>,
}

type EncodeMap = BTreeMap<u32, Encoding>;

/// Where several names stand for one character the last in the list wins.
fn encode_map(list: &[(&'static str, u32, u32)]) -> EncodeMap {
    let mut map = EncodeMap::new();
    for &(name, first, second) in list {
        let entry = map.entry(first).or_default();
        if second == 0 {
            entry.single = Some(name);
        } else {
            entry.pairs.insert(second, name);
        }
    }
    map
}

static ENCODE_HTML401: LazyLock<EncodeMap> = LazyLock::new(|| encode_map(entities::HTML401));
static ENCODE_HTML5: LazyLock<EncodeMap> = LazyLock::new(|| encode_map(entities::HTML5));

/// The full map of a document type (XHTML shares HTML 4.01's).
pub fn all_entities(doctype: Doctype) -> &'static EncodeMap {
    if doctype == Doctype::Html5 { &ENCODE_HTML5 } else { &ENCODE_HTML401 }
}

type DecodeMap = HashMap<&'static [u8], (u32, u32)>;

fn decode_map(list: &[(&'static str, u32, u32)]) -> DecodeMap {
    list.iter().map(|&(name, first, second)| (name.as_bytes(), (first, second))).collect()
}

static DECODE_HTML401: LazyLock<DecodeMap> = LazyLock::new(|| decode_map(entities::HTML401));
static DECODE_HTML5: LazyLock<DecodeMap> = LazyLock::new(|| decode_map(entities::HTML5));

/// The code points an entity name stands for. `all` is false for
/// `htmlspecialchars_decode`, which knows only the special characters.
pub fn named_entity(name: &[u8], all: bool, doctype: Doctype) -> Option<(u32, u32)> {
    match doctype {
        Doctype::Html401 | Doctype::Xhtml if all => {
            // XHTML uses the HTML 4.01 names and has `apos` besides.
            let extra = (doctype == Doctype::Xhtml && name == b"apos").then_some((39, 0));
            DECODE_HTML401.get(name).copied().or(extra)
        }
        Doctype::Html5 if all => DECODE_HTML5.get(name).copied(),
        _ => {
            let code = match name {
                b"quot" => 34,
                b"amp" => 38,
                b"apos" if doctype != Doctype::Html401 => 39,
                b"lt" => 60,
                b"gt" => 62,
                _ => return None,
            };
            Some((code, 0))
        }
    }
}

/// Whether the character may appear in such a document.
pub fn is_allowed(code: u32, doctype: Doctype) -> bool {
    match doctype {
        Doctype::Html401 => matches!(code, 0x09 | 0x0A | 0x0D | 0x20..=0x7E | 0xA0..=0xD7FF | 0xE000..=0x10FFFF),
        Doctype::Html5 => match code {
            0x09 | 0x0A | 0x0C | 0x0D | 0x20..=0x7E | 0xA0..=0xD7FF => true,
            0xE000..=0x10FFFF => (code & 0xFFFF) < 0xFFFE && !(0xFDD0..=0xFDEF).contains(&code),
            _ => false,
        },
        Doctype::Xhtml | Doctype::Xml1 => {
            matches!(code, 0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
        }
    }
}

/// Whether `&#code;` may appear, which is a little looser than `is_allowed`.
pub fn is_numeric_allowed(code: u32, doctype: Doctype) -> bool {
    match doctype {
        Doctype::Html401 => code <= 0x10FFFF,
        Doctype::Html5 => match code {
            0x09 | 0x0A | 0x0C | 0x20..=0x7E => true,
            0xA0..=0x10FFFF => (code & 0xFFFF) < 0xFFFE && !(0xFDD0..=0xFDEF).contains(&code),
            _ => false,
        },
        Doctype::Xhtml | Doctype::Xml1 => is_allowed(code, doctype),
    }
}

/// Reads `#123` or `#x7B` at the start of `text` (which starts after the
/// '#') up to a ';'. Returns the code point and the number of bytes before
/// the ';'.
pub fn numeric_entity(text: &[u8]) -> Option<(u32, usize)> {
    let hexadecimal = matches!(text.first(), Some(b'x' | b'X'));
    let start = usize::from(hexadecimal);
    let base = if hexadecimal { 16 } else { 10 };
    let mut code: u32 = 0;
    let mut end = start;
    while let Some(digit) = text.get(end).and_then(|&b| char::from(b).to_digit(base)) {
        code = code.saturating_mul(base).saturating_add(digit);
        end += 1;
    }
    (end > start && text.get(end) == Some(&b';') && code <= 0x10FFFF).then_some((code, end))
}
