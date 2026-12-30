//! `unpack`: `code[count]name/...` turns bytes into an array.
//!
//! Follows `ext/standard/pack.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::codes::{self, Kind, Order};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};

/// One entry of the format.
struct Entry<'a> {
    code: u8,
    kind: Kind,
    order: Order,
    /// `None` for `*`.
    count: Option<i64>,
    name: &'a [u8],
}

pub fn unpack(interp: &Interp, args: &mut Args) -> Result<Value> {
    let format = args.str(0);
    let data = args.str(1);
    let Some(input) = usize::try_from(args.int(2)).ok().and_then(|offset| data.get(offset..)) else {
        return Err(interp.value_error("unpack(): Argument #3 ($offset) must be contained in argument #2 ($data)"));
    };

    let mut result = Array::new();
    let mut reader = Reader { interp, input, pos: 0 };
    let mut pos = 0;
    while pos < format.len() {
        let code = format[pos];
        pos += 1;
        let modifier = codes::modifier(&format, &mut pos);
        let mut count = Some(1);
        if format.get(pos).is_some_and(u8::is_ascii_digit) {
            let number = codes::number(&format, &mut pos);
            let Ok(number) = i32::try_from(number) else {
                interp.warning(format!("unpack(): Type {}: integer overflow", char::from(code)))?;
                return Ok(Value::Bool(false));
            };
            count = Some(i64::from(number));
        } else if format.get(pos) == Some(&b'*') {
            count = None;
            pos += 1;
        }
        let name_length = format[pos..].iter().position(|&b| b == b'/').unwrap_or(format.len() - pos);
        let name = &format[pos..pos + name_length.min(200)];
        pos += name_length + 1;

        let Some(kind) = codes::kind(code) else {
            return Err(interp.value_error(format!("Invalid format type {}", char::from(code))));
        };
        let order = codes::order(interp, code, modifier)?;
        if !reader.entry(Entry { code, kind, order, count, name }, &mut result)? {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::array(result))
}

struct Reader<'a> {
    interp: &'a Interp,
    input: &'a [u8],
    pos: i64,
}

impl Reader<'_> {
    fn warn(&self, code: u8, text: &str) -> Result<()> {
        self.interp.warning(format!("unpack(): Type {}: {text}", char::from(code)))
    }

    /// Reads all repetitions of one entry; `false` when the input is too short.
    fn entry(&mut self, entry: Entry, result: &mut Array) -> Result<bool> {
        let Entry { code, kind, order, count, name } = entry;
        // The bytes one repetition takes; -1 is "all the rest" for strings.
        let mut size: i64 = match kind {
            Kind::Back => -1,
            Kind::Absolute => 0,
            Kind::Text => count.unwrap_or(-1),
            Kind::Hex => match count {
                Some(digits) if digits > 0 => (digits + 1) / 2,
                other => other.unwrap_or(-1),
            },
            Kind::Skip => 1,
            Kind::Int(width) | Kind::Float(width) => width as i64,
        };
        let repetitions = match kind {
            Kind::Text | Kind::Hex => Some(1),
            Kind::Back if count.is_none() => {
                self.warn(code, "'*' ignored")?;
                Some(1)
            }
            _ => count,
        };

        let length = self.input.len() as i64;
        let mut i = 0;
        while repetitions != Some(i) {
            if self.pos + size > length {
                if repetitions.is_none() {
                    break;
                }
                let left = length - self.pos;
                let were = if left == 1 { "was" } else { "were" };
                self.warn(code, &format!("not enough input values, need {size} values but only {left} {were} provided"))?;
                return Ok(false);
            }

            let start = usize::try_from(self.pos).unwrap_or(0);
            let rest = &self.input[start.min(self.input.len())..];
            let mut last = false;
            let value = match kind {
                Kind::Text => {
                    let take = usize::try_from(size).map_or(rest.len(), |s| s.min(rest.len()));
                    size = take as i64;
                    Some(Value::str(string_value(code, &rest[..take])))
                }
                Kind::Hex => {
                    if size > i64::from(i32::MAX / 2) {
                        return Err(self.interp.value_error(format!(
                            "unpack(): Argument #1 ($format) repeater must be less than or equal to {}",
                            i32::MAX / 2
                        )));
                    }
                    Some(Value::str(hex_digits(code, rest, size, count)))
                }
                Kind::Int(width) => {
                    let number = codes::read_int(&rest[..width], order);
                    // Lower-case codes are signed.
                    let unused = 64 - 8 * width as u32;
                    let signed = matches!(code, b'c' | b's' | b'i' | b'l' | b'q');
                    let number = if signed { ((number << unused) as i64) >> unused } else { number as i64 };
                    Some(Value::Int(number))
                }
                Kind::Float(width) => {
                    let bits = codes::read_int(&rest[..width], order);
                    let number = if width == 4 { f64::from(f32::from_bits(bits as u32)) } else { f64::from_bits(bits) };
                    Some(Value::Float(number))
                }
                Kind::Skip | Kind::Back => None,
                Kind::Absolute => {
                    match repetitions {
                        Some(target) if target <= length => self.pos = target,
                        // `@*` goes before the start, which warns below.
                        None => self.pos = -1,
                        Some(_) => self.warn(code, "outside of string")?,
                    }
                    last = true;
                    None
                }
            };
            if let Some(value) = value {
                result.set(key(name, repetitions, i), value);
            }

            self.pos += size;
            if self.pos < 0 {
                if size != -1 {
                    self.warn(code, "outside of string")?;
                }
                self.pos = 0;
            }
            if last {
                break;
            }
            i += 1;
        }
        Ok(true)
    }
}

/// The name, followed by the number of the element when there are several.
fn key(name: &[u8], repetitions: Option<i64>, i: i64) -> Key {
    if name.is_empty() {
        Key::Int(i + 1)
    } else if repetitions == Some(1) {
        Key::from_bytes(name)
    } else {
        let mut numbered = name.to_vec();
        numbered.extend_from_slice((i + 1).to_string().as_bytes());
        Key::from_bytes(&numbered)
    }
}

/// `a` keeps everything, `A` drops trailing blanks and NULs, `Z` stops at NUL.
fn string_value(code: u8, bytes: &[u8]) -> &[u8] {
    match code {
        b'A' => {
            let end = bytes.iter().rposition(|b| !matches!(b, 0 | b' ' | b'\t' | b'\r' | b'\n'));
            &bytes[..end.map_or(0, |e| e + 1)]
        }
        b'Z' => bytes.split(|&b| b == 0).next().unwrap_or_default(),
        _ => bytes,
    }
}

fn hex_digits(code: u8, rest: &[u8], size: i64, count: Option<i64>) -> Vec<u8> {
    let mut length = rest.len() * 2;
    if let Ok(size) = usize::try_from(size) {
        length = length.min(size * 2);
    }
    if length > 0 && count.is_some_and(|c| c % 2 == 1) {
        length -= 1;
    }
    (0..length)
        .map(|i| {
            let byte = rest[i / 2];
            let high = (i % 2 == 0) == (code == b'H');
            let nibble = if high { byte >> 4 } else { byte & 0xf };
            b"0123456789abcdef"[usize::from(nibble)]
        })
        .collect()
}
