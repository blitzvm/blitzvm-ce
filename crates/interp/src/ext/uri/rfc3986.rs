//! `Uri\Rfc3986\Uri` and `Uri\Rfc3986\UriBuilder`.
//!
//! A port of php-src ext/uri/uri_parser_rfc3986.c and the RFC 3986 parts of
//! php_uri.c (BSD-3-Clause, Máté Kocsis; see THIRD_PARTY_NOTICES.md).

use super::{add, enum_case, object_of, optional, property, set_property, text, this, this_parsed, Parsed, Property};
use crate::builtin::{Args, Builtin, Handler};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use blitz_uri::rfc3986::{well_formed, Component, Error, HostType, Parts, Uri};
use indexmap::IndexMap;
use std::rc::Rc;

const BUILDER: &str = "Uri\\Rfc3986\\UriBuilder";

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let uri: &[(&str, Handler)] = &[
        ("getUriType", uri_type),
        ("getHostType", host_type),
        ("getRawScheme", |i, a| super::read(i, a, Property::Scheme, true)),
        ("getRawUsername", |i, a| super::read(i, a, Property::Username, true)),
        ("getRawPassword", |i, a| super::read(i, a, Property::Password, true)),
        ("getUserInfo", |i, a| user_info(i, a, false)),
        ("getRawUserInfo", |i, a| user_info(i, a, true)),
        ("withUserInfo", with_user_info),
        ("getHost", |i, a| super::read(i, a, Property::Host, false)),
        ("getRawHost", |i, a| super::read(i, a, Property::Host, true)),
        ("getRawPath", |i, a| super::read(i, a, Property::Path, true)),
        ("getRawQuery", |i, a| super::read(i, a, Property::Query, true)),
        ("getRawFragment", |i, a| super::read(i, a, Property::Fragment, true)),
        ("toString", |i, a| to_string(i, a, false)),
        ("toRawString", |i, a| to_string(i, a, true)),
    ];
    add(table, "Uri\\Rfc3986\\Uri", uri);
    let builder: &[(&str, Handler)] = &[
        ("reset", reset),
        ("setScheme", |i, a| set(i, a, "scheme", Component::Scheme)),
        ("setUserInfo", |i, a| set(i, a, "userinfo", Component::UserInfo)),
        ("setHost", |i, a| set(i, a, "host", Component::Host)),
        ("setPort", |i, a| set(i, a, "port", Component::Port)),
        ("setPath", |i, a| set(i, a, "path", Component::Path)),
        ("setQuery", |i, a| set(i, a, "query", Component::Query)),
        ("setFragment", |i, a| set(i, a, "fragment", Component::Fragment)),
        ("build", build),
    ];
    add(table, BUILDER, builder);
}

fn invalid(interp: &Interp, message: impl AsRef<[u8]>) -> Unwind {
    interp.throw_new("Uri\\InvalidUriException", message)
}

fn failed(interp: &Interp, message: impl AsRef<[u8]>) -> Unwind {
    interp.throw_new("Uri\\UriError", message)
}

/// The port's digits as PHP's integer; `None` when they are too many.
fn port_number(digits: &[u8]) -> Option<i64> {
    std::str::from_utf8(digits).ok()?.parse().ok()
}

pub(super) fn port_in_range(uri: &Uri) -> bool {
    uri.parts().port.is_none_or(|port| port.is_empty() || port_number(&port).is_some())
}

/// Checks the memory `copies` of a URI of this text take against
/// `memory_limit`, before uriparser allocates it where the interpreter does
/// not count: each segment of a path is a structure of its own.
fn check_size(interp: &Interp, text: &[u8], copies: usize) -> Result<()> {
    const SEGMENT: usize = 40;
    let segments = text.iter().filter(|&&byte| byte == b'/').count();
    interp.check_allocation(copies * (text.len() + segments * SEGMENT))
}

/// Parses a URI, resolved against the base when there is one.
pub(super) fn parse(interp: &Interp, input: &[u8], base: Option<&Uri>, throw: bool) -> Result<Option<Uri>> {
    let fail = |error: Unwind| match throw {
        true => Err(error),
        false => Ok(None),
    };
    check_size(interp, input, 1)?;
    let mut uri = match Uri::parse(input) {
        Ok(uri) => uri,
        Err(Error::Syntax) => return fail(invalid(interp, "The specified URI is malformed")),
        Err(_) => return fail(failed(interp, "Failed to parse the specified URI")),
    };
    if let Some(base) = base {
        uri = match uri.resolve(base) {
            Ok(uri) => uri,
            Err(error) => return fail(resolve_error(interp, error)),
        };
    }
    if !port_in_range(&uri) {
        return fail(invalid(interp, "The port is out of range"));
    }
    Ok(Some(uri))
}

fn resolve_error(interp: &Interp, error: Error) -> Unwind {
    match error {
        Error::RelativeBase => invalid(interp, "The specified base URI must be absolute"),
        _ => failed(interp, "Failed to resolve the specified URI against the base URI"),
    }
}

/// The components, as written or normalized.
fn parts(interp: &Interp, uri: &Uri, raw: bool, what: &str) -> Result<Parts> {
    if raw {
        return Ok(uri.parts());
    }
    // The URI and its normal form.
    check_size(interp, &uri.recompose().unwrap_or_default(), 2)?;
    match uri.normalized() {
        Ok(uri) => Ok(uri.parts()),
        Err(_) => Err(failed(interp, format!("The {what} component cannot be retrieved"))),
    }
}

pub(super) fn read(interp: &Interp, uri: &Uri, property: Property, raw: bool) -> Result<Value> {
    let parts = parts(interp, uri, raw, property.name())?;
    let colon = |info: &[u8]| info.iter().position(|&byte| byte == b':');
    Ok(match property {
        Property::Scheme => optional(parts.scheme),
        Property::Username => optional(parts.userinfo.map(|info| {
            let end = colon(&info).unwrap_or(info.len());
            info[..end].to_vec()
        })),
        Property::Password => optional(parts.userinfo.map(|info| colon(&info).map_or(Vec::new(), |at| info[at + 1..].to_vec()))),
        Property::Host => optional(parts.host.map(|host| match parts.host_type {
            Some(HostType::IpV6 | HostType::IpVFuture) => [b"[", &host[..], b"]"].concat(),
            _ => host,
        })),
        Property::Port => match parts.port.filter(|port| !port.is_empty()) {
            Some(port) => Value::Int(port_number(&port).unwrap_or(-1)),
            None => Value::Null,
        },
        Property::Path => text(parts.path),
        Property::Query => optional(parts.query),
        Property::Fragment => optional(parts.fragment),
    })
}

/// Sets one component to a string, or removes it for null.
fn write(interp: &Interp, uri: &mut Uri, component: Component, value: &Value) -> Result<()> {
    let value = match value {
        Value::Null => None,
        Value::Int(number) => Some(number.to_string().into_bytes()),
        Value::String(value) => Some(value.to_vec()),
        _ => None,
    };
    // An empty path is no path.
    let value = value.as_deref().filter(|value| component != Component::Path || !value.is_empty());
    check_size(interp, value.unwrap_or_default(), 1)?;
    let name = match component {
        Component::Scheme => "scheme",
        Component::UserInfo => "userinfo",
        Component::Host => "host",
        Component::Port => "port",
        Component::Path => "path",
        Component::Query => "query",
        Component::Fragment => "fragment",
    };
    let Err(error) = uri.set(component, value) else { return Ok(()) };
    Err(match error {
        Error::Syntax => invalid(interp, format!("The specified {name} is malformed")),
        Error::UserInfoWithoutHost => invalid(interp, "Cannot set a userinfo without having a host"),
        Error::PortWithoutHost => invalid(interp, "Cannot set a port without having a host"),
        Error::HostRemovedWithPort => invalid(interp, "Cannot remove the host from a URI that has a port"),
        Error::HostRemovedWithUserInfo => invalid(interp, "Cannot remove the host from a URI that has a userinfo"),
        _ => failed(interp, format!("Failed to update the {name}")),
    })
}

fn changed(interp: &Interp, uri: &Uri, component: Component, value: &Value) -> Result<Uri> {
    let mut copy = uri.try_clone().map_err(|_| failed(interp, "Failed to copy the URI"))?;
    write(interp, &mut copy, component, value)?;
    Ok(copy)
}

/// A `with...()` method the two classes share.
pub(super) fn with(interp: &Interp, uri: &Uri, property: Property, value: &Value) -> Result<Uri> {
    let component = match property {
        Property::Scheme => Component::Scheme,
        Property::Host => Component::Host,
        Property::Port => Component::Port,
        Property::Path => Component::Path,
        Property::Query => Component::Query,
        Property::Fragment => Component::Fragment,
        // Only `Url` declares methods for these.
        Property::Username | Property::Password => Component::UserInfo,
    };
    changed(interp, uri, component, value)
}

fn user_info(interp: &Interp, args: &mut Args, raw: bool) -> Result<Value> {
    let value = this_parsed(interp, args)?;
    let Parsed::Rfc3986(uri) = &*value else { return Ok(Value::Null) };
    Ok(optional(parts(interp, uri, raw, "userinfo")?.userinfo))
}

fn with_user_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = this_parsed(interp, args)?;
    let Parsed::Rfc3986(uri) = &*value else { return Ok(Value::Null) };
    let copy = changed(interp, uri, Component::UserInfo, &args.get(0))?;
    Ok(Value::Object(object_of(interp, "Uri\\Rfc3986\\Uri", Parsed::Rfc3986(copy))?))
}

fn uri_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = this_parsed(interp, args)?;
    let Parsed::Rfc3986(uri) = &*value else { return Ok(Value::Null) };
    let parts = uri.parts();
    let case = if parts.scheme.is_some() {
        "Uri"
    } else if parts.host.is_some() {
        "NetworkPathReference"
    } else if parts.absolute_path {
        "AbsolutePathReference"
    } else {
        "RelativePathReference"
    };
    enum_case(interp, "Uri\\Rfc3986\\UriType", case)
}

fn host_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = this_parsed(interp, args)?;
    let Parsed::Rfc3986(uri) = &*value else { return Ok(Value::Null) };
    let case = match uri.parts().host_type {
        Some(HostType::IpV4) => "IpV4",
        Some(HostType::IpV6) => "IpV6",
        Some(HostType::IpVFuture) => "IpVFuture",
        Some(HostType::RegisteredName) => "RegisteredName",
        None => return Ok(Value::Null),
    };
    enum_case(interp, "Uri\\Rfc3986\\UriHostType", case)
}

/// The URI written out; `None` when uriparser can not.
pub(super) fn recompose(interp: &Interp, uri: &Uri, raw: bool, exclude_fragment: bool, copies: usize) -> Result<Option<Vec<u8>>> {
    let Some(mut written) = uri.recompose() else { return Ok(None) };
    if !raw {
        check_size(interp, &written, 2 * copies)?;
        let Some(normalized) = uri.normalized().ok().and_then(|uri| uri.recompose()) else { return Ok(None) };
        written = normalized;
    }
    if exclude_fragment && let Some(at) = written.iter().rposition(|&byte| byte == b'#') {
        written.truncate(at);
    }
    Ok(Some(written))
}

fn to_string(interp: &Interp, args: &mut Args, raw: bool) -> Result<Value> {
    let written = super::recompose(interp, &*this_parsed(interp, args)?, raw, false, false, 1)?;
    Ok(text(written))
}

fn reset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let builder = this(interp, args)?;
    for name in ["scheme", "userinfo", "host", "port", "query", "fragment"] {
        set_property(&builder, BUILDER, name, Value::Null);
    }
    set_property(&builder, BUILDER, "path", text(""));
    Ok(Value::Object(builder))
}

/// A setter of the builder: checks the component and keeps it.
fn set(interp: &Interp, args: &mut Args, name: &str, component: Component) -> Result<Value> {
    let builder = this(interp, args)?;
    let value = args.get(0);
    let written = match &value {
        Value::String(value) => Some(value.to_vec()),
        Value::Int(number) => Some(number.to_string().into_bytes()),
        _ => None,
    };
    if written.is_some_and(|written| !well_formed(component, &written)) {
        return Err(invalid(interp, format!("The specified {name} is malformed")));
    }
    set_property(&builder, BUILDER, name, value);
    Ok(Value::Object(builder))
}

fn build(interp: &Interp, args: &mut Args) -> Result<Value> {
    let builder = this(interp, args)?;
    let base = args.object(0);
    let uri = build_uri(interp, &builder, base)?;
    Ok(Value::Object(object_of(interp, "Uri\\Rfc3986\\Uri", Parsed::Rfc3986(uri))?))
}

fn build_uri(interp: &Interp, builder: &Object, base: Option<Object>) -> Result<Uri> {
    let value = |name| property(builder, BUILDER, name);
    let (scheme, host) = (value("scheme"), value("host"));
    if let Value::String(path) = value("path") {
        // The first segment of a relative reference cannot hold a colon.
        let first_segment = path.split(|&byte| byte == b'/').next().unwrap_or_default();
        if scheme.is_null() && first_segment.contains(&b':') {
            return Err(invalid(interp, "The path must not begin with \":\" when the URI does not contain a scheme"));
        }
        if host.is_null() && path.starts_with(b"//") {
            return Err(invalid(interp, "The path must not begin with \"//\" when the URI does not contain a host"));
        }
    }

    let mut uri = Uri::default();
    write(interp, &mut uri, Component::Scheme, &scheme)?;
    // The host first: userinfo and port need one.
    write(interp, &mut uri, Component::Host, &host)?;
    write(interp, &mut uri, Component::UserInfo, &value("userinfo"))?;
    write(interp, &mut uri, Component::Port, &value("port"))?;
    write(interp, &mut uri, Component::Path, &value("path"))?;
    write(interp, &mut uri, Component::Query, &value("query"))?;
    write(interp, &mut uri, Component::Fragment, &value("fragment"))?;

    let Some(base) = base else { return Ok(uri) };
    match &*super::parsed(interp, &base)? {
        Parsed::Rfc3986(base) => uri.resolve(base).map_err(|error| resolve_error(interp, error)),
        Parsed::WhatWg(_) => Ok(uri),
    }
}
