//! `htmlspecialchars`, `htmlentities`, their decoders and
//! `get_html_translation_table`.
//!
//! Translated from php-src 8.6 ext/standard/html.c
//! (Copyright The PHP Group and Contributors; authors Rasmus Lerdorf, Jaakko Hyvatti, Wez Furlong, Gustavo Lopes),
//! Modified BSD License (BSD-3-Clause).

mod charset_tables;
mod charsets;
mod decode;
pub(crate) mod encode;
mod entities;
pub(crate) mod maps;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
pub use charsets::Charset;
use maps::Flags;

pub fn register(table: &mut Table) {
    table.add("htmlspecialchars", htmlspecialchars);
    table.add("htmlentities", htmlentities);
    table.add("htmlspecialchars_decode", htmlspecialchars_decode);
    table.add("html_entity_decode", html_entity_decode);
    table.add("get_html_translation_table", get_html_translation_table);
}

/// The character set named by the argument, else by `default_charset`.
fn charset(interp: &Interp, args: &Args, hint: Option<Value>) -> Result<Charset> {
    let mut name = hint.map_or_else(Vec::new, |v| match v {
        Value::String(s) => s.to_vec(),
        _ => Vec::new(),
    });
    if name.is_empty() {
        name = ["internal_encoding", "default_charset"]
            .iter()
            .filter_map(|key| interp.ini.get(key))
            .find(|v| !v.is_empty())
            .unwrap_or_default();
    }
    // PHP reads the name as a C string.
    if let Some(end) = name.iter().position(|&b| b == 0) {
        name.truncate(end);
    }
    if name.is_empty() {
        return Ok(Charset::Utf8);
    }
    match Charset::from_name(&name) {
        Some(charset) => Ok(charset),
        None => {
            let mut message = format!("{}(): Charset \"", args.function.name).into_bytes();
            message.extend_from_slice(&name);
            message.extend_from_slice(b"\" is not supported, assuming UTF-8");
            interp.warning(message)?;
            Ok(Charset::Utf8)
        }
    }
}

fn htmlspecialchars(interp: &Interp, args: &mut Args) -> Result<Value> {
    escape(interp, args, false)
}

fn htmlentities(interp: &Interp, args: &mut Args) -> Result<Value> {
    escape(interp, args, true)
}

/// Both take `(string, flags, encoding, double_encode)`; `all` asks for every
/// named entity instead of the five special characters.
fn escape(interp: &Interp, args: &mut Args, mut all: bool) -> Result<Value> {
    let text = args.str(0);
    if text.is_empty() {
        return Ok(Value::str(""));
    }
    let flags = Flags(if args.len() > 1 { args.int(1) } else { maps::DEFAULT_FLAGS });
    let double_encode = args.len() < 4 || args.bool(3);
    let charset = charset(interp, args, args.non_null(2))?;
    if all {
        if charset.is_partially_supported() {
            interp.notice(format!(
                "{}(): Only basic entities substitution is supported for multi-byte encodings other than UTF-8; \
                 functionality is equivalent to htmlspecialchars",
                args.function.name
            ))?;
        }
        all = flags.can_use_all_entities(charset);
    }
    Ok(Value::str(encode::escape(&text, all, flags, charset, double_encode)))
}

fn htmlspecialchars_decode(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let flags = Flags(if args.len() > 1 { args.int(1) } else { maps::DEFAULT_FLAGS });
    // Only ASCII comes out, so the character set does not matter.
    Ok(Value::str(decode::unescape(&text, false, flags, Charset::Iso88591)))
}

fn html_entity_decode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    // Without an '&' the character set is not even looked at.
    if !text.contains(&b'&') {
        return Ok(Value::String(text));
    }
    let flags = Flags(if args.len() > 1 { args.int(1) } else { maps::DEFAULT_FLAGS });
    let charset = charset(interp, args, args.non_null(2))?;
    Ok(Value::str(decode::unescape(&text, true, flags, charset)))
}

fn get_html_translation_table(interp: &Interp, args: &mut Args) -> Result<Value> {
    // HTML_SPECIALCHARS is 0, HTML_ENTITIES 1.
    let all = args.len() > 0 && args.int(0) != 0;
    let flags = Flags(if args.len() > 1 { args.int(1) } else { maps::DEFAULT_FLAGS });
    let charset = charset(interp, args, args.non_null(2))?;
    let all = all && flags.can_use_all_entities(charset);

    let mut table = Array::new();
    for (key, entity) in encode::translation_table(all, flags, charset) {
        let mut value = b"&".to_vec();
        value.extend_from_slice(entity.as_bytes());
        value.push(b';');
        table.set(Key::from_bytes(&key), Value::str(value));
    }
    Ok(Value::array(table))
}
