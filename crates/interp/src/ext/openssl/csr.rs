//! Certificate signing requests, and making certificates from them.
//!
//! Follows `ext/openssl/openssl.c` and `ext/openssl/openssl_backend_common.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::config::{self, Request};
use super::key::{generate, key_from, private_key};
use super::x509::{NOT_RETRIEVED_REQUEST, certificate_from, name_parts};
use super::{
    Key, assign, boolean, certificate_object, inside, key_object, noted, request_object, store, store_pending,
    string, text_or_file, warn, write_file,
};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::names;
use blitz_openssl::openssl::asn1::Asn1Time;
use blitz_openssl::openssl::bn::BigNum;
use blitz_openssl::openssl::nid::Nid;
use blitz_openssl::openssl::pkey::{PKey, Private};
use blitz_openssl::openssl::x509::{X509, X509NameBuilder, X509Req};
use blitz_openssl::x509;
use blitz_runtime::{Array, Key as ArrayKey, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("openssl_csr_new", csr_new);
    table.add("openssl_csr_sign", csr_sign);
    table.add("openssl_csr_export", csr_export);
    table.add("openssl_csr_export_to_file", csr_export_to_file);
    table.add("openssl_csr_get_subject", csr_get_subject);
    table.add("openssl_csr_get_public_key", csr_get_public_key);
}

/// A request: the object, PEM text, or a `file://` name.
fn request_from(interp: &Interp, args: &Args) -> Result<Option<Rc<X509Req>>> {
    let value = args.get(0);
    if let Some(request) = inside::<X509Req>(&value) {
        return Ok(Some(request));
    }
    let text = interp.to_string(&value)?;
    let Some(pem) = text_or_file(interp, args, 1, &text)? else { return Ok(None) };
    Ok(noted(interp, X509Req::from_pem(&pem)).map(Rc::new))
}

fn request_or_warn(interp: &Interp, args: &Args) -> Result<Option<Rc<X509Req>>> {
    let found = request_from(interp, args)?;
    if found.is_none() {
        warn(interp, args, NOT_RETRIEVED_REQUEST)?;
    }
    Ok(found)
}

fn optional_array(args: &Args, index: usize) -> Option<Rc<Array>> {
    args.non_null(index).map(|_| args.array(index))
}

/// The subject of a new request: what is given, then the defaults of the
/// configuration for what is not.
fn subject(
    interp: &Interp,
    args: &Args,
    request: &Request,
    given: &Array,
) -> Result<Option<X509NameBuilder>> {
    let Some(section) = request.conf.string(Some(&request.section), "distinguished_name") else {
        store_pending(interp);
        return Ok(None);
    };
    let Some(defaults) = request.conf.section(&section) else { return Ok(None) };
    let Some(mut name) = noted(interp, X509NameBuilder::new()) else { return Ok(None) };
    let mut used = Vec::new();
    for (key, item) in given.pairs() {
        let ArrayKey::Str(key) = key else { continue };
        let Some(nid) = names::nid_of(&key) else {
            warn(interp, args, &format!("dn: {} is not a recognized name", String::from_utf8_lossy(&key)))?;
            continue;
        };
        let values: Vec<Value> = match item {
            Value::Array(many) => many.values().collect(),
            one => vec![one],
        };
        for value in values {
            let value = interp.to_string(&value)?;
            let value = String::from_utf8_lossy(&value).into_owned();
            if let Err(errors) = name.append_entry_by_nid(nid, &value) {
                store(interp, errors);
                let message = format!(
                    "dn: add_entry_by_NID {} -> {value} (failed; check error queue and value of string_mask OpenSSL option if illegal characters are reported)",
                    nid.as_raw()
                );
                warn(interp, args, &message)?;
                return Ok(None);
            }
            used.push(nid);
        }
    }
    for (entry, value) in defaults {
        let Some(mut kind) = entry.strip_suffix("_default").filter(|k| !k.is_empty()) else { continue };
        // "0.organizationName" names the second of a kind.
        if let Some((_, rest)) = kind.split_once([':', ',', '.'])
            && !rest.is_empty()
        {
            kind = rest;
        }
        let nid = names::nid_of(kind.as_bytes());
        if nid.is_some_and(|nid| used.contains(&nid)) {
            continue;
        }
        if let Err(errors) = name.append_entry_by_text(kind, &value) {
            store(interp, errors);
            warn(interp, args, &format!("add_entry_by_txt {kind} -> {value} (failed)"))?;
            return Ok(None);
        }
        used.extend(nid);
    }
    Ok(Some(name))
}

/// The attributes given, then the defaults of the configuration.
fn add_attributes(
    interp: &Interp,
    args: &Args,
    request: &Request,
    given: Option<&Array>,
    out: &mut X509Req,
) -> Result<bool> {
    // The defaults only count when attributes are given at all.
    let Some(given) = given else { return Ok(true) };
    let mut used: Vec<Nid> = Vec::new();
    for (key, item) in given.pairs() {
        let ArrayKey::Str(key) = key else {
            warn(interp, args, "attributes: numeric fild names are not supported")?;
            continue;
        };
        let Some(nid) = names::nid_of(&key) else {
            let shown = String::from_utf8_lossy(&key);
            warn(interp, args, &format!("attributes: {shown} is not a recognized attribute name"))?;
            continue;
        };
        let value = interp.to_string(&item)?;
        if let Err(errors) = x509::add_attribute(out, &key, &value) {
            store(interp, errors);
            let shown = String::from_utf8_lossy(&value);
            warn(interp, args, &format!("attributes: add_attr_by_NID {} -> {shown} (failed)", nid.as_raw()))?;
            return Ok(false);
        }
        used.push(nid);
    }
    let Some(section) = request.conf.string(Some(&request.section), "attributes") else { return Ok(true) };
    let Some(defaults) = request.conf.section(&section) else {
        store_pending(interp);
        return Ok(false);
    };
    for (name, value) in defaults {
        if names::nid_of(name.as_bytes()).is_some_and(|nid| used.contains(&nid)) {
            continue;
        }
        if let Err(errors) = x509::add_attribute(out, name.as_bytes(), value.as_bytes()) {
            store(interp, errors);
            let message = format!(
                "add1_attr_by_txt {name} -> {value} (failed; check error queue and value of string_mask OpenSSL option if illegal characters are reported)"
            );
            warn(interp, args, &message)?;
            return Ok(false);
        }
    }
    Ok(true)
}

fn make_request(
    interp: &Interp,
    args: &Args,
    request: &Request,
    key: &PKey<Private>,
    given: &Array,
    attributes: Option<&Array>,
) -> Result<Option<X509Req>> {
    let Some(name) = subject(interp, args, request, given)? else { return Ok(None) };
    let name = name.build();
    let built = X509Req::builder().and_then(|mut builder| {
        builder.set_version(0)?;
        builder.set_subject_name(&name)?;
        builder.set_pubkey(key)?;
        Ok(builder.build())
    });
    let Some(mut out) = noted(interp, built) else { return Ok(None) };
    if !add_attributes(interp, args, request, attributes, &mut out)? {
        return Ok(None);
    }
    Ok(Some(out))
}

fn csr_new(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = args.array(0);
    let options = optional_array(args, 2);
    let attributes = optional_array(args, 3);
    let Some(request) = config::parse(interp, args, options.as_deref())? else { return boolean(false) };
    let value = args.get(1);
    let mut key = None;
    // A key that cannot be read is thrown about after the request is made
    // with a new one, as PHP does.
    let mut thrown = None;
    if !value.is_null() {
        match key_from(interp, args, &value, false, None, 2) {
            Ok(Some(Key::Private(found))) => key = Some(found),
            Ok(_) => {}
            Err(error) => thrown = Some(error),
        }
    }
    let result = new_request(interp, args, &request, key, &given, attributes.as_deref());
    match thrown {
        Some(error) => Err(error),
        None => result,
    }
}

fn new_request(
    interp: &Interp,
    args: &mut Args,
    request: &Request,
    mut key: Option<PKey<Private>>,
    given: &Array,
    attributes: Option<&Array>,
) -> Result<Value> {
    let made = key.is_none();
    if made {
        key = generate(interp, args, request)?;
    }
    let Some(key) = key else {
        warn(interp, args, "Unable to generate a private key")?;
        return boolean(false);
    };
    let Some(mut out) = make_request(interp, args, request, &key, given, attributes)? else {
        return boolean(false);
    };
    if let Some(section) = &request.request_extensions
        && let Err(errors) = request.conf.extend_request(section, &mut out)
    {
        store(interp, errors);
        warn(interp, args, &format!("Error loading extension section {section}"))?;
        return boolean(false);
    }
    let result = match x509::sign_request(&mut out, &key, request.digest) {
        Ok(()) => request_object(interp, out)?,
        Err(errors) => {
            store(interp, errors);
            warn(interp, args, "Error signing request")?;
            Value::Bool(true)
        }
    };
    if made {
        let key = key_object(interp, Key::Private(key))?;
        assign(args, 1, key);
    }
    Ok(result)
}

fn csr_sign(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(request) = request_or_warn(interp, args)? else { return boolean(false) };
    let mut authority = None;
    if args.non_null(1).is_some() {
        authority = certificate_from(interp, args, &args.get(1), 2)?;
        if authority.is_none() {
            warn(interp, args, super::x509::NOT_RETRIEVED)?;
            return boolean(false);
        }
    }
    let complaint = "Cannot get private key from parameter 3";
    let Some(signer) = private_key(interp, args, &args.get(2), None, 3, complaint)? else { return boolean(false) };
    if let Some(authority) = &authority
        && !x509::key_matches(authority, &signer)
    {
        store_pending(interp);
        warn(interp, args, "Private key does not correspond to signing cert")?;
        return boolean(false);
    }
    let days = args.int(3);
    let most = i64::MAX / 86400;
    if days < 0 || days > most {
        warn(interp, args, &format!("Days must be between 0 and {most}"))?;
        return boolean(false);
    }
    let options = optional_array(args, 4);
    let Some(settings) = config::parse(interp, args, options.as_deref())? else { return boolean(false) };
    let Some(subject_key) = noted(interp, request.public_key()) else {
        warn(interp, args, "Error unpacking public key")?;
        return boolean(false);
    };
    match noted(interp, request.verify(&subject_key)) {
        None => {
            warn(interp, args, "Signature verification problems")?;
            return boolean(false);
        }
        Some(false) => {
            warn(interp, args, "Signature did not match the certificate request")?;
            return boolean(false);
        }
        Some(true) => {}
    }
    let serial = match args.non_null(6).map(|_| args.str(6)) {
        Some(hex) => {
            if hex.len() > 200 {
                warn(interp, args, "Error parsing serial number because it is too long")?;
                return boolean(false);
            }
            // As the library's a2i_ASN1_INTEGER, which PHP uses: the digits
            // up to the first other character, an even number of them.
            let length = hex.iter().take_while(|b| b.is_ascii_hexdigit()).count();
            let digits = String::from_utf8_lossy(&hex[..length]);
            let parsed = (length >= 2 && length % 2 == 0)
                .then(|| noted(interp, BigNum::from_hex_str(&digits)))
                .flatten();
            let Some(parsed) = parsed else {
                warn(interp, args, "Error parsing serial number")?;
                return boolean(false);
            };
            parsed
        }
        None => {
            let number = args.int(5);
            let Some(mut serial) = noted(interp, BigNum::from_slice(&number.unsigned_abs().to_be_bytes())) else {
                return boolean(false);
            };
            serial.set_negative(number < 0);
            serial
        }
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let built = (|| {
        let mut builder = X509::builder()?;
        builder.set_version(2)?;
        let serial = serial.to_asn1_integer()?;
        builder.set_serial_number(&serial)?;
        builder.set_subject_name(request.subject_name())?;
        let issuer = authority.as_ref().map_or_else(|| request.subject_name(), |a| a.subject_name());
        builder.set_issuer_name(issuer)?;
        let start = Asn1Time::from_unix(now)?;
        builder.set_not_before(&start)?;
        let end = Asn1Time::from_unix(now.saturating_add(days.saturating_mul(86400)))?;
        builder.set_not_after(&end)?;
        builder.set_pubkey(&subject_key)?;
        Ok(builder.build())
    })();
    let Some(mut certificate) = noted(interp, built) else { return boolean(false) };
    if let Some(section) = &settings.extensions
        && let Err(errors) = settings.conf.extend_certificate(section, &mut certificate, authority.as_ref(), &request)
    {
        store(interp, errors);
        return boolean(false);
    }
    if let Err(errors) = x509::sign(&mut certificate, &signer, settings.digest) {
        store(interp, errors);
        warn(interp, args, "Failed to sign it")?;
        return boolean(false);
    }
    certificate_object(interp, certificate)
}

/// The request as PEM, with its description in front if asked for.
fn exported(interp: &Interp, request: &X509Req, without_text: bool) -> Option<Vec<u8>> {
    let mut out = if without_text { Vec::new() } else { noted(interp, request.to_text())? };
    out.extend(noted(interp, request.to_pem())?);
    Some(out)
}

fn csr_export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(request) = request_or_warn(interp, args)? else { return boolean(false) };
    let without_text = args.len() < 3 || args.bool(2);
    match exported(interp, &request, without_text) {
        Some(out) => {
            assign(args, 1, string(out));
            boolean(true)
        }
        None => boolean(false),
    }
}

fn csr_export_to_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(request) = request_or_warn(interp, args)? else { return boolean(false) };
    let without_text = args.len() < 3 || args.bool(2);
    let Some(out) = exported(interp, &request, without_text) else { return boolean(false) };
    Ok(Value::Bool(write_file(interp, args, 2, &args.str(1), &out)?))
}

fn csr_get_subject(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(request) = request_from(interp, args)? else { return boolean(false) };
    let short = args.len() < 2 || args.bool(1);
    Ok(Value::array(name_parts(request.subject_name(), short)))
}

fn csr_get_public_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(request) = request_from(interp, args)? else { return boolean(false) };
    match noted(interp, request.public_key()) {
        Some(key) => key_object(interp, Key::Public(key)),
        None => boolean(false),
    }
}
