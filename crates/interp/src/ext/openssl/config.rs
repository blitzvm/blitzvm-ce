//! The settings of a request or certificate: OpenSSL's configuration file and
//! the `$options` array over it.
//!
//! Follows `ext/openssl/openssl_backend_common.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::cipher::{cipher_by_number, digest_by_name};
use super::{store, warn};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_openssl::config::Config;
use blitz_openssl::names;
use blitz_openssl::openssl::cipher::Cipher;
use blitz_openssl::openssl::error::ErrorStack;
use blitz_openssl::openssl::hash::MessageDigest;
use blitz_openssl::openssl::nid::Nid;
use blitz_runtime::{Array, Value};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

pub struct Request {
    pub conf: Config,
    pub section: String,
    /// `None` is the "null" digest.
    pub digest: Option<MessageDigest>,
    pub extensions: Option<String>,
    pub request_extensions: Option<String>,
    pub bits: i64,
    pub key_type: i64,
    pub encrypt: bool,
    pub cipher: Option<Cipher>,
    pub curve: Option<Nid>,
}

/// The configuration file read when none is named.
pub fn default_file() -> PathBuf {
    for name in ["OPENSSL_CONF", "SSLEAY_CONF"] {
        if let Some(path) = std::env::var_os(name) {
            return path.into();
        }
    }
    PathBuf::from(blitz_openssl::x509::locations().cert_area).join("openssl.cnf")
}

/// `None` after a warning, or with the reason among the library's errors.
pub fn parse(interp: &Interp, args: &Args, options: Option<&Array>) -> Result<Option<Request>> {
    let option = |name: &str| options.and_then(|options| options.get_str(name));
    let text = |value: Value| match value {
        Value::String(s) => Some(String::from_utf8_lossy(&s).into_owned()),
        _ => None,
    };
    let number = |value: Value| match value {
        Value::Int(i) => Some(i),
        _ => None,
    };
    let path = option("config").and_then(text).map_or_else(default_file, PathBuf::from);
    let section = option("config_section_name").and_then(text).unwrap_or_else(|| "req".into());
    let conf = match Config::load(&path) {
        Ok(Some(conf)) => conf,
        Ok(None) => return Ok(None),
        Err(errors) => {
            store(interp, errors);
            return Ok(None);
        }
    };
    let oid_file = conf.string(None, "oid_file");
    if oid_file.as_ref().is_some_and(|file| file.len() >= 4096) {
        warn(interp, args, "Path for oid_file option must be a valid file path")?;
    }
    let judged = match oid_file {
        Some(file) => basedir::checked(interp, &args.function.name, file.as_bytes())?,
        None => None,
    };
    if let Some(full) = judged
        && let Ok(list) = std::fs::read_to_string(std::ffi::OsStr::from_bytes(&full))
    {
        for line in list.lines() {
            let mut words = line.split_whitespace();
            if let (Some(oid), Some(name)) = (words.next(), words.next()) {
                names::create_object(oid, name);
            }
        }
    }
    if let Some(oids) = conf.string(None, "oid_section") {
        let Some(entries) = conf.section(&oids) else {
            warn(interp, args, &format!("Problem loading oid section {oids}"))?;
            return Ok(None);
        };
        for (name, oid) in entries {
            if names::nid_of(name.as_bytes()).is_none() && !names::create_object(&oid, &name) {
                warn(interp, args, &format!("Problem creating object {name}={oid}"))?;
                return Ok(None);
            }
        }
    }
    let of_section = |name: &str| conf.string(Some(&section), name);
    let digest_name = option("digest_alg").and_then(text).or_else(|| of_section("default_md"));
    let extensions = option("x509_extensions").and_then(text).or_else(|| of_section("x509_extensions"));
    let request_extensions = option("req_extensions").and_then(text).or_else(|| of_section("req_extensions"));
    let bits = option("private_key_bits").and_then(number).unwrap_or_else(|| {
        of_section("default_bits").and_then(|v| v.trim().parse().ok()).unwrap_or(0)
    });
    let key_type = option("private_key_type").and_then(number).unwrap_or(0);
    let encrypt = match option("encrypt_key") {
        Some(value) => matches!(value, Value::Bool(true)),
        None => of_section("encrypt_rsa_key").or_else(|| of_section("encrypt_key")).is_none_or(|v| v != "no"),
    };
    let mut cipher = None;
    if encrypt
        && let Some(number) = option("encrypt_key_cipher").and_then(number)
    {
        cipher = cipher_by_number(number);
        if cipher.is_none() {
            warn(interp, args, "Unknown cipher algorithm for private key")?;
            return Ok(None);
        }
    }
    let digest = match digest_name.as_deref() {
        Some("null") => None,
        name => Some(name.and_then(|n| digest_by_name(n.as_bytes())).unwrap_or_else(|| {
            store(interp, ErrorStack::get());
            MessageDigest::sha1()
        })),
    };
    let checked = |label: &str, name: &Option<String>| -> Result<bool> {
        let Some(name) = name else { return Ok(true) };
        match conf.check_extensions(name) {
            Ok(()) => Ok(true),
            Err(errors) => {
                store(interp, errors);
                warn(interp, args, &format!("Error loading {label} section {name} of {}", path.display()))?;
                Ok(false)
            }
        }
    };
    if !checked("extensions_section", &extensions)? {
        return Ok(None);
    }
    let mut curve = None;
    if let Some(name) = option("curve_name").and_then(text) {
        curve = names::nid_of(name.as_bytes());
        if curve.is_none() {
            warn(interp, args, &format!("Unknown elliptic curve (short) name {name}"))?;
            return Ok(None);
        }
    }
    if let Some(mask) = of_section("string_mask")
        && !blitz_openssl::x509::set_string_mask(&mask)
    {
        warn(interp, args, &format!("Invalid global string mask setting {mask}"))?;
        return Ok(None);
    }
    if !checked("request_extensions_section", &request_extensions)? {
        return Ok(None);
    }
    Ok(Some(Request {
        conf,
        section,
        digest,
        extensions,
        request_extensions,
        bits,
        key_type,
        encrypt,
        cipher,
        curve,
    }))
}
