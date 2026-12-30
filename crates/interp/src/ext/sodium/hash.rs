//! Hashing and key derivation: `generichash`, `shorthash` and `kdf`.
//!
//! Behaviour and messages follow php-src ext/sodium (BSD-3-Clause, Frank
//! Denis; see THIRD_PARTY_NOTICES.md).

use super::{done, failed, fixed, held, hold, invalid, string};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_sodium as sodium;

pub fn register(table: &mut Table) {
    table.add("sodium_crypto_generichash", generichash);
    table.add("sodium_crypto_generichash_final", generichash_final);
    table.add("sodium_crypto_generichash_init", generichash_init);
    table.add("sodium_crypto_generichash_keygen", generichash_keygen);
    table.add("sodium_crypto_generichash_update", generichash_update);
    table.add("sodium_crypto_kdf_derive_from_key", kdf_derive_from_key);
    table.add("sodium_crypto_kdf_keygen", kdf_keygen);
    table.add("sodium_crypto_shorthash", shorthash);
    table.add("sodium_crypto_shorthash_keygen", shorthash_keygen);
}

fn generichash_keygen(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(string(sodium::random(32)))
}
fn kdf_keygen(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(string(sodium::random(32)))
}
fn shorthash_keygen(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(string(sodium::random(16)))
}

fn shorthash(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = fixed(interp, args, 1, "SODIUM_CRYPTO_SHORTHASH_KEYBYTES")?;
    Ok(string(done(interp, sodium::shorthash(&args.str(0), &key))?))
}

fn output_length(interp: &Interp, length: i64) -> Result<usize> {
    if !(16..=64).contains(&length) {
        return Err(failed(interp, "unsupported output length"));
    }
    Ok(length as usize)
}

fn check_key(interp: &Interp, key: &[u8]) -> Result<()> {
    if !key.is_empty() && !(16..=64).contains(&key.len()) {
        return Err(failed(interp, "unsupported key length"));
    }
    Ok(())
}

fn generichash(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = output_length(interp, args.int_or(2, 32))?;
    let key = args.str(1);
    check_key(interp, &key)?;
    Ok(string(done(interp, sodium::generichash(&args.str(0), &key, length))?))
}

fn generichash_init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = output_length(interp, args.int_or(1, 32))?;
    let key = args.str(0);
    check_key(interp, &key)?;
    let state = done(interp, sodium::HashState::new(&key, length))?;
    Ok(string(state.bytes()))
}

/// The state the first argument holds by reference.
fn state(interp: &Interp, args: &mut Args) -> Result<sodium::HashState> {
    let Some(bytes) = held(args, 0) else {
        return Err(invalid(interp, args, 0, "must be a reference to a state"));
    };
    sodium::HashState::restore(&bytes).ok_or_else(|| failed(interp, "incorrect state length"))
}

fn generichash_update(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut state = state(interp, args)?;
    if !state.update(&args.str(1)) {
        return Err(failed(interp, "internal error"));
    }
    hold(args, 0, string(state.bytes()));
    Ok(Value::Bool(true))
}

fn generichash_final(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut state = state(interp, args)?;
    let length = output_length(interp, args.int_or(1, 32))?;
    let hash = done(interp, state.finish(length))?;
    hold(args, 0, Value::Null);
    Ok(string(hash))
}

fn kdf_derive_from_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int(0);
    if length < 16 {
        return Err(invalid(interp, args, 0, "must be greater than or equal to SODIUM_CRYPTO_KDF_BYTES_MIN"));
    }
    if length > 64 {
        return Err(invalid(interp, args, 0, "must be less than or equal to SODIUM_CRYPTO_KDF_BYTES_MAX"));
    }
    let Ok(id) = u64::try_from(args.int(1)) else {
        return Err(invalid(interp, args, 1, "must be greater than or equal to 0"));
    };
    let context = fixed(interp, args, 2, "SODIUM_CRYPTO_KDF_CONTEXTBYTES")?;
    let key = fixed(interp, args, 3, "SODIUM_CRYPTO_KDF_KEYBYTES")?;
    Ok(string(done(interp, sodium::kdf(length as usize, id, &context, &key))?))
}
