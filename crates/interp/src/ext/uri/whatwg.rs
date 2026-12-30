//! `Uri\WhatWg\Url` and `url_percent_encode()`.
//!
//! A port of php-src ext/uri/uri_parser_whatwg.c and the WHATWG parts of
//! php_uri.c (BSD-3-Clause, Máté Kocsis; see THIRD_PARTY_NOTICES.md).

use super::{add, assign, case_name, enum_case, optional, text, this_parsed, Parsed, Property};
use crate::builtin::{Args, Builtin, Handler};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use blitz_uri::whatwg::{Component, EncodeSet, HostType, Log, Url, ValidationError};
use indexmap::IndexMap;
use std::rc::Rc;

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let url: &[(&str, Handler)] = &[
        ("isSpecialScheme", is_special),
        ("withUsername", |i, a| super::with(i, a, Property::Username)),
        ("withPassword", |i, a| super::with(i, a, Property::Password)),
        ("getAsciiHost", |i, a| host(i, a, false)),
        ("getUnicodeHost", |i, a| host(i, a, true)),
        ("getHostType", host_type),
        ("toAsciiString", |i, a| to_string(i, a, false)),
        ("toUnicodeString", |i, a| to_string(i, a, true)),
    ];
    add(table, "Uri\\WhatWg\\Url", url);
}

/// Checks the memory parsing this text takes against `memory_limit`, before
/// lexbor allocates it where the interpreter does not count: a domain that is
/// not ASCII is held as code points of four bytes.
pub(super) fn check_size(interp: &Interp, text: &[u8]) -> Result<()> {
    let per_byte = if text.is_ascii() { 1 } else { 4 };
    interp.check_allocation(text.len() * per_byte)
}

/// The errors of a parse, once there is room for them.
pub(super) fn errors_of(interp: &Interp, log: &Log) -> Result<Vec<ValidationError>> {
    interp.check_allocation(log.size())?;
    Ok(log.read())
}

/// The errors as the `UrlValidationError` objects PHP gives.
pub(super) fn error_list(interp: &Interp, errors: &[ValidationError]) -> Result<Value> {
    let class = interp.require_class(b"Uri\\WhatWg\\UrlValidationError")?;
    let mut list = Vec::new();
    for error in errors {
        let object = interp.instantiate(&class)?;
        let kind = enum_case(interp, "Uri\\WhatWg\\UrlValidationErrorType", error.kind.name())?;
        let mut properties = object.props.borrow_mut();
        properties.set(Key::from_bytes(b"context"), text(error.context.clone()));
        properties.set(Key::from_bytes(b"type"), kind);
        properties.set(Key::from_bytes(b"failure"), Value::Bool(error.kind.is_failure()));
        drop(properties);
        list.push(Value::Object(object));
    }
    Ok(Value::array(Array::from_values(list)))
}

/// An `InvalidUrlException` carrying the errors.
pub(super) fn exception(interp: &Interp, message: impl AsRef<[u8]>, errors: &[ValidationError]) -> Unwind {
    let list = match error_list(interp, errors) {
        Ok(list) => list,
        Err(unwind) => return unwind,
    };
    let unwind = interp.throw_new("Uri\\WhatWg\\InvalidUrlException", message);
    if let Unwind::Throw(object) = &unwind {
        object.props.borrow_mut().set(Key::from_bytes(b"errors"), list);
    }
    unwind
}

/// "The specified ... is malformed", with the first error that made it fail.
pub(super) fn malformed(interp: &Interp, what: &str, errors: &[ValidationError]) -> Unwind {
    let reason = errors.iter().find(|error| error.kind.is_failure());
    let reason = reason.map_or(String::new(), |error| format!(" ({})", error.kind.name()));
    exception(interp, format!("The specified {what} is malformed{reason}"), errors)
}

/// Parses; the errors go to the third argument.
pub(super) fn parse(interp: &Interp, args: &mut Args, input: &[u8], base: Option<&Url>, throw: bool) -> Result<Option<Url>> {
    parse_into(interp, args, 2, input, base, throw)
}

pub(super) fn resolve(interp: &Interp, args: &mut Args, input: &[u8], base: &Url) -> Result<Option<Url>> {
    parse_into(interp, args, 1, input, Some(base), true)
}

fn parse_into(interp: &Interp, args: &mut Args, errors_at: usize, input: &[u8], base: Option<&Url>, throw: bool) -> Result<Option<Url>> {
    check_size(interp, input)?;
    let (url, log) = Url::parse(input, base);
    let errors = errors_of(interp, &log)?;
    if url.is_none() && throw {
        assign(interp, args, errors_at, Value::array(Array::new()))?;
        return Err(malformed(interp, "URI", &errors));
    }
    if args.len() > errors_at {
        let list = error_list(interp, &errors)?;
        assign(interp, args, errors_at, list)?;
    }
    Ok(url)
}

pub(super) fn read(url: &Url, property: Property) -> Value {
    let parts = url.parts();
    let credentials = !parts.username.is_empty() || !parts.password.is_empty();
    match property {
        Property::Scheme => text(parts.scheme),
        Property::Username => optional(credentials.then_some(parts.username)),
        Property::Password => optional(credentials.then_some(parts.password)),
        Property::Host => optional(url.host(false)),
        Property::Port => parts.port.map_or(Value::Null, |port| Value::Int(i64::from(port))),
        Property::Path => text(parts.path),
        Property::Query => optional(parts.query),
        Property::Fragment => optional(parts.fragment),
    }
}

/// Runs a setter; null and the empty string clear the component. The errors of
/// a setter that succeeds are returned.
pub(super) fn write(interp: &Interp, url: &mut Url, property: Property, value: &Value) -> Result<Vec<ValidationError>> {
    let value = match value {
        Value::String(value) => value.to_vec(),
        Value::Int(number) => number.to_string().into_bytes(),
        _ => Vec::new(),
    };
    let (component, what) = match property {
        Property::Scheme => (Component::Scheme, "scheme"),
        Property::Username => (Component::Username, "username"),
        Property::Password => (Component::Password, "password"),
        Property::Host => (Component::Host, "host"),
        Property::Port => (Component::Port, "port"),
        Property::Path => (Component::Path, "path"),
        Property::Query => (Component::Query, "query string"),
        Property::Fragment => (Component::Fragment, "fragment"),
    };
    check_size(interp, &value)?;
    let outcome = url.set(component, &value);
    let errors = errors_of(interp, &outcome.errors)?;
    match outcome.ok {
        true => Ok(errors),
        false => Err(malformed(interp, what, &errors)),
    }
}

/// A `with...()` method.
pub(super) fn with(interp: &Interp, url: &Url, property: Property, value: &Value) -> Result<Url> {
    let mut copy = url.copy();
    write(interp, &mut copy, property, value)?;
    Ok(copy)
}

fn host(interp: &Interp, args: &mut Args, unicode: bool) -> Result<Value> {
    Ok(match &*this_parsed(interp, args)? {
        Parsed::WhatWg(url) => optional(url.host(unicode)),
        Parsed::Rfc3986(_) => Value::Null,
    })
}

fn is_special(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = this_parsed(interp, args)?;
    Ok(Value::Bool(matches!(&*value, Parsed::WhatWg(url) if url.parts().special)))
}

fn host_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = this_parsed(interp, args)?;
    let Parsed::WhatWg(url) = &*value else { return Ok(Value::Null) };
    let case = match url.parts().host_type {
        Some(HostType::Domain) => "Domain",
        Some(HostType::Opaque) => "Opaque",
        Some(HostType::IpV4) => "IpV4",
        Some(HostType::IpV6) => "IpV6",
        Some(HostType::Empty) => "Empty",
        None => return Ok(Value::Null),
    };
    enum_case(interp, "Uri\\WhatWg\\UrlHostType", case)
}

fn to_string(interp: &Interp, args: &mut Args, unicode: bool) -> Result<Value> {
    let written = super::recompose(interp, &*this_parsed(interp, args)?, true, unicode, false, 1)?;
    Ok(text(written))
}

pub(super) fn percent_encode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let set = match &case_name(&args.get(1))[..] {
        b"Username" | b"Password" => EncodeSet::UserInfo,
        b"OpaqueHost" | b"OpaquePath" => EncodeSet::C0Control,
        b"Path" => EncodeSet::Path,
        b"PathSegment" => EncodeSet::PathSegment,
        b"Query" => EncodeSet::Query,
        b"SpecialQuery" => EncodeSet::SpecialQuery,
        b"FormQuery" => EncodeSet::Form,
        _ => EncodeSet::Fragment,
    };
    match blitz_uri::whatwg::percent_encode(&args.str(0), set) {
        Some(encoded) => Ok(text(encoded)),
        None => Err(interp.throw_new("Uri\\UriError", "Cannot percent-encode input")),
    }
}
