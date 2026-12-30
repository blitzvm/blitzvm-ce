//! PKCS #12 bundles, and signed or encrypted messages: PKCS #7 and CMS.
//!
//! Follows `ext/openssl/openssl.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::cipher::{cipher_by_name, cipher_by_number};
use super::key::private_key;
use super::x509::{
    certificate_or_warn, certificates_from, certificates_of_file, stack_of,
    trust_store,
};
use super::{
    assign, boolean, list, noted, path, read_file, store, store_pending, string, value_error, warn, write_file,
};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::cms::{Cms, Encoding};
use blitz_openssl::openssl::cipher::Cipher;
use blitz_openssl::openssl::pkcs12::Pkcs12;
use blitz_openssl::openssl::pkcs7::{Pkcs7, Pkcs7Flags};
use blitz_openssl::openssl::pkey::{PKey, Private};
use blitz_openssl::openssl::symm;
use blitz_openssl::openssl::x509::{X509, X509Ref};
use blitz_openssl::x509;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("openssl_pkcs12_export", pkcs12_export);
    table.add("openssl_pkcs12_export_to_file", pkcs12_export_to_file);
    table.add("openssl_pkcs12_read", pkcs12_read);
    table.add("openssl_pkcs7_sign", pkcs7_sign);
    table.add("openssl_pkcs7_verify", pkcs7_verify);
    table.add("openssl_pkcs7_encrypt", pkcs7_encrypt);
    table.add("openssl_pkcs7_decrypt", pkcs7_decrypt);
    table.add("openssl_pkcs7_read", pkcs7_read);
    table.add("openssl_cms_sign", cms_sign);
    table.add("openssl_cms_verify", cms_verify);
    table.add("openssl_cms_encrypt", cms_encrypt);
    table.add("openssl_cms_decrypt", cms_decrypt);
    table.add("openssl_cms_read", cms_read);
}

const DETACHED: i64 = 64;

/// A file name argument that may be left out or null.
fn optional_name(args: &Args, index: usize) -> Option<Vec<u8>> {
    args.non_null(index).map(|_| args.str(index).to_vec())
}

/// Judges every file name before anything is done; false if `open_basedir`
/// shuts one out.
fn check_names(interp: &Interp, args: &Args, positions: &[usize]) -> Result<bool> {
    for &position in positions {
        if args.non_null(position - 1).is_some() && path(interp, args, position, &args.str(position - 1))?.is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The contents of the input file named by argument `position`.
fn input(interp: &Interp, args: &Args, position: usize, name: &[u8]) -> Result<Option<Vec<u8>>> {
    let found = read_file(interp, args, position, name)?;
    if found.is_none() {
        store_pending(interp);
    }
    Ok(found)
}

/// Writes an output file named by argument `position`.
fn output(interp: &Interp, args: &Args, position: usize, name: &[u8], data: &[u8]) -> Result<bool> {
    let Some(path) = path(interp, args, position, name)? else { return Ok(false) };
    Ok(std::fs::write(path, data).is_ok())
}

/// The message headers of an array, one line each.
fn headers(interp: &Interp, args: &Args, index: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    if args.non_null(index).is_some() {
        for (key, value) in args.array(index).pairs() {
            if let blitz_runtime::Key::Str(name) = key {
                out.extend_from_slice(&name);
                out.extend_from_slice(b": ");
            }
            out.extend_from_slice(&interp.to_string(&value)?);
            out.push(b'\n');
        }
    }
    Ok(out)
}

fn pem_of(interp: &Interp, certificate: &X509Ref) -> Option<Value> {
    noted(interp, certificate.to_pem()).map(string)
}

/// The certificate and key of a bundle, checked to belong together.
fn holder(interp: &Interp, args: &Args, key_position: usize) -> Result<Option<(X509, PKey<Private>)>> {
    let Some(certificate) = certificate_or_warn(interp, args, 1)? else { return Ok(None) };
    let value = args.get(key_position - 1);
    let complaint = "Cannot get private key from parameter 3";
    let Some(key) = private_key(interp, args, &value, None, 3, complaint)? else { return Ok(None) };
    if !x509::key_matches(&certificate, &key) {
        store_pending(interp);
        warn(interp, args, "Private key does not correspond to cert")?;
        return Ok(None);
    }
    Ok(Some((certificate, key)))
}

fn bundle(interp: &Interp, args: &Args, certificate: &X509, key: &PKey<Private>) -> Result<Option<Vec<u8>>> {
    let passphrase = String::from_utf8_lossy(&args.str(3)).replace('\0', "");
    let options = args.non_null(4).map(|_| args.array(4));
    let option = |name: &str| options.as_ref().and_then(|o| o.get_str(name));
    let mut builder = Pkcs12::builder();
    if let Some(Value::String(name)) = option("friendly_name") {
        builder.name(&String::from_utf8_lossy(&name).replace('\0', ""));
    }
    if let Some(extra) = option("extracerts") {
        let Some(found) = certificates_from(interp, args, &extra, 5)? else { return Ok(None) };
        let Some(stack) = stack_of(interp, found) else { return Ok(None) };
        builder.ca(stack);
    }
    builder.pkey(key).cert(certificate);
    Ok(noted(interp, builder.build2(&passphrase).and_then(|bundle| bundle.to_der())))
}

fn pkcs12_export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some((certificate, key)) = holder(interp, args, 3)? else { return boolean(false) };
    match bundle(interp, args, &certificate, &key)? {
        Some(der) => {
            assign(args, 1, string(der));
            boolean(true)
        }
        None => boolean(false),
    }
}

fn pkcs12_export_to_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[2])? {
        return boolean(false);
    }
    let name = args.str(1);
    let Some((certificate, key)) = holder(interp, args, 3)? else { return boolean(false) };
    let Some(der) = bundle(interp, args, &certificate, &key)? else { return boolean(false) };
    Ok(Value::Bool(write_file(interp, args, 2, &name, &der)?))
}

fn pkcs12_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    let passphrase = String::from_utf8_lossy(&args.str(2)).replace('\0', "");
    let Some(parsed) = noted(interp, Pkcs12::from_der(&data).and_then(|p| p.parse2(&passphrase))) else {
        return boolean(false);
    };
    let mut out = Array::new();
    if let Some(pem) = parsed.cert.as_ref().and_then(|c| pem_of(interp, c)) {
        out.set_str("cert", pem);
    }
    if let Some(key) = &parsed.pkey
        && let Some(pem) = noted(interp, key.private_key_to_pem_pkcs8())
    {
        out.set_str("pkey", string(pem));
    }
    if let Some(others) = parsed.ca.as_ref().filter(|others| !others.is_empty()) {
        // PHP takes them from the end.
        let pems: Vec<Value> = others.iter().rev().filter_map(|c| noted(interp, c.to_pem())).map(string).collect();
        out.set_str("extracerts", list(pems));
    }
    assign(args, 1, Value::array(out));
    boolean(true)
}

fn pkcs7_flags(flags: i64) -> Pkcs7Flags {
    Pkcs7Flags::from_bits_retain(flags as _)
}

/// The signer's certificate and key and the certificates to send along.
type Signing = (X509, PKey<Private>, Vec<X509>);

/// Reads what signing needs: arguments 3 and 4, and the file of more
/// certificates at `extra_position`.
fn signing(interp: &Interp, args: &Args, extra_position: usize) -> Result<Option<Signing>> {
    let mut others = Vec::new();
    if args.non_null(extra_position - 1).is_some() {
        let Some(found) = certificates_of_file(interp, args, extra_position)? else { return Ok(None) };
        others = found;
    }
    let complaint = "Error getting private key";
    let Some(key) = private_key(interp, args, &args.get(3), None, 4, complaint)? else { return Ok(None) };
    let Some(certificate) = certificate_or_warn(interp, args, 3)? else { return Ok(None) };
    Ok(Some((certificate, key, others)))
}

fn pkcs7_sign(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 2, 7])? {
        return boolean(false);
    }
    let Some((certificate, key, others)) = signing(interp, args, 7)? else { return boolean(false) };
    let (from, to) = (args.str(0), args.str(1));
    let flags = args.int_or(5, DETACHED);
    let Some(data) = input(interp, args, 1, &from)? else {
        warn(interp, args, &format!("Error opening input file {}!", String::from_utf8_lossy(&from)))?;
        return boolean(false);
    };
    let Some(others) = stack_of(interp, others) else { return boolean(false) };
    let flags = pkcs7_flags(flags);
    let Some(signed) = noted(interp, Pkcs7::sign(&certificate, &key, &others, &data, flags)) else {
        warn(interp, args, "Error creating PKCS7 structure!")?;
        return boolean(false);
    };
    let Some(message) = noted(interp, signed.to_smime(&data, flags)) else { return boolean(false) };
    let mut out = headers(interp, args, 4)?;
    out.extend(message);
    if !output(interp, args, 2, &to, &out)? {
        warn(interp, args, &format!("Error opening output file {}!", String::from_utf8_lossy(&to)))?;
        return boolean(false);
    }
    boolean(true)
}

fn pkcs7_verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 3, 5, 6, 7])? {
        return Ok(Value::Int(-1));
    }
    let failed = Ok(Value::Int(-1));
    let name = args.str(0);
    let flags = args.int(1) & !DETACHED;
    let mut others = Vec::new();
    if args.non_null(4).is_some() {
        let Some(found) = certificates_of_file(interp, args, 5)? else { return failed };
        others = found;
    }
    let listed = args.non_null(3).map(|_| args.array(3));
    let Some(trusted) = trust_store(interp, args, listed.as_deref(), 4)? else { return failed };
    let trusted = trusted.build();
    let Some(text) = input(interp, args, 1, &name)? else { return failed };
    let Some((message, content)) = noted(interp, Pkcs7::from_smime(&text)) else { return failed };
    let Some(others) = stack_of(interp, others) else { return failed };
    let flags = pkcs7_flags(flags);
    let mut out = Vec::new();
    let verified = message.verify(&others, &trusted, content.as_deref(), Some(&mut out), flags);
    if let Some(file) = optional_name(args, 5)
        && !output(interp, args, 6, &file, &out)?
    {
        return failed;
    }
    if noted(interp, verified).is_none() {
        return boolean(false);
    }
    if let Some(file) = optional_name(args, 2) {
        let Some(signers) = noted(interp, message.signers(&others, flags)) else { return failed };
        let pem: Vec<u8> = signers.iter().filter_map(|c| noted(interp, c.to_pem())).flatten().collect();
        if !output(interp, args, 3, &file, &pem)? {
            let shown = String::from_utf8_lossy(&file);
            warn(interp, args, &format!("Signature OK, but cannot open {shown} for writing"))?;
            return failed;
        }
        if let Some(file) = optional_name(args, 6) {
            let Some(pem) = noted(interp, message.to_pem()) else { return boolean(false) };
            output(interp, args, 7, &file, &pem)?;
        }
    }
    boolean(true)
}

fn pkcs7_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 2])? {
        return boolean(false);
    }
    let (from, to) = (args.str(0), args.str(1));
    let flags = args.int(4);
    let Some(data) = input(interp, args, 1, &from)? else { return boolean(false) };
    let Some(recipients) = certificates_from(interp, args, &args.get(2), 3)? else { return boolean(false) };
    let Some(recipients) = stack_of(interp, recipients) else { return boolean(false) };
    let cipher = cipher_by_number(args.int_or(5, 5))
        .and_then(|c| symm::Cipher::from_nid(blitz_openssl::names::cipher_nid(&c)));
    let Some(cipher) = cipher else {
        warn(interp, args, "Failed to get cipher")?;
        return boolean(false);
    };
    let flags = pkcs7_flags(flags);
    let made = Pkcs7::encrypt(&recipients, &data, cipher, flags).and_then(|p7| p7.to_smime(&data, flags));
    let Some(message) = noted(interp, made) else { return boolean(false) };
    let mut out = headers(interp, args, 3)?;
    out.extend(message);
    Ok(Value::Bool(output(interp, args, 2, &to, &out)?))
}

/// The certificate and private key that open a message.
fn recipient(interp: &Interp, args: &Args) -> Result<Option<(X509, PKey<Private>)>> {
    let Some(certificate) = certificate_or_warn(interp, args, 3)? else { return Ok(None) };
    let (value, position) = match args.non_null(3) {
        Some(value) => (value, 4),
        None => (args.get(2), 3),
    };
    let complaint = "Unable to get private key";
    let Some(key) = private_key(interp, args, &value, None, position, complaint)? else { return Ok(None) };
    Ok(Some((certificate, key)))
}

fn pkcs7_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 2])? {
        return boolean(false);
    }
    let (from, to) = (args.str(0), args.str(1));
    let Some((certificate, key)) = recipient(interp, args)? else { return boolean(false) };
    let Some(text) = input(interp, args, 1, &from)? else { return boolean(false) };
    let Some((message, _)) = noted(interp, Pkcs7::from_smime(&text)) else { return boolean(false) };
    let opened = message.decrypt(&key, &certificate, pkcs7_flags(DETACHED));
    let Some(data) = noted(interp, opened) else { return boolean(false) };
    Ok(Value::Bool(output(interp, args, 2, &to, &data)?))
}

fn pkcs7_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let Some(message) = noted(interp, Pkcs7::from_pem(&text)) else { return boolean(false) };
    // A signed PKCS #7 structure is a CMS one, which has readers for both
    // lists it carries.
    let Some(pem) = noted(interp, message.to_pem()) else { return boolean(false) };
    let pem = String::from_utf8_lossy(&pem).replace("PKCS7", "CMS");
    assign(args, 1, carried(interp, pem.as_bytes()).unwrap_or_else(|| list([])));
    boolean(true)
}

/// The `OPENSSL_ENCODING_*` number of an argument.
fn encoding(args: &Args, index: usize) -> Option<Encoding> {
    match args.int_or(index, 1) {
        0 => Some(Encoding::Der),
        1 => Some(Encoding::Smime),
        2 => Some(Encoding::Pem),
        _ => None,
    }
}

const DETACHED_SMIME: &str = "Detached signatures not possible with S/MIME encoding";

fn cms_sign(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 2, 8])? {
        return boolean(false);
    }
    let Some((certificate, key, others)) = signing(interp, args, 8)? else { return boolean(false) };
    let (from, to) = (args.str(0), args.str(1));
    let flags = args.int(5);
    let number = args.int_or(6, 1);
    if number & 1 != 0 && flags & DETACHED != 0 {
        warn(interp, args, DETACHED_SMIME)?;
        return boolean(false);
    }
    let Some(data) = input(interp, args, 1, &from)? else {
        warn(interp, args, &format!("Error opening input file {}!", String::from_utf8_lossy(&from)))?;
        return boolean(false);
    };
    let Some(others) = stack_of(interp, others) else { return boolean(false) };
    let Some(mut message) = noted(interp, Cms::sign(&certificate, &key, &others, &data, flags as u32)) else {
        warn(interp, args, "Error creating CMS structure!")?;
        return boolean(false);
    };
    let Some(kind) = encoding(args, 6) else {
        warn(interp, args, "Unknown OPENSSL encoding")?;
        return boolean(false);
    };
    let lines = if kind == Encoding::Smime { headers(interp, args, 4)? } else { Vec::new() };
    let Some(out) = noted(interp, message.write(&data, kind, flags as u32, &lines)) else { return boolean(false) };
    if !output(interp, args, 2, &to, &out)? {
        warn(interp, args, &format!("Error opening output file {}!", String::from_utf8_lossy(&to)))?;
        return boolean(false);
    }
    boolean(true)
}

fn cms_encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 2])? {
        return boolean(false);
    }
    let (from, to) = (args.str(0), args.str(1));
    let flags = args.int(4) as u32;
    let Some(data) = input(interp, args, 1, &from)? else { return boolean(false) };
    let Some(recipients) = certificates_from(interp, args, &args.get(2), 3)? else { return boolean(false) };
    let Some(recipients) = stack_of(interp, recipients) else { return boolean(false) };
    let cipher: Option<Cipher> = match args.get(6) {
        Value::String(name) => cipher_by_name(&name),
        _ => cipher_by_number(args.int_or(6, 5)),
    };
    let Some(cipher) = cipher else {
        warn(interp, args, "Failed to get cipher")?;
        return boolean(false);
    };
    let Some(mut message) = noted(interp, Cms::encrypt(&recipients, &data, &cipher, flags)) else {
        return boolean(false);
    };
    let Some(kind) = encoding(args, 5) else {
        warn(interp, args, "Unknown OPENSSL encoding")?;
        return boolean(false);
    };
    let lines = if kind == Encoding::Smime { headers(interp, args, 3)? } else { Vec::new() };
    let Some(out) = noted(interp, message.write(&data, kind, flags, &lines)) else { return boolean(false) };
    Ok(Value::Bool(output(interp, args, 2, &to, &out)?))
}

fn cms_decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 2])? {
        return boolean(false);
    }
    let (from, to) = (args.str(0), args.str(1));
    let Some((certificate, key)) = recipient(interp, args)? else { return boolean(false) };
    let Some(text) = input(interp, args, 1, &from)? else { return boolean(false) };
    let Some(kind) = encoding(args, 4) else {
        return Err(value_error(interp, args, 5, "must be an OPENSSL_ENCODING_* constant"));
    };
    let Some((mut message, _)) = noted(interp, Cms::read(&text, kind)) else { return boolean(false) };
    let Some(data) = noted(interp, message.decrypt(&key, &certificate)) else { return boolean(false) };
    Ok(Value::Bool(output(interp, args, 2, &to, &data)?))
}

fn cms_verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !check_names(interp, args, &[1, 3, 5, 6, 7])? {
        return boolean(false);
    }
    let name = args.str(0);
    let flags = args.int(1);
    let Some(text) = input(interp, args, 1, &name)? else { return boolean(false) };
    let Some(kind) = encoding(args, 8) else {
        warn(interp, args, "Unknown encoding")?;
        return boolean(false);
    };
    let detached = flags & DETACHED != 0;
    let mut signature = None;
    if detached && let Some(file) = optional_name(args, 7) {
        if kind == Encoding::Smime {
            warn(interp, args, DETACHED_SMIME)?;
            return boolean(false);
        }
        let Some(found) = input(interp, args, 8, &file)? else { return boolean(false) };
        signature = Some(found);
    }
    let Some((mut message, content)) = noted(interp, Cms::read(signature.as_ref().unwrap_or(&text), kind)) else {
        return boolean(false);
    };
    // What is signed: the other part of an S/MIME message, or the input file
    // beside a signature of its own.
    let content = match kind {
        Encoding::Smime => content,
        _ => detached.then_some(text),
    };
    let mut others = Vec::new();
    if args.non_null(4).is_some() {
        let Some(found) = certificates_of_file(interp, args, 5)? else { return boolean(false) };
        others = found;
    }
    let listed = args.non_null(3).map(|_| args.array(3));
    let Some(trusted) = trust_store(interp, args, listed.as_deref(), 4)? else { return boolean(false) };
    let trusted = trusted.build();
    let Some(others) = stack_of(interp, others) else { return boolean(false) };
    let verified = message.verify(&others, &trusted, content.as_deref(), flags as u32);
    let out = match verified {
        Ok(out) => out,
        Err(errors) => {
            store(interp, errors);
            return boolean(false);
        }
    };
    if let Some(file) = optional_name(args, 5) {
        output(interp, args, 6, &file, &out)?;
    }
    if let Some(file) = optional_name(args, 2) {
        let signers = message.signers();
        let pem: Vec<u8> = signers.iter().filter_map(|c| noted(interp, c.to_pem())).flatten().collect();
        if !output(interp, args, 3, &file, &pem)? {
            let shown = String::from_utf8_lossy(&file);
            warn(interp, args, &format!("Signature OK, but cannot open {shown} for writing"))?;
            return boolean(false);
        }
        if let Some(file) = optional_name(args, 6) {
            let Some(pem) = noted(interp, message.write(&[], Encoding::Pem, 0, &[])) else { return boolean(false) };
            output(interp, args, 7, &file, &pem)?;
        }
    }
    boolean(true)
}

/// The certificates and revocation lists of a signed message in PEM.
fn carried(interp: &Interp, text: &[u8]) -> Option<Value> {
    let (mut message, _) = noted(interp, Cms::read(text, Encoding::Pem))?;
    let (certificates, lists) = message.carried();
    let mut pems: Vec<Value> = certificates.iter().filter_map(|c| pem_of(interp, c)).collect();
    pems.extend(lists.iter().filter_map(|l| noted(interp, l.to_pem())).map(string));
    Some(list(pems))
}

fn cms_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(found) = carried(interp, &args.str(0)) else { return boolean(false) };
    assign(args, 1, found);
    boolean(true)
}
