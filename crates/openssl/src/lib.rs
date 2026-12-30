//! OpenSSL for the openssl extension and TLS streams. Most of it is the safe
//! `openssl` crate, passed on as [`openssl`]; this is a C binding, and its
//! modules hold what that crate has no interface for: the one place with
//! `unsafe`.
//!
//! Functions bound, all from OpenSSL's libcrypto:
//!
//! - [`names`]: `ERR_error_string_n`, `OBJ_NAME_do_all_sorted`,
//!   `EVP_CIPHER_do_all_provided`, `EVP_CIPHER_get0_name`,
//!   `EVP_CIPHER_names_do_all`, `EVP_CIPHER_get_mode`, `EVP_CIPHER_get_nid`,
//!   `EC_get_builtin_curves`, `OBJ_nid2obj`, `OBJ_obj2txt`, `OBJ_txt2nid`,
//!   `OBJ_create`.
//! - [`x509`]: `X509_NAME_oneline`, the
//!   `GENERAL_NAME` of an `otherName`, `ASN1_STRING_get0_data`,
//!   `ASN1_STRING_get_length`, `ASN1_STRING_type`, `X509_get_ext_count`,
//!   `X509_get_ext`, `X509_EXTENSION_get_object`,
//!   `X509_EXTENSION_get_critical`, `X509_EXTENSION_get_data`,
//!   `X509V3_EXT_print`, the `X509_PURPOSE_*` readers, `X509_check_purpose`,
//!   `X509_check_private_key`, `X509_STORE_CTX_set_purpose`, `X509_sign`, `X509_REQ_sign`,
//!   `X509_REQ_add1_attr_by_txt`, `X509_get_default_*`,
//!   `ASN1_STRING_set_default_mask_asc`, and the memory `BIO` functions.
//! - [`config`]: `NCONF_*` and `X509V3_EXT_add_nconf`.
//! - [`files`]: `BIO_new_file`, `BIO_read`, `BIO_write`.
//! - [`spki`]: `NETSCAPE_SPKI_*`.
//! - [`cms`]: `CMS_*`, `SMIME_read_CMS`, `SMIME_write_CMS` and the DER and
//!   PEM readers and writers of CMS.
//! - [`session`]: `SSL_SESSION_*`, `PEM_*_bio_SSL_SESSION`, `SSL_CIPHER_*`,
//!   the TLS 1.3 PSK callbacks and the early data settings of libssl.
//!
//! Why the lifetimes hold:
//!
//! - Every pointer handed to OpenSSL comes from a reference or an owned value
//!   of this crate or of `openssl` that lives across the call; lengths are the
//!   lengths of the slices.
//! - Owned C objects ([`config::Config`], [`cms::Cms`] and the memory BIOs)
//!   are freed once in `drop` and are neither `Clone` nor `Copy`; their raw
//!   pointers keep them off other threads.
//! - Data OpenSSL returns by pointer is copied out before its owner is
//!   dropped. A memory BIO made over a slice borrows it.

pub use openssl;

pub mod cms;
pub mod config;
pub mod files;
mod mem;
pub mod names;
pub mod session;
pub mod spki;
pub mod ssl;
pub mod x509;
