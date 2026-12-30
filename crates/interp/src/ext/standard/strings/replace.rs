//! `str_replace`, `str_ireplace`, `substr_replace` and `strtr`.

use super::common::{find, strings_of};
use super::search::slice_bounds;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Value};

pub fn register(table: &mut Table) {
    table.add("str_replace", str_replace);
    table.add("str_ireplace", str_ireplace);
    table.add("substr_replace", substr_replace);
    table.add("strtr", strtr);
}

/// Replaces the non-overlapping occurrences from left to right and counts them.
fn replace_all(subject: &[u8], search: &[u8], replacement: &[u8], fold_case: bool, count: &mut i64) -> Vec<u8> {
    if search.is_empty() {
        return subject.to_vec();
    }
    let (haystack, needle) = if fold_case {
        (subject.to_ascii_lowercase(), search.to_ascii_lowercase())
    } else {
        (subject.to_vec(), search.to_vec())
    };
    let mut out = Vec::new();
    let mut done = 0;
    while let Some(at) = find(&haystack, &needle, done) {
        out.extend_from_slice(&subject[done..at]);
        out.extend_from_slice(replacement);
        done = at + search.len();
        *count += 1;
    }
    out.extend_from_slice(&subject[done..]);
    out
}

fn replace(interp: &Interp, args: &mut Args, function: &str, fold_case: bool) -> Result<Value> {
    let (search, replacement, subject) = (args.get(0), args.get(1), args.get(2));
    if !matches!(search, Value::Array(_)) && matches!(replacement, Value::Array(_)) {
        return Err(interp.type_error(format!(
            "{function}(): Argument #2 ($replace) must be of type string when argument #1 ($search) is a string"
        )));
    }
    let searches = strings_of(interp, &search)?;
    // With one replacement string it is used for every search; with an array
    // they pair up, and searches without a partner are removed.
    let replacements = strings_of(interp, &replacement)?;
    let one_for_all = !matches!(replacement, Value::Array(_));
    let pairs: Vec<(Vec<u8>, Vec<u8>)> = searches
        .into_iter()
        .enumerate()
        .map(|(i, search)| {
            let index = if one_for_all { 0 } else { i };
            (search, replacements.get(index).cloned().unwrap_or_default())
        })
        .collect();

    let mut count = 0;
    let mut apply = |interp: &Interp, subject: &Value| -> Result<Value> {
        let mut text = interp.to_string(subject)?.to_vec();
        // Each pair works on the result of the ones before.
        for (search, replacement) in &pairs {
            text = replace_all(&text, search, replacement, fold_case, &mut count);
        }
        Ok(Value::str(text))
    };
    let result = match &subject {
        Value::Array(subjects) => {
            let mut results = Array::new();
            for (key, slot) in subjects.iter() {
                results.set(key.clone(), apply(interp, &slot.get())?);
            }
            Value::array(results)
        }
        other => apply(interp, other)?,
    };
    if args.len() > 3 {
        *args.cell(3).borrow_mut() = Value::Int(count);
    }
    Ok(result)
}

fn str_replace(interp: &Interp, args: &mut Args) -> Result<Value> {
    replace(interp, args, "str_replace", false)
}

fn str_ireplace(interp: &Interp, args: &mut Args) -> Result<Value> {
    replace(interp, args, "str_ireplace", true)
}

/// Each of the four arguments may be an array; arrays are walked in step with
/// the subjects.
fn substr_replace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (subject, replacement, offset) = (args.get(0), args.get(1), args.get(2));
    let length = args.non_null(3);
    let replacements = strings_of(interp, &replacement)?;
    let items = |value: &Value| match value {
        Value::Array(a) => Some(a.values().map(|v| convert::to_int(&v)).collect::<Vec<_>>()),
        _ => None,
    };
    let offsets = items(&offset);
    let lengths = length.as_ref().and_then(items);

    // The values for the subject number `i`.
    let splice = |text: &[u8], i: usize| -> Value {
        let new: &[u8] = match &replacement {
            Value::Array(_) => replacements.get(i).map_or(&[], Vec::as_slice),
            _ => &replacements[0],
        };
        let from = match &offsets {
            Some(list) => list.get(i).copied().unwrap_or(0),
            None => convert::to_int(&offset),
        };
        let count = match (&lengths, &length) {
            (Some(list), _) => list.get(i).copied(),
            (None, Some(length)) => Some(convert::to_int(length)),
            (None, None) => None,
        };
        let (start, end) = slice_bounds(text.len(), from, count);
        Value::str([&text[..start], new, &text[end..]].concat())
    };

    if let Value::Array(subjects) = &subject {
        let mut results = Array::new();
        for (i, (key, slot)) in subjects.iter().enumerate() {
            let text = interp.to_string(&slot.get())?;
            results.set(key.clone(), splice(&text, i));
        }
        return Ok(Value::array(results));
    }
    for (number, name, is_array) in [(3, "offset", offsets.is_some()), (4, "length", lengths.is_some())] {
        if is_array {
            return Err(interp.type_error(format!(
                "substr_replace(): Argument #{number} (${name}) cannot be an array when working on a single string"
            )));
        }
    }
    Ok(splice(&interp.to_string(&subject)?, 0))
}

/// With two arguments, replaces the keys of an array by their values, longest
/// key first and never looking at replaced text again. With three, maps single
/// bytes.
fn strtr(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if args.len() < 3 {
        let Value::Array(pairs) = args.get(1) else {
            return Err(interp.type_error(format!(
                "strtr(): Argument #2 ($from) must be of type array, {} given",
                args.get(1).type_name()
            )));
        };
        return translate_pairs(interp, &text, &pairs);
    }
    let given = args.get(1);
    if matches!(given, Value::Array(_) | Value::Resource(_)) {
        return Err(interp.type_error(format!(
            "strtr(): Argument #2 ($from) must be of type string, {} given",
            given.type_name()
        )));
    }
    let from = interp.to_string(&args.get(1))?;
    let to = args.str(2);
    let mut table: Vec<u8> = (0..=255).collect();
    for (&old, &new) in from.iter().zip(to.iter()) {
        table[old as usize] = new;
    }
    Ok(Value::str(text.iter().map(|&b| table[b as usize]).collect::<Vec<_>>()))
}

fn translate_pairs(interp: &Interp, text: &[u8], pairs: &Array) -> Result<Value> {
    if text.is_empty() {
        return Ok(Value::from(""));
    }
    let mut list = Vec::new();
    for (key, slot) in pairs.iter() {
        let search = interp.to_string(&key.to_value())?.to_vec();
        // PHP converts the replacement of a single pair before looking for it.
        let mut replacement = slot.get();
        if pairs.len() == 1 {
            replacement = Value::str(interp.to_string(&replacement)?.to_vec());
        }
        if search.is_empty() {
            interp.warning("strtr(): Ignoring replacement of empty string")?;
            continue;
        }
        if search.len() <= text.len() {
            list.push((search, replacement));
        }
    }
    list.sort_by_key(|(search, _)| std::cmp::Reverse(search.len()));
    let mut out = Vec::new();
    let mut position = 0;
    while position < text.len() {
        match list.iter().find(|(search, _)| text[position..].starts_with(search)) {
            Some((search, replacement)) => {
                out.extend_from_slice(&interp.to_string(replacement)?);
                position += search.len();
            }
            None => {
                out.push(text[position]);
                position += 1;
            }
        }
    }
    Ok(Value::str(out))
}
