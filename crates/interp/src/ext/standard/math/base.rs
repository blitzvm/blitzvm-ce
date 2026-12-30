//! Number bases: `bindec`, `octdec`, `hexdec`, `decbin`, `decoct`, `dechex`, `base_convert`.
//!
//! Ported from php-src `ext/standard/math.c` (PHP 8.6).
//! Authors: Jim Winstead, Stig Sæther Bakken, Zeev Suraski, Thies C. Arntzen.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::errors::E_NOTICE;
use crate::interp::Interp;
use blitz_runtime::numeric::is_space;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("bindec", bindec);
    table.add("octdec", octdec);
    table.add("hexdec", hexdec);
    table.add("decbin", decbin);
    table.add("decoct", decoct);
    table.add("dechex", dechex);
    table.add("base_convert", base_convert);
}

/// Reads digits in `base`: an int, or a float once it no longer fits.
/// Characters that are not digits are skipped.
fn read_number(interp: &Interp, text: &[u8], base: u32) -> Result<Value> {
    let mut digits = text;
    while let [first, rest @ ..] = digits
        && is_space(*first)
    {
        digits = rest;
    }
    while let [rest @ .., last] = digits
        && is_space(*last)
    {
        digits = rest;
    }
    // The prefix of the base may be there.
    if let [b'0', letter, rest @ ..] = digits
        && matches!((base, letter.to_ascii_lowercase()), (16, b'x') | (8, b'o') | (2, b'b'))
    {
        digits = rest;
    }
    let mut number: i64 = 0;
    let mut large: Option<f64> = None;
    let mut invalid = false;
    for &b in digits {
        let Some(digit) = (b as char).to_digit(base) else {
            invalid = true;
            continue;
        };
        if let Some(f) = large {
            large = Some(f * f64::from(base) + f64::from(digit));
            continue;
        }
        match number.checked_mul(i64::from(base)).and_then(|n| n.checked_add(i64::from(digit))) {
            Some(next) => number = next,
            None => {
                interp.diagnose(E_NOTICE, b"Input number is larger than PHP_INT_MAX, precision has been lost in conversion")?;
                large = Some(number as f64 * f64::from(base) + f64::from(digit));
            }
        }
    }
    if invalid {
        interp.deprecated("Invalid characters passed for attempted conversion, these have been ignored")?;
    }
    Ok(large.map_or(Value::Int(number), Value::Float))
}

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// The digits of an int, taken as unsigned.
fn write_int(number: i64, base: u32) -> Vec<u8> {
    let mut rest = number as u64;
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(rest % u64::from(base)) as usize]);
        rest /= u64::from(base);
        if rest == 0 {
            break;
        }
    }
    out.reverse();
    out
}

/// The digits of a large number that is only known as a float.
fn write_float(interp: &Interp, number: f64, base: u32) -> Result<Vec<u8>> {
    let mut rest = number.floor();
    if rest.is_infinite() {
        return Err(interp.value_error(format!("An infinite value cannot be converted to base {base}")));
    }
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(rest % f64::from(base)) as usize]);
        rest /= f64::from(base);
        if rest.abs() < 1.0 {
            break;
        }
    }
    out.reverse();
    Ok(out)
}

fn bindec(interp: &Interp, args: &mut Args) -> Result<Value> {
    read_number(interp, &args.str(0), 2)
}

fn octdec(interp: &Interp, args: &mut Args) -> Result<Value> {
    read_number(interp, &args.str(0), 8)
}

fn hexdec(interp: &Interp, args: &mut Args) -> Result<Value> {
    read_number(interp, &args.str(0), 16)
}

fn decbin(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(write_int(args.int(0), 2)))
}

fn decoct(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(write_int(args.int(0), 8)))
}

fn dechex(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(write_int(args.int(0), 16)))
}

fn base_convert(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let (from, to) = (args.int(1), args.int(2));
    for (number, name, base) in [(2, "from_base", from), (3, "to_base", to)] {
        if !(2..=36).contains(&base) {
            return Err(interp.value_error(format!(
                "base_convert(): Argument #{number} (${name}) must be between 2 and 36 (inclusive)"
            )));
        }
    }
    let digits = match read_number(interp, &text, from as u32)? {
        Value::Float(f) => write_float(interp, f, to as u32)?,
        number => write_int(blitz_runtime::convert::to_int(&number), to as u32),
    };
    Ok(Value::str(digits))
}
