//! Signatures, encryption with a key pair, and sealed envelopes.
//!
//! Follows `ext/openssl/openssl.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::cipher::{cipher_by_name, digest_by_name, digest_by_number};
use super::key::{private_key, public_key};
use super::{assign, boolean, list, noted, string, value_error, warn};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::openssl::envelope::{Open, Seal};
use blitz_openssl::openssl::error::ErrorStack;
use blitz_openssl::openssl::hash::MessageDigest;
use blitz_openssl::openssl::pkey::{HasPublic, Id, PKey, PKeyRef, Public};
use blitz_openssl::openssl::pkey_ctx::PkeyCtx;
use blitz_openssl::openssl::rsa::Padding;
use blitz_openssl::openssl::sign::{RsaPssSaltlen, Signer, Verifier};
use blitz_openssl::openssl::symm;
use blitz_runtime::Value;

const PKCS1: i64 = 1;
const OAEP: i64 = 4;
const PSS: i64 = 6;
const SALT_AUTO: i64 = -2;

pub fn register(table: &mut Table) {
    table.add("openssl_sign", sign);
    table.add("openssl_verify", verify);
    table.add("openssl_private_encrypt", private_encrypt);
    table.add("openssl_private_decrypt", private_decrypt);
    table.add("openssl_public_encrypt", public_encrypt);
    table.add("openssl_public_decrypt", public_decrypt);
    table.add("openssl_seal", seal);
    table.add("openssl_open", open);
}

/// The digest named by a string or an `OPENSSL_ALGO_*` number. `None` after the
/// warning; `Some(None)` leaves the choice to the key.
fn chosen_digest(interp: &Interp, args: &Args, index: usize) -> Result<Option<Option<MessageDigest>>> {
    let (found, number) = match args.get(index) {
        Value::String(name) => (digest_by_name(&name), 1),
        _ => {
            let number = args.int_or(index, 1);
            (digest_by_number(number), number)
        }
    };
    if found.is_none() && number != 0 {
        warn(interp, args, "Unknown digest algorithm")?;
        return Ok(None);
    }
    Ok(Some(found))
}

/// The padding and salt length of an RSA signature.
struct Scheme {
    padding: Option<Padding>,
    salt: Option<RsaPssSaltlen>,
}

/// `None` after a warning.
fn scheme<T: HasPublic>(interp: &Interp, args: &Args, key: &PKeyRef<T>) -> Result<Option<Scheme>> {
    let (padding, salt) = (args.int(4), args.int_or(5, SALT_AUTO));
    let rsa = key.id() == Id::RSA;
    let padding = match padding {
        0 => None,
        _ if !rsa => {
            warn(interp, args, "Padding parameter is only supported for RSA keys")?;
            return Ok(None);
        }
        PSS => Some(Padding::PKCS1_PSS),
        PKCS1 => None,
        _ => {
            warn(interp, args, "Unknown padding type")?;
            return Ok(None);
        }
    };
    let salt = (padding.is_some() && salt != SALT_AUTO && (rsa || key.id() == Id::from_raw(912)))
        .then(|| RsaPssSaltlen::custom(i32::try_from(salt).unwrap_or(i32::MAX)));
    Ok(Some(Scheme { padding, salt }))
}

fn sign(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(2);
    let complaint = "Supplied key param cannot be coerced into a private key";
    let Some(key) = private_key(interp, args, &value, None, 3, complaint)? else { return boolean(false) };
    let Some(digest) = chosen_digest(interp, args, 3)? else { return boolean(false) };
    let Some(scheme) = scheme(interp, args, &key)? else { return boolean(false) };
    let data = args.str(0);
    let signed = (|| -> std::result::Result<Vec<u8>, ErrorStack> {
        let mut signer = match digest {
            Some(digest) => Signer::new(digest, &key)?,
            None => Signer::new_without_digest(&key)?,
        };
        if let Some(padding) = scheme.padding {
            signer.set_rsa_padding(padding)?;
        }
        if let Some(salt) = scheme.salt {
            signer.set_rsa_pss_saltlen(salt)?;
        }
        signer.sign_oneshot_to_vec(&data)
    })();
    match noted(interp, signed) {
        Some(signature) => {
            assign(args, 1, string(signature));
            boolean(true)
        }
        None => boolean(false),
    }
}

fn verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(digest) = chosen_digest(interp, args, 3)? else { return boolean(false) };
    let value = args.get(2);
    let complaint = "Supplied key param cannot be coerced into a public key";
    let Some(key) = public_key(interp, args, &value, 3, complaint)? else { return boolean(false) };
    let Some(scheme) = scheme(interp, args, &key)? else { return Ok(Value::Int(-1)) };
    let (data, signature) = (args.str(0), args.str(1));
    let begun = (|| -> std::result::Result<Verifier, ErrorStack> {
        let mut verifier = match digest {
            Some(digest) => Verifier::new(digest, &key)?,
            None => Verifier::new_without_digest(&key)?,
        };
        if let Some(padding) = scheme.padding {
            verifier.set_rsa_padding(padding)?;
        }
        if let Some(salt) = scheme.salt {
            verifier.set_rsa_pss_saltlen(salt)?;
        }
        Ok(verifier)
    })();
    let Some(mut verifier) = noted(interp, begun) else { return Ok(Value::Int(-1)) };
    Ok(Value::Int(match noted(interp, verifier.verify_oneshot(&signature, &data)) {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    }))
}

/// Sets the padding and, for OAEP, the digest; `false` after a warning.
fn prepare<T>(interp: &Interp, args: &Args, context: &mut PkeyCtx<T>) -> Result<bool> {
    let padding = args.int_or(3, PKCS1);
    let set = context.set_rsa_padding(Padding::from_raw(i32::try_from(padding).unwrap_or(0)));
    if noted(interp, set).is_none() {
        return Ok(false);
    }
    if let Some(name) = args.non_null(4).map(|_| args.str(4)) {
        if name.contains(&0) {
            return Err(value_error(interp, args, 5, "must not contain any null bytes"));
        }
        let Some(digest) = blitz_openssl::openssl::md::Md::from_nid(
            digest_by_name(&name).map_or(blitz_openssl::openssl::nid::Nid::UNDEF, |d| d.type_()),
        ) else {
            warn(interp, args, &format!("Unknown digest algorithm: {}", String::from_utf8_lossy(&name)))?;
            return Ok(false);
        };
        if padding == OAEP && noted(interp, context.set_rsa_oaep_md(digest)).is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Gives the result of one of the four key pair operations.
fn give(interp: &Interp, args: &mut Args, result: std::result::Result<Vec<u8>, ErrorStack>) -> Result<Value> {
    match noted(interp, result) {
        Some(out) => {
            assign(args, 1, string(out));
            boolean(true)
        }
        None => boolean(false),
    }
}

fn private_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(2);
    let complaint = "key param is not a valid private key";
    let Some(key) = private_key(interp, args, &value, None, 3, complaint)? else { return boolean(false) };
    let Some(mut context) = noted(interp, PkeyCtx::new(&key)) else { return boolean(false) };
    if noted(interp, context.sign_init()).is_none() || !prepare(interp, args, &mut context)? {
        return boolean(false);
    }
    let mut out = Vec::new();
    let result = context.sign_to_vec(&args.str(0), &mut out).map(|_| out);
    give(interp, args, result)
}

fn private_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(2);
    let complaint = "key parameter is not a valid private key";
    let Some(key) = private_key(interp, args, &value, None, 3, complaint)? else { return boolean(false) };
    let Some(mut context) = noted(interp, PkeyCtx::new(&key)) else { return boolean(false) };
    if noted(interp, context.decrypt_init()).is_none() || !prepare(interp, args, &mut context)? {
        return boolean(false);
    }
    let mut out = Vec::new();
    let result = context.decrypt_to_vec(&args.str(0), &mut out).map(|_| out);
    give(interp, args, result)
}

fn public_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(2);
    let complaint = "key parameter is not a valid public key";
    let Some(key) = public_key(interp, args, &value, 3, complaint)? else { return boolean(false) };
    let Some(mut context) = noted(interp, PkeyCtx::new(&key)) else { return boolean(false) };
    if noted(interp, context.encrypt_init()).is_none() || !prepare(interp, args, &mut context)? {
        return boolean(false);
    }
    let mut out = Vec::new();
    let result = context.encrypt_to_vec(&args.str(0), &mut out).map(|_| out);
    give(interp, args, result)
}

fn public_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(2);
    let complaint = "key parameter is not a valid public key";
    let Some(key) = public_key(interp, args, &value, 3, complaint)? else { return boolean(false) };
    let Some(mut context) = noted(interp, PkeyCtx::new(&key)) else { return boolean(false) };
    if noted(interp, context.verify_recover_init()).is_none() || !prepare(interp, args, &mut context)? {
        return boolean(false);
    }
    let data = args.str(0);
    let result = context.verify_recover(&data, None).and_then(|length| {
        let mut out = vec![0; length];
        let written = context.verify_recover(&data, Some(&mut out))?;
        out.truncate(written);
        Ok(out)
    });
    give(interp, args, result)
}

/// The older kind of cipher that envelopes take.
fn envelope_cipher(name: &[u8]) -> Option<symm::Cipher> {
    // A cipher no provider offers is still known by name, and fails in use.
    let nid = match cipher_by_name(name) {
        Some(cipher) => blitz_openssl::names::cipher_nid(&cipher),
        None => blitz_openssl::names::nid_of(&name.to_ascii_uppercase())?,
    };
    symm::Cipher::from_nid(nid)
}

fn seal(interp: &Interp, args: &mut Args) -> Result<Value> {
    let values: Vec<Value> = args.array(3).values().collect();
    if values.is_empty() {
        return Err(value_error(interp, args, 4, "must not be empty"));
    }
    let Some(cipher) = envelope_cipher(&args.str(4)) else {
        warn(interp, args, "Unknown cipher algorithm")?;
        return boolean(false);
    };
    let wants_iv = args.len() > 5;
    if !wants_iv && cipher.iv_len().is_some_and(|l| l > 0) {
        return Err(value_error(interp, args, 6, "cannot be null for the chosen cipher algorithm"));
    }
    let mut keys: Vec<PKey<Public>> = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let complaint = format!("Not a public key ({}th member of pubkeys)", index + 1);
        let Some(key) = public_key(interp, args, value, 4, &complaint)? else { return boolean(false) };
        keys.push(key);
    }
    let data = args.str(0);
    let sealed = (|| -> std::result::Result<_, ErrorStack> {
        let mut seal = Seal::new(cipher, &keys)?;
        let mut out = vec![0; data.len() + 2 * cipher.block_size()];
        let written = seal.update(&data, &mut out)?;
        let total = written + seal.finalize(&mut out[written..])?;
        out.truncate(total);
        let envelopes: Vec<Vec<u8>> = seal.encrypted_keys().to_vec();
        Ok((out, envelopes, seal.iv().map(<[u8]>::to_vec)))
    })();
    let Some((out, envelopes, iv)) = noted(interp, sealed) else { return boolean(false) };
    let length = out.len() as i64;
    if length > 0 {
        assign(args, 1, string(out));
        assign(args, 2, list(envelopes.into_iter().map(string)));
        if wants_iv {
            assign(args, 5, string(iv.unwrap_or_default()));
        }
    }
    Ok(Value::Int(length))
}

fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(3);
    let complaint = "Unable to coerce parameter 4 into a private key";
    let Some(key) = private_key(interp, args, &value, None, 4, complaint)? else { return boolean(false) };
    let Some(cipher) = envelope_cipher(&args.str(4)) else {
        warn(interp, args, "Unknown cipher algorithm")?;
        return boolean(false);
    };
    let iv = args.non_null(5).map(|_| args.str(5));
    let needed = cipher.iv_len().unwrap_or(0);
    if needed > 0 {
        let Some(iv) = &iv else {
            return Err(value_error(interp, args, 6, "cannot be null for the chosen cipher algorithm"));
        };
        if iv.len() != needed {
            warn(interp, args, "IV length is invalid")?;
            return boolean(false);
        }
    }
    let (data, envelope) = (args.str(0), args.str(2));
    let opened = (|| -> std::result::Result<Vec<u8>, ErrorStack> {
        let iv = iv.as_ref().filter(|_| needed > 0).map(|iv| iv.as_slice());
        let mut open = Open::new(cipher, &key, iv, &envelope)?;
        let mut out = vec![0; data.len() + 2 * cipher.block_size()];
        let written = open.update(&data, &mut out)?;
        let total = written + open.finalize(&mut out[written..])?;
        out.truncate(total);
        Ok(out)
    })();
    match noted(interp, opened) {
        Some(out) if !out.is_empty() => {
            assign(args, 1, string(out));
            boolean(true)
        }
        _ => boolean(false),
    }
}
