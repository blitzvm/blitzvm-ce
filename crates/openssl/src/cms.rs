//! Cryptographic Message Syntax: signing, verifying and encrypting.
//!
//! Follows `ext/openssl/openssl.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::mem::{Bio, check, positive};
use foreign_types::{ForeignType, ForeignTypeRef};
use openssl::cipher::CipherRef;
use openssl::error::ErrorStack;
use openssl::pkey::{PKey, Private};
use openssl::stack::{Stack, StackRef};
use openssl::x509::store::X509StoreRef;
use openssl::x509::{X509, X509Crl};
use std::ffi::{c_int, c_uint, c_void};
use std::ptr;

unsafe extern "C" {
    fn CMS_ContentInfo_free(cms: *mut c_void);
    fn CMS_sign(
        certificate: *mut c_void,
        key: *mut c_void,
        others: *mut c_void,
        data: *mut c_void,
        flags: c_uint,
    ) -> *mut c_void;
    fn CMS_encrypt(certificates: *mut c_void, data: *mut c_void, cipher: *const c_void, flags: c_uint)
    -> *mut c_void;
    fn CMS_decrypt(
        cms: *mut c_void,
        key: *mut c_void,
        certificate: *mut c_void,
        content: *mut c_void,
        out: *mut c_void,
        flags: c_uint,
    ) -> c_int;
    fn CMS_verify(
        cms: *mut c_void,
        certificates: *mut c_void,
        store: *mut c_void,
        content: *mut c_void,
        out: *mut c_void,
        flags: c_uint,
    ) -> c_int;
    fn CMS_final(cms: *mut c_void, data: *mut c_void, content: *mut c_void, flags: c_uint) -> c_int;
    fn CMS_get0_signers(cms: *mut c_void) -> *mut c_void;
    fn CMS_get1_certs(cms: *mut c_void) -> *mut c_void;
    fn CMS_get1_crls(cms: *mut c_void) -> *mut c_void;
    fn OPENSSL_sk_num(stack: *const c_void) -> c_int;
    fn OPENSSL_sk_value(stack: *const c_void, index: c_int) -> *mut c_void;
    fn OPENSSL_sk_free(stack: *mut c_void);
    fn X509_up_ref(certificate: *mut c_void) -> c_int;
    fn d2i_CMS_bio(bio: *mut c_void, cms: *mut *mut c_void) -> *mut c_void;
    fn i2d_CMS_bio(bio: *mut c_void, cms: *mut c_void) -> c_int;
    fn PEM_read_bio_CMS(
        bio: *mut c_void,
        cms: *mut *mut c_void,
        password: *mut c_void,
        data: *mut c_void,
    ) -> *mut c_void;
    fn PEM_write_bio_CMS(bio: *mut c_void, cms: *mut c_void) -> c_int;
    fn PEM_write_bio_CMS_stream(out: *mut c_void, cms: *mut c_void, data: *mut c_void, flags: c_int) -> c_int;
    fn SMIME_read_CMS(bio: *mut c_void, content: *mut *mut c_void) -> *mut c_void;
    fn SMIME_write_CMS(out: *mut c_void, cms: *mut c_void, data: *mut c_void, flags: c_int) -> c_int;
    fn BIO_free_all(bio: *mut c_void);
    fn BIO_ctrl(bio: *mut c_void, cmd: c_int, larg: std::ffi::c_long, parg: *mut c_void) -> std::ffi::c_long;
}

const CMS_STREAM: u32 = 0x1000;
const CMS_PARTIAL: u32 = 0x4000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Der,
    Smime,
    Pem,
}

pub struct Cms(*mut c_void);

impl Drop for Cms {
    fn drop(&mut self) {
        // SAFETY: owned, freed once.
        unsafe { CMS_ContentInfo_free(self.0) };
    }
}

impl Cms {
    pub fn sign(
        certificate: &X509,
        key: &PKey<Private>,
        others: &StackRef<X509>,
        data: &[u8],
        flags: u32,
    ) -> Result<Cms, ErrorStack> {
        let data = Bio::reading(data)?;
        // SAFETY: the arguments are alive; a streaming structure keeps no
        // pointer to the data BIO until it is given again.
        let cms = unsafe {
            CMS_sign(certificate.as_ptr().cast(), key.as_ptr().cast(), others.as_ptr().cast(), data.ptr(), flags)
        };
        Ok(Cms(check(cms)?))
    }

    pub fn encrypt(
        certificates: &Stack<X509>,
        data: &[u8],
        cipher: &CipherRef,
        flags: u32,
    ) -> Result<Cms, ErrorStack> {
        let data = Bio::reading(data)?;
        // SAFETY: as above.
        let cms = unsafe { CMS_encrypt(certificates.as_ptr().cast(), data.ptr(), cipher.as_ptr().cast(), flags) };
        Ok(Cms(check(cms)?))
    }

    /// The structure written out; `headers` come before an S/MIME message.
    pub fn write(&mut self, data: &[u8], encoding: Encoding, flags: u32, headers: &[u8]) -> Result<Vec<u8>, ErrorStack> {
        let out = Bio::sink()?;
        let input = Bio::reading(data)?;
        // SAFETY: the structure and both BIOs are alive across the calls.
        unsafe {
            if encoding != Encoding::Smime && flags & CMS_PARTIAL != 0 && flags & CMS_STREAM == 0 {
                positive(CMS_final(self.0, input.ptr(), ptr::null_mut(), flags))?;
            }
            match encoding {
                Encoding::Smime => {
                    out.write(headers);
                    positive(SMIME_write_CMS(out.ptr(), self.0, input.ptr(), flags as c_int))?;
                }
                Encoding::Der => positive(i2d_CMS_bio(out.ptr(), self.0))?,
                Encoding::Pem if flags & CMS_STREAM != 0 => {
                    positive(PEM_write_bio_CMS_stream(out.ptr(), self.0, input.ptr(), flags as c_int))?;
                }
                Encoding::Pem => positive(PEM_write_bio_CMS(out.ptr(), self.0))?,
            }
        }
        Ok(out.contents())
    }

    /// The structure and, of a detached S/MIME signature, what it signs.
    pub fn read(data: &[u8], encoding: Encoding) -> Result<(Cms, Option<Vec<u8>>), ErrorStack> {
        let input = Bio::reading(data)?;
        // SAFETY: the content BIO returned is ours to read and free.
        unsafe {
            let mut content: *mut c_void = ptr::null_mut();
            let cms = match encoding {
                Encoding::Der => d2i_CMS_bio(input.ptr(), ptr::null_mut()),
                Encoding::Pem => PEM_read_bio_CMS(input.ptr(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()),
                Encoding::Smime => SMIME_read_CMS(input.ptr(), &mut content),
            };
            let detached = (!content.is_null()).then(|| {
                const BIO_CTRL_INFO: c_int = 3;
                let mut start: *const u8 = ptr::null();
                let length = BIO_ctrl(content, BIO_CTRL_INFO, 0, (&raw mut start).cast());
                let owned = crate::mem::copy(start, length.max(0) as usize);
                BIO_free_all(content);
                owned
            });
            Ok((Cms(check(cms)?), detached))
        }
    }

    /// Verifies the signatures and gives the signed content.
    pub fn verify(
        &mut self,
        certificates: &StackRef<X509>,
        store: &X509StoreRef,
        content: Option<&[u8]>,
        flags: u32,
    ) -> Result<Vec<u8>, ErrorStack> {
        let out = Bio::sink()?;
        let content = content.map(Bio::reading).transpose()?;
        let data = content.as_ref().map_or(ptr::null_mut(), Bio::ptr);
        // SAFETY: everything is alive for the call.
        positive(unsafe {
            CMS_verify(self.0, certificates.as_ptr().cast(), store.as_ptr().cast(), data, out.ptr(), flags)
        })?;
        Ok(out.contents())
    }

    pub fn decrypt(&mut self, key: &PKey<Private>, certificate: &X509) -> Result<Vec<u8>, ErrorStack> {
        let out = Bio::sink()?;
        // SAFETY: everything is alive for the call.
        positive(unsafe {
            CMS_decrypt(self.0, key.as_ptr().cast(), certificate.as_ptr().cast(), ptr::null_mut(), out.ptr(), 0)
        })?;
        Ok(out.contents())
    }

    /// The certificates of the signers, after a verification.
    pub fn signers(&mut self) -> Vec<X509> {
        // SAFETY: the stack is ours, its certificates belong to the structure:
        // each gets a reference of its own.
        unsafe {
            let stack = CMS_get0_signers(self.0);
            if stack.is_null() {
                return Vec::new();
            }
            let found = (0..OPENSSL_sk_num(stack))
                .map(|i| {
                    let certificate = OPENSSL_sk_value(stack, i);
                    X509_up_ref(certificate);
                    X509::from_ptr(certificate.cast())
                })
                .collect();
            OPENSSL_sk_free(stack);
            found
        }
    }

    /// The certificates and revocation lists that are carried along.
    pub fn carried(&mut self) -> (Vec<X509>, Vec<X509Crl>) {
        // SAFETY: both stacks and their entries are new references of ours.
        unsafe {
            let certificates = CMS_get1_certs(self.0);
            let lists = CMS_get1_crls(self.0);
            let entries = |stack: *mut c_void| {
                let count = if stack.is_null() { 0 } else { OPENSSL_sk_num(stack) };
                (0..count).map(|i| OPENSSL_sk_value(stack, i)).collect::<Vec<_>>()
            };
            let found = (
                entries(certificates).into_iter().map(|p| X509::from_ptr(p.cast())).collect(),
                entries(lists).into_iter().map(|p| X509Crl::from_ptr(p.cast())).collect(),
            );
            OPENSSL_sk_free(certificates);
            OPENSSL_sk_free(lists);
            found
        }
    }
}
