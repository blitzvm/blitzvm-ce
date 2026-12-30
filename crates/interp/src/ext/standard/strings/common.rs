//! Helpers shared by several string functions.
//!
//! Follows `ext/standard/string.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

/// The position of `needle` in `haystack` at or after `from`.
pub fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let last = haystack.len().checked_sub(needle.len())?;
    (from..=last).find(|&i| haystack[i..].starts_with(needle))
}

/// A set of bytes given the way `trim` takes it: single bytes and ranges such
/// as `a..z`. A malformed range is warned about and its bytes are skipped.
pub fn char_mask(interp: &Interp, function: &str, list: &[u8]) -> Result<[bool; 256]> {
    let mut mask = [false; 256];
    let mut i = 0;
    while i < list.len() {
        let byte = list[i];
        if i + 3 < list.len() && list[i + 1] == b'.' && list[i + 2] == b'.' && list[i + 3] >= byte {
            for c in byte..=list[i + 3] {
                mask[c as usize] = true;
            }
            i += 3;
        } else if i + 1 < list.len() && byte == b'.' && list[i + 1] == b'.' {
            let problem = if i == 0 {
                "Invalid '..'-range, no character to the left of '..'"
            } else if i + 2 >= list.len() {
                "Invalid '..'-range, no character to the right of '..'"
            } else if list[i - 1] > list[i + 2] {
                "Invalid '..'-range, '..'-range needs to be incrementing"
            } else {
                "Invalid '..'-range"
            };
            interp.warning(format!("{function}(): {problem}"))?;
        } else {
            mask[byte as usize] = true;
        }
        i += 1;
    }
    Ok(mask)
}

/// The values of an argument that is a string or an array of them.
pub fn strings_of(interp: &Interp, value: &Value) -> Result<Vec<Vec<u8>>> {
    match value {
        Value::Array(array) => array.values().map(|v| Ok(interp.to_string(&v)?.to_vec())).collect(),
        other => Ok(vec![interp.to_string(other)?.to_vec()]),
    }
}
