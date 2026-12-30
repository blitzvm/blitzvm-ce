//! `Uri\WhatWg\UrlBuilder`.
//!
//! A port of the builder of php-src ext/uri/uri_parser_whatwg.c (BSD-3-Clause,
//! Máté Kocsis; see THIRD_PARTY_NOTICES.md).

use super::whatwg::{check_size, error_list, errors_of, exception, malformed, write};
use super::{add, assign, object_of, parsed, property, set_property, text, this, Parsed, Property};
use crate::builtin::{Args, Builtin, Handler};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use blitz_uri::whatwg::{check_ipv6, ErrorType, HostType, State, Url, ValidationError};
use indexmap::IndexMap;
use std::rc::Rc;

const BUILDER: &str = "Uri\\WhatWg\\UrlBuilder";

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let builder: &[(&str, Handler)] = &[
        ("reset", reset),
        ("setScheme", |i, a| set(i, a, "scheme", check_scheme)),
        ("setUsername", |i, a| set(i, a, "username", |_, _| Ok(()))),
        ("setPassword", |i, a| set(i, a, "password", |_, _| Ok(()))),
        ("setHost", |i, a| set(i, a, "host", check_host)),
        ("setPort", |i, a| set(i, a, "port", check_port)),
        ("setPath", |i, a| set(i, a, "path", |_, _| Ok(()))),
        ("setQuery", |i, a| set(i, a, "query", |_, _| Ok(()))),
        ("setFragment", |i, a| set(i, a, "fragment", |_, _| Ok(()))),
        ("build", build),
    ];
    add(table, BUILDER, builder);
}

fn reset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let builder = this(interp, args)?;
    for name in ["username", "password", "host", "port", "query", "fragment"] {
        set_property(&builder, BUILDER, name, Value::Null);
    }
    set_property(&builder, BUILDER, "scheme", text(""));
    set_property(&builder, BUILDER, "path", text(""));
    Ok(Value::Object(builder))
}

type Check = fn(&Interp, &Value) -> Result<()>;

/// A setter of the builder: checks the component and keeps it.
fn set(interp: &Interp, args: &mut Args, name: &str, check: Check) -> Result<Value> {
    let builder = this(interp, args)?;
    let value = args.get(0);
    if !value.is_null() {
        check(interp, &value)?;
    }
    set_property(&builder, BUILDER, name, value);
    Ok(Value::Object(builder))
}

/// The exception of a component that a setter refuses.
fn component_error(interp: &Interp, what: &str, kind: Option<ErrorType>) -> Unwind {
    let errors: Vec<ValidationError> = kind.map(|kind| ValidationError { kind, context: Vec::new() }).into_iter().collect();
    let reason = kind.map_or(String::new(), |kind| format!(" ({})", kind.name()));
    exception(interp, format!("The specified {what} is malformed{reason}"), &errors)
}

fn is_tab_or_newline(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\r')
}

/// Without the tabs and newlines the URL parser ignores.
fn stripped(text: &[u8]) -> Vec<u8> {
    text.iter().copied().filter(|&byte| !is_tab_or_newline(byte)).collect()
}

fn skip_tabs_and_newlines(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|&byte| !is_tab_or_newline(byte)).unwrap_or(text.len());
    &text[start..]
}

fn bytes(value: &Value) -> Vec<u8> {
    match value {
        Value::String(value) => value.to_vec(),
        _ => Vec::new(),
    }
}

fn check_scheme(interp: &Interp, value: &Value) -> Result<()> {
    let scheme = stripped(&bytes(value));
    let well_formed = scheme.first().is_some_and(u8::is_ascii_alphabetic)
        && scheme.iter().all(|&byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'));
    match well_formed {
        true => Ok(()),
        false => Err(component_error(interp, "scheme", Some(ErrorType::MISSING_SCHEME_NON_RELATIVE_URL))),
    }
}

fn check_host(interp: &Interp, value: &Value) -> Result<()> {
    let host = bytes(value);
    let host = skip_tabs_and_newlines(&host);
    // The hostname setter would stop at one of these, and so take a part.
    if host.iter().any(|byte| matches!(byte, b'/' | b'?' | b'#' | b'\\')) {
        return Err(component_error(interp, "host", Some(ErrorType::HOST_INVALID_CODE_POINT)));
    }
    if host.first() != Some(&b'[') {
        return Ok(());
    }
    let outcome = check_ipv6(&stripped(host));
    match outcome.ok {
        true => Ok(()),
        false => Err(component_error(interp, "host", errors_of(interp, &outcome.errors)?.last().map(|error| error.kind))),
    }
}

fn check_port(interp: &Interp, value: &Value) -> Result<()> {
    let Value::Int(port) = *value else { return Ok(()) };
    match port {
        ..0 => Err(component_error(interp, "port", Some(ErrorType::PORT_INVALID))),
        65536.. => Err(component_error(interp, "port", Some(ErrorType::PORT_OUT_OF_RANGE))),
        _ => Ok(()),
    }
}

/// The builder's properties.
struct Components {
    scheme: Value,
    username: Value,
    password: Value,
    host: Value,
    port: Value,
    path: Vec<u8>,
    query: Value,
    fragment: Value,
}

fn components(builder: &Object) -> Components {
    let value = |name| property(builder, BUILDER, name);
    Components {
        scheme: value("scheme"),
        username: value("username"),
        password: value("password"),
        host: value("host"),
        port: value("port"),
        path: bytes(&value("path")),
        query: value("query"),
        fragment: value("fragment"),
    }
}

fn build(interp: &Interp, args: &mut Args) -> Result<Value> {
    let builder = this(interp, args)?;
    let base = match args.object(0) {
        Some(base) => Some(parsed(interp, &base)?),
        None => None,
    };
    let base = match base.as_deref() {
        Some(Parsed::WhatWg(base)) => Some(base),
        _ => None,
    };
    // Every error met, also those of a build that succeeds.
    let mut errors = Vec::new();
    let components = components(&builder);
    let built = match base {
        Some(base) if bytes(&components.scheme).is_empty() => resolve(interp, base, components, &mut errors),
        _ => build_url(interp, &components, &mut errors),
    };
    match built {
        Ok(url) => {
            if args.len() > 1 {
                let list = error_list(interp, &errors)?;
                assign(interp, args, 1, list)?;
            }
            Ok(Value::Object(object_of(interp, "Uri\\WhatWg\\Url", Parsed::WhatWg(url))?))
        }
        Err(unwind) => {
            prepend_errors(interp, &unwind, &errors)?;
            assign(interp, args, 1, Value::array(Array::new()))?;
            Err(unwind)
        }
    }
}

/// Gives the exception of a later component the errors of the earlier ones.
fn prepend_errors(interp: &Interp, unwind: &Unwind, errors: &[ValidationError]) -> Result<()> {
    let Unwind::Throw(exception) = unwind else { return Ok(()) };
    if errors.is_empty() || !interp.instance_of_name(exception.class_id(), b"Uri\\WhatWg\\InvalidUrlException") {
        return Ok(());
    }
    let Value::Array(mut list) = error_list(interp, errors)? else { return Ok(()) };
    let key = Key::from_bytes(b"errors");
    let later = exception.props.borrow().get(&key);
    if let Some(Value::Array(later)) = later {
        let list = Rc::make_mut(&mut list);
        for (_, error) in later.iter() {
            list.push(error.get());
        }
    }
    exception.props.borrow_mut().set(key, Value::Array(list));
    Ok(())
}

/// A URL without an authority takes no username, password or port.
fn refuse_credentials(interp: &Interp, components: &Components) -> Result<()> {
    for (name, value) in [("username", &components.username), ("password", &components.password)] {
        if !bytes(value).is_empty() {
            return Err(exception(interp, format!("The specified URL cannot have {name}"), &[]));
        }
    }
    if !components.port.is_null() {
        return Err(exception(interp, "The specified URL cannot have port", &[]));
    }
    Ok(())
}

fn is_special(scheme: &[u8]) -> bool {
    let scheme = stripped(scheme).to_ascii_lowercase();
    matches!(&scheme[..], b"ws" | b"wss" | b"ftp" | b"file" | b"http" | b"https")
}

/// A URL of the components alone.
fn build_url(interp: &Interp, components: &Components, errors: &mut Vec<ValidationError>) -> Result<Url> {
    let mut url = Url::empty(!is_special(&bytes(&components.scheme)));
    errors.extend(write(interp, &mut url, Property::Scheme, &components.scheme)?);

    // Without a host the path of a scheme that is not special can be opaque.
    if !components.host.is_null() || url.parts().special {
        errors.extend(write(interp, &mut url, Property::Host, &components.host)?);
    }
    let parts = url.parts();
    if matches!(parts.host_type, None | Some(HostType::Empty)) || parts.file {
        refuse_credentials(interp, components)?;
    }
    errors.extend(write(interp, &mut url, Property::Username, &components.username)?);
    errors.extend(write(interp, &mut url, Property::Password, &components.password)?);
    errors.extend(write(interp, &mut url, Property::Port, &components.port)?);
    build_path(interp, &mut url, components, errors)?;
    errors.extend(write(interp, &mut url, Property::Query, &components.query)?);
    errors.extend(write(interp, &mut url, Property::Fragment, &components.fragment)?);
    Ok(url)
}

fn build_path(interp: &Interp, url: &mut Url, components: &Components, errors: &mut Vec<ValidationError>) -> Result<()> {
    let path = &components.path;
    if url.parts().host_type.is_some() || skip_tabs_and_newlines(path).starts_with(b"/") {
        errors.extend(write(interp, url, Property::Path, &text(path.clone()))?);
        return Ok(());
    }
    // The pathname setter cannot make an opaque path. It is parsed directly,
    // without the delimiters that would start a query or a fragment.
    if path.iter().any(|byte| matches!(byte, b'?' | b'#')) {
        return Err(malformed(interp, "path", &[]));
    }
    let mut input = path.clone();
    // A space before the delimiter that follows is encoded.
    if !bytes(&components.query).is_empty() {
        input.push(b'?');
    } else if !bytes(&components.fragment).is_empty() {
        input.push(b'#');
    }
    check_size(interp, &input)?;
    let outcome = url.parse_from(&input, None, State::OpaquePath);
    let found = errors_of(interp, &outcome.errors)?;
    if !outcome.ok {
        return Err(malformed(interp, "path", &found));
    }
    errors.extend(found);
    Ok(())
}

/// The components as a reference against the base URL: a builder without a
/// scheme.
fn resolve(interp: &Interp, base: &Url, mut components: Components, errors: &mut Vec<ValidationError>) -> Result<Url> {
    let base_parts = base.parts();
    if !components.host.is_null() {
        if base_parts.opaque_path {
            return Err(component_error(interp, "host", Some(ErrorType::MISSING_SCHEME_NON_RELATIVE_URL)));
        }
        // A new authority takes only the scheme from the base.
        components.scheme = text(base_parts.scheme);
        return build_url(interp, &components, errors);
    }
    refuse_credentials(interp, &components)?;

    let path = &components.path;
    let first = skip_tabs_and_newlines(path);
    let mut url = base.copy();
    if base_parts.opaque_path && first.is_empty() && (!components.query.is_null() || components.fragment.is_null()) {
        let what = if components.query.is_null() { "path" } else { "query" };
        return Err(component_error(interp, what, Some(ErrorType::MISSING_SCHEME_NON_RELATIVE_URL)));
    }
    // The reference's fragment is applied below.
    url.remove_fragment();

    if !path.is_empty() {
        // A relative path is resolved against the base's folder. An absolute
        // one is read in a path state, so that slashes start no authority.
        let mut state = State::NoScheme;
        let slash = |byte: Option<&u8>| matches!(byte, Some(b'/')) || (base_parts.special && matches!(byte, Some(b'\\')));
        if !base_parts.opaque_path && slash(first.first()) {
            state = State::PathStart;
            if base_parts.file {
                let second = skip_tabs_and_newlines(&first[1..]);
                if !matches!(second.first(), Some(b'/' | b'\\')) {
                    state = State::File;
                }
            }
        }
        // Delimiters stay part of the path.
        let mut reference = Vec::new();
        for (at, &byte) in path.iter().enumerate() {
            match byte {
                b'?' => reference.extend_from_slice(b"%3F"),
                b'#' => {
                    reference.extend_from_slice(b"%23");
                    errors.push(ValidationError { kind: ErrorType::INVALID_URL_UNIT, context: path[at..].to_vec() });
                }
                _ => reference.push(byte),
            }
        }
        // Only a fragment reference is accepted with an opaque base.
        if base_parts.opaque_path && first.is_empty() && components.query.is_null() && !components.fragment.is_null() {
            reference.push(b'#');
        }
        url.remove_path();
        check_size(interp, &reference)?;
        let outcome = url.parse_from(&reference, Some(base), state);
        let found = errors_of(interp, &outcome.errors)?;
        if !outcome.ok {
            return Err(malformed(interp, "path", &found));
        }
        errors.extend(found);
        if !first.is_empty() {
            url.remove_query();
        }
    }
    if !components.query.is_null() {
        errors.extend(write(interp, &mut url, Property::Query, &components.query)?);
    }
    if !components.fragment.is_null() {
        errors.extend(write(interp, &mut url, Property::Fragment, &components.fragment)?);
    }
    Ok(url)
}
