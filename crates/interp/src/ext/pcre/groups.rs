//! The arrays of matched groups that `preg_match`, `preg_match_all` and the
//! callback functions hand out.
//!
//! Follows `ext/pcre/php_pcre.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::pattern::Search;
use blitz_runtime::{Array, Key, Str, Value};

pub const OFFSET_CAPTURE: i64 = 1 << 8;
pub const UNMATCHED_AS_NULL: i64 = 1 << 9;

/// One group as an entry: the text, or with PREG_OFFSET_CAPTURE the text and
/// its offset. `range` is `None` for a group that took no part.
pub fn group_value(subject: &[u8], range: Option<(usize, usize)>, flags: i64) -> Value {
    let (text, offset) = match range {
        Some((start, end)) => (Value::str(&subject[start..end]), start as i64),
        None if flags & UNMATCHED_AS_NULL != 0 => (Value::Null, -1),
        None => (Value::str(Vec::new()), -1),
    };
    if flags & OFFSET_CAPTURE != 0 {
        Value::array(Array::from_values([text, Value::Int(offset)]))
    } else {
        text
    }
}

/// Sets a group under its name. A group that did not match leaves what another
/// group of the same name has put there.
fn add_named(array: &mut Array, name: &Str, value: &Value, unmatched: bool) {
    let key = Key::Str(name.clone());
    if !unmatched || !array.contains_key(&key) {
        array.set(key, value.clone());
    }
}

/// The groups of the current match, which sets `count` pairs, with (*MARK).
pub fn match_array(search: &Search, count: usize, flags: i64) -> Array {
    let mut array = Array::new();
    // Trailing groups that took no part are listed only as null.
    let listed = if flags & UNMATCHED_AS_NULL != 0 { search.pattern.groups() } else { count };
    for index in 0..listed {
        let range = if index < count { search.range(index) } else { None };
        let value = group_value(search.subject, range, flags);
        if let Some(name) = &search.pattern.names[index] {
            add_named(&mut array, name, &value, range.is_none());
        }
        array.push(value);
    }
    if let Some(mark) = search.mark() {
        array.set_str("MARK", Value::str(mark));
    }
    array
}
