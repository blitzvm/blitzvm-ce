//! `strip_tags`, a state machine over HTML, PHP tags and comments.
//!
//! A translation of `php_strip_tags_ex` in ext/standard/string.c of php-src
//! (Copyright The PHP Group and Contributors, Rasmus Lerdorf, Stig Sæther Bakken,
//! Zeev Suraski and others), Modified BSD License (BSD-3-Clause).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("strip_tags", strip_tags);
}

fn strip_tags(interp: &Interp, args: &mut Args) -> Result<Value> {
    // The allowed tags are written "<a><br>"; an array gives the names.
    let allow = match args.get(1) {
        Value::Null => Vec::new(),
        Value::Array(names) => {
            let mut list = Vec::new();
            for name in names.values() {
                list.push(b'<');
                list.extend_from_slice(&interp.to_string(&name)?);
                list.push(b'>');
            }
            list
        }
        other => interp.to_string(&other)?.to_vec(),
    };
    Ok(Value::str(strip(&args.str(0), &allow.to_ascii_lowercase())))
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Text,
    /// Inside an HTML tag.
    Tag,
    /// Inside `<? ... ?>`.
    Code,
    /// Inside `<! ... >`.
    Declaration,
    Comment,
}

pub fn strip(input: &[u8], allow: &[u8]) -> Vec<u8> {
    strip_tags_of(input, allow, false)
}

/// With `spaced`, as ext/filter asks, `< a` begins a tag too.
pub fn strip_tags_of(input: &[u8], allow: &[u8], spaced: bool) -> Vec<u8> {
    let at = |i: usize| input.get(i).copied().unwrap_or(0);
    // Whether the bytes just before `i` are `word`, ignoring case.
    let after = |i: usize, word: &[u8]| i >= word.len() && input[i - word.len()..i].eq_ignore_ascii_case(word);

    let mut out = Vec::new();
    // The tag being read, kept in case it turns out to be allowed.
    let mut tag = Vec::new();
    let mut state = State::Text;
    // The character that last mattered: a quote or bracket in code.
    let mut last = 0u8;
    let mut brackets = 0i32;
    let mut depth = 0usize;
    let mut quote = 0u8;
    let mut is_xml = false;

    for (i, &c) in input.iter().enumerate() {
        let toggle_quote = |quote: &mut u8| {
            if *quote == 0 {
                *quote = c;
            } else if *quote == c {
                *quote = 0;
            }
        };
        match state {
            State::Text => match c {
                0 => {}
                b'<' if quote != 0 => {}
                b'<' if !spaced && (at(i + 1).is_ascii_whitespace() || at(i + 1) == 11) => out.push(c),
                b'<' => {
                    last = b'<';
                    state = State::Tag;
                    tag.push(c);
                }
                b'>' if depth > 0 => depth -= 1,
                b'>' if quote != 0 => {}
                _ => out.push(c),
            },
            State::Tag => match c {
                0 => {}
                b'<' if quote != 0 => {}
                b'<' if !spaced && at(i + 1).is_ascii_whitespace() => tag.push(c),
                b'<' => depth += 1,
                b'>' if depth > 0 => depth -= 1,
                b'>' if quote != 0 => {}
                b'>' => {
                    last = b'>';
                    if is_xml && after(i, b"-") {
                        continue;
                    }
                    state = State::Text;
                    is_xml = false;
                    tag.push(c);
                    if !allow.is_empty() && is_allowed(&tag, allow) {
                        out.extend_from_slice(&tag);
                    }
                    tag.clear();
                }
                b'"' | b'\'' => {
                    if i != 0 {
                        toggle_quote(&mut quote);
                    }
                    tag.push(c);
                }
                b'!' if after(i, b"<") => {
                    state = State::Declaration;
                    last = c;
                }
                b'?' if after(i, b"<") => {
                    brackets = 0;
                    state = State::Code;
                }
                _ => tag.push(c),
            },
            State::Code => match c {
                b'(' | b')' if last != b'"' && last != b'\'' => {
                    last = c;
                    brackets += if c == b'(' { 1 } else { -1 };
                }
                b'>' if depth > 0 => depth -= 1,
                b'>' if quote != 0 => {}
                b'>' if brackets == 0 && last != b'"' && after(i, b"?") => {
                    state = State::Text;
                    tag.clear();
                }
                b'"' | b'\'' if i > 0 && input[i - 1] != b'\\' => {
                    if last == c {
                        last = 0;
                    } else if last != b'\\' {
                        last = c;
                    }
                    toggle_quote(&mut quote);
                }
                // `<?xml` is a tag, not code.
                b'l' | b'L' if i > 4 && after(i, b"<?xm") => {
                    state = State::Tag;
                    is_xml = true;
                }
                _ => {}
            },
            State::Declaration => match c {
                b'>' if depth > 0 => depth -= 1,
                b'>' if quote != 0 => {}
                b'>' => {
                    state = State::Text;
                    tag.clear();
                }
                b'"' | b'\'' if i > 0 && input[i - 1] != b'\\' => toggle_quote(&mut quote),
                b'-' if after(i, b"!-") => state = State::Comment,
                b'E' | b'e' if i > 6 && after(i, b"doctyp") => state = State::Tag,
                _ => {}
            },
            State::Comment => {
                if c == b'>' && quote == 0 && after(i, b"--") {
                    state = State::Text;
                    tag.clear();
                }
            }
        }
    }
    out
}

/// Reduces `<A href="x">` or `</a>` to `<a>` and looks for it in the list.
fn is_allowed(tag: &[u8], allow: &[u8]) -> bool {
    let tag = tag.to_ascii_lowercase();
    let mut name = Vec::new();
    let mut started = false;
    for (i, &c) in tag.iter().enumerate() {
        match c {
            b'<' => name.push(c),
            b'>' => break,
            _ if c.is_ascii_whitespace() => {
                if started {
                    break;
                }
            }
            _ => {
                started = true;
                let previous = if i > 0 { tag[i - 1] } else { 0 };
                if c != b'/' || (previous != b'<' && tag.get(i + 1) != Some(&b'>')) {
                    name.push(c);
                }
            }
        }
    }
    name.push(b'>');
    super::super::common::find(allow, &name, 0).is_some()
}
