//! `preg_replace`, `preg_filter`, `preg_replace_callback` and
//! `preg_replace_callback_array`.
//!
//! Follows `ext/pcre/php_pcre.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::groups::match_array;
use super::pattern::{self, Search};
use super::{PregError, State};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Str, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("preg_replace", preg_replace);
    table.add("preg_filter", preg_filter);
    table.add("preg_replace_callback", preg_replace_callback);
    table.add("preg_replace_callback_array", preg_replace_callback_array);
}

/// What takes the place of a match.
#[derive(Clone, Copy)]
enum Replacement<'a> {
    /// A string with references to groups.
    Text(&'a [u8]),
    /// What a callback returns for the array of groups, made with these flags.
    Callback(&'a Value, i64),
}

/// The settings of one call, and the replacements counted so far.
struct Replacer<'a> {
    interp: &'a Interp,
    function: String,
    /// A negative limit is none.
    limit: i64,
    count: i64,
}

impl Replacer<'_> {
    /// One pattern over one subject. `None` is a failed pattern or match.
    fn one(&mut self, source: &[u8], replacement: Replacement, subject: &Str) -> Result<Option<Str>> {
        let Some(compiled) = pattern::compile(self.interp, &self.function, source)? else {
            return Ok(None);
        };
        let state = self.interp.state::<State>();
        state.last_error.set(PregError::None);
        let mut search = Search::new(compiled, subject, 0);
        let mut out = Vec::new();
        let mut copied = 0;
        let mut left = self.limit;
        let mut replaced = false;
        while left != 0 {
            let count = match search.next(self.interp) {
                Ok(Some(count)) => count,
                Ok(None) => break,
                Err(error) => {
                    state.last_error.set(error);
                    return Ok(None);
                }
            };
            let (start, end) = search.pair(0);
            if end < start || start < copied {
                state.last_error.set(PregError::Internal);
                return Ok(None);
            }
            self.count += 1;
            left -= 1;
            replaced = true;
            out.extend_from_slice(&subject[copied..start]);
            match replacement {
                Replacement::Text(text) => expand(&mut out, text, &search, count),
                Replacement::Callback(callback, flags) => {
                    let groups = Value::array(match_array(&search, count, flags));
                    let result = self.interp.call_value(callback, vec![groups])?;
                    let text = self.interp.to_string(&result)?;
                    out.extend_from_slice(&text);
                    // The callback may have run other patterns.
                    state.last_error.set(PregError::None);
                }
            }
            copied = end;
        }
        if !replaced {
            return Ok(Some(subject.clone()));
        }
        out.extend_from_slice(&subject[copied..]);
        // The string holds no more memory than its bytes, as `memory_get_usage`
        // shows.
        out.shrink_to_fit();
        Ok(Some(Rc::new(out)))
    }

    /// Several patterns one after the other, each with its own replacement
    /// string or all with the same.
    fn all(&mut self, patterns: &Value, replacement: &Value, subject: Str) -> Result<Option<Str>> {
        let Value::Array(patterns) = patterns else {
            let source = self.interp.to_string(patterns)?;
            let text = self.interp.to_string(replacement)?;
            return self.one(&source, Replacement::Text(&text), &subject);
        };
        let mut texts = match replacement {
            Value::Array(texts) => Some(texts.values().collect::<Vec<_>>().into_iter()),
            _ => None,
        };
        let mut subject = subject;
        for pattern in patterns.values() {
            let source = self.interp.to_string(&pattern)?;
            // Patterns beyond the last replacement delete what they match.
            let text = match &mut texts {
                Some(texts) => match texts.next() {
                    Some(value) => self.interp.to_string(&value)?,
                    None => Str::default(),
                },
                None => self.interp.to_string(replacement)?,
            };
            let Some(result) = self.one(&source, Replacement::Text(&text), &subject)? else {
                return Ok(None);
            };
            subject = result;
        }
        Ok(Some(subject))
    }

    /// Several patterns one after the other with the same callback.
    fn all_with(&mut self, patterns: &Value, callback: &Value, flags: i64, subject: Str) -> Result<Option<Str>> {
        let replacement = Replacement::Callback(callback, flags);
        let Value::Array(patterns) = patterns else {
            let source = self.interp.to_string(patterns)?;
            return self.one(&source, replacement, &subject);
        };
        let mut subject = subject;
        for pattern in patterns.values() {
            let source = self.interp.to_string(&pattern)?;
            let Some(result) = self.one(&source, replacement, &subject)? else {
                return Ok(None);
            };
            subject = result;
        }
        Ok(Some(subject))
    }
}

/// Appends the replacement string, filling in `$1`, `${1}` and `\1`.
fn expand(out: &mut Vec<u8>, text: &[u8], search: &Search, count: usize) {
    let mut i = 0;
    let mut last = 0;
    while i < text.len() {
        let c = text[i];
        if c == b'\\' || c == b'$' {
            // A backslash before either makes it an ordinary character.
            if last == b'\\' {
                out.pop();
                out.push(c);
                i += 1;
                last = 0;
                continue;
            }
            if let Some((group, length)) = reference(&text[i..]) {
                if group < count
                    && let Some((start, end)) = search.range(group)
                {
                    out.extend_from_slice(&search.subject[start..end]);
                }
                i += length;
                continue;
            }
        }
        out.push(c);
        i += 1;
        last = c;
    }
}

/// The group a reference at the start of `text` names, and its length.
fn reference(text: &[u8]) -> Option<(usize, usize)> {
    let braced = text.starts_with(b"${");
    let mut i = if braced { 2 } else { 1 };
    let mut group = usize::from(text.get(i)?.checked_sub(b'0').filter(|&d| d < 10)?);
    i += 1;
    if let Some(&d @ b'0'..=b'9') = text.get(i) {
        group = group * 10 + usize::from(d - b'0');
        i += 1;
    }
    if braced {
        if text.get(i) != Some(&b'}') {
            return None;
        }
        i += 1;
    }
    Some((group, i))
}

fn store_count(args: &mut Args, index: usize, count: i64) {
    if args.len() > index {
        let old = args.cell(index).replace(Value::Int(count));
        drop(old);
    }
}

fn replacer<'a>(interp: &'a Interp, args: &Args, limit: usize) -> Replacer<'a> {
    Replacer { interp, function: args.function.name.clone(), limit: args.int_or(limit, -1), count: 0 }
}

/// Applies `replace` to a subject or to each of an array of them, keeping the
/// keys. Failed subjects are left out; with `filter` also unchanged ones.
fn over_subjects(
    replacer: &mut Replacer,
    subject: &Value,
    filter: bool,
    mut replace: impl FnMut(&mut Replacer, Str) -> Result<Option<Str>>,
) -> Result<Value> {
    let mut apply = |replacer: &mut Replacer, text: Str| -> Result<Option<Value>> {
        let before = replacer.count;
        let result = replace(replacer, text)?;
        Ok(result.filter(|_| !filter || replacer.count > before).map(Value::String))
    };
    let Value::Array(subjects) = subject else {
        let text = replacer.interp.to_string(subject)?;
        return Ok(apply(replacer, text)?.unwrap_or_default());
    };
    let mut results = Array::new();
    let mut thrown = None;
    for (key, value) in subjects.pairs() {
        // A subject that is no string ends the loop.
        let text = replacer.interp.to_string(&value)?;
        // After an exception PHP goes on to the other subjects, which are
        // still turned into strings, but calls nothing more
        // (php_preg_replace_func_impl).
        if thrown.is_some() {
            continue;
        }
        match apply(replacer, text) {
            Ok(Some(result)) => {
                results.set(key, result);
            }
            Ok(None) => {}
            Err(error) => thrown = Some(error),
        }
    }
    match thrown {
        Some(error) => Err(error),
        None => Ok(Value::array(results)),
    }
}

fn preg_replace(interp: &Interp, args: &mut Args) -> Result<Value> {
    replace_text(interp, args, false)
}

fn preg_filter(interp: &Interp, args: &mut Args) -> Result<Value> {
    replace_text(interp, args, true)
}

fn replace_text(interp: &Interp, args: &mut Args, filter: bool) -> Result<Value> {
    let patterns = args.get(0);
    let replacement = args.get(1);
    let subject = args.get(2);
    let mut replacer = replacer(interp, args, 3);
    if matches!(replacement, Value::Array(_)) && !matches!(patterns, Value::Array(_)) {
        return Err(interp.type_error(format!(
            "{}(): Argument #1 ($pattern) must be of type array when argument #2 ($replacement) is an array, \
             string given",
            replacer.function
        )));
    }
    let result = over_subjects(&mut replacer, &subject, filter, |replacer, subject| {
        replacer.all(&patterns, &replacement, subject)
    })?;
    store_count(args, 4, replacer.count);
    Ok(result)
}

fn preg_replace_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    let patterns = args.get(0);
    let callback = args.get(1);
    let subject = args.get(2);
    let flags = args.int_or(5, 0);
    let mut replacer = replacer(interp, args, 3);
    let result = over_subjects(&mut replacer, &subject, false, |replacer, subject| {
        replacer.all_with(&patterns, &callback, flags, subject)
    })?;
    store_count(args, 4, replacer.count);
    Ok(result)
}

fn preg_replace_callback_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let patterns = args.array(0);
    let mut subject = args.get(1);
    let flags = args.int_or(4, 0);
    let mut replacer = replacer(interp, args, 2);
    for (key, callback) in patterns.pairs() {
        let Key::Str(source) = key else {
            return Err(interp.type_error(
                "preg_replace_callback_array(): Argument #1 ($pattern) must contain only string patterns as keys",
            ));
        };
        if interp.resolve_callable(&callback)?.is_err() {
            return Err(interp.type_error(
                "preg_replace_callback_array(): Argument #1 ($pattern) must contain only valid callbacks",
            ));
        }
        let replacement = Replacement::Callback(&callback, flags);
        subject = over_subjects(&mut replacer, &subject, false, |replacer, subject| {
            replacer.one(&source, replacement, &subject)
        })?;
        // A failed single subject ends it all, with no count.
        if subject.is_null() {
            return Ok(Value::Null);
        }
    }
    store_count(args, 3, replacer.count);
    Ok(subject)
}
