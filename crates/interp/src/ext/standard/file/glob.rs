//! Shell patterns: `fnmatch` and `glob`.
//!
//! Follows `ext/standard/dir.c`, `ext/standard/file.c` and `main/streams/glob_wrapper.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::basedir;
use super::open::{check_path, os_path};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

const FNM_PATHNAME: i64 = 1;
const FNM_NOESCAPE: i64 = 2;
const FNM_PERIOD: i64 = 4;
const FNM_CASEFOLD: i64 = 16;

const GLOB_ERR: i64 = 4;
const GLOB_MARK: i64 = 8;
const GLOB_NOCHECK: i64 = 16;
const GLOB_NOSORT: i64 = 32;
const GLOB_BRACE: i64 = 128;
const GLOB_NOESCAPE: i64 = 4096;
const GLOB_ONLYDIR: i64 = 1 << 30;

pub fn register(table: &mut Table) {
    table.add("fnmatch", fnmatch);
    table.add("glob", glob);
}

/// Whether `text` matches the whole of `pattern`.
fn matches(pattern: &[u8], text: &[u8], flags: i64, at_start: bool) -> bool {
    let pathname = flags & FNM_PATHNAME != 0;
    let fold = |b: u8| if flags & FNM_CASEFOLD != 0 { b.to_ascii_lowercase() } else { b };
    // A leading period must be written out.
    let hidden = flags & FNM_PERIOD != 0 && at_start && text.first() == Some(&b'.');
    let Some(&first) = pattern.first() else {
        return text.is_empty();
    };
    let next_at_start = |b: u8| pathname && b == b'/';
    match first {
        b'*' => {
            if hidden {
                return false;
            }
            let rest = &pattern[1..];
            (0..=text.len()).any(|skip| {
                let skipped_slash = pathname && text[..skip].contains(&b'/');
                !skipped_slash && matches(rest, &text[skip..], flags, skip == 0 && at_start)
            })
        }
        b'?' => match text.first() {
            Some(&b) if !hidden && !(pathname && b == b'/') => matches(&pattern[1..], &text[1..], flags, false),
            _ => false,
        },
        b'[' => {
            let Some(&b) = text.first() else {
                return false;
            };
            match bracket(&pattern[1..], fold(b), &fold) {
                Some((inside, length)) => {
                    let allowed = !hidden && !(pathname && b == b'/');
                    allowed && inside && matches(&pattern[1 + length..], &text[1..], flags, next_at_start(b))
                }
                // No closing bracket: an ordinary character.
                None => b == b'[' && matches(&pattern[1..], &text[1..], flags, false),
            }
        }
        _ => {
            let (wanted, used) = match pattern {
                [b'\\', c, ..] if flags & FNM_NOESCAPE == 0 => (*c, 2),
                _ => (first, 1),
            };
            match text.first() {
                Some(&b) if fold(b) == fold(wanted) => {
                    matches(&pattern[used..], &text[1..], flags, next_at_start(b))
                }
                _ => false,
            }
        }
    }
}

/// A `[...]` after its `[`: whether `b` is in it, and the length up to and
/// including `]`.
fn bracket(pattern: &[u8], b: u8, fold: &dyn Fn(u8) -> u8) -> Option<(bool, usize)> {
    let negated = matches!(pattern.first(), Some(b'!' | b'^'));
    let start = usize::from(negated);
    let mut i = start;
    let mut inside = false;
    loop {
        let &c = pattern.get(i)?;
        if c == b']' && i > start {
            return Some((inside != negated, i + 1));
        }
        if pattern[i..].starts_with(b"[:")
            && let Some(length) = pattern[i + 2..].windows(2).position(|w| w == b":]")
        {
            inside |= in_class(&pattern[i + 2..i + 2 + length], b);
            i += length + 4;
            continue;
        }
        match pattern.get(i + 1..i + 3) {
            Some(&[b'-', high]) if high != b']' => {
                inside |= (fold(c)..=fold(high)).contains(&b);
                i += 3;
            }
            _ => {
                inside |= fold(c) == b;
                i += 1;
            }
        }
    }
}

/// `[:alpha:]` and the like.
fn in_class(name: &[u8], b: u8) -> bool {
    match name {
        b"alnum" => b.is_ascii_alphanumeric(),
        b"alpha" => b.is_ascii_alphabetic(),
        b"digit" => b.is_ascii_digit(),
        b"xdigit" => b.is_ascii_hexdigit(),
        b"lower" => b.is_ascii_lowercase(),
        b"upper" => b.is_ascii_uppercase(),
        b"space" => b.is_ascii_whitespace() || b == 0x0b,
        b"punct" => b.is_ascii_punctuation(),
        b"print" => b == b' ' || b.is_ascii_graphic(),
        b"graph" => b.is_ascii_graphic(),
        b"cntrl" => b.is_ascii_control(),
        b"blank" => b == b' ' || b == b'\t',
        _ => false,
    }
}

fn fnmatch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let pattern = args.str(0);
    let name = args.str(1);
    check_path(interp, "fnmatch", 1, "pattern", &pattern)?;
    check_path(interp, "fnmatch", 2, "filename", &name)?;
    for (what, length) in [("Filename", name.len()), ("Pattern", pattern.len())] {
        if length >= 4096 {
            interp.warning(format!("fnmatch(): {what} exceeds the maximum allowed length of 4096 characters"))?;
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(matches(&pattern, &name, args.int_or(2, 0), true)))
}

/// Writes out the alternatives of `{a,b}`.
fn expand_braces(pattern: &[u8]) -> Vec<Vec<u8>> {
    let Some(open) = pattern.iter().position(|&b| b == b'{') else {
        return vec![pattern.to_vec()];
    };
    let mut depth = 0;
    let mut commas = Vec::new();
    for (i, &b) in pattern.iter().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b',' if depth == 1 => commas.push(i),
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let mut starts = vec![open + 1];
                    starts.extend(commas.iter().map(|c| c + 1));
                    let ends = commas.iter().copied().chain([i]);
                    return starts
                        .into_iter()
                        .zip(ends)
                        .flat_map(|(from, to)| {
                            expand_braces(&[&pattern[..open], &pattern[from..to], &pattern[i + 1..]].concat())
                        })
                        .collect();
                }
            }
            _ => {}
        }
    }
    vec![pattern.to_vec()]
}

fn has_magic(segment: &[u8], flags: i64) -> bool {
    segment.iter().any(|b| b"*?[".contains(b)) || (flags & FNM_NOESCAPE == 0 && segment.contains(&b'\\'))
}

/// The existing paths a pattern without braces names, one directory level at
/// a time. An unreadable directory fails only with GLOB_ERR.
fn expand(pattern: &[u8], flags: i64) -> Option<Vec<Vec<u8>>> {
    let match_flags = FNM_PERIOD | if flags & GLOB_NOESCAPE != 0 { FNM_NOESCAPE } else { 0 };
    let absolute = pattern.starts_with(b"/");
    let mut found: Vec<Vec<u8>> = vec![if absolute { b"/".to_vec() } else { Vec::new() }];
    let segments: Vec<&[u8]> = pattern[usize::from(absolute)..].split(|&b| b == b'/').collect();
    for (index, segment) in segments.iter().enumerate() {
        let mut next = Vec::new();
        for prefix in found {
            let prefix = if index == 0 || prefix.ends_with(b"/") { prefix } else { [&prefix[..], b"/"].concat() };
            if !has_magic(segment, match_flags) {
                let path = [&prefix[..], segment].concat();
                if os_path(&path).symlink_metadata().is_ok() {
                    next.push(path);
                }
                continue;
            }
            let directory = if prefix.is_empty() { b".".to_vec() } else { prefix.clone() };
            let names = match super::dir::entries(&directory) {
                Ok(names) => names,
                Err(e) if flags & GLOB_ERR != 0 && e.raw_os_error() != Some(20) => return None,
                Err(_) => continue,
            };
            for name in names {
                if matches(segment, &name, match_flags, true) {
                    next.push([&prefix[..], &name].concat());
                }
            }
        }
        found = next;
    }
    Some(found)
}

const KNOWN: i64 = GLOB_ERR | GLOB_MARK | GLOB_NOCHECK | GLOB_NOSORT | GLOB_BRACE | GLOB_NOESCAPE | GLOB_ONLYDIR;

/// What the pattern matches; `None` when a directory cannot be read.
fn search(pattern: &[u8], flags: i64) -> Option<Vec<Vec<u8>>> {
    // Results keep the "./" or directory the pattern was written with.
    let patterns = if flags & GLOB_BRACE != 0 { expand_braces(pattern) } else { vec![pattern.to_vec()] };
    let mut results = Vec::new();
    for pattern in patterns {
        let mut found = expand(&pattern, flags)?;
        if flags & GLOB_NOSORT == 0 {
            found.sort();
        }
        results.extend(found);
    }
    Some(results)
}

/// What the flags make of the matches.
fn finish(mut results: Vec<Vec<u8>>, pattern: &[u8], flags: i64) -> Vec<Vec<u8>> {
    if results.is_empty() && flags & GLOB_NOCHECK != 0 {
        results.push(pattern.to_vec());
    }
    if flags & GLOB_ONLYDIR != 0 {
        results.retain(|path| os_path(path).is_dir());
    }
    if flags & GLOB_MARK != 0 {
        for path in &mut results {
            if os_path(path).is_dir() && !path.ends_with(b"/") {
                path.push(b'/');
            }
        }
    }
    results
}

/// What a `glob://` directory lists: the last part of each match that
/// `open_basedir` allows. Follows `php_glob_stream_opener` in php-src
/// `main/streams/glob_wrapper.c`.
pub fn wrapper_entries(interp: &Interp, path: &[u8]) -> Vec<Vec<u8>> {
    let pattern = &path[b"glob://".len()..];
    let mut results = search(pattern, 0).map_or_else(Vec::new, |found| finish(found, pattern, 0));
    let setting = interp.ini.get("open_basedir").unwrap_or_default();
    if !setting.is_empty() {
        results.retain(|path| basedir::within(&setting, path));
    }
    let last = |path: Vec<u8>| path.rsplit(|&b| b == b'/').next().unwrap_or_default().to_vec();
    results.into_iter().map(last).collect()
}

/// The matches of `glob()` with no `open_basedir` check; `None` for flags it
/// does not take.
#[cfg(feature = "zip")]
pub fn paths(pattern: &[u8], flags: i64) -> Option<Vec<Vec<u8>>> {
    if flags & !KNOWN != 0 {
        return None;
    }
    Some(search(pattern, flags).map_or_else(Vec::new, |found| finish(found, pattern, flags)))
}

fn glob(interp: &Interp, args: &mut Args) -> Result<Value> {
    let pattern = args.str(0);
    check_path(interp, "glob", 1, "pattern", &pattern)?;
    let flags = args.int_or(1, 0);
    if flags & !KNOWN != 0 {
        interp.warning("glob(): At least one of the passed flags is invalid or not supported on this platform")?;
        return Ok(Value::Bool(false));
    }
    let Some(mut results) = search(&pattern, flags) else {
        return Ok(Value::Bool(false));
    };
    let setting = basedir::setting(interp);
    if !setting.is_empty() {
        let found = results.len();
        results.retain(|path| basedir::within(&setting, path));
        if results.is_empty() && found > 0 {
            return Ok(Value::Bool(false));
        }
    }
    let mut list = Array::new();
    for path in finish(results, &pattern, flags) {
        list.push(Value::str(path));
    }
    Ok(Value::array(list))
}
