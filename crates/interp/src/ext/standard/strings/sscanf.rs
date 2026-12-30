//! `sscanf`; `scan` is also what `fscanf` needs for one line.
//!
//! Close translation of PHP 8.6's `ext/standard/scanf.c`. Source: php-src; authors:
//! The PHP Group and Contributors, Clayton Collie; licence: Modified BSD
//! (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.
//! scanf.c is itself derived from Tcl 8.3.0 (scan command), copyright the
//! Regents of the University of California, Sun Microsystems, Inc., Scriptics
//! Corporation and other parties; its terms are in THIRD_PARTY_NOTICES.md.

mod format;
mod number;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use format::{is_space, CharSet, Format};

pub fn register(table: &mut Table) {
    table.add("sscanf", sscanf);
}

fn sscanf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (input, format) = (args.str(0), args.str(1));
    scan_into(interp, &input, &format, args, 2)
}

/// Scans `input` and gives the values to the by-reference arguments from
/// `first_variable` on, or returns them as an array if there are none.
pub(crate) fn scan_into(
    interp: &Interp,
    input: &[u8],
    format: &[u8],
    args: &mut Args,
    first_variable: usize,
) -> Result<Value> {
    let variables = args.len().saturating_sub(first_variable);
    let total = format::validate(interp, format, variables)?;
    let scanned = scan(input, format);

    if variables > 0 {
        for (index, value) in scanned.values {
            args.cell(first_variable + index).replace(value);
        }
        let count = if scanned.ended_early { -1 } else { scanned.conversions };
        return Ok(Value::Int(count));
    }
    if scanned.ended_early {
        return Ok(Value::Null);
    }
    let mut result = Array::from_values(std::iter::repeat_n(Value::Null, total));
    for (index, value) in scanned.values {
        result.set(Key::Int(index as i64), value);
    }
    Ok(Value::array(result))
}

struct Scanned {
    /// Which variable gets what.
    values: Vec<(usize, Value)>,
    conversions: i64,
    /// The input ran out before the first conversion.
    ended_early: bool,
}

/// Matches `input` against a format that has been validated. Both end at a NUL.
fn scan(input: &[u8], format: &[u8]) -> Scanned {
    let input = input.split(|&b| b == 0).next().unwrap_or_default();
    let mut format = Format::new(format);
    let mut scanned = Scanned { values: Vec::new(), conversions: 0, ended_early: false };
    // The read position in the input and the variable to assign next.
    let mut pos = 0;
    let mut variable = 0;
    let mut underflow = false;

    while let Some(c) = format.next() {
        // White space in the format skips white space in the input.
        if is_space(c) {
            while input.get(pos).copied().is_some_and(is_space) {
                pos += 1;
            }
            continue;
        }
        let literal = if c != b'%' {
            Some(c)
        } else if format.peek() == Some(b'%') {
            format.next();
            Some(b'%')
        } else {
            None
        };
        if let Some(literal) = literal {
            match input.get(pos) {
                None => underflow = true,
                Some(&found) if found == literal => {
                    pos += 1;
                    continue;
                }
                Some(_) => {}
            }
            break;
        }

        let conversion = format.conversion();
        if let Some(index) = conversion.position {
            variable = index;
        }
        let mut assign = |value: Value| {
            if !conversion.suppressed {
                scanned.values.push((variable, value));
                variable += 1;
            }
        };

        // `%n` reports the position and needs no input.
        if conversion.kind == b'n' {
            assign(Value::Int(pos as i64));
            scanned.conversions += 1;
            continue;
        }
        if pos >= input.len() {
            underflow = true;
            break;
        }
        if !matches!(conversion.kind, b'c' | b'[') {
            while input.get(pos).copied().is_some_and(is_space) {
                pos += 1;
            }
            if pos >= input.len() {
                underflow = true;
                break;
            }
        }

        let rest = &input[pos..];
        let width = conversion.width;
        match conversion.kind {
            b's' | b'c' => {
                // `%c` is one character unless a width says otherwise.
                let width = match width {
                    0 if conversion.kind == b'c' => 1,
                    0 => usize::MAX,
                    w => w,
                };
                let length = rest.iter().take(width).take_while(|&&b| !is_space(b)).count();
                assign(Value::str(&rest[..length]));
                pos += length;
            }
            b'[' => {
                let set = CharSet::read(&mut format);
                let width = if width == 0 { usize::MAX } else { width };
                let length = rest.iter().take(width).take_while(|&&b| set.contains(b)).count();
                if length == 0 {
                    break;
                }
                assign(Value::str(&rest[..length]));
                pos += length;
            }
            b'f' | b'e' | b'E' | b'g' => match number::float(rest, width) {
                Ok((value, length)) => {
                    assign(Value::Float(value));
                    pos += length;
                }
                Err(at_end) => {
                    underflow |= at_end;
                    break;
                }
            },
            kind => match number::integer(rest, width, kind) {
                Ok((value, length)) => {
                    assign(value);
                    pos += length;
                }
                Err(at_end) => {
                    underflow |= at_end;
                    break;
                }
            },
        }
        scanned.conversions += 1;
    }
    scanned.ended_early = underflow && scanned.conversions == 0;
    scanned
}
