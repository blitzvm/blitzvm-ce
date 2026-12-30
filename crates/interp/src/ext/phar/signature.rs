//! The signatures of archives.
//! Follows php-src 8.6 ext/phar/util.c (BSD-3-Clause, The PHP Group and Contributors).

use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_openssl::openssl::hash::MessageDigest;
use blitz_openssl::openssl::pkey::PKey;
use blitz_openssl::openssl::sign::{Signer, Verifier};
use sha1::Digest;
use std::io::Read;

pub const MD5: u32 = 1;
pub const SHA1: u32 = 2;
pub const SHA256: u32 = 3;
pub const SHA512: u32 = 4;
pub const OPENSSL: u32 = 0x10;
pub const OPENSSL_SHA256: u32 = 0x11;
pub const OPENSSL_SHA512: u32 = 0x12;

pub fn is_openssl(kind: u32) -> bool {
    matches!(kind, OPENSSL | OPENSSL_SHA256 | OPENSSL_SHA512)
}

pub fn name(kind: u32) -> Option<&'static str> {
    Some(match kind {
        MD5 => "MD5",
        SHA1 => "SHA-1",
        SHA256 => "SHA-256",
        SHA512 => "SHA-512",
        OPENSSL => "OpenSSL",
        OPENSSL_SHA256 => "OpenSSL_SHA256",
        OPENSSL_SHA512 => "OpenSSL_SHA512",
        _ => return None,
    })
}

fn digest(kind: u32, data: &[u8]) -> Vec<u8> {
    match kind {
        MD5 => md5::Md5::digest(data).to_vec(),
        SHA1 => sha1::Sha1::digest(data).to_vec(),
        SHA512 => sha2::Sha512::digest(data).to_vec(),
        _ => sha2::Sha256::digest(data).to_vec(),
    }
}

/// The length of a digest, for those that are not made with a key.
pub fn length(kind: u32) -> Option<usize> {
    (MD5..=SHA512).contains(&kind).then(|| digest(kind, b"").len())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn message_digest(kind: u32) -> MessageDigest {
    match kind {
        OPENSSL_SHA512 => MessageDigest::sha512(),
        OPENSSL_SHA256 => MessageDigest::sha256(),
        _ => MessageDigest::sha1(),
    }
}

/// The signature of `data`. A kind that is not known becomes SHA-256.
pub fn sign(kind: u32, data: &[u8], key: &[u8], fname: &str) -> Result<Vec<u8>, String> {
    if !is_openssl(kind) {
        return Ok(digest(kind, data));
    }
    let refused = || format!("unable to write phar \"{fname}\" with requested openssl signature");
    let key = PKey::private_key_from_pem_passphrase(key, b"").map_err(|_| refused())?;
    let mut signer = Signer::new(message_digest(kind), &key).map_err(|_| refused())?;
    signer.sign_oneshot_to_vec(data).map_err(|_| refused())
}

/// Checks a signature; an OpenSSL one against the key in `fname.pubkey`.
/// `open_basedir` holds for the key file as for any other
/// (`phar_verify_signature` looks for it and opens it as a stream).
pub fn verify(interp: &Interp, kind: u32, data: &[u8], signature: &[u8], fname: &[u8]) -> Result<(), &'static str> {
    let mut key_file = fname.to_vec();
    key_file.extend_from_slice(b".pubkey");
    // `None` for a name that is shut out.
    let key_file = basedir::permitted(interp, &key_file);
    if !is_openssl(kind) {
        if key_file.as_ref().is_some_and(|name| crate::include::os_path(name).exists()) {
            return Err("openssl public key found, but the signature does not use openssl");
        }
        if digest(kind, data) == signature {
            return Ok(());
        }
        return Err(if kind == SHA512 { "broken openssl signature" } else { "broken signature" });
    }
    let read = || {
        let mut file = basedir::open(interp, &key_file?, std::fs::OpenOptions::new().read(true), false).ok()?;
        let mut key = Vec::new();
        file.read_to_end(&mut key).ok()?;
        Some(key)
    };
    let public = read().filter(|k| !k.is_empty()).ok_or("openssl public key could not be read")?;
    let key = PKey::public_key_from_pem(&public).map_err(|_| "openssl signature could not be processed")?;
    let checked = Verifier::new(message_digest(kind), &key).and_then(|mut v| v.verify_oneshot(signature, data));
    if matches!(checked, Ok(true)) { Ok(()) } else { Err("broken openssl signature") }
}
