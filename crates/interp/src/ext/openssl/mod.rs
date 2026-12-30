//! The openssl extension over OpenSSL (the `blitz-openssl` crate).
//!
//! Translated from `ext/openssl/openssl.c` and
//! `openssl_backend_{common,v3}.c` of php-src (Copyright The PHP Group and
//! Contributors; authors Stig Venaas, Wez Furlong, Sascha Kettler, Scott
//! MacVicar, Eliot Lear, Jakub Zelenka and others), Modified BSD License
//! (BSD-3-Clause).
//! The `https://` streams are in standard/file/http.rs.

mod cipher;
mod config;
mod csr;
mod key;
mod pkcs;
pub(crate) mod session;
mod sign;
mod spki;
mod x509;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_openssl::openssl::error::ErrorStack;
use blitz_openssl::openssl::pkey::{PKey, Private, Public};
use blitz_openssl::openssl::x509::{X509, X509Req};
use blitz_openssl::files;
use std::ffi::CString;
use std::os::unix::ffi::OsStringExt;
use blitz_runtime::{Array, Object, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("openssl.php");

/// The error codes `openssl_error_string` has yet to give, oldest first.
#[derive(Default)]
struct Errors(RefCell<VecDeque<u64>>);

const PATH_MAX: usize = 4096;

/// PHP keeps the last fifteen.
const ERRORS_KEPT: usize = 15;

/// Notes the errors of a failed call of the library.
pub fn store(interp: &Interp, errors: ErrorStack) {
    let state = interp.state::<Errors>();
    // PHP keeps them in static memory, which the script's usage does not include.
    interp.keeping(|| {
        let mut kept = state.0.borrow_mut();
        for error in errors.errors() {
            if kept.len() == ERRORS_KEPT {
                kept.pop_front();
            }
            kept.push_back(u64::from(error.code()));
        }
    });
}

/// Notes the errors the library still holds, of calls that failed quietly.
fn store_pending(interp: &Interp) {
    store(interp, ErrorStack::get());
}

/// The value of a call of the library, or its errors noted.
fn noted<T>(interp: &Interp, result: std::result::Result<T, ErrorStack>) -> Option<T> {
    result.map_err(|errors| store(interp, errors)).ok()
}

/// A warning under the name of the running function.
fn warn(interp: &Interp, args: &Args, message: &str) -> Result<()> {
    interp.warning(format!("{}(): {message}", args.function.name))
}

fn value_error(interp: &Interp, args: &Args, position: usize, message: &str) -> crate::control::Unwind {
    let name = args.function.params.get(position - 1).map_or("", |p| p.name.as_str());
    interp.value_error(format!("{}(): Argument #{position} (${name}) {message}", args.function.name))
}

/// A file name given as argument `position`; NUL bytes are refused. `None`
/// after the warning if `open_basedir` shuts it out
/// (`php_openssl_check_path_ex`).
fn path(interp: &Interp, args: &Args, position: usize, name: &[u8]) -> Result<Option<PathBuf>> {
    if name.contains(&0) {
        return Err(value_error(interp, args, position, "must not contain any null bytes"));
    }
    let found = match name.is_empty() {
        true => Some(Vec::new()),
        false => basedir::checked(interp, &args.function.name, name)?,
    };
    Ok(found.map(|full| PathBuf::from(std::ffi::OsString::from_vec(full))))
}

/// The bytes a string argument stands for: those of the file for a
/// `file://` name, else its own. `None` if the file cannot be read.
fn text_or_file(interp: &Interp, args: &Args, position: usize, text: &[u8]) -> Result<Option<Vec<u8>>> {
    match text.strip_prefix(b"file://") {
        Some(name) if !name.is_empty() => {
            let Some(path) = path(interp, args, position, name)? else { return Ok(None) };
            let Ok(path) = CString::new(path.into_os_string().into_vec()) else { return Ok(None) };
            Ok(noted(interp, files::read(&path)))
        }
        _ => Ok(Some(text.to_vec())),
    }
}

/// The contents of the file named by argument `position`.
fn read_file(interp: &Interp, args: &Args, position: usize, name: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(path) = path(interp, args, position, name)? else { return Ok(None) };
    let Ok(path) = CString::new(path.into_os_string().into_vec()) else { return Ok(None) };
    Ok(noted(interp, files::read(&path)))
}

/// Writes the file named by argument `position`; `false` with a warning if it
/// cannot be opened.
fn write_file(interp: &Interp, args: &Args, position: usize, name: &[u8], data: &[u8]) -> Result<bool> {
    let Some(path) = path(interp, args, position, name)? else { return Ok(false) };
    let shown = path.display().to_string();
    if name.len() >= PATH_MAX {
        warn(interp, args, "must be a valid file path")?;
        return Ok(false);
    }
    let Ok(path) = CString::new(path.into_os_string().into_vec()) else { return Ok(false) };
    if noted(interp, files::write(&path, data)).is_some() {
        return Ok(true);
    }
    warn(interp, args, &format!("Error opening file {shown}"))?;
    Ok(false)
}

/// Assigns to a by-reference parameter.
fn assign(args: &mut Args, index: usize, value: Value) {
    let old = args.cell(index).replace(value);
    drop(old);
}

fn string(bytes: impl Into<Vec<u8>>) -> Value {
    Value::str(bytes.into())
}

fn list(values: impl IntoIterator<Item = Value>) -> Value {
    Value::array(Array::from_values(values))
}

fn boolean(value: bool) -> Result<Value> {
    Ok(Value::Bool(value))
}

/// The key inside an `OpenSSLAsymmetricKey`.
#[derive(Clone)]
enum Key {
    Private(PKey<Private>),
    Public(PKey<Public>),
}

fn new_object<T: 'static>(interp: &Interp, class: &str, inside: T) -> Result<Value> {
    let object = interp.new_internal_object(class.as_bytes())?;
    object.set_internal(Rc::new(inside));
    Ok(Value::Object(object))
}

fn inside<T: 'static>(value: &Value) -> Option<Rc<T>> {
    match value {
        Value::Object(object) => Object::internal::<T>(object),
        _ => None,
    }
}

fn key_object(interp: &Interp, key: Key) -> Result<Value> {
    new_object(interp, "OpenSSLAsymmetricKey", key)
}

pub(crate) fn certificate_object(interp: &Interp, certificate: X509) -> Result<Value> {
    new_object(interp, "OpenSSLCertificate", certificate)
}

fn request_object(interp: &Interp, request: X509Req) -> Result<Value> {
    new_object(interp, "OpenSSLCertificateSigningRequest", request)
}

/// The constants that depend on the library that was built.
pub fn constants() -> [(&'static str, Value); 2] {
    [
        ("OPENSSL_VERSION_TEXT", string(blitz_openssl::openssl::version::version())),
        ("OPENSSL_VERSION_NUMBER", Value::Int(blitz_openssl::openssl::version::number())),
    ]
}

pub fn register(table: &mut Table) {
    table.add("openssl_error_string", error_string);
    table.add("openssl_get_cert_locations", get_cert_locations);
    cipher::register(table);
    key::register(table);
    sign::register(table);
    x509::register(table);
    csr::register(table);
    pkcs::register(table);
    spki::register(table);
}

fn error_string(interp: &Interp, _args: &mut Args) -> Result<Value> {
    store_pending(interp);
    let code = interp.state::<Errors>().0.borrow_mut().pop_front();
    Ok(code.map_or(Value::Bool(false), |code| string(blitz_openssl::names::error_text(code))))
}

fn get_cert_locations(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let locations = blitz_openssl::x509::locations();
    let mut out = Array::new();
    out.set_str("default_cert_file", string(locations.cert_file));
    out.set_str("default_cert_file_env", string(locations.cert_file_env));
    out.set_str("default_cert_dir", string(locations.cert_dir));
    out.set_str("default_cert_dir_env", string(locations.cert_dir_env));
    out.set_str("default_private_dir", string(locations.private_dir));
    out.set_str("default_default_cert_area", string(locations.cert_area));
    out.set_str("ini_cafile", string(interp.ini.get("openssl.cafile").unwrap_or_default()));
    out.set_str("ini_capath", string(interp.ini.get("openssl.capath").unwrap_or_default()));
    Ok(Value::array(out))
}
