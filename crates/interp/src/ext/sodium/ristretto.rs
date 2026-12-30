//! The Ristretto255 group.
//!
//! Behaviour and messages follow php-src ext/sodium (BSD-3-Clause, Frank
//! Denis; see THIRD_PARTY_NOTICES.md).

use super::{done, failed, fixed, invalid, string};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_sodium as sodium;

const POINT: &str = "SODIUM_CRYPTO_CORE_RISTRETTO255_BYTES";
const SCALAR: &str = "SODIUM_CRYPTO_CORE_RISTRETTO255_SCALARBYTES";

pub fn register(table: &mut Table) {
    table.add("sodium_crypto_core_ristretto255_add", add);
    table.add("sodium_crypto_core_ristretto255_from_hash", from_hash);
    table.add("sodium_crypto_core_ristretto255_is_valid_point", is_valid_point);
    table.add("sodium_crypto_core_ristretto255_random", random);
    table.add("sodium_crypto_core_ristretto255_scalar_add", scalar_add);
    table.add("sodium_crypto_core_ristretto255_scalar_complement", scalar_complement);
    table.add("sodium_crypto_core_ristretto255_scalar_invert", scalar_invert);
    table.add("sodium_crypto_core_ristretto255_scalar_mul", scalar_mul);
    table.add("sodium_crypto_core_ristretto255_scalar_negate", scalar_negate);
    table.add("sodium_crypto_core_ristretto255_scalar_random", scalar_random);
    table.add("sodium_crypto_core_ristretto255_scalar_reduce", scalar_reduce);
    table.add("sodium_crypto_core_ristretto255_scalar_sub", scalar_sub);
    table.add("sodium_crypto_core_ristretto255_sub", sub);
    table.add("sodium_crypto_scalarmult_ristretto255", scalarmult);
    table.add("sodium_crypto_scalarmult_ristretto255_base", scalarmult_base);
}

type Binary = fn(&[u8; 32], &[u8; 32]) -> [u8; 32];
type Unary = fn(&[u8; 32]) -> [u8; 32];

fn two(interp: &Interp, args: &Args, size: &str) -> Result<([u8; 32], [u8; 32])> {
    Ok((fixed(interp, args, 0, size)?, fixed(interp, args, 1, size)?))
}

fn of_scalars(interp: &Interp, args: &Args, function: Binary) -> Result<Value> {
    let (x, y) = two(interp, args, SCALAR)?;
    Ok(string(function(&x, &y)))
}

fn of_scalar(interp: &Interp, args: &Args, function: Unary) -> Result<Value> {
    Ok(string(function(&fixed(interp, args, 0, SCALAR)?)))
}

fn add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (p, q) = two(interp, args, POINT)?;
    Ok(string(done(interp, sodium::ristretto_add(&p, &q))?))
}

fn sub(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (p, q) = two(interp, args, POINT)?;
    Ok(string(done(interp, sodium::ristretto_sub(&p, &q))?))
}

fn from_hash(interp: &Interp, args: &mut Args) -> Result<Value> {
    let hash = fixed(interp, args, 0, "SODIUM_CRYPTO_CORE_RISTRETTO255_HASHBYTES")?;
    Ok(string(done(interp, sodium::ristretto_from_hash(&hash))?))
}

fn is_valid_point(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(sodium::ristretto_is_valid_point(&fixed(interp, args, 0, POINT)?)))
}

fn random(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(string(sodium::ristretto_random()))
}

fn scalar_random(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(string(sodium::ristretto_scalar_random()))
}

fn scalar_add(interp: &Interp, args: &mut Args) -> Result<Value> {
    of_scalars(interp, args, sodium::ristretto_scalar_add)
}

fn scalar_sub(interp: &Interp, args: &mut Args) -> Result<Value> {
    of_scalars(interp, args, sodium::ristretto_scalar_sub)
}

fn scalar_mul(interp: &Interp, args: &mut Args) -> Result<Value> {
    of_scalars(interp, args, sodium::ristretto_scalar_mul)
}

fn scalar_complement(interp: &Interp, args: &mut Args) -> Result<Value> {
    of_scalar(interp, args, sodium::ristretto_scalar_complement)
}

fn scalar_negate(interp: &Interp, args: &mut Args) -> Result<Value> {
    of_scalar(interp, args, sodium::ristretto_scalar_negate)
}

fn scalar_invert(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scalar = fixed(interp, args, 0, SCALAR)?;
    Ok(string(done(interp, sodium::ristretto_scalar_invert(&scalar))?))
}

fn scalar_reduce(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scalar = fixed(interp, args, 0, "SODIUM_CRYPTO_CORE_RISTRETTO255_NONREDUCEDSCALARBYTES")?;
    Ok(string(sodium::ristretto_scalar_reduce(&scalar)))
}

fn scalarmult(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scalar = fixed(interp, args, 0, "SODIUM_CRYPTO_SCALARMULT_RISTRETTO255_SCALARBYTES")?;
    let point = fixed(interp, args, 1, "SODIUM_CRYPTO_SCALARMULT_RISTRETTO255_BYTES")?;
    let made = sodium::ristretto_scalarmult(&scalar, &point);
    made.map(string).ok_or_else(|| failed(interp, "Result is identity element"))
}

fn scalarmult_base(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scalar = fixed(interp, args, 0, "SODIUM_CRYPTO_SCALARMULT_RISTRETTO255_SCALARBYTES")?;
    let made = sodium::ristretto_scalarmult_base(&scalar);
    made.map(string).ok_or_else(|| invalid(interp, args, 0, "must not be zero"))
}
