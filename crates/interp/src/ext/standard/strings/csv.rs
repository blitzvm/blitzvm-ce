//! `str_getcsv`, and the CSV record parser that `fgetcsv` can share.
//!
//! Close translation of PHP 8.6's `ext/standard/file.c` (php_fgetcsv)`. Source: php-src; authors:
//! The PHP Group and Contributors, Rasmus Lerdorf and others; licence: Modified BSD
//! (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("str_getcsv", str_getcsv);
}

/// The characters that shape a CSV record.
pub(crate) struct Dialect {
    pub delimiter: u8,
    pub enclosure: u8,
    /// `None` when the escape argument is the empty string.
    pub escape: Option<u8>,
}

fn str_getcsv(interp: &Interp, args: &mut Args) -> Result<Value> {
    let single = |index: usize, name: &str, default: u8| {
        if index >= args.len() {
            return Ok(default);
        }
        match args.str(index).as_slice() {
            &[c] => Ok(c),
            _ => Err(interp.value_error(format!(
                "str_getcsv(): Argument #{} (${name}) must be a single character",
                index + 1
            ))),
        }
    };
    let delimiter = single(1, "separator", b',')?;
    let enclosure = single(2, "enclosure", b'"')?;
    let escape = if args.len() > 3 {
        match args.str(3).as_slice() {
            [] => None,
            &[c] => Some(c),
            _ => {
                return Err(interp.value_error("str_getcsv(): Argument #4 ($escape) must be empty or a single character"));
            }
        }
    } else {
        interp.deprecated("str_getcsv(): the $escape parameter must be provided as its default value will change")?;
        Some(b'\\')
    };
    let dialect = Dialect { delimiter, enclosure, escape };
    Ok(Value::array(fields_array(parse_record(&args.str(0), &dialect, || None))))
}

/// The record as PHP returns it: a blank line is `[null]`.
pub(crate) fn fields_array(fields: Option<Vec<Vec<u8>>>) -> Array {
    match fields {
        Some(fields) => Array::from_values(fields.into_iter().map(Value::str)),
        None => Array::from_values([Value::Null]),
    }
}

/// The length of a line without its `\n`, `\r` or `\r\n`.
fn without_line_end(line: &[u8]) -> usize {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line).len()
}

/// Splits one record into fields; `None` for a blank line. `next_line` gives
/// the following line when an enclosed field goes on past the end of one.
pub(crate) fn parse_record(
    first_line: &[u8],
    dialect: &Dialect,
    mut next_line: impl FnMut() -> Option<Vec<u8>>,
) -> Option<Vec<Vec<u8>>> {
    let mut line = first_line.to_vec();
    let mut end = without_line_end(&line);
    let mut pos = 0;
    let mut fields = Vec::new();
    loop {
        // Blanks before an opening enclosure are skipped.
        if pos < end {
            let mut start = pos;
            while start < line.len()
                && line[start] != dialect.delimiter
                && matches!(line[start], b' ' | b'\t'..=b'\r')
            {
                start += 1;
            }
            if start < end && line[start] == dialect.enclosure {
                pos = start;
            }
        }
        if fields.is_empty() && pos == end {
            return None;
        }

        let mut field = Vec::new();
        if pos < end && line[pos] == dialect.enclosure {
            pos += 1;
            let mut copied = pos;
            // PHP reads the NUL ending its buffer once when the opening
            // enclosure is the last byte, and an escape of "\0" keeps it.
            if pos == line.len() && dialect.escape == Some(0) {
                field.push(0);
            }
            let mut escaped = false;
            // An enclosure was seen: it closes the field or is doubled.
            let mut quote = false;
            loop {
                if pos < end {
                    let c = line[pos];
                    if escaped {
                        pos += 1;
                        escaped = false;
                    } else if quote {
                        if c != dialect.enclosure {
                            field.extend_from_slice(&line[copied..pos - 1]);
                            copied = pos;
                            break;
                        }
                        field.extend_from_slice(&line[copied..pos]);
                        pos += 1;
                        copied = pos;
                        quote = false;
                    } else {
                        if c == dialect.enclosure {
                            quote = true;
                        } else if Some(c) == dialect.escape {
                            escaped = true;
                        }
                        pos += 1;
                    }
                    continue;
                }
                // The line is used up.
                if quote {
                    field.extend_from_slice(&line[copied..pos - 1]);
                    copied = pos;
                    break;
                }
                if escaped {
                    field.extend_from_slice(&line[copied..pos]);
                    copied = pos;
                    escaped = false;
                }
                if copied != end {
                    field.extend_from_slice(&line[copied..pos]);
                    copied = pos;
                }
                field.extend_from_slice(&line[end..]);
                let Some(more) = next_line() else {
                    break;
                };
                line = more;
                end = without_line_end(&line);
                (pos, copied) = (0, 0);
            }
            // Whatever follows the closing enclosure belongs to the field.
            while pos < end && line[pos] != dialect.delimiter {
                pos += 1;
            }
            field.extend_from_slice(&line[copied.min(pos)..pos]);
            fields.push(field);
        } else {
            let start = pos;
            while pos < end && line[pos] != dialect.delimiter {
                pos += 1;
            }
            field.extend_from_slice(&line[start..pos]);
            field.truncate(without_line_end(&field));
            fields.push(field);
        }

        if pos >= end {
            return Some(fields);
        }
        pos += 1;
    }
}
