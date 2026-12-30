//! Netscape's signed public key and challenge (SPKAC).
//!
//! Follows `ext/openssl/openssl.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::cipher::digest_by_number;
use super::key::private_key;
use super::{boolean, noted, store_pending, string, warn};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::spki::Spki;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("openssl_spki_new", spki_new);
    table.add("openssl_spki_verify", spki_verify);
    table.add("openssl_spki_export", spki_export);
    table.add("openssl_spki_export_challenge", spki_export_challenge);
}

fn spki_new(interp: &Interp, args: &mut Args) -> Result<Value> {
    let challenge = args.str(1);
    let value = args.get(0);
    let complaint = "Unable to use supplied private key";
    let Some(key) = private_key(interp, args, &value, Some(&challenge), 1, complaint)? else { return boolean(false) };
    let Some(digest) = digest_by_number(args.int_or(2, 2)) else {
        warn(interp, args, "Unknown digest algorithm")?;
        return boolean(false);
    };
    match noted(interp, Spki::create(&challenge, &key, digest)) {
        Some(text) => Ok(string([b"SPKAC=".as_slice(), &text].concat())),
        None => {
            warn(interp, args, "Unable to sign with specified digest algorithm")?;
            boolean(false)
        }
    }
}

/// The structure in the first argument, line breaks aside.
fn decoded(interp: &Interp, args: &Args, complaint: &str) -> Result<Option<Spki>> {
    let text: Vec<u8> = args.str(0).iter().copied().filter(|b| !matches!(b, b'\n' | b'\r')).collect();
    if text.is_empty() {
        warn(interp, args, "Invalid SPKAC")?;
        return Ok(None);
    }
    let found = noted(interp, Spki::decode(&text));
    if found.is_none() {
        warn(interp, args, complaint)?;
    }
    Ok(found)
}

fn spki_verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(spki) = decoded(interp, args, "Unable to decode supplied SPKAC")? else { return boolean(false) };
    let valid = noted(interp, spki.verify()).is_some();
    if !valid {
        store_pending(interp);
    }
    boolean(valid)
}

fn spki_export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(spki) = decoded(interp, args, "Unable to decode supplied SPKAC")? else { return boolean(false) };
    Ok(noted(interp, spki.public_key_pem()).map_or(Value::Bool(false), string))
}

fn spki_export_challenge(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(spki) = decoded(interp, args, "Unable to decode SPKAC")? else { return boolean(false) };
    Ok(string(spki.challenge()))
}
