//! The values of the binary protocol (prepared statements), and the text
//! protocol's native integers and floats.
//
// A close port of `ext/mysqlnd/mysqlnd_ps_codec.c` and the text row reader of
// `mysqlnd_wireprotocol.c` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors:
// Andrey Hristov, Ulf Wendel, Georg Richter.

use super::packet::Reader;
use super::{types, Column};
use blitz_runtime::Value;

const UNSIGNED: u16 = 32;
const ZEROFILL: u16 = 64;
/// Decimals saying a FLOAT has no fixed number of them.
const NOT_FIXED: u8 = 31;

fn unsigned(number: u64) -> Value {
    i64::try_from(number).map_or_else(|_| Value::str(number.to_string().into_bytes()), Value::Int)
}

fn big_endian(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |value, &byte| value << 8 | u64::from(byte))
}

/// What a text-protocol value becomes when integers and floats are native.
pub fn native(value: Value, column: &Column) -> Value {
    let Value::String(text) = &value else {
        return value;
    };
    let number = || std::str::from_utf8(text).ok();
    match column.kind {
        types::TINY | types::SHORT | types::INT24 | types::LONG | types::LONGLONG | types::YEAR
            if column.flags & ZEROFILL == 0 =>
        {
            number().and_then(|t| t.parse().ok()).map_or(value.clone(), Value::Int)
        }
        types::FLOAT | types::DOUBLE => number().and_then(|t| t.parse().ok()).map_or(value.clone(), Value::Float),
        _ => value,
    }
}

/// A BIT value of the text protocol: an integer, as mysqlnd gives it.
pub fn bit(bytes: &[u8]) -> Value {
    unsigned(big_endian(bytes))
}

/// A FLOAT as the double with the digits the server would print.
fn float_to_double(float: f32, decimals: u8) -> f64 {
    let plain = f64::from(float);
    if !plain.is_finite() {
        return plain;
    }
    let text = if decimals >= NOT_FIXED {
        format!("{plain:.5e}")
    } else {
        format!("{plain:.*}", usize::from(decimals))
    };
    text.parse().unwrap_or(plain)
}

fn fraction(microseconds: u32, decimals: u8) -> String {
    if decimals == 0 || decimals > 6 {
        return String::new();
    }
    let value = microseconds / 10u32.pow(u32::from(6 - decimals));
    format!(".{value:0width$}", width = usize::from(decimals))
}

/// The bytes of a date or time, filled up with zeros as far as they are read.
fn temporal(reader: &mut Reader) -> Option<[u8; 12]> {
    let length = usize::try_from(reader.length()??).ok()?;
    let given = reader.bytes(length)?;
    let mut bytes = [0; 12];
    let used = given.len().min(12);
    bytes[..used].copy_from_slice(&given[..used]);
    Some(bytes)
}

fn number_at(bytes: &[u8; 12], start: usize) -> u32 {
    u32::from_le_bytes([bytes[start], bytes[start + 1], bytes[start + 2], bytes[start + 3]])
}

fn date(bytes: &[u8; 12]) -> String {
    let year = u16::from_le_bytes([bytes[0], bytes[1]]);
    format!("{year:04}-{:02}-{:02}", bytes[2], bytes[3])
}

/// One value that is not NULL.
fn value(reader: &mut Reader, column: &Column) -> Option<Value> {
    let is_unsigned = column.flags & UNSIGNED != 0;
    let integer = |reader: &mut Reader, width: usize| {
        let number = reader.integer(width)?;
        if column.flags & ZEROFILL != 0 && is_unsigned {
            let width = (column.length as usize).min(1024);
            return Some(Value::str(format!("{number:0width$}").into_bytes()));
        }
        if is_unsigned {
            return Some(unsigned(number));
        }
        let shift = 64 - 8 * width as u32;
        Some(Value::Int(((number << shift) as i64) >> shift))
    };
    match column.kind {
        types::NULL => Some(Value::Null),
        types::TINY => integer(reader, 1),
        types::SHORT | types::YEAR => integer(reader, 2),
        types::INT24 | types::LONG => integer(reader, 4),
        types::LONGLONG => integer(reader, 8),
        types::FLOAT => {
            let float = f32::from_bits(reader.integer(4)? as u32);
            Some(Value::Float(float_to_double(float, column.decimals)))
        }
        types::DOUBLE => Some(Value::Float(f64::from_bits(reader.integer(8)?))),
        types::TIME => {
            // A sign, four bytes of days, hours, minutes, seconds.
            let bytes = temporal(reader)?;
            let sign = if bytes[0] != 0 { "-" } else { "" };
            let hours = u64::from(number_at(&bytes, 1)) * 24 + u64::from(bytes[5]);
            let part = fraction(number_at(&bytes, 8), column.decimals);
            let text = format!("{sign}{hours:02}:{:02}:{:02}{part}", bytes[6], bytes[7]);
            Some(Value::str(text.into_bytes()))
        }
        types::DATE => Some(Value::str(date(&temporal(reader)?).into_bytes())),
        types::DATETIME | types::TIMESTAMP => {
            let bytes = temporal(reader)?;
            let part = fraction(number_at(&bytes, 7), column.decimals);
            let text = format!("{} {:02}:{:02}:{:02}{part}", date(&bytes), bytes[4], bytes[5], bytes[6]);
            Some(Value::str(text.into_bytes()))
        }
        types::BIT => Some(bit(reader.counted()??)),
        _ => Some(Value::str(reader.counted()??.to_vec())),
    }
}

/// A binary row: a header byte, a bitmap of the NULLs from bit 2, the values.
pub fn binary_row(packet: &[u8], columns: &[Column]) -> Result<Vec<Value>, &'static str> {
    const PAST: &str = "Field length pointing after the end of packet";
    let bitmap = packet.get(1..1 + (columns.len() + 9) / 8).ok_or(PAST)?;
    let mut reader = Reader::new(packet.get(1 + bitmap.len()..).ok_or(PAST)?);
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let bit = index + 2;
            if bitmap[bit / 8] & (1 << (bit % 8)) != 0 {
                return Ok(Value::Null);
            }
            if column.kind != types::NULL && reader.left() == 0 {
                return Err("No packet space left for the field");
            }
            // A date or time has to hold the parts that are read of it.
            let least = match column.kind {
                types::TIME => 8,
                types::DATE | types::DATETIME | types::TIMESTAMP => 4,
                _ => 0,
            };
            let mut peek = reader.clone();
            if least > 0
                && let Some(Some(length @ 1..)) = peek.length()
                && length < least
                && length <= peek.left() as u64
            {
                return Err("Field length is too short for the field type");
            }
            value(&mut reader, column).ok_or(PAST)
        })
        .collect()
}
