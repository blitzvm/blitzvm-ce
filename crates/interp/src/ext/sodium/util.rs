//! Encodings, comparisons, little-endian numbers and padding.
//!
//! Behaviour and messages follow php-src ext/sodium (BSD-3-Clause, Frank
//! Denis; see THIRD_PARTY_NOTICES.md).

use super::{failed, held, hold, invalid, string};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_sodium as sodium;

pub fn register(table: &mut Table) {
    table.add("sodium_add", add);
    table.add("sodium_base642bin", base642bin);
    table.add("sodium_bin2base64", bin2base64);
    table.add("sodium_bin2hex", bin2hex);
    table.add("sodium_compare", compare);
    table.add("sodium_hex2bin", hex2bin);
    table.add("sodium_increment", increment);
    table.add("sodium_memcmp", memcmp);
    table.add("sodium_memzero", memzero);
    table.add("sodium_pad", pad);
    table.add("sodium_unpad", unpad);
}

fn bin2hex(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(string(sodium::bin2hex(&args.str(0))))
}

fn hex2bin(interp: &Interp, args: &mut Args) -> Result<Value> {
    let bin = sodium::hex2bin(&args.str(0), &args.str(1));
    bin.map(string).ok_or_else(|| invalid(interp, args, 0, "must be a valid hexadecimal string"))
}

fn variant(interp: &Interp, args: &Args) -> Result<i64> {
    let variant = args.int(1);
    if !sodium::is_base64_variant(variant) {
        return Err(invalid(interp, args, 1, "must be a valid base64 variant identifier"));
    }
    Ok(variant)
}

fn bin2base64(interp: &Interp, args: &mut Args) -> Result<Value> {
    let variant = variant(interp, args)?;
    Ok(string(sodium::bin2base64(&args.str(0), variant)))
}

fn base642bin(interp: &Interp, args: &mut Args) -> Result<Value> {
    let variant = variant(interp, args)?;
    let bin = sodium::base642bin(&args.str(0), variant, &args.str(2));
    bin.map(string).ok_or_else(|| invalid(interp, args, 0, "must be a valid base64 string"))
}

/// The two strings of one length.
fn pair(interp: &Interp, args: &Args) -> Result<(blitz_runtime::Str, blitz_runtime::Str)> {
    let (first, second) = (args.str(0), args.str(1));
    if first.len() != second.len() {
        return Err(invalid(interp, args, 0, "and argument #2 ($string2) must have the same length"));
    }
    Ok((first, second))
}

fn memcmp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (first, second) = pair(interp, args)?;
    Ok(Value::Int(i64::from(sodium::memcmp(&first, &second))))
}

fn compare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (first, second) = pair(interp, args)?;
    Ok(Value::Int(i64::from(sodium::compare(&first, &second))))
}

fn memzero(interp: &Interp, args: &mut Args) -> Result<Value> {
    if held(args, 0).is_none() {
        return Err(failed(interp, "a PHP string is required"));
    }
    // Other holders of the same string keep it, so there is nothing to wipe.
    hold(args, 0, Value::Null);
    Ok(Value::Null)
}

fn increment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(mut number) = held(args, 0) else {
        return Err(failed(interp, "a PHP string is required"));
    };
    sodium::increment(&mut number);
    hold(args, 0, string(number));
    Ok(Value::Null)
}

fn add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(mut number) = held(args, 0) else {
        return Err(failed(interp, "PHP strings are required"));
    };
    let other = args.str(1);
    if number.len() != other.len() {
        return Err(invalid(interp, args, 0, "and argument #2 ($string2) must have the same length"));
    }
    sodium::add(&mut number, &other);
    hold(args, 0, string(number));
    Ok(Value::Null)
}

fn block_size(interp: &Interp, args: &Args) -> Result<usize> {
    match usize::try_from(args.int(1)) {
        Ok(size) if size > 0 => Ok(size),
        _ => Err(invalid(interp, args, 1, "must be greater than 0")),
    }
}

fn pad(interp: &Interp, args: &mut Args) -> Result<Value> {
    let block = block_size(interp, args)?;
    let padded = sodium::pad(&args.str(0), block);
    padded.map(string).ok_or_else(|| failed(interp, "input is too large"))
}

fn unpad(interp: &Interp, args: &mut Args) -> Result<Value> {
    let block = block_size(interp, args)?;
    let padded = args.str(0);
    if padded.len() < block {
        return Err(invalid(interp, args, 0, "must be at least as long as the block size"));
    }
    let length = sodium::unpad(&padded, block).ok_or_else(|| failed(interp, "invalid padding"))?;
    Ok(string(&padded[..length]))
}
