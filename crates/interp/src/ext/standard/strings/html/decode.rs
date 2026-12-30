//! Turning entities back into characters.
//!
//! Translated from php-src 8.6 ext/standard/html.c (traverse_for_entities)
//! (Copyright The PHP Group and Contributors; authors Rasmus Lerdorf, Jaakko Hyvatti, Wez Furlong, Gustavo Lopes),
//! Modified BSD License (BSD-3-Clause).

use super::charsets::Charset;
use super::maps::{self, Doctype, Flags};

/// The longest entity name, without '&' and ';'.
const LONGEST_NAME: usize = 31;

/// The entity at the start of `text`, which begins with '&': what it stands
/// for and its length including both ends. `None` if it is to stay as it is.
fn entity_at(text: &[u8], all: bool, flags: Flags, charset: Charset) -> Option<(u32, u32, usize)> {
    // PHP does not look at the last three bytes.
    if text.len() < 4 {
        return None;
    }
    let doctype = flags.doctype();
    let (code, second, length) = if text[1] == b'#' {
        let (code, length) = maps::numeric_entity(&text[2..])?;
        // htmlspecialchars_decode takes only the numbers of the special
        // characters.
        if !all && maps::basic_entity(code, Doctype::Xml1).is_none() {
            return None;
        }
        if !maps::is_allowed(code, doctype) || (doctype == Doctype::Html5 && code == 0x0D) {
            return None;
        }
        (code, 0, length + 3)
    } else {
        let name = &text[1..];
        let length = name.iter().take(LONGEST_NAME + 1).position(|&b| b == b';')?;
        let (code, second) = maps::named_entity(&name[..length], all, doctype)?;
        (code, second, length + 2)
    };
    if flags.keeps_quote(code) {
        return None;
    }
    if charset == Charset::Utf8 {
        return Some((code, second, length));
    }
    // Other sets cannot hold every character, nor the two-character entities.
    let code = charset.from_unicode(code)?;
    (second == 0).then_some((code, 0, length))
}

pub fn unescape(text: &[u8], all: bool, flags: Flags, charset: Charset) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        if text[pos] == b'&'
            && let Some((code, second, length)) = entity_at(&text[pos..], all, flags, charset)
        {
            charset.write(&mut out, code);
            if second != 0 {
                charset.write(&mut out, second);
            }
            pos += length;
        } else {
            out.push(text[pos]);
            pos += 1;
        }
    }
    out
}
