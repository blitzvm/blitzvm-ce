//! Reading and checking the format string of `sscanf`.
//!
//! Follows `ext/standard/scanf.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::control::Result;
use crate::interp::Interp;
use std::collections::HashMap;

/// The largest `%n$` position allowed without variables.
const MAX_POSITION: usize = 0xff;

pub fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t'..=b'\r')
}

/// What follows a `%`: `[*|n$][width][l|L|h]kind`.
pub struct Conversion {
    pub suppressed: bool,
    /// The variable of a `%n$`, counted from 0.
    pub position: Option<usize>,
    pub width: usize,
    /// The conversion letter, 0 if the format ends.
    pub kind: u8,
}

pub struct Format<'a> {
    text: &'a [u8],
    pos: usize,
}

impl<'a> Format<'a> {
    pub fn new(text: &'a [u8]) -> Format<'a> {
        Format { text: text.split(|&b| b == 0).next().unwrap_or_default(), pos: 0 }
    }

    pub fn next(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    pub fn peek(&self) -> Option<u8> {
        self.text.get(self.pos).copied()
    }

    fn number(&mut self) -> Option<usize> {
        let mut number = None;
        while let Some(digit) = self.peek().filter(u8::is_ascii_digit) {
            let so_far: usize = number.unwrap_or(0);
            number = Some(so_far.saturating_mul(10).saturating_add(usize::from(digit - b'0')));
            self.pos += 1;
        }
        number
    }

    pub fn conversion(&mut self) -> Conversion {
        let mut conversion = Conversion { suppressed: false, position: None, width: 0, kind: 0 };
        if self.peek() == Some(b'*') {
            conversion.suppressed = true;
            self.pos += 1;
        }
        let mut number = self.number();
        if !conversion.suppressed
            && let Some(position) = number
            && self.peek() == Some(b'$')
        {
            self.pos += 1;
            conversion.position = Some(position.saturating_sub(1));
            if position == 0 {
                conversion.position = Some(usize::MAX);
            }
            number = self.number();
        }
        conversion.width = number.unwrap_or(0);
        if matches!(self.peek(), Some(b'l' | b'L' | b'h')) {
            self.pos += 1;
        }
        conversion.kind = self.next().unwrap_or(0);
        conversion
    }
}

/// The characters of a `[...]` conversion.
pub struct CharSet {
    excluded: bool,
    /// Ranges, a single character being a range of one. C's `char` is signed.
    ranges: Vec<(i8, i8)>,
}

impl CharSet {
    /// Reads from after `[` to the closing `]`.
    pub fn read(format: &mut Format) -> CharSet {
        let excluded = format.peek() == Some(b'^');
        if excluded {
            format.pos += 1;
        }
        let mut members = Vec::new();
        // A `]` right at the start is a member.
        if format.peek() == Some(b']') {
            members.push(b']');
            format.pos += 1;
        }
        while let Some(c) = format.next() {
            if c == b']' {
                break;
            }
            members.push(c);
        }

        let mut ranges = Vec::new();
        let mut i = 0;
        while i < members.len() {
            let start = members[i] as i8;
            // `a-z` is a range; a `-` first or last stands for itself.
            if members.get(i + 1) == Some(&b'-') && i + 2 < members.len() {
                let end = members[i + 2] as i8;
                ranges.push((start.min(end), start.max(end)));
                i += 3;
            } else {
                ranges.push((start, start));
                i += 1;
            }
        }
        CharSet { excluded, ranges }
    }

    pub fn contains(&self, c: u8) -> bool {
        let c = c as i8;
        self.ranges.iter().any(|&(low, high)| low <= c && c <= high) != self.excluded
    }
}

/// Checks the format against the number of variables, which may be 0, and
/// returns how many values it assigns.
pub fn validate(interp: &Interp, format: &[u8], variables: usize) -> Result<usize> {
    let mut format = Format::new(format);
    let (mut positional, mut sequential) = (false, false);
    let mut next = 0usize;
    let mut highest_position = 0;
    let mut assigned: HashMap<usize, u32> = HashMap::new();

    while let Some(c) = format.next() {
        if c != b'%' {
            continue;
        }
        if format.peek() == Some(b'%') {
            format.next();
            continue;
        }
        let conversion = format.conversion();
        let mut bad_index = false;
        if !conversion.suppressed {
            match conversion.position {
                Some(position) => {
                    positional = true;
                    let limit = if variables > 0 { variables } else { MAX_POSITION };
                    if !sequential && position >= limit {
                        return Err(interp.value_error("\"%n$\" argument index out of range"));
                    }
                    if variables == 0 {
                        highest_position = highest_position.max(position.saturating_add(1));
                    }
                    next = position;
                }
                None => sequential = true,
            }
            if positional && sequential {
                return Err(interp.value_error("cannot mix \"%\" and \"%n$\" conversion specifiers"));
            }
            bad_index = variables > 0 && next >= variables;
        }
        if bad_index {
            let message = if positional {
                "\"%n$\" argument index out of range"
            } else {
                "Different numbers of variable names and field specifiers"
            };
            return Err(interp.value_error(message));
        }
        match conversion.kind {
            b'n' | b'd' | b'D' | b'i' | b'o' | b'x' | b'X' | b'u' | b'f' | b'e' | b'E' | b'g' | b's' | b'c' => {}
            b'[' => {
                if !skip_set(&mut format) {
                    return Err(interp.value_error("Unmatched [ in format string"));
                }
            }
            other => {
                let mut message = b"Bad scan conversion character \"".to_vec();
                // The NUL that ends the format is named too.
                message.push(other);
                message.push(b'"');
                return Err(interp.value_error(message));
            }
        }
        if !conversion.suppressed {
            *assigned.entry(next).or_default() += 1;
            next += 1;
        }
    }

    let total = if variables > 0 {
        variables
    } else if highest_position > 0 {
        highest_position
    } else {
        next
    };
    for index in 0..total {
        match assigned.get(&index) {
            Some(&times) if times > 1 => {
                return Err(interp.value_error("Variable is assigned by multiple \"%n$\" conversion specifiers"));
            }
            None if highest_position == 0 => {
                return Err(interp.value_error("Variable is not assigned by any conversion specifiers"));
            }
            _ => {}
        }
    }
    Ok(total)
}

/// Steps over a set; `false` if it has no closing `]`.
fn skip_set(format: &mut Format) -> bool {
    if format.peek() == Some(b'^') {
        format.pos += 1;
    }
    if format.peek() == Some(b']') {
        format.pos += 1;
    }
    while let Some(c) = format.next() {
        if c == b']' {
            return true;
        }
    }
    false
}
