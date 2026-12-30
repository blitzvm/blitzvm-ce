//! `pack` and `unpack`.
//!
//! Close translation of PHP 8.6's `ext/standard/pack.c`. Source: php-src; authors:
//! The PHP Group and Contributors, Chris Schneider; licence: Modified BSD
//! (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

mod codes;
mod unpack;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::convert::{float_to_int, to_float, to_int};
use blitz_runtime::{float, Value};
use codes::{Kind, Order};

pub fn register(table: &mut Table) {
    table.add("pack", pack);
    table.add("unpack", unpack::unpack);
}

/// One format code with its count and byte order.
struct Field {
    code: u8,
    kind: Kind,
    count: usize,
    order: Order,
}

fn pack(interp: &Interp, args: &mut Args) -> Result<Value> {
    let format = args.str(0);
    let values = args.rest(1);
    let fields = parse(interp, &format, &values)?;
    check_size(interp, &fields)?;
    Ok(Value::str(write(interp, &fields, &values)?))
}

/// Reads the format, settling what each `*` stands for and checking that the
/// arguments are there.
fn parse(interp: &Interp, format: &[u8], values: &[Value]) -> Result<Vec<Field>> {
    let mut fields = Vec::new();
    // The next argument to be taken.
    let mut next = 0usize;
    let mut pos = 0;
    while pos < format.len() {
        let code = format[pos];
        pos += 1;
        let modifier = codes::modifier(format, &mut pos);
        let mut count = None;
        let mut star = false;
        if format.get(pos) == Some(&b'*') {
            star = true;
            pos += 1;
        } else if format.get(pos).is_some_and(u8::is_ascii_digit) {
            count = Some(codes::number(format, &mut pos));
        }
        let Some(kind) = codes::kind(code) else {
            return Err(interp.value_error(format!("Type {}: unknown format code", char::from(code))));
        };
        let order = codes::order(interp, code, modifier)?;

        let count = match kind {
            Kind::Skip | Kind::Back | Kind::Absolute => {
                if star {
                    interp.warning(format!("pack(): Type {}: '*' ignored", char::from(code)))?;
                }
                count.unwrap_or(1)
            }
            Kind::Text | Kind::Hex => {
                let Some(value) = values.get(next) else {
                    return Err(interp.value_error(format!("Type {}: not enough arguments", char::from(code))));
                };
                next += 1;
                if star {
                    // `Z*` adds room for its closing NUL.
                    interp.to_string(value)?.len() + usize::from(code == b'Z')
                } else {
                    count.unwrap_or(1)
                }
            }
            Kind::Int(_) | Kind::Float(_) => {
                let left = values.len() - next;
                let count = if star { left } else { count.unwrap_or(1) };
                if count > left {
                    return Err(interp.value_error(format!("Type {}: too few arguments", char::from(code))));
                }
                next += count;
                count
            }
        };
        fields.push(Field { code, kind, count, order });
    }
    if next < values.len() {
        interp.warning(format!("pack(): {} arguments unused", values.len() - next))?;
    }
    Ok(fields)
}

/// The result may not be longer than a C int counts.
fn check_size(interp: &Interp, fields: &[Field]) -> Result<()> {
    let mut position = 0usize;
    for field in fields {
        let width = match field.kind {
            Kind::Int(width) | Kind::Float(width) => width,
            _ => 1,
        };
        let bytes = match field.kind {
            Kind::Hex => field.count.div_ceil(2),
            _ => field.count,
        };
        match field.kind {
            Kind::Back => {
                if bytes > position {
                    interp.warning(format!("pack(): Type {}: outside of string", char::from(field.code)))?;
                }
                position = position.saturating_sub(bytes);
            }
            Kind::Absolute => position = field.count,
            _ => {
                if bytes > (i32::MAX as usize).saturating_sub(position) / width {
                    return Err(interp.value_error(format!(
                        "Type {}: integer overflow in format string",
                        char::from(field.code)
                    )));
                }
                position += bytes * width;
            }
        }
    }
    Ok(())
}

/// An argument as an int; PHP warns about a float that does not fit.
fn integer(interp: &Interp, value: &Value) -> Result<i64> {
    if let Value::Float(f) = value
        && !(*f >= i64::MIN as f64 && *f < i64::MAX as f64)
    {
        let shown = float::format(*f, -1, false);
        interp.warning(format!("The float {shown} is not representable as an int, cast occurred"))?;
        return Ok(float_to_int(*f));
    }
    Ok(to_int(value))
}

/// Writes `bytes` at `position`, growing the output as needed.
fn put(out: &mut Vec<u8>, position: &mut usize, bytes: &[u8]) {
    let end = *position + bytes.len();
    if out.len() < end {
        out.resize(end, 0);
    }
    out[*position..end].copy_from_slice(bytes);
    *position = end;
}

fn write(interp: &Interp, fields: &[Field], values: &[Value]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut position = 0;
    let mut next = values.iter();
    let mut take = || next.next().cloned().unwrap_or_default();
    for field in fields {
        match field.kind {
            Kind::Text => {
                let text = interp.to_string(&take())?;
                // `a` and `Z` pad with NUL, `A` with spaces; `Z` keeps the last
                // byte NUL.
                let pad = if field.code == b'A' { b' ' } else { 0 };
                let room = if field.code == b'Z' { field.count.saturating_sub(1) } else { field.count };
                let mut bytes = text[..text.len().min(room)].to_vec();
                bytes.resize(field.count, pad);
                put(&mut out, &mut position, &bytes);
            }
            Kind::Hex => {
                let text = interp.to_string(&take())?;
                let bytes = hex(interp, field, &text)?;
                put(&mut out, &mut position, &bytes);
            }
            Kind::Int(width) => {
                for _ in 0..field.count {
                    let number = integer(interp, &take())? as u64;
                    let bytes = codes::int_bytes(number, width, field.order);
                    put(&mut out, &mut position, &bytes);
                }
            }
            Kind::Float(width) => {
                for _ in 0..field.count {
                    let number = to_float(&take());
                    let bits = if width == 4 { u64::from((number as f32).to_bits()) } else { number.to_bits() };
                    let bytes = codes::int_bytes(bits, width, field.order);
                    put(&mut out, &mut position, &bytes);
                }
            }
            Kind::Skip => put(&mut out, &mut position, &vec![0; field.count]),
            Kind::Back => position = position.saturating_sub(field.count),
            Kind::Absolute => {
                if field.count > position {
                    let fill = vec![0; field.count - position];
                    put(&mut out, &mut position, &fill);
                }
                position = field.count;
            }
        }
    }
    out.resize(position, 0);
    Ok(out)
}

/// `h` puts the low nibble first, `H` the high one.
fn hex(interp: &Interp, field: &Field, text: &[u8]) -> Result<Vec<u8>> {
    let mut count = field.count;
    if count > text.len() {
        let code = char::from(field.code);
        interp.warning(format!("pack(): Type {code}: not enough characters in string"))?;
        count = text.len();
    }
    let mut bytes = vec![0u8; count.div_ceil(2)];
    for (index, &digit) in text[..count].iter().enumerate() {
        let nibble = match char::from(digit).to_digit(16) {
            Some(nibble) => nibble as u8,
            None => {
                let mut message = format!("pack(): Type {}: illegal hex digit ", char::from(field.code)).into_bytes();
                message.push(digit);
                interp.warning(message)?;
                0
            }
        };
        let high = (index % 2 == 0) == (field.code == b'H');
        bytes[index / 2] |= nibble << if high { 4 } else { 0 };
    }
    Ok(bytes)
}
