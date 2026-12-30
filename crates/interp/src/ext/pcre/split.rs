//! `preg_split` and `preg_grep`.
//!
//! Follows `ext/pcre/php_pcre.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::groups::{group_value, OFFSET_CAPTURE};
use super::pattern::{self, Search};
use super::{PregError, State};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

const NO_EMPTY: i64 = 1;
const DELIM_CAPTURE: i64 = 2;
const SPLIT_OFFSET_CAPTURE: i64 = 4;
const GREP_INVERT: i64 = 1;

pub fn register(table: &mut Table) {
    table.add("preg_split", preg_split);
    table.add("preg_grep", preg_grep);
}

fn preg_split(interp: &Interp, args: &mut Args) -> Result<Value> {
    let source = args.str(0);
    let subject = args.str(1);
    let mut limit = args.int_or(2, -1);
    let flags = args.int_or(3, 0);
    let Some(compiled) = pattern::compile(interp, "preg_split", &source)? else {
        return Ok(Value::Bool(false));
    };
    let state = interp.state::<State>();
    state.last_error.set(PregError::None);
    // Zero is no limit, as -1 is.
    if limit == 0 {
        limit = -1;
    }
    let no_empty = flags & NO_EMPTY != 0;
    let offsets = if flags & SPLIT_OFFSET_CAPTURE != 0 { OFFSET_CAPTURE } else { 0 };
    let part = |start: usize, end: usize| group_value(&subject, Some((start, end)), offsets);

    let mut parts = Array::new();
    let mut last = 0;
    if limit == -1 || limit > 1 {
        let mut search = Search::new(compiled, &subject, 0);
        while limit == -1 || limit > 1 {
            let count = match search.next(interp) {
                Ok(Some(count)) => count,
                Ok(None) => break,
                Err(error) => {
                    state.last_error.set(error);
                    return Ok(Value::Bool(false));
                }
            };
            let (start, end) = search.pair(0);
            if end < start || start < last {
                state.last_error.set(PregError::Internal);
                return Ok(Value::Bool(false));
            }
            if !no_empty || start != last {
                parts.push(part(last, start));
                if limit != -1 {
                    limit -= 1;
                }
            }
            if flags & DELIM_CAPTURE != 0 {
                for index in 1..count {
                    let range = search.range(index);
                    if no_empty && range.is_none_or(|(a, b)| a == b) {
                        continue;
                    }
                    parts.push(group_value(&subject, range, offsets));
                }
            }
            last = end;
        }
    }
    if !no_empty || last < subject.len() {
        parts.push(part(last, subject.len()));
    }
    Ok(Value::array(parts))
}

/// The entries that match, or with PREG_GREP_INVERT those that do not.
fn preg_grep(interp: &Interp, args: &mut Args) -> Result<Value> {
    let source = args.str(0);
    let input = args.array(1);
    let flags = args.int_or(2, 0);
    let Some(compiled) = pattern::compile(interp, "preg_grep", &source)? else {
        return Ok(Value::Bool(false));
    };
    let state = interp.state::<State>();
    state.last_error.set(PregError::None);
    let mut found = Array::new();
    for (key, slot) in input.iter() {
        let subject = interp.to_string(&slot.get())?;
        match Search::new(compiled.clone(), &subject, 0).next(interp) {
            Ok(matched) => {
                if matched.is_some() == (flags & GREP_INVERT == 0) {
                    // A reference stays one.
                    found.set_slot(key.clone(), slot.clone());
                }
            }
            Err(error) => {
                state.last_error.set(error);
                return Ok(Value::Bool(false));
            }
        }
    }
    Ok(Value::array(found))
}
