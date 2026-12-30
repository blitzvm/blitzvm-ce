//! Netscape's signed public key and challenge (SPKAC).
//!
//! Follows `ext/openssl/openssl.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::mem::{check, copy, positive};
use foreign_types::{ForeignType, ForeignTypeRef};
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::pkey::{PKey, PKeyRef, Private, Public};
use std::ffi::{CStr, c_char, c_int, c_uchar, c_void};

/// The layout of `Netscape_spki_st` and of its first part.
#[repr(C)]
struct Signed {
    content: *mut Content,
}

#[repr(C)]
struct Content {
    public_key: *mut c_void,
    challenge: *mut c_void,
}

unsafe extern "C" {
    fn NETSCAPE_SPKI_new() -> *mut Signed;
    fn NETSCAPE_SPKI_free(spki: *mut Signed);
    fn NETSCAPE_SPKI_set_pubkey(spki: *mut Signed, key: *mut c_void) -> c_int;
    fn NETSCAPE_SPKI_get_pubkey(spki: *mut Signed) -> *mut c_void;
    fn NETSCAPE_SPKI_sign(spki: *mut Signed, key: *mut c_void, digest: *const c_void) -> c_int;
    fn NETSCAPE_SPKI_verify(spki: *mut Signed, key: *mut c_void) -> c_int;
    fn NETSCAPE_SPKI_b64_encode(spki: *mut Signed) -> *mut c_char;
    fn NETSCAPE_SPKI_b64_decode(text: *const c_char, length: c_int) -> *mut Signed;
    fn ASN1_STRING_set(string: *mut c_void, data: *const c_void, length: c_int) -> c_int;
    fn ASN1_STRING_get0_data(string: *const c_void) -> *const c_uchar;
    fn ASN1_STRING_length(string: *const c_void) -> c_int;
    fn CRYPTO_free(pointer: *mut c_void, file: *const c_char, line: c_int);
}

pub struct Spki(*mut Signed);

impl Drop for Spki {
    fn drop(&mut self) {
        // SAFETY: owned, freed once.
        unsafe { NETSCAPE_SPKI_free(self.0) };
    }
}

impl Spki {
    /// The base64 text of the key and challenge, signed with the key.
    pub fn create(challenge: &[u8], key: &PKeyRef<Private>, digest: MessageDigest) -> Result<Vec<u8>, ErrorStack> {
        // SAFETY: the structure is ours; the challenge is copied into it, and
        // the text returned is copied and freed.
        unsafe {
            let spki = Spki(check(NETSCAPE_SPKI_new())?);
            let content = &*(*spki.0).content;
            positive(ASN1_STRING_set(content.challenge, challenge.as_ptr().cast(), challenge.len() as c_int))?;
            positive(NETSCAPE_SPKI_set_pubkey(spki.0, key.as_ptr().cast()))?;
            positive(NETSCAPE_SPKI_sign(spki.0, key.as_ptr().cast(), digest.as_ptr().cast()))?;
            let text = check(NETSCAPE_SPKI_b64_encode(spki.0))?;
            let owned = CStr::from_ptr(text).to_bytes().to_vec();
            CRYPTO_free(text.cast(), c"spki.rs".as_ptr(), 0);
            Ok(owned)
        }
    }

    pub fn decode(text: &[u8]) -> Result<Spki, ErrorStack> {
        // SAFETY: the length is that of the slice.
        let spki = unsafe { NETSCAPE_SPKI_b64_decode(text.as_ptr().cast(), text.len() as c_int) };
        Ok(Spki(check(spki)?))
    }

    pub fn public_key(&self) -> Result<PKey<Public>, ErrorStack> {
        // SAFETY: the key returned is a new reference, which `PKey` owns.
        unsafe {
            let key = check(NETSCAPE_SPKI_get_pubkey(self.0))?;
            Ok(PKey::from_ptr(key.cast()))
        }
    }

    pub fn verify(&self) -> Result<bool, ErrorStack> {
        let key = self.public_key()?;
        // SAFETY: both are alive.
        let result = unsafe { NETSCAPE_SPKI_verify(self.0, key.as_ptr().cast()) };
        if result > 0 { Ok(true) } else { Err(ErrorStack::get()) }
    }

    pub fn challenge(&self) -> Vec<u8> {
        // SAFETY: the string belongs to the structure and is copied.
        unsafe {
            let challenge = (*(*self.0).content).challenge;
            copy(ASN1_STRING_get0_data(challenge), ASN1_STRING_length(challenge).max(0) as usize)
        }
    }

    /// The public key as PEM.
    pub fn public_key_pem(&self) -> Result<Vec<u8>, ErrorStack> {
        self.public_key()?.public_key_to_pem()
    }
}
