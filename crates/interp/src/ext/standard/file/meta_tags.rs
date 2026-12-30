//! `get_meta_tags`.
//!
//! Translated from php-src 8.6 ext/standard/file.c
//! (Copyright The PHP Group and Contributors), Modified BSD License
//! (BSD-3-Clause).

use super::close_stream;
use super::open::{check_path, open_with_context};
use super::stream::CHUNK;
use super::userstream;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("get_meta_tags", get_meta_tags);
}

#[derive(PartialEq)]
enum Token<'a> {
    Open,
    Close,
    Equal,
    Slash,
    Space,
    Id(&'a [u8]),
    Text(&'a [u8]),
    Other,
}

/// The longest word or quoted value.
const LONGEST: usize = 8192;

/// The next token of `rest`; a zero byte ends the text.
fn next_token<'a>(rest: &mut &'a [u8]) -> Option<Token<'a>> {
    loop {
        let (&byte, after) = rest.split_first()?;
        let start = *rest;
        *rest = after;
        return Some(match byte {
            0 => return None,
            b'<' => Token::Open,
            b'>' => Token::Close,
            b'=' => Token::Equal,
            b'/' => Token::Slash,
            b' ' => Token::Space,
            b'\n' | b'\r' | b'\t' => continue,
            b'\'' | b'"' => {
                let end = after.iter().take(LONGEST).position(|&b| b == byte || matches!(b, b'<' | b'>' | 0));
                let end = end.unwrap_or(after.len().min(LONGEST));
                // The closing quote is taken; a bracket was not one.
                let used = end + usize::from(after.get(end).is_some_and(|&b| b == byte));
                *rest = &after[used..];
                Token::Text(&after[..end])
            }
            _ if byte.is_ascii_alphanumeric() => {
                let in_word = |b: &u8| b.is_ascii_alphanumeric() || b"-_.:".contains(b);
                let length = start.iter().take(LONGEST).position(|b| !in_word(b));
                let length = length.unwrap_or(start.len().min(LONGEST));
                *rest = &start[length..];
                Token::Id(&start[..length])
            }
            _ => Token::Other,
        });
    }
}

/// The `name` and `content` of the `<meta>` tags before `</head>`.
fn meta_tags(text: &[u8]) -> Array {
    let mut tags = Array::new();
    let mut rest = text;
    let mut last = None;
    let (mut in_tag, mut in_meta, mut looking_for_value) = (false, false, false);
    let (mut saw_name, mut saw_content) = (false, false);
    let (mut name, mut content): (Option<Vec<u8>>, Option<&[u8]>) = (None, None);
    while let Some(token) = next_token(&mut rest) {
        let value = match token {
            Token::Id(word) if last == Some(Token::Open) => {
                in_meta = word.eq_ignore_ascii_case(b"meta");
                None
            }
            Token::Id(word) if last == Some(Token::Slash) && in_tag => {
                if word.eq_ignore_ascii_case(b"head") {
                    break;
                }
                None
            }
            Token::Id(word) | Token::Text(word) if last == Some(Token::Equal) && looking_for_value => Some(word),
            Token::Id(word) if in_meta => {
                let is_name = word.eq_ignore_ascii_case(b"name");
                if is_name || word.eq_ignore_ascii_case(b"content") {
                    (saw_name, saw_content, looking_for_value) = (is_name, !is_name, true);
                }
                None
            }
            Token::Open => {
                if looking_for_value {
                    (looking_for_value, saw_name, saw_content) = (false, false, false);
                    (name, content) = (None, None);
                }
                in_tag = true;
                None
            }
            Token::Close => {
                if let Some(mut name) = name.take() {
                    name.make_ascii_lowercase();
                    tags.set(blitz_runtime::Key::from_bytes(&name), Value::str(content.unwrap_or_default()));
                }
                content = None;
                (in_tag, in_meta, looking_for_value, saw_name, saw_content) = (false, false, false, false, false);
                None
            }
            _ => None,
        };
        if let Some(value) = value {
            if saw_name {
                let safe = |&b: &u8| if b".\\+*?[^]$() ".contains(&b) { b'_' } else { b };
                name = Some(value.iter().map(safe).collect());
            } else if saw_content {
                content = Some(value);
            }
            looking_for_value = false;
        }
        last = Some(token);
    }
    tags
}

fn get_meta_tags(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    check_path(interp, "get_meta_tags", 1, "filename", &path)?;
    let Some(mut stream) = open_with_context(interp, "get_meta_tags", &path, b"rb", args.bool(1), &Value::Null)? else {
        return Ok(Value::Bool(false));
    };
    // PHP takes the file byte by byte and asks no further once `feof` says so.
    let mut text = Vec::new();
    loop {
        let piece = stream.read(interp, CHUNK).unwrap_or_default();
        userstream::raise(interp)?;
        if piece.is_empty() {
            break;
        }
        text.extend(piece);
        if stream.eof {
            break;
        }
    }
    close_stream(interp, stream)?;
    Ok(Value::array(meta_tags(&text)))
}
