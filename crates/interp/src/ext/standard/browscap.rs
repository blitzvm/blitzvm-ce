//! `get_browser()`: what the file named by the `browscap` setting says about
//! a user agent.
//!
//! Follows `ext/standard/browscap.c` in php-src (Zeev Suraski; Modified BSD
//! License, see THIRD_PARTY_NOTICES.md). The file is read at each call.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};

/// The section for agents nothing else matches.
const DEFAULT_SECTION: &[u8] = b"Default Browser Capability Settings";

pub fn register(table: &mut Table) {
    table.add("get_browser", get_browser);
}

fn get_browser(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(path) = interp.ini.configured("browscap").filter(|path| !path.is_empty()) else {
        interp.warning("get_browser(): browscap ini directive not set")?;
        return Ok(Value::Bool(false));
    };
    let Some(text) = crate::ext::standard::file::read_file(interp, "get_browser", &path, false)? else {
        return Ok(Value::Bool(false));
    };
    let Some(sections) = super::ini_file::raw_sections(interp, &text)? else {
        return Ok(Value::Bool(false));
    };
    let agent = match args.non_null(0) {
        Some(agent) => interp.to_string(&agent)?.to_vec(),
        None => {
            let server = interp.global_value(b"_SERVER");
            let written = match server {
                Some(Value::Array(server)) => server.get(&Key::from_bytes(b"HTTP_USER_AGENT")),
                _ => None,
            };
            let Some(agent) = written else {
                interp.warning(
                    "get_browser(): HTTP_USER_AGENT variable is not set, cannot determine user agent name",
                )?;
                return Ok(Value::Bool(false));
            };
            interp.to_string(&agent)?.to_vec()
        }
    };
    let Some(mut pattern) = best_match(&sections, &agent.to_ascii_lowercase()) else {
        return Ok(Value::Bool(false));
    };

    let mut found = Array::new();
    found.set_str("browser_name_regex", Value::str(regex_of(&pattern)));
    found.set_str("browser_name_pattern", Value::str(pattern.clone()));
    if let Some(parent) = parent_of(&sections, &pattern) {
        found.set_str("parent", Value::str(parent));
    }
    // What a section says wins over what its parents say.
    let mut seen = Vec::new();
    while !seen.contains(&pattern) {
        let Some(Value::Array(section)) = sections.get(&Key::from_bytes(&pattern)) else {
            break;
        };
        for (key, value) in section.iter() {
            let name = key_text(key).to_ascii_lowercase();
            let name = Key::from_bytes(&name);
            if name != Key::from_bytes(b"parent") && !found.contains_key(&name) {
                found.set(name, meaning(value.get()));
            }
        }
        let Some(parent) = parent_of(&sections, &pattern) else {
            break;
        };
        seen.push(std::mem::replace(&mut pattern, parent));
    }

    if args.bool(1) {
        return Ok(Value::array(found));
    }
    Ok(Value::Object(interp.new_std_class(found)?))
}

fn key_text(key: &Key) -> Vec<u8> {
    match key {
        Key::Int(i) => i.to_string().into_bytes(),
        Key::Str(s) => s.to_vec(),
    }
}

/// The words for yes and no become `"1"` and `""`.
fn meaning(value: Value) -> Value {
    let Value::String(text) = &value else {
        return value;
    };
    match text.to_ascii_lowercase().as_slice() {
        b"on" | b"yes" | b"true" => Value::from("1"),
        b"no" | b"off" | b"none" | b"false" => Value::from(""),
        _ => value,
    }
}

fn parent_of(sections: &Array, pattern: &[u8]) -> Option<Vec<u8>> {
    let Some(Value::Array(section)) = sections.get(&Key::from_bytes(pattern)) else {
        return None;
    };
    section.iter().find_map(|(key, value)| match value.get() {
        Value::String(parent) if key_text(key).eq_ignore_ascii_case(b"parent") => Some(parent.to_vec()),
        _ => None,
    })
}

/// The pattern that names the agent, else of those that match it the one with
/// the most characters that are not wildcards, else the default section.
fn best_match(sections: &Array, agent: &[u8]) -> Option<Vec<u8>> {
    if sections.contains_key(&Key::from_bytes(agent)) {
        return Some(agent.to_vec());
    }
    let mut best: Option<(usize, Vec<u8>)> = None;
    for (key, _) in sections.iter() {
        let pattern = key_text(key);
        let lower = pattern.to_ascii_lowercase();
        if lower == agent {
            return Some(pattern);
        }
        let literals = lower.iter().filter(|&&b| b != b'*' && b != b'?').count();
        if best.as_ref().is_none_or(|(most, _)| *most < literals) && matches(&lower, agent) {
            best = Some((literals, pattern));
        }
    }
    best.map(|(_, pattern)| pattern)
        .or_else(|| sections.contains_key(&Key::from_bytes(DEFAULT_SECTION)).then(|| DEFAULT_SECTION.to_vec()))
}

/// Whether `text` fits `pattern`, where `*` stands for any run of bytes and
/// `?` for one.
fn matches(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    // Where to go on from if what follows the last `*` does not fit.
    let mut retry = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(b'*') => {
                p += 1;
                retry = Some((p, t));
            }
            Some(&c) if c == b'?' || c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => {
                let Some((after, from)) = retry else {
                    return false;
                };
                p = after;
                t = from + 1;
                retry = Some((after, t));
            }
        }
    }
    pattern[p..].iter().all(|&b| b == b'*')
}

/// The pattern as the regular expression PHP shows for it.
fn regex_of(pattern: &[u8]) -> Vec<u8> {
    let mut regex = b"~^".to_vec();
    for &b in pattern {
        match b {
            b'?' => regex.push(b'.'),
            b'*' => regex.extend_from_slice(b".*"),
            b'.' | b'\\' | b'(' | b')' | b'~' | b'+' => regex.extend_from_slice(&[b'\\', b]),
            _ => regex.push(b.to_ascii_lowercase()),
        }
    }
    regex.extend_from_slice(b"$~");
    regex
}
