//! Certificates and requests: what `openssl` cannot read or set.
//!
//! Follows `ext/openssl/openssl_backend_common.c` and `ext/openssl/xp_ssl.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.
//! The subjectAltName handling there is after a fix by Christian Heimes.

use crate::mem::{Bio, copy, positive};
use foreign_types::{ForeignType, ForeignTypeRef};
use openssl::asn1::Asn1TimeRef;
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::{PKeyRef, Private};
use openssl::x509::{GeneralNameRef, X509, X509NameRef, X509Ref, X509Req, X509StoreContextRef};
use std::ffi::{CStr, CString, c_char, c_int, c_uchar, c_void};
use std::ptr;

/// The start of `OTHERNAME`: an identifier, then the value.
#[repr(C)]
struct OtherName {
    type_id: *const c_void,
    value: *const c_void,
}

/// Whether a subject alternative name is an SRV-ID: an `otherName` of the
/// type `id-on-dnsSRV`.
pub fn is_srv_name(name: &GeneralNameRef) -> bool {
    let mut buffer = [0 as c_char; 32];
    // SAFETY: the pointer is that of a live `GENERAL_NAME`, whose `d` is an
    // `OTHERNAME` for this type; the text is written within the length.
    unsafe {
        let name = &*name.as_ptr();
        if name.type_ != openssl_sys::GEN_OTHERNAME || name.d.is_null() {
            return false;
        }
        let other = &*name.d.cast::<OtherName>();
        if OBJ_obj2txt(buffer.as_mut_ptr(), buffer.len() as c_int, other.type_id, 1) <= 0 {
            return false;
        }
        CStr::from_ptr(buffer.as_ptr()).to_bytes() == b"1.3.6.1.5.5.7.8.7"
    }
}

unsafe extern "C" {
    fn X509_NAME_oneline(name: *const c_void, buffer: *mut c_char, length: c_int) -> *mut c_char;
    fn CRYPTO_free(pointer: *mut c_void, file: *const c_char, line: c_int);
    fn ASN1_STRING_get0_data(string: *const c_void) -> *const c_uchar;
    fn ASN1_STRING_length(string: *const c_void) -> c_int;
    fn ASN1_STRING_type(string: *const c_void) -> c_int;
    fn X509_get_ext_count(certificate: *const c_void) -> c_int;
    fn X509_get_ext(certificate: *const c_void, index: c_int) -> *const c_void;
    fn X509_EXTENSION_get_object(extension: *const c_void) -> *const c_void;
    fn X509_EXTENSION_get_critical(extension: *const c_void) -> c_int;
    fn X509_EXTENSION_get_data(extension: *const c_void) -> *const c_void;
    fn GENERAL_NAME_print(out: *mut c_void, name: *const c_void) -> c_int;
    fn X509V3_EXT_print(out: *mut c_void, extension: *const c_void, flags: u64, indent: c_int) -> c_int;
    fn OBJ_obj2nid(object: *const c_void) -> c_int;
    fn OBJ_obj2txt(buffer: *mut c_char, length: c_int, object: *const c_void, no_name: c_int) -> c_int;
    fn X509_PURPOSE_get_count() -> c_int;
    fn X509_PURPOSE_get0(index: c_int) -> *const c_void;
    fn X509_PURPOSE_get_id(purpose: *const c_void) -> c_int;
    fn X509_PURPOSE_get0_sname(purpose: *const c_void) -> *const c_char;
    fn X509_PURPOSE_get0_name(purpose: *const c_void) -> *const c_char;
    fn X509_check_purpose(certificate: *const c_void, id: c_int, authority: c_int) -> c_int;
    fn X509_check_private_key(certificate: *const c_void, key: *const c_void) -> c_int;
    fn X509_STORE_CTX_set_purpose(context: *mut c_void, purpose: c_int) -> c_int;
    fn X509_sign(certificate: *mut c_void, key: *const c_void, digest: *const c_void) -> c_int;
    fn X509_REQ_sign(request: *mut c_void, key: *const c_void, digest: *const c_void) -> c_int;
    fn X509_REQ_add1_attr_by_txt(
        request: *mut c_void,
        name: *const c_char,
        kind: c_int,
        bytes: *const c_uchar,
        length: c_int,
    ) -> c_int;
    fn ASN1_STRING_set_default_mask_asc(mask: *const c_char) -> c_int;
    fn X509_get_default_cert_file() -> *const c_char;
    fn X509_get_default_cert_file_env() -> *const c_char;
    fn X509_get_default_cert_dir() -> *const c_char;
    fn X509_get_default_cert_dir_env() -> *const c_char;
    fn X509_get_default_private_dir() -> *const c_char;
    fn X509_get_default_cert_area() -> *const c_char;
}

/// The name written on one line, `/C=UK/O=...`.
pub fn oneline(name: &X509NameRef) -> Vec<u8> {
    // SAFETY: the library allocates a NUL-terminated string, copied and freed.
    unsafe {
        let text = X509_NAME_oneline(name.as_ptr().cast(), ptr::null_mut(), 0);
        if text.is_null() {
            return Vec::new();
        }
        let owned = CStr::from_ptr(text).to_bytes().to_vec();
        CRYPTO_free(text.cast(), c"x509.rs".as_ptr(), 0);
        owned
    }
}

/// The bytes of a time as the certificate holds them, and whether it is a
/// `GeneralizedTime` (with a four digit year).
pub fn time_bytes(time: &Asn1TimeRef) -> (Vec<u8>, bool) {
    const V_ASN1_GENERALIZEDTIME: c_int = 24;
    let pointer = time.as_ptr().cast::<c_void>();
    // SAFETY: a time is an ASN1_STRING, alive for the call.
    unsafe {
        let length = ASN1_STRING_length(pointer).max(0) as usize;
        (copy(ASN1_STRING_get0_data(pointer), length), ASN1_STRING_type(pointer) == V_ASN1_GENERALIZEDTIME)
    }
}

pub struct Extension {
    /// The short name, or the dotted identifier of an unknown one.
    pub name: Vec<u8>,
    pub critical: bool,
    /// As OpenSSL prints it, else its bytes.
    pub text: Vec<u8>,
}

/// The alternative names as PHP writes them: the library's printer stops at a
/// NUL byte in a name, which would hide what follows it (CVE-2013-4073).
fn alternative_names(certificate: &X509Ref) -> Result<Option<Vec<u8>>, ErrorStack> {
    let Some(names) = certificate.subject_alt_names() else { return Ok(None) };
    let mut text = Vec::new();
    for (index, name) in names.iter().enumerate() {
        if index > 0 {
            text.extend_from_slice(b", ");
        }
        // The crate reads the three kinds of text names as UTF-8 only, so
        // their bytes are taken from the string itself.
        let (label, bytes) = if let Some(email) = name.email() {
            ("email:", email.as_bytes())
        } else if let Some(dns) = name.dnsname() {
            ("DNS:", dns.as_bytes())
        } else if let Some(uri) = name.uri() {
            ("URI:", uri.as_bytes())
        } else {
            let out = Bio::sink()?;
            // SAFETY: the name belongs to the stack above.
            unsafe { GENERAL_NAME_print(out.ptr(), name.as_ptr().cast()) };
            text.extend(out.contents());
            continue;
        };
        text.extend_from_slice(label.as_bytes());
        text.extend_from_slice(bytes);
    }
    Ok(Some(text))
}

pub fn extensions(certificate: &X509Ref) -> Result<Vec<Extension>, ErrorStack> {
    const NID_SUBJECT_ALT_NAME: c_int = 85;
    let names = alternative_names(certificate)?;
    let certificate = certificate.as_ptr().cast::<c_void>();
    let mut found = Vec::new();
    // SAFETY: the extensions belong to the certificate, which outlives the loop.
    unsafe {
        for index in 0..X509_get_ext_count(certificate) {
            let extension = X509_get_ext(certificate, index);
            let object = X509_EXTENSION_get_object(extension);
            let nid = OBJ_obj2nid(object);
            let name = if nid != 0 {
                Nid::from_raw(nid).short_name()?.as_bytes().to_vec()
            } else {
                let mut buffer = [0 as c_char; 256];
                OBJ_obj2txt(buffer.as_mut_ptr(), 255, object, 1);
                CStr::from_ptr(buffer.as_ptr()).to_bytes().to_vec()
            };
            let out = Bio::sink()?;
            let text = if nid == NID_SUBJECT_ALT_NAME
                && let Some(names) = &names
            {
                names.clone()
            } else if X509V3_EXT_print(out.ptr(), extension, 0, 0) > 0 {
                out.contents()
            } else {
                let data = X509_EXTENSION_get_data(extension);
                copy(ASN1_STRING_get0_data(data), ASN1_STRING_length(data).max(0) as usize)
            };
            found.push(Extension { name, critical: X509_EXTENSION_get_critical(extension) != 0, text });
        }
    }
    Ok(found)
}

pub struct Purpose {
    pub id: i32,
    /// Whether the certificate may be used so, and as an authority for it.
    pub end: bool,
    pub authority: bool,
    pub short_name: &'static str,
    pub long_name: &'static str,
}

pub fn purposes(certificate: &X509Ref) -> Vec<Purpose> {
    let certificate = certificate.as_ptr().cast::<c_void>();
    // SAFETY: the table of purposes and its names are static.
    unsafe {
        let text = |name: *const c_char| CStr::from_ptr(name).to_str().unwrap_or_default();
        (0..X509_PURPOSE_get_count())
            .map(|index| {
                let purpose = X509_PURPOSE_get0(index);
                let id = X509_PURPOSE_get_id(purpose);
                Purpose {
                    id,
                    end: X509_check_purpose(certificate, id, 0) != 0,
                    authority: X509_check_purpose(certificate, id, 1) != 0,
                    short_name: text(X509_PURPOSE_get0_sname(purpose)),
                    long_name: text(X509_PURPOSE_get0_name(purpose)),
                }
            })
            .collect()
    }
}

/// Whether the key is the one of the certificate.
pub fn key_matches(certificate: &X509Ref, key: &PKeyRef<Private>) -> bool {
    // SAFETY: both are alive.
    unsafe { X509_check_private_key(certificate.as_ptr().cast(), key.as_ptr().cast()) == 1 }
}

fn digest_pointer(digest: Option<MessageDigest>) -> *const c_void {
    digest.map_or(ptr::null(), |digest| digest.as_ptr().cast())
}

/// Sets the purpose of one verification, after `init`.
pub fn set_purpose(context: &mut X509StoreContextRef, purpose: c_int) -> Result<(), ErrorStack> {
    // SAFETY: the pointer is that of a live `X509_STORE_CTX` borrowed uniquely.
    let done = unsafe { X509_STORE_CTX_set_purpose(context.as_ptr().cast(), purpose) };
    if done == 1 { Ok(()) } else { Err(ErrorStack::get()) }
}

/// Signs a certificate; no digest is for keys that bring their own.
pub fn sign(certificate: &mut X509, key: &PKeyRef<Private>, digest: Option<MessageDigest>) -> Result<(), ErrorStack> {
    // SAFETY: the certificate is owned by the caller and borrowed mutably.
    positive(unsafe { X509_sign(certificate.as_ptr().cast(), key.as_ptr().cast(), digest_pointer(digest)) })
}

pub fn sign_request(
    request: &mut X509Req,
    key: &PKeyRef<Private>,
    digest: Option<MessageDigest>,
) -> Result<(), ErrorStack> {
    // SAFETY: the request is owned by the caller and borrowed mutably.
    positive(unsafe { X509_REQ_sign(request.as_ptr().cast(), key.as_ptr().cast(), digest_pointer(digest)) })
}

pub fn add_attribute(request: &mut X509Req, name: &[u8], value: &[u8]) -> Result<(), ErrorStack> {
    const MBSTRING_UTF8: c_int = 0x1000;
    let Ok(name) = CString::new(name) else { return Ok(()) };
    // SAFETY: the name is NUL-terminated, the value is copied within its length.
    positive(unsafe {
        X509_REQ_add1_attr_by_txt(
            request.as_ptr().cast(),
            name.as_ptr(),
            MBSTRING_UTF8,
            value.as_ptr(),
            value.len() as c_int,
        )
    })
}

/// The string types new names may use, as `string_mask` of a configuration.
pub fn set_string_mask(mask: &str) -> bool {
    let Ok(mask) = CString::new(mask) else { return false };
    // SAFETY: a NUL-terminated string.
    unsafe { ASN1_STRING_set_default_mask_asc(mask.as_ptr()) != 0 }
}

/// Where the library looks for certificates.
pub struct Locations {
    pub cert_file: &'static str,
    pub cert_file_env: &'static str,
    pub cert_dir: &'static str,
    pub cert_dir_env: &'static str,
    pub private_dir: &'static str,
    pub cert_area: &'static str,
}

pub fn locations() -> Locations {
    // SAFETY: the functions return static strings of the library.
    unsafe {
        let text = |name: *const c_char| CStr::from_ptr(name).to_str().unwrap_or_default();
        Locations {
            cert_file: text(X509_get_default_cert_file()),
            cert_file_env: text(X509_get_default_cert_file_env()),
            cert_dir: text(X509_get_default_cert_dir()),
            cert_dir_env: text(X509_get_default_cert_dir_env()),
            private_dir: text(X509_get_default_private_dir()),
            cert_area: text(X509_get_default_cert_area()),
        }
    }
}
