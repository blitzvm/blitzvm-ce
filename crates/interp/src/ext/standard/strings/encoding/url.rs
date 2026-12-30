//! `parse_url`.
//!
//! Translated from php-src 8.6 ext/standard/url.c (php_url_parse_ex2)
//! (Copyright The PHP Group and Contributors; author Jim Winstead),
//! Modified BSD License (BSD-3-Clause).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("parse_url", parse_url);
}

#[derive(Default)]
pub(crate) struct Url {
    pub scheme: Option<Vec<u8>>,
    pub host: Option<Vec<u8>>,
    pub port: Option<u16>,
    pub user: Option<Vec<u8>>,
    pub pass: Option<Vec<u8>>,
    pub path: Option<Vec<u8>>,
    pub query: Option<Vec<u8>>,
    pub fragment: Option<Vec<u8>>,
}

/// Where parsing goes on after looking for a scheme.
enum Next {
    /// A port may follow the colon at this index.
    Port(usize),
    Host(usize),
    Path(usize),
    Done,
}

/// A component with control characters replaced by '_'.
fn clean(part: &[u8]) -> Option<Vec<u8>> {
    Some(part.iter().map(|&b| if b.is_ascii_control() { b'_' } else { b }).collect())
}

fn find(text: &[u8], from: usize, to: usize, wanted: u8) -> Option<usize> {
    text[from..to].iter().position(|&b| b == wanted).map(|i| from + i)
}

fn find_last(text: &[u8], from: usize, to: usize, wanted: u8) -> Option<usize> {
    text[from..to].iter().rposition(|&b| b == wanted).map(|i| from + i)
}

/// The end of a run of digits starting at `from`, looking at no more than
/// `most` of them.
fn digits_end(text: &[u8], from: usize, most: usize) -> usize {
    from + text[from..].iter().take(most).take_while(|b| b.is_ascii_digit()).count()
}

/// `None` when the digits are not a port number.
fn port_number(text: &[u8]) -> Option<u16> {
    // Like strtol: leading white space and a sign are allowed, and what
    // follows the number is ignored.
    let text = String::from_utf8_lossy(text);
    let text = text.trim_start_matches([' ', '\t', '\n', '\x0B', '\x0C', '\r']);
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let digits: String = unsigned.chars().take_while(char::is_ascii_digit).collect();
    let number: u32 = digits.parse().ok()?;
    if text.starts_with('-') && number != 0 {
        return None;
    }
    u16::try_from(number).ok()
}

fn starts_with_slashes(s: &[u8], at: usize) -> bool {
    at + 1 < s.len() && s[at] == b'/' && s[at + 1] == b'/'
}

fn scheme(s: &[u8], url: &mut Url) -> Next {
    let relative = if starts_with_slashes(s, 0) { Next::Host(2) } else { Next::Path(0) };
    let Some(colon) = find(s, 0, s.len(), b':') else {
        return relative;
    };
    if colon == 0 {
        return Next::Port(colon);
    }
    if !s[..colon].iter().all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-')) {
        // Not a scheme, but "host:port" may still be what this is.
        let query = s.iter().position(|&b| b == b'?' || b == b'#').unwrap_or(s.len());
        return if colon + 1 < s.len() && colon < query { Next::Port(colon) } else { relative };
    }
    if colon + 1 == s.len() {
        url.scheme = clean(&s[..colon]);
        return Next::Done;
    }
    if s[colon + 1] != b'/' {
        // "a.com:80" is a host and a port; "mailto:x" has a scheme.
        let end = digits_end(s, colon + 1, usize::MAX);
        if (end == s.len() || s[end] == b'/') && end - colon < 7 {
            return Next::Port(colon);
        }
        url.scheme = clean(&s[..colon]);
        return Next::Path(colon + 1);
    }
    url.scheme = clean(&s[..colon]);
    if s.get(colon + 2) != Some(&b'/') {
        return Next::Path(colon + 1);
    }
    if s[..colon].eq_ignore_ascii_case(b"file") && s.get(colon + 3) == Some(&b'/') {
        // file:///c:/dir keeps the drive letter at the start of the path.
        let drive = s.get(colon + 5) == Some(&b':');
        return Next::Path(if drive { colon + 4 } else { colon + 3 });
    }
    Next::Host(colon + 3)
}

/// Reads "host:port" without a scheme.
fn leading_port(s: &[u8], colon: usize, url: &mut Url) -> Option<Next> {
    let start = colon + 1;
    let end = digits_end(s, start, 6);
    let mut from = 0;
    if end > start && end - start < 6 && (end == s.len() || s[end] == b'/') {
        url.port = Some(port_number(&s[start..end])?);
        if starts_with_slashes(s, 0) {
            from = 2;
        }
        Some(Next::Host(from))
    } else if start == end && end == s.len() {
        None
    } else if starts_with_slashes(s, 0) {
        Some(Next::Host(2))
    } else {
        Some(Next::Path(0))
    }
}

/// Reads "user:pass@host:port" and returns where the path begins.
fn authority(s: &[u8], mut from: usize, url: &mut Url) -> Option<usize> {
    let end = s[from..].iter().position(|&b| matches!(b, b'/' | b'?' | b'#')).map_or(s.len(), |i| from + i);
    if let Some(at) = find_last(s, from, end, b'@') {
        match find(s, from, at, b':') {
            Some(colon) => {
                url.user = clean(&s[from..colon]);
                url.pass = clean(&s[colon + 1..at]);
            }
            None => url.user = clean(&s[from..at]),
        }
        from = at + 1;
    }
    // The colons of an IPv6 address in brackets are not a port.
    let bracketed = from < end && s[from] == b'[' && s[end - 1] == b']';
    let colon = if bracketed { None } else { find_last(s, from, end, b':') };
    let mut host_end = end;
    if let Some(colon) = colon {
        host_end = colon;
        if url.port.unwrap_or(0) == 0 {
            let digits = &s[colon + 1..end];
            if digits.len() > 5 {
                return None;
            }
            if !digits.is_empty() {
                url.port = Some(port_number(digits)?);
            }
        }
    }
    if host_end <= from {
        return None;
    }
    url.host = clean(&s[from..host_end]);
    Some(end)
}

fn path_query_fragment(s: &[u8], from: usize, url: &mut Url) {
    let mut end = s.len();
    if let Some(hash) = find(s, from, end, b'#') {
        url.fragment = clean(&s[hash + 1..end]);
        end = hash;
    }
    if let Some(mark) = find(s, from, end, b'?') {
        url.query = clean(&s[mark + 1..end]);
        end = mark;
    }
    if from < end || from == s.len() {
        url.path = clean(&s[from..end]);
    }
}

pub(crate) fn parse(s: &[u8]) -> Option<Url> {
    let mut url = Url::default();
    let mut next = scheme(s, &mut url);
    if let Next::Port(colon) = next {
        next = leading_port(s, colon, &mut url)?;
    }
    let path = match next {
        Next::Host(from) => {
            let end = authority(s, from, &mut url)?;
            if end == s.len() {
                return Some(url);
            }
            end
        }
        Next::Path(from) => from,
        _ => return Some(url),
    };
    path_query_fragment(s, path, &mut url);
    Some(url)
}

fn parse_url(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(url) = parse(&args.str(0)) else {
        return Ok(Value::Bool(false));
    };
    let component = if args.len() > 1 { args.int(1) } else { -1 };
    let text = |part: Option<Vec<u8>>| part.map(Value::str);
    // In the order of the PHP_URL_* numbers; the array has its own order.
    let parts = [
        ("scheme", text(url.scheme)),
        ("host", text(url.host)),
        ("port", url.port.map(|p| Value::Int(i64::from(p)))),
        ("user", text(url.user)),
        ("pass", text(url.pass)),
        ("path", text(url.path)),
        ("query", text(url.query)),
        ("fragment", text(url.fragment)),
    ];
    if component > -1 {
        return match parts.into_iter().nth(component as usize) {
            Some((_, value)) => Ok(value.unwrap_or_default()),
            None => Err(interp.value_error(format!(
                "parse_url(): Argument #2 ($component) must be a valid URL component identifier, {component} given"
            ))),
        };
    }
    let mut out = Array::new();
    for (name, value) in parts {
        if let Some(value) = value {
            out.set_str(name, value);
        }
    }
    Ok(Value::array(out))
}
