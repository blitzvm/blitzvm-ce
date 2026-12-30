//! Encryption and authentication with a shared key: `secretbox`, `auth`,
//! `stream`, the AEAD constructions and `secretstream`.
//!
//! Behaviour and messages follow php-src ext/sodium (BSD-3-Clause, Frank
//! Denis; see THIRD_PARTY_NOTICES.md).

use super::{done, failed, fixed, held, hold, invalid, string, string_or_false};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use blitz_sodium as sodium;

pub fn register(table: &mut Table) {
    table.add("sodium_crypto_aead_aes256gcm_is_available", |_, _| Ok(Value::Bool(sodium::aes256gcm_is_available())));
    table.add("sodium_crypto_aead_aes256gcm_decrypt", aes256gcm_decrypt);
    table.add("sodium_crypto_aead_aes256gcm_encrypt", aes256gcm_encrypt);
    table.add("sodium_crypto_aead_aes256gcm_keygen", keygen);
    table.add("sodium_crypto_aead_chacha20poly1305_decrypt", chacha20poly1305_decrypt);
    table.add("sodium_crypto_aead_chacha20poly1305_encrypt", chacha20poly1305_encrypt);
    table.add("sodium_crypto_aead_chacha20poly1305_keygen", keygen);
    table.add("sodium_crypto_aead_chacha20poly1305_ietf_decrypt", ietf_decrypt);
    table.add("sodium_crypto_aead_chacha20poly1305_ietf_encrypt", ietf_encrypt);
    table.add("sodium_crypto_aead_chacha20poly1305_ietf_keygen", keygen);
    table.add("sodium_crypto_aead_xchacha20poly1305_ietf_decrypt", xchacha_decrypt);
    table.add("sodium_crypto_aead_xchacha20poly1305_ietf_encrypt", xchacha_encrypt);
    table.add("sodium_crypto_aead_xchacha20poly1305_ietf_keygen", keygen);
    table.add("sodium_crypto_auth", auth);
    table.add("sodium_crypto_auth_keygen", keygen);
    table.add("sodium_crypto_auth_verify", auth_verify);
    table.add("sodium_crypto_secretbox", secretbox);
    table.add("sodium_crypto_secretbox_keygen", keygen);
    table.add("sodium_crypto_secretbox_open", secretbox_open);
    table.add("sodium_crypto_secretstream_xchacha20poly1305_init_pull", init_pull);
    table.add("sodium_crypto_secretstream_xchacha20poly1305_init_push", init_push);
    table.add("sodium_crypto_secretstream_xchacha20poly1305_keygen", keygen);
    table.add("sodium_crypto_secretstream_xchacha20poly1305_pull", pull);
    table.add("sodium_crypto_secretstream_xchacha20poly1305_push", push);
    table.add("sodium_crypto_secretstream_xchacha20poly1305_rekey", rekey);
    table.add("sodium_crypto_stream", stream);
    table.add("sodium_crypto_stream_keygen", keygen);
    table.add("sodium_crypto_stream_xor", stream_xor);
    table.add("sodium_crypto_stream_xchacha20", stream_xchacha20);
    table.add("sodium_crypto_stream_xchacha20_keygen", keygen);
    table.add("sodium_crypto_stream_xchacha20_xor", stream_xchacha20_xor);
    table.add("sodium_crypto_stream_xchacha20_xor_ic", stream_xchacha20_xor_ic);
}

/// Every key of this file has 32 bytes.
fn keygen(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(string(sodium::random(32)))
}

fn secretbox(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_SECRETBOX_NONCEBYTES")?;
    let key = fixed(interp, args, 2, "SODIUM_CRYPTO_SECRETBOX_KEYBYTES")?;
    Ok(string(done(interp, sodium::secretbox(&args.str(0), &nonce, &key))?))
}

fn secretbox_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_SECRETBOX_NONCEBYTES")?;
    let key = fixed(interp, args, 2, "SODIUM_CRYPTO_SECRETBOX_KEYBYTES")?;
    Ok(string_or_false(sodium::secretbox_open(&args.str(0), &nonce, &key)))
}

fn auth(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = fixed(interp, args, 1, "SODIUM_CRYPTO_AUTH_KEYBYTES")?;
    Ok(string(done(interp, sodium::auth(&args.str(0), &key))?))
}

fn auth_verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = fixed(interp, args, 2, "SODIUM_CRYPTO_AUTH_KEYBYTES")?;
    let mac = fixed(interp, args, 0, "SODIUM_CRYPTO_AUTH_BYTES")?;
    Ok(Value::Bool(sodium::auth_verify(&mac, &args.str(1), &key)))
}

type Seal<const N: usize> = fn(&[u8], &[u8], &[u8; N], &[u8; 32]) -> Option<Vec<u8>>;

/// The nonce and key of an AEAD function, whose constants begin with `name`.
fn nonce_and_key<const N: usize>(interp: &Interp, args: &Args, name: &str) -> Result<([u8; N], [u8; 32])> {
    let nonce = fixed(interp, args, 2, &format!("SODIUM_CRYPTO_AEAD_{name}_NPUBBYTES"))?;
    let key = fixed(interp, args, 3, &format!("SODIUM_CRYPTO_AEAD_{name}_KEYBYTES"))?;
    Ok((nonce, key))
}

fn encrypt<const N: usize>(interp: &Interp, args: &Args, name: &str, seal: Seal<N>) -> Result<Value> {
    let (nonce, key) = nonce_and_key(interp, args, name)?;
    Ok(string(done(interp, seal(&args.str(0), &args.str(1), &nonce, &key))?))
}

fn decrypt<const N: usize>(interp: &Interp, args: &Args, name: &str, open: Seal<N>) -> Result<Value> {
    let (nonce, key) = nonce_and_key(interp, args, name)?;
    Ok(string_or_false(open(&args.str(0), &args.str(1), &nonce, &key)))
}

/// AES-GCM needs the processor's instructions for it.
fn need_aes(interp: &Interp) -> Result<()> {
    if sodium::aes256gcm_is_available() { Ok(()) } else { Err(failed(interp, "internal error")) }
}

fn aes256gcm_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    need_aes(interp)?;
    encrypt(interp, args, "AES256GCM", sodium::aes256gcm_encrypt)
}

fn aes256gcm_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    need_aes(interp)?;
    decrypt(interp, args, "AES256GCM", sodium::aes256gcm_decrypt)
}

fn chacha20poly1305_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    encrypt(interp, args, "CHACHA20POLY1305", sodium::chacha20poly1305_encrypt)
}

fn chacha20poly1305_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    decrypt(interp, args, "CHACHA20POLY1305", sodium::chacha20poly1305_decrypt)
}

fn ietf_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    encrypt(interp, args, "CHACHA20POLY1305_IETF", sodium::chacha20poly1305_ietf_encrypt)
}

fn ietf_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    decrypt(interp, args, "CHACHA20POLY1305_IETF", sodium::chacha20poly1305_ietf_decrypt)
}

fn xchacha_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    encrypt(interp, args, "XCHACHA20POLY1305_IETF", sodium::xchacha20poly1305_ietf_encrypt)
}

fn xchacha_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    decrypt(interp, args, "XCHACHA20POLY1305_IETF", sodium::xchacha20poly1305_ietf_decrypt)
}

fn init_push(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = fixed(interp, args, 0, "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_KEYBYTES")?;
    let (state, header) = done(interp, sodium::stream_init_push(&key))?;
    Ok(Value::array(Array::from_values([string(state), string(header)])))
}

fn init_pull(interp: &Interp, args: &mut Args) -> Result<Value> {
    let header = fixed(interp, args, 0, "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_HEADERBYTES")?;
    let key = fixed(interp, args, 1, "SODIUM_CRYPTO_SECRETSTREAM_XCHACHA20POLY1305_KEYBYTES")?;
    Ok(string(done(interp, sodium::stream_init_pull(&header, &key))?))
}

/// The state the first argument holds by reference; `wrong_length` makes the
/// error for one of another size.
fn state(
    interp: &Interp,
    args: &mut Args,
    wrong_length: fn(&Interp, &Args) -> crate::control::Unwind,
) -> Result<[u8; sodium::STREAM_STATE]> {
    let Some(bytes) = held(args, 0) else {
        return Err(invalid(interp, args, 0, "must be a reference to a state"));
    };
    bytes.try_into().map_err(|_| wrong_length(interp, args))
}

fn incorrect_state(interp: &Interp, _: &Args) -> crate::control::Unwind {
    failed(interp, "incorrect state length")
}

fn push(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut state = state(interp, args, |interp, args| invalid(interp, args, 0, "must have a correct length"))?;
    let Ok(tag) = u8::try_from(args.int(3)) else {
        return Err(invalid(interp, args, 3, "must be in the range of 0-255"));
    };
    let sealed = done(interp, sodium::stream_push(&mut state, &args.str(1), &args.str(2), tag))?;
    hold(args, 0, string(state));
    Ok(string(sealed))
}

fn pull(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut state = state(interp, args, incorrect_state)?;
    let Some((message, tag)) = sodium::stream_pull(&mut state, &args.str(1), &args.str(2)) else {
        return Ok(Value::Bool(false));
    };
    hold(args, 0, string(state));
    Ok(Value::array(Array::from_values([string(message), Value::Int(i64::from(tag))])))
}

fn rekey(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut state = state(interp, args, incorrect_state)?;
    sodium::stream_rekey(&mut state);
    hold(args, 0, string(state));
    Ok(Value::Null)
}

fn length(interp: &Interp, args: &Args) -> Result<usize> {
    match usize::try_from(args.int(0)) {
        Ok(length) if length > 0 => Ok(length),
        _ => Err(invalid(interp, args, 0, "must be greater than 0")),
    }
}

fn stream(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = length(interp, args)?;
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_STREAM_NONCEBYTES")?;
    let key = fixed(interp, args, 2, "SODIUM_CRYPTO_STREAM_KEYBYTES")?;
    Ok(string(done(interp, sodium::stream(length, &nonce, &key))?))
}

fn stream_xor(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_STREAM_NONCEBYTES")?;
    let key = fixed(interp, args, 2, "SODIUM_CRYPTO_STREAM_KEYBYTES")?;
    Ok(string(done(interp, sodium::stream_xor(&args.str(0), &nonce, &key))?))
}

fn stream_xchacha20(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = length(interp, args)?;
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_STREAM_XCHACHA20_NONCEBYTES")?;
    let key = fixed(interp, args, 2, "SODIUM_CRYPTO_STREAM_XCHACHA20_KEYBYTES")?;
    Ok(string(done(interp, sodium::stream_xchacha20(length, &nonce, &key))?))
}

fn stream_xchacha20_xor(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_STREAM_XCHACHA20_NONCEBYTES")?;
    let key = fixed(interp, args, 2, "SODIUM_CRYPTO_STREAM_XCHACHA20_KEYBYTES")?;
    Ok(string(done(interp, sodium::stream_xchacha20_xor(&args.str(0), &nonce, 0, &key))?))
}

fn stream_xchacha20_xor_ic(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_STREAM_XCHACHA20_NONCEBYTES")?;
    let key = fixed(interp, args, 3, "SODIUM_CRYPTO_STREAM_XCHACHA20_KEYBYTES")?;
    let counter = args.int(2) as u64;
    Ok(string(done(interp, sodium::stream_xchacha20_xor(&args.str(0), &nonce, counter, &key))?))
}
