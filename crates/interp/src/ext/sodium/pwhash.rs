//! Password hashing with Argon2 and scrypt.
//!
//! Behaviour and messages follow php-src ext/sodium (BSD-3-Clause, Frank
//! Denis; see THIRD_PARTY_NOTICES.md).

use super::{done, failed, invalid, string, string_or_false};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_sodium as sodium;

pub fn register(table: &mut Table) {
    table.add("sodium_crypto_pwhash", pwhash);
    table.add("sodium_crypto_pwhash_str", pwhash_str);
    table.add("sodium_crypto_pwhash_str_needs_rehash", pwhash_str_needs_rehash);
    table.add("sodium_crypto_pwhash_str_verify", pwhash_str_verify);
    table.add("sodium_crypto_pwhash_scryptsalsa208sha256", pwhash_scryptsalsa208sha256);
    table.add("sodium_crypto_pwhash_scryptsalsa208sha256_str", pwhash_scryptsalsa208sha256_str);
    table.add("sodium_crypto_pwhash_scryptsalsa208sha256_str_verify", pwhash_scryptsalsa208sha256_str_verify);
}

/// The smallest limits the two schemes take.
const ARGON_LIMITS: (i64, i64) = (1, 8192);
const SCRYPT_LIMITS: (i64, i64) = (524_288, 16_777_216);
const MAX_LENGTH: i64 = 0xffff_ffff;

/// A `ValueError` about an argument.
fn value(interp: &Interp, args: &Args, index: usize, message: &str) -> Unwind {
    interp.value_error(super::argument(args, index, message))
}

/// The operation and memory limits, at `at` and the place after it, both
/// positive.
fn positive_limits(interp: &Interp, args: &Args, at: usize) -> Result<(i64, i64)> {
    let limits = (args.int(at), args.int(at + 1));
    if limits.0 <= 0 {
        return Err(value(interp, args, at, "must be greater than 0"));
    }
    if limits.1 <= 0 {
        return Err(value(interp, args, at + 1, "must be greater than 0"));
    }
    Ok(limits)
}

fn check_minimum(interp: &Interp, args: &Args, at: usize, limits: (i64, i64), minimum: (i64, i64)) -> Result<()> {
    if limits.0 < minimum.0 {
        return Err(value(interp, args, at, &format!("must be greater than or equal to {}", minimum.0)));
    }
    if limits.1 < minimum.1 {
        return Err(value(interp, args, at + 1, &format!("must be greater than or equal to {}", minimum.1)));
    }
    Ok(())
}

fn warn_if_empty(interp: &Interp, password: &[u8]) -> Result<()> {
    if password.is_empty() { interp.warning("empty password") } else { Ok(()) }
}

fn pwhash(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (length, password, salt) = (args.int(0), args.str(1), args.str(2));
    let algorithm = args.int_or(5, sodium::ARGON2ID);
    if length <= 0 {
        return Err(value(interp, args, 0, "must be greater than 0"));
    }
    if length >= MAX_LENGTH {
        return Err(value(interp, args, 0, "must be less than 4294967295 bytes"));
    }
    if password.len() as i64 >= MAX_LENGTH {
        return Err(value(interp, args, 1, "must be less than 4294967295 bytes"));
    }
    let limits = positive_limits(interp, args, 3)?;
    if algorithm != sodium::ARGON2I && algorithm != sodium::ARGON2ID {
        return Err(failed(interp, "unsupported password hashing algorithm"));
    }
    warn_if_empty(interp, &password)?;
    let Ok(salt) = salt.as_slice().try_into() else {
        return Err(value(interp, args, 2, "must be SODIUM_CRYPTO_PWHASH_SALTBYTES bytes long"));
    };
    check_minimum(interp, args, 3, limits, ARGON_LIMITS)?;
    let hash = sodium::pwhash(length as usize, &password, &salt, limits.0 as u64, limits.1 as usize, algorithm);
    Ok(string(done(interp, hash)?))
}

fn pwhash_str(interp: &Interp, args: &mut Args) -> Result<Value> {
    let password = args.str(0);
    let limits = positive_limits(interp, args, 1)?;
    if password.len() as i64 >= MAX_LENGTH {
        return Err(value(interp, args, 0, "must be less than 4294967295 bytes"));
    }
    warn_if_empty(interp, &password)?;
    check_minimum(interp, args, 1, limits, ARGON_LIMITS)?;
    Ok(string(done(interp, sodium::pwhash_str(&password, limits.0 as u64, limits.1 as usize))?))
}

fn pwhash_str_needs_rehash(_: &Interp, args: &mut Args) -> Result<Value> {
    let needs = sodium::pwhash_str_needs_rehash(&args.str(0), args.int(1) as u64, args.int(2) as usize);
    Ok(Value::Bool(needs))
}

fn pwhash_str_verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (hash, password) = (args.str(0), args.str(1));
    if password.len() as i64 >= MAX_LENGTH {
        return Err(invalid(interp, args, 1, "is too long"));
    }
    warn_if_empty(interp, &password)?;
    Ok(Value::Bool(sodium::pwhash_str_verify(&hash, &password)))
}

fn pwhash_scryptsalsa208sha256(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (length, password) = (args.int(0), args.str(1));
    if length <= 0 || length > 0x1_ffff_ffe0 {
        return Err(value(interp, args, 0, "must be greater than 0"));
    }
    let limits = positive_limits(interp, args, 3)?;
    warn_if_empty(interp, &password)?;
    let Ok(salt) = args.str(2).as_slice().try_into() else {
        return Err(value(interp, args, 2, "must be SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_SALTBYTES bytes long"));
    };
    check_minimum(interp, args, 3, limits, SCRYPT_LIMITS)?;
    let hash = sodium::scrypt(length as usize, &password, &salt, limits.0 as u64, limits.1 as usize);
    Ok(string(done(interp, hash)?))
}

fn pwhash_scryptsalsa208sha256_str(interp: &Interp, args: &mut Args) -> Result<Value> {
    let password = args.str(0);
    let limits = positive_limits(interp, args, 1)?;
    warn_if_empty(interp, &password)?;
    check_minimum(interp, args, 1, limits, SCRYPT_LIMITS)?;
    Ok(string_or_false(sodium::scrypt_str(&password, limits.0 as u64, limits.1 as usize)))
}

fn pwhash_scryptsalsa208sha256_str_verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (hash, password) = (args.str(0), args.str(1));
    warn_if_empty(interp, &password)?;
    if hash.len() != 101 {
        interp.warning("wrong size for the hashed password")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(sodium::scrypt_str_verify(&hash, &password)))
}
