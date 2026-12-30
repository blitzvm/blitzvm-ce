//! Certificates.
//!
//! Follows `ext/openssl/openssl.c` and `ext/openssl/openssl_backend_common.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.
//! The subjectAltName handling there is after a fix by Christian Heimes.

use super::cipher::digest_by_name;
use super::key::key_from;
use super::{
    Key, assign, boolean, certificate_object, inside, noted, path, read_file, store_pending, string, text_or_file,
    value_error, warn, write_file,
};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::errors::E_WARNING;
use crate::interp::Interp;
use blitz_openssl::openssl::bn::BigNum;
use blitz_openssl::openssl::stack::Stack;
use blitz_openssl::openssl::x509::store::{X509Lookup, X509StoreBuilder};
use blitz_openssl::openssl::x509::{X509, X509NameRef, X509StoreContext};
use blitz_openssl::openssl::ssl::SslFiletype;
use blitz_openssl::x509;
use blitz_runtime::{Array, Key as ArrayKey, Value};

pub fn register(table: &mut Table) {
    table.add("openssl_x509_read", x509_read);
    table.add("openssl_x509_free", x509_free);
    table.add("openssl_x509_export", x509_export);
    table.add("openssl_x509_export_to_file", x509_export_to_file);
    table.add("openssl_x509_fingerprint", x509_fingerprint);
    table.add("openssl_x509_check_private_key", x509_check_private_key);
    table.add("openssl_x509_verify", x509_verify);
    table.add("openssl_x509_parse", x509_parse);
    table.add("openssl_x509_checkpurpose", x509_checkpurpose);
}

pub const NOT_RETRIEVED: &str = "X.509 Certificate cannot be retrieved";
pub const NOT_RETRIEVED_REQUEST: &str = "X.509 Certificate Signing Request cannot be retrieved";

/// A certificate parameter: the object, PEM text, or a `file://` name.
pub fn certificate_from(interp: &Interp, args: &Args, value: &Value, position: usize) -> Result<Option<X509>> {
    if let Some(certificate) = inside::<X509>(value) {
        return Ok(Some((*certificate).clone()));
    }
    let text = interp.to_string(value)?;
    let Some(pem) = text_or_file(interp, args, position, &text)? else { return Ok(None) };
    Ok(noted(interp, X509::from_pem(&pem)))
}

/// The same, with the warning when there is none.
pub fn certificate_or_warn(interp: &Interp, args: &Args, position: usize) -> Result<Option<X509>> {
    let found = certificate_from(interp, args, &args.get(position - 1), position);
    // PHP warns also where the parameter is thrown about, but cannot run the
    // script's error handler while the exception is pending, and then the
    // warning is lost.
    let handled = || {
        let handler = interp.errors.handlers.borrow().last().map(|(handler, mask)| (handler.is_null(), *mask));
        handler.is_some_and(|(none, mask)| !none && mask & E_WARNING != 0)
    };
    if matches!(found, Ok(None)) || found.is_err() && !handled() {
        warn(interp, args, NOT_RETRIEVED)?;
    }
    found
}

/// One certificate or an array of them. `None` if any is none.
pub fn certificates_from(interp: &Interp, args: &Args, value: &Value, position: usize) -> Result<Option<Vec<X509>>> {
    let values: Vec<Value> = match value {
        Value::Array(many) => many.values().collect(),
        one => vec![one.clone()],
    };
    let mut found = Vec::new();
    let many = matches!(value, Value::Array(_));
    for value in values {
        if many && matches!(&value, Value::String(text) if text.starts_with(b"file://") && text.contains(&0)) {
            // PHP names the option the array is under.
            let option = if args.function.name.starts_with("openssl_pkcs12") { "option extracerts " } else { "" };
            return Err(value_error(interp, args, position, &format!("{option}array item must not contain any null bytes")));
        }
        let Some(certificate) = certificate_from(interp, args, &value, position)? else { return Ok(None) };
        found.push(certificate);
    }
    Ok(Some(found))
}

pub fn stack_of(interp: &Interp, certificates: Vec<X509>) -> Option<Stack<X509>> {
    let made = Stack::new().and_then(|mut stack| {
        for certificate in certificates {
            stack.push(certificate)?;
        }
        Ok(stack)
    });
    noted(interp, made)
}

/// Every certificate of the file named by argument `position`, after the
/// warning when there is none.
pub fn certificates_of_file(interp: &Interp, args: &Args, position: usize) -> Result<Option<Vec<X509>>> {
    let name = args.str(position - 1);
    let shown = String::from_utf8_lossy(&name).into_owned();
    let Some(pem) = read_file(interp, args, position, &name)? else {
        warn(interp, args, &format!("Error opening the file, {shown}"))?;
        return Ok(None);
    };
    match noted(interp, X509::stack_from_pem(&pem)) {
        Some(found) if !found.is_empty() => Ok(Some(found)),
        Some(_) => {
            warn(interp, args, &format!("No certificates in file, {shown}"))?;
            Ok(None)
        }
        None => {
            warn(interp, args, &format!("Error reading the file, {shown}"))?;
            Ok(None)
        }
    }
}

/// The trusted certificates: the files and directories listed, and the
/// system's for whichever of the two kinds is not listed.
pub fn trust_store(interp: &Interp, args: &Args, listed: Option<&Array>, position: usize) -> Result<Option<X509StoreBuilder>> {
    let Some(mut store) = noted(interp, X509StoreBuilder::new()) else { return Ok(None) };
    let (mut files, mut directories) = (0, 0);
    for item in listed.map(|list| list.values().collect::<Vec<_>>()).unwrap_or_default() {
        let name = interp.to_string(&item)?;
        if name.contains(&0) {
            return Err(value_error(interp, args, position, "array item must not contain any null bytes"));
        }
        let Some(file) = path(interp, args, position, &name)? else { continue };
        let shown = file.display().to_string();
        let Ok(found) = std::fs::metadata(&file) else {
            warn(interp, args, &format!("Unable to stat {shown}"))?;
            continue;
        };
        if found.is_file() {
            let added = store
                .add_lookup(X509Lookup::file())
                .and_then(|lookup| lookup.load_cert_file(&file, SslFiletype::PEM));
            match noted(interp, added) {
                Some(_) => files += 1,
                None => warn(interp, args, &format!("Error loading file {shown}"))?,
            }
        } else {
            let added = store
                .add_lookup(X509Lookup::hash_dir())
                .and_then(|lookup| lookup.add_dir(&shown, SslFiletype::PEM));
            match noted(interp, added) {
                Some(()) => directories += 1,
                None => warn(interp, args, &format!("Error loading directory {shown}"))?,
            }
        }
    }
    let locations = x509::locations();
    if files == 0 && std::path::Path::new(locations.cert_file).is_file() {
        let added = store
            .add_lookup(X509Lookup::file())
            .and_then(|lookup| lookup.load_cert_file(locations.cert_file, SslFiletype::PEM));
        noted(interp, added);
    }
    if directories == 0 {
        let added = store
            .add_lookup(X509Lookup::hash_dir())
            .and_then(|lookup| lookup.add_dir(locations.cert_dir, SslFiletype::PEM));
        noted(interp, added);
    }
    Ok(Some(store))
}

/// A name as an array of its parts; a part that comes twice is a list.
pub fn name_parts(name: &X509NameRef, short: bool) -> Array {
    let mut out = Array::new();
    for entry in name.entries() {
        let nid = entry.object().nid();
        let label = if short { nid.short_name() } else { nid.long_name() };
        let Ok(label) = label else { continue };
        let Ok(text) = entry.data().as_utf8() else { continue };
        let text = string(text.as_bytes().to_vec());
        let key = ArrayKey::from_bytes(label.as_bytes());
        match out.get(&key) {
            None => out.set(key, text),
            Some(Value::Array(many)) => {
                let mut many = (*many).clone();
                many.push(text);
                out.set(key, Value::array(many));
            }
            Some(first) => out.set(key, Value::array(Array::from_values([first, text]))),
        }
    }
    out
}

fn x509_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    match certificate_or_warn(interp, args, 1)? {
        Some(certificate) => certificate_object(interp, certificate),
        None => boolean(false),
    }
}

fn x509_free(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Null)
}

/// The certificate as PEM, with its description in front if asked for.
fn exported(interp: &Interp, certificate: &X509, without_text: bool) -> Option<Vec<u8>> {
    let mut out = if without_text { Vec::new() } else { noted(interp, certificate.to_text())? };
    out.extend(noted(interp, certificate.to_pem())?);
    Some(out)
}

fn x509_export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(certificate) = certificate_or_warn(interp, args, 1)? else { return boolean(false) };
    let without_text = args.len() < 3 || args.bool(2);
    match exported(interp, &certificate, without_text) {
        Some(out) => {
            assign(args, 1, string(out));
            boolean(true)
        }
        None => boolean(false),
    }
}

fn x509_export_to_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(certificate) = certificate_or_warn(interp, args, 1)? else { return boolean(false) };
    let without_text = args.len() < 3 || args.bool(2);
    let Some(out) = exported(interp, &certificate, without_text) else { return boolean(false) };
    Ok(Value::Bool(write_file(interp, args, 2, &args.str(1), &out)?))
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn x509_fingerprint(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(certificate) = certificate_or_warn(interp, args, 1)? else { return boolean(false) };
    let method = args.str(1);
    let method: &[u8] = if args.len() < 2 { b"sha1" } else { &method };
    let Some(digest) = digest_by_name(method) else {
        warn(interp, args, "Unknown digest algorithm")?;
        return boolean(false);
    };
    let Some(sum) = noted(interp, certificate.digest(digest)) else {
        warn(interp, args, "Could not generate signature")?;
        return boolean(false);
    };
    Ok(if args.bool(2) { string(sum.to_vec()) } else { string(hex(&sum)) })
}

fn x509_check_private_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(certificate) = certificate_from(interp, args, &args.get(0), 1)? else { return boolean(false) };
    let value = args.get(1);
    Ok(Value::Bool(match key_from(interp, args, &value, false, None, 2)? {
        Some(Key::Private(key)) => x509::key_matches(&certificate, &key),
        _ => false,
    }))
}

fn x509_verify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let failed = Ok(Value::Int(-1));
    let Some(certificate) = certificate_from(interp, args, &args.get(0), 1)? else { return failed };
    let value = args.get(1);
    let Some(Key::Public(key)) = key_from(interp, args, &value, true, None, 2)? else { return failed };
    Ok(Value::Int(match noted(interp, certificate.verify(&key)) {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    }))
}

/// Seconds since 1970 of a time written as `YYMMDDHHMMSSZ` or with a four
/// digit year.
fn timestamp(interp: &Interp, bytes: &[u8], long_year: bool) -> Result<i64> {
    if bytes.contains(&0) {
        interp.warning("openssl_x509_parse(): Illegal length in timestamp")?;
        return Ok(-1);
    }
    let text = String::from_utf8_lossy(bytes);
    if bytes.len() < if long_year { 15 } else { 13 } || !bytes.is_ascii() {
        interp.warning(format!("openssl_x509_parse(): Unable to parse time string {text} correctly"))?;
        return Ok(-1);
    }
    let number = |from: usize, length: usize| text[from..from + length].parse::<i64>().unwrap_or(0);
    // The fields are counted from the end, where the zone letter is.
    let end = text.len() - 1;
    let field = |back: usize| number(end - back, 2);
    let (second, minute, hour, day, month) = (field(2), field(4), field(6), field(8), field(10));
    let year = if long_year {
        number(end - 14, 4)
    } else {
        let year = field(12);
        year + if year < 68 { 2000 } else { 1900 }
    };
    // Days of the proleptic Gregorian calendar, March first.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let of_era = shifted - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Ok(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// The serial number as OpenSSL writes an integer and in hexadecimal.
fn serial_texts(serial: &BigNum) -> Option<(String, String)> {
    let hex = serial.to_hex_str().ok()?.to_string();
    let written = if serial.num_bits() < 128 {
        serial.to_dec_str().ok()?.to_string()
    } else if let Some(digits) = hex.strip_prefix('-') {
        format!("-0x{digits}")
    } else {
        format!("0x{hex}")
    };
    Some((written, hex))
}

fn x509_parse(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(certificate) = certificate_from(interp, args, &args.get(0), 1)? else { return boolean(false) };
    let short = args.len() < 2 || args.bool(1);
    let mut out = Array::new();
    out.set_str("name", string(x509::oneline(certificate.subject_name())));
    out.set_str("subject", Value::array(name_parts(certificate.subject_name(), short)));
    out.set_str("hash", string(format!("{:08x}", certificate.subject_name_hash())));
    out.set_str("issuer", Value::array(name_parts(certificate.issuer_name(), short)));
    out.set_str("version", Value::Int(i64::from(certificate.version())));
    let Some(serial) = noted(interp, certificate.serial_number().to_bn()) else { return boolean(false) };
    let Some((serial, serial_hex)) = serial_texts(&serial) else { return boolean(false) };
    out.set_str("serialNumber", string(serial));
    out.set_str("serialNumberHex", string(serial_hex));
    let (from, from_long) = x509::time_bytes(certificate.not_before());
    let (to, to_long) = x509::time_bytes(certificate.not_after());
    out.set_str("validFrom", string(from.clone()));
    out.set_str("validTo", string(to.clone()));
    out.set_str("validFrom_time_t", Value::Int(timestamp(interp, &from, from_long)?));
    out.set_str("validTo_time_t", Value::Int(timestamp(interp, &to, to_long)?));
    if let Some(alias) = certificate.alias() {
        out.set_str("alias", string(alias.to_vec()));
    }
    let signature = certificate.signature_algorithm().object().nid();
    out.set_str("signatureTypeSN", string(signature.short_name().unwrap_or_default()));
    out.set_str("signatureTypeLN", string(signature.long_name().unwrap_or_default()));
    out.set_str("signatureTypeNID", Value::Int(i64::from(signature.as_raw())));
    let mut purposes = Array::new();
    for purpose in x509::purposes(&certificate) {
        let name = if short { purpose.short_name } else { purpose.long_name };
        let entry = [Value::Bool(purpose.end), Value::Bool(purpose.authority), string(name)];
        purposes.set(ArrayKey::Int(i64::from(purpose.id)), Value::array(Array::from_values(entry)));
    }
    out.set_str("purposes", Value::array(purposes));
    let Some(extensions) = noted(interp, x509::extensions(&certificate)) else { return boolean(false) };
    let mut texts = Array::new();
    let mut critical = Array::new();
    for extension in extensions {
        if extension.critical {
            critical.push(string(extension.name.clone()));
        }
        texts.set(ArrayKey::from_bytes(&extension.name), string(extension.text));
    }
    out.set_str("extensions", Value::array(texts));
    if !critical.is_empty() {
        out.set_str("criticalExtensions", Value::array(critical));
    }
    store_pending(interp);
    Ok(Value::array(out))
}

fn x509_checkpurpose(interp: &Interp, args: &mut Args) -> Result<Value> {
    let failed = Ok(Value::Int(-1));
    let purpose = args.int(1);
    let listed = (args.len() > 2).then(|| args.array(2));
    let mut untrusted = Vec::new();
    if args.non_null(3).is_some() {
        let Some(found) = certificates_of_file(interp, args, 4)? else { return failed };
        untrusted = found;
    }
    let Some(store) = trust_store(interp, args, listed.as_deref(), 3)? else { return failed };
    let Some(certificate) = certificate_from(interp, args, &args.get(0), 1)? else { return failed };
    let store = store.build();
    let Some(chain) = stack_of(interp, untrusted) else { return failed };
    let verified = X509StoreContext::new().and_then(|mut context| {
        context.init(&store, &certificate, &chain, |context| {
            // Set on the verification itself (`php_openssl_check_cert`): a
            // purpose OpenSSL does not have is an error, and it goes on.
            if purpose >= 0 {
                noted(interp, x509::set_purpose(context, i32::try_from(purpose).unwrap_or(0)));
            }
            context.verify_cert()
        })
    });
    Ok(match noted(interp, verified) {
        Some(valid) => Value::Bool(valid),
        None => Value::Int(-1),
    })
}
