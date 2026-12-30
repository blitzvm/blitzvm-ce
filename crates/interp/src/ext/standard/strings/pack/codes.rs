//! What the format codes of `pack` and `unpack` mean.
//!
//! Follows `ext/standard/pack.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::control::Result;
use crate::interp::Interp;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// `a`, `A`, `Z`: a string.
    Text,
    /// `h`, `H`: a string of hex digits.
    Hex,
    /// Integers of this many bytes.
    Int(usize),
    /// Floats of this many bytes.
    Float(usize),
    /// `x`: NUL bytes.
    Skip,
    /// `X`: back up.
    Back,
    /// `@`: go to a position.
    Absolute,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Order {
    Little,
    Big,
}

const MACHINE: Order = if cfg!(target_endian = "big") { Order::Big } else { Order::Little };

pub fn kind(code: u8) -> Option<Kind> {
    Some(match code {
        b'a' | b'A' | b'Z' => Kind::Text,
        b'h' | b'H' => Kind::Hex,
        b'c' | b'C' => Kind::Int(1),
        b's' | b'S' | b'n' | b'v' => Kind::Int(2),
        b'i' | b'I' | b'l' | b'L' | b'N' | b'V' => Kind::Int(4),
        b'q' | b'Q' | b'J' | b'P' => Kind::Int(8),
        b'f' | b'g' | b'G' => Kind::Float(4),
        b'd' | b'e' | b'E' => Kind::Float(8),
        b'x' => Kind::Skip,
        b'X' => Kind::Back,
        b'@' => Kind::Absolute,
        _ => return None,
    })
}

/// The `<` or `>` after a code.
pub fn modifier(format: &[u8], pos: &mut usize) -> Option<Order> {
    let order = match format.get(*pos) {
        Some(b'<') => Order::Little,
        Some(b'>') => Order::Big,
        _ => return None,
    };
    *pos += 1;
    Some(order)
}

/// The digits at `pos`.
pub fn number(format: &[u8], pos: &mut usize) -> usize {
    let mut number = 0usize;
    while let Some(digit) = format.get(*pos).filter(|d| d.is_ascii_digit()) {
        number = number.saturating_mul(10).saturating_add(usize::from(digit - b'0'));
        *pos += 1;
    }
    number
}

/// The byte order of a code. Only some codes accept a modifier.
pub fn order(interp: &Interp, code: u8, modifier: Option<Order>) -> Result<Order> {
    let inherent = match code {
        b'n' | b'N' | b'J' | b'G' | b'E' => Some(Order::Big),
        b'v' | b'V' | b'P' | b'g' | b'e' => Some(Order::Little),
        _ => None,
    };
    if let Some(order) = modifier {
        let code_name = char::from(code);
        if inherent.is_some() {
            let sign = if order == Order::Little { '<' } else { '>' };
            return Err(interp.value_error(format!(
                "Endianness modifier '{sign}' cannot be applied to format code '{code_name}' \
                 which already has inherent endianness"
            )));
        }
        if !matches!(code, b's' | b'S' | b'l' | b'L' | b'q' | b'Q' | b'f' | b'd') {
            return Err(interp.value_error(format!(
                "Endianness modifier is not supported for format code '{code_name}'"
            )));
        }
    }
    Ok(inherent.or(modifier).unwrap_or(MACHINE))
}

/// The lowest `width` bytes of `number`.
pub fn int_bytes(number: u64, width: usize, order: Order) -> Vec<u8> {
    let mut bytes = number.to_le_bytes()[..width].to_vec();
    if order == Order::Big {
        bytes.reverse();
    }
    bytes
}

/// The unsigned number stored in `bytes`.
pub fn read_int(bytes: &[u8], order: Order) -> u64 {
    let step = |number: u64, &byte: &u8| (number << 8) | u64::from(byte);
    match order {
        Order::Big => bytes.iter().fold(0, step),
        Order::Little => bytes.iter().rev().fold(0, step),
    }
}
