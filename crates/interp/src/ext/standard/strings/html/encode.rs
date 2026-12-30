//! Turning characters into entities.
//!
//! Translated from php-src 8.6 ext/standard/html.c (php_escape_html_entities_ex)
//! (Copyright The PHP Group and Contributors; authors Rasmus Lerdorf, Jaakko Hyvatti, Wez Furlong, Gustavo Lopes),
//! Modified BSD License (BSD-3-Clause).

use super::charsets::Charset;
use super::maps::{self, Doctype, Flags};

/// Finds the entity for `code`, the character just read. An entity of two
/// characters also consumes the next one.
fn entity_for(code: u32, doctype: Doctype, charset: Charset, text: &[u8], pos: &mut usize) -> Option<&'static str> {
    let entry = maps::all_entities(doctype).get(&code)?;
    if !entry.pairs.is_empty() && *pos < text.len() {
        let mut after = *pos;
        if let Some(name) = charset.next(text, &mut after).and_then(|second| entry.pairs.get(&second)) {
            *pos = after;
            return Some(name);
        }
    }
    entry.single
}

/// With `double_encode` off an existing entity is copied as it is. `rest`
/// starts after the '&'; returns the length of the entity before its ';'.
fn existing_entity(rest: &[u8], flags: Flags) -> Option<usize> {
    let doctype = flags.doctype();
    if rest.first() == Some(&b'#') {
        let (code, length) = maps::numeric_entity(&rest[1..])?;
        if flags.substitute_disallowed() && !maps::is_numeric_allowed(code, doctype) {
            return None;
        }
        return Some(length + 1);
    }
    let length = rest.iter().position(|b| !b.is_ascii_alphanumeric())?;
    if rest[length] != b';' {
        return None;
    }
    maps::named_entity(&rest[..length], true, doctype).map(|_| length)
}

pub fn escape(text: &[u8], all: bool, flags: Flags, charset: Charset, double_encode: bool) -> Vec<u8> {
    let doctype = flags.doctype();
    let replacement: &[u8] = if charset == Charset::Utf8 { "\u{FFFD}".as_bytes() } else { b"&#xFFFD;" };
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        let start = pos;
        let Some(code) = charset.next(text, &mut pos) else {
            // A malformed sequence empties the whole result unless a flag says
            // to drop or replace it.
            if flags.ignore_errors() {
                continue;
            }
            if flags.substitute_errors() {
                out.extend_from_slice(replacement);
                continue;
            }
            return Vec::new();
        };
        let original = &text[start..pos];

        if code == u32::from(b'&') {
            match (!double_encode).then(|| existing_entity(&text[pos..], flags)).flatten() {
                Some(length) => {
                    out.push(b'&');
                    out.extend_from_slice(&text[pos..pos + length + 1]);
                    pos += length + 1;
                }
                None => out.extend_from_slice(b"&amp;"),
            }
            continue;
        }
        if flags.keeps_quote(code) {
            out.extend_from_slice(original);
            continue;
        }

        // The code point of the character, where PHP can tell.
        let mut unicode = Some(code);
        let entity = if all {
            if !charset.is_unicode_compatible() {
                unicode = Some(charset.to_unicode(code)).filter(|&c| c != 0xFFFF);
            }
            unicode.and_then(|c| entity_for(c, doctype, charset, text, &mut pos))
        } else {
            // Of a set whose table is not used only ASCII is certain.
            if !charset.is_unicode_compatible() && code > 0x7D {
                unicode = None;
            }
            maps::basic_entity(code, doctype)
        };
        match entity {
            Some(name) => {
                out.push(b'&');
                out.extend_from_slice(name.as_bytes());
                out.push(b';');
            }
            None if flags.substitute_disallowed() && unicode.is_some_and(|c| !maps::is_allowed(c, doctype)) => {
                out.extend_from_slice(replacement);
            }
            None => out.extend_from_slice(original),
        }
    }
    out
}

/// The character-to-entity pairs, in PHP's order.
pub fn translation_table(all: bool, flags: Flags, charset: Charset) -> Vec<(Vec<u8>, &'static str)> {
    let doctype = flags.doctype();
    let mut table = Vec::new();
    let bytes_of = |code: u32| {
        let mut bytes = Vec::new();
        charset.write(&mut bytes, code);
        bytes
    };

    if !all {
        for code in 0..64 {
            if let Some(name) = maps::basic_entity(code, doctype)
                && !flags.keeps_quote(code)
            {
                table.push((vec![code as u8], name));
            }
        }
        return table;
    }

    let map = maps::all_entities(doctype);
    // Rows are (character in the result's set, code point).
    let rows: Vec<(u32, u32)> = if charset == Charset::Utf8 {
        map.keys().map(|&code| (code, code)).collect()
    } else {
        (0..=0xFF).map(|byte| (byte, charset.to_unicode(byte))).collect()
    };
    for (character, code) in rows {
        let Some(entry) = map.get(&code) else {
            continue;
        };
        if flags.keeps_quote(character) {
            continue;
        }
        let first = bytes_of(character);
        if let Some(name) = entry.single {
            table.push((first.clone(), name));
        }
        for (&second, &name) in &entry.pairs {
            // ISO-8859-1 cuts the second character down to a byte.
            let second = if charset.is_unicode_compatible() { Some(second) } else { charset.from_unicode(second) };
            if let Some(second) = second {
                let mut key = first.clone();
                charset.write(&mut key, second);
                table.push((key, name));
            }
        }
    }
    table
}
