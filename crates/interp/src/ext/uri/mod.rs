//! ext/uri: `Uri\Rfc3986\Uri` on uriparser and `Uri\WhatWg\Url` on lexbor
//! (`blitz-uri`), with their builders. The classes are declared in `uri.php`.
//!
//! A port of php-src ext/uri/php_uri.c and php_uri_common.c (BSD-3-Clause,
//! Máté Kocsis; see THIRD_PARTY_NOTICES.md).

mod rfc3986;
mod whatwg;
mod whatwg_builder;

use crate::builtin::{declared, Args, Builtin, Handler, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::ext::standard::strings::encoding::url::Url;
use crate::interp::Interp;
use blitz_runtime::object::mangle;
use blitz_runtime::{Array, Key, Object, Value};
use indexmap::IndexMap;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "uri",
    listed: true,
    functions: register,
    methods,
    prelude: include_str!("uri.php"),
    constants: "",
    ini: &[],
    owns: |name| name.eq_ignore_ascii_case("Uri\\WhatWg\\url_percent_encode"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// What a `Uri\Rfc3986\Uri` or `Uri\WhatWg\Url` holds. It never changes, so
/// clones share it.
enum Parsed {
    Rfc3986(blitz_uri::rfc3986::Uri),
    WhatWg(blitz_uri::whatwg::Url),
}

fn register(table: &mut Table) {
    table.add("Uri\\WhatWg\\url_percent_encode", whatwg::percent_encode);
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let both: &[(&str, Handler)] = &[
        ("parse", parse),
        ("__construct", construct),
        ("getScheme", |i, a| read(i, a, Property::Scheme, false)),
        ("withScheme", |i, a| with(i, a, Property::Scheme)),
        ("getUsername", |i, a| read(i, a, Property::Username, false)),
        ("getPassword", |i, a| read(i, a, Property::Password, false)),
        ("withHost", |i, a| with(i, a, Property::Host)),
        ("getPort", |i, a| read(i, a, Property::Port, true)),
        ("withPort", |i, a| with(i, a, Property::Port)),
        ("getPath", |i, a| read(i, a, Property::Path, false)),
        ("withPath", |i, a| with(i, a, Property::Path)),
        ("getQuery", |i, a| read(i, a, Property::Query, false)),
        ("withQuery", |i, a| with(i, a, Property::Query)),
        ("getFragment", |i, a| read(i, a, Property::Fragment, false)),
        ("withFragment", |i, a| with(i, a, Property::Fragment)),
        ("equals", equals),
        ("resolve", resolve),
        ("__serialize", serialize),
        ("__unserialize", unserialize),
        ("__debugInfo", debug_info),
    ];
    for class in ["Uri\\Rfc3986\\Uri", "Uri\\WhatWg\\Url"] {
        add(table, class, both);
    }
    rfc3986::methods(table);
    whatwg::methods(table);
    whatwg_builder::methods(table);
}

/// Adds methods whose signatures the prelude declares.
fn add(table: &mut IndexMap<String, Rc<Builtin>>, class: &str, methods: &[(&str, Handler)]) {
    for &(method, handler) in methods {
        let name = format!("{class}::{method}");
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Property {
    Scheme,
    Username,
    Password,
    Host,
    Port,
    Path,
    Query,
    Fragment,
}

impl Property {
    fn name(self) -> &'static str {
        match self {
            Property::Scheme => "scheme",
            Property::Username => "username",
            Property::Password => "password",
            Property::Host => "host",
            Property::Port => "port",
            Property::Path => "path",
            Property::Query => "query",
            Property::Fragment => "fragment",
        }
    }
}

fn text(bytes: impl Into<Vec<u8>>) -> Value {
    Value::str(bytes.into())
}

fn optional(bytes: Option<Vec<u8>>) -> Value {
    bytes.map_or(Value::Null, text)
}

fn this(interp: &Interp, args: &Args) -> Result<Object> {
    crate::ext::dom::this_object(interp, args)
}

fn parsed(interp: &Interp, object: &Object) -> Result<Rc<Parsed>> {
    object.internal::<Parsed>().ok_or_else(|| {
        let class = String::from_utf8_lossy(&object.class_name()).into_owned();
        interp.error(format!("The {class} object has not been constructed"))
    })
}

fn this_parsed(interp: &Interp, args: &Args) -> Result<Rc<Parsed>> {
    parsed(interp, &this(interp, args)?)
}

/// An object of a class of this extension holding `value`.
fn object_of(interp: &Interp, class: &str, value: Parsed) -> Result<Object> {
    let object = interp.instantiate(&interp.require_class(class.as_bytes())?)?;
    object.set_internal(Rc::new(value));
    Ok(object)
}

fn enum_case(interp: &Interp, class: &str, case: &str) -> Result<Value> {
    let class = interp.require_class(class.as_bytes())?;
    interp.class_constant(&class, case.as_bytes())
}

/// The name of the enum case given as an argument.
fn case_name(value: &Value) -> Vec<u8> {
    let Value::Object(case) = value else { return Vec::new() };
    match case.props.borrow().get(&Key::from_bytes(b"name")) {
        Some(Value::String(name)) => name.to_vec(),
        _ => Vec::new(),
    }
}

/// Assigns to a by-reference parameter that was passed.
fn assign(interp: &Interp, args: &mut Args, index: usize, value: Value) -> Result<()> {
    if args.len() <= index {
        return Ok(());
    }
    let cell = args.cell(index);
    let value = interp.typed_reference_value(&cell, value)?;
    let old = cell.replace(value);
    drop(old);
    Ok(())
}

/// Parses with the parser of the class named, against the base URL at
/// `args[1]`; the WhatWg errors go to `args[2]`. `None` is a failure that
/// was not to be thrown.
fn create(interp: &Interp, args: &mut Args, class: &[u8], input: &[u8], base: Option<Object>, throw: bool) -> Result<Option<Parsed>> {
    let base = match base {
        Some(base) => Some(parsed(interp, &base)?),
        None => None,
    };
    match class {
        b"Uri\\Rfc3986\\Uri" => {
            let base = match base.as_deref() {
                Some(Parsed::Rfc3986(base)) => Some(base),
                _ => None,
            };
            Ok(rfc3986::parse(interp, input, base, throw)?.map(Parsed::Rfc3986))
        }
        _ => {
            let base = match base.as_deref() {
                Some(Parsed::WhatWg(base)) => Some(base),
                _ => None,
            };
            Ok(whatwg::parse(interp, args, input, base, throw)?.map(Parsed::WhatWg))
        }
    }
}

/// The components as written, for code that takes a `uri_parser_class`;
/// `None` when the parser of that class refuses the text. The flag says that
/// the port is larger than any there is, which RFC 3986 allows.
pub(crate) fn components(interp: &Interp, class: &str, input: &[u8]) -> Result<Option<(Url, bool)>> {
    let value = match class {
        "Uri\\Rfc3986\\Uri" => rfc3986::parse(interp, input, None, false)?.map(Parsed::Rfc3986),
        _ => {
            whatwg::check_size(interp, input)?;
            blitz_uri::whatwg::Url::parse(input, None).0.map(Parsed::WhatWg)
        }
    };
    let Some(value) = value else { return Ok(None) };
    let text = |property| -> Result<Option<Vec<u8>>> {
        Ok(match component(interp, &value, property, true)? {
            Value::String(text) => Some(text.to_vec()),
            _ => None,
        })
    };
    let port = match component(interp, &value, Property::Port, true)? {
        Value::Int(port) => Some(u16::try_from(port)),
        _ => None,
    };
    let url = Url {
        scheme: text(Property::Scheme)?,
        user: text(Property::Username)?,
        pass: text(Property::Password)?,
        host: text(Property::Host)?,
        port: port.and_then(|port| port.ok()),
        path: text(Property::Path)?,
        query: text(Property::Query)?,
        fragment: text(Property::Fragment)?,
    };
    Ok(Some((url, matches!(port, Some(Err(_))))))
}

/// The class a method that was called is declared in; both are final.
fn class_of_call(args: &Args) -> &'static str {
    match args.function.name.starts_with("Uri\\Rfc3986") {
        true => "Uri\\Rfc3986\\Uri",
        false => "Uri\\WhatWg\\Url",
    }
}

fn parse(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = class_of_call(args);
    let input = args.str(0);
    let base = args.object(1);
    Ok(match create(interp, args, class.as_bytes(), &input, base, false)? {
        Some(value) => Value::Object(object_of(interp, class, value)?),
        None => Value::Null,
    })
}

fn already_constructed(interp: &Interp, object: &Object) -> Unwind {
    let class = String::from_utf8_lossy(&object.class_name()).into_owned();
    interp.error(format!("Cannot modify readonly object of class {class}"))
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    if object.internal::<Parsed>().is_some() {
        return Err(already_constructed(interp, &object));
    }
    let input = args.str(0);
    let base = args.object(1);
    if let Some(value) = create(interp, args, class_of_call(args).as_bytes(), &input, base, true)? {
        object.set_internal(Rc::new(value));
    }
    Ok(Value::Null)
}

fn resolve(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = class_of_call(args);
    let input = args.str(0);
    let base = this(interp, args)?;
    // The errors of `Url::resolve` are its second parameter.
    let created = match &*parsed(interp, &base)? {
        Parsed::Rfc3986(base) => rfc3986::parse(interp, &input, Some(base), true)?.map(Parsed::Rfc3986),
        Parsed::WhatWg(base) => whatwg::resolve(interp, args, &input, base)?.map(Parsed::WhatWg),
    };
    Ok(match created {
        Some(value) => Value::Object(object_of(interp, class, value)?),
        None => Value::Null,
    })
}

/// A component of a URI; `raw` is as it was written, else normalized.
fn component(interp: &Interp, value: &Parsed, property: Property, raw: bool) -> Result<Value> {
    match value {
        Parsed::Rfc3986(uri) => rfc3986::read(interp, uri, property, raw),
        Parsed::WhatWg(url) => Ok(whatwg::read(url, property)),
    }
}

fn read(interp: &Interp, args: &mut Args, property: Property, raw: bool) -> Result<Value> {
    component(interp, &*this_parsed(interp, args)?, property, raw)
}

/// A `with...()` method: a copy with one component changed.
fn with(interp: &Interp, args: &mut Args, property: Property) -> Result<Value> {
    let value = args.get(0);
    let changed = match &*this_parsed(interp, args)? {
        Parsed::Rfc3986(uri) => Parsed::Rfc3986(rfc3986::with(interp, uri, property, &value)?),
        Parsed::WhatWg(url) => Parsed::WhatWg(whatwg::with(interp, url, property, &value)?),
    };
    Ok(Value::Object(object_of(interp, class_of_call(args), changed)?))
}

/// The whole URI as text.
/// `copies` is how many such texts the caller holds at once.
fn recompose(interp: &Interp, value: &Parsed, raw: bool, unicode: bool, exclude_fragment: bool, copies: usize) -> Result<Vec<u8>> {
    let written = match value {
        Parsed::Rfc3986(uri) => rfc3986::recompose(interp, uri, raw, exclude_fragment, copies)?,
        Parsed::WhatWg(url) => url.serialize(unicode, exclude_fragment),
    };
    written.ok_or_else(|| {
        let class = match value {
            Parsed::Rfc3986(_) => "Uri\\Rfc3986\\Uri",
            Parsed::WhatWg(_) => "Uri\\WhatWg\\Url",
        };
        interp.throw_new("Uri\\UriError", format!("Cannot recompose {class} to a string"))
    })
}

fn equals(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mine = this_parsed(interp, args)?;
    let other = match args.object(0) {
        Some(other) => parsed(interp, &other)?,
        None => return Ok(Value::Bool(false)),
    };
    let exclude = args.len() < 2 || case_name(&args.get(1)) == b"ExcludeFragment";
    let mine = recompose(interp, &mine, false, false, exclude, 2)?;
    Ok(Value::Bool(mine == recompose(interp, &other, false, false, exclude, 2)?))
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let written = recompose(interp, &*this_parsed(interp, args)?, true, false, false, 1)?;
    let mut state = Array::new();
    state.set_str("uri", text(written));
    Ok(Value::array(Array::from_values([Value::array(state), Value::array(Array::new())])))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let class = String::from_utf8_lossy(&object.class_name()).into_owned();
    let invalid = || interp.throw_new("Exception", format!("Invalid serialization data for {class} object"));
    if object.internal::<Parsed>().is_some() {
        // Two exceptions, one the previous of the other.
        let first = already_constructed(interp, &object);
        let second = invalid();
        if let (Unwind::Throw(first), Unwind::Throw(second)) = (&first, &second) {
            interp.set_throwable_property(second, "previous", Value::Object(first.clone()));
        }
        return Err(second);
    }
    let data = args.array(0);
    let element = |array: &Array, index: i64| match array.get(&Key::Int(index)) {
        Some(Value::Array(array)) => Ok(array),
        _ => Err(invalid()),
    };
    if data.len() != 2 {
        return Err(invalid());
    }
    let state = element(&data, 0)?;
    let written = match state.get(&Key::from_bytes(b"uri")) {
        Some(Value::String(written)) if state.len() == 1 => written,
        _ => return Err(invalid()),
    };
    let value = match class_of_call(args) {
        "Uri\\Rfc3986\\Uri" => blitz_uri::rfc3986::Uri::parse(&written).ok().filter(rfc3986::port_in_range).map(Parsed::Rfc3986),
        _ => {
            whatwg::check_size(interp, &written)?;
            blitz_uri::whatwg::Url::parse(&written, None).0.map(Parsed::WhatWg)
        }
    };
    object.set_internal(Rc::new(value.ok_or_else(invalid)?));
    if !element(&data, 1)?.is_empty() {
        return Err(invalid());
    }
    Ok(Value::Null)
}

/// What `var_dump` shows: the components as written.
fn debug_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let mut shown = object.props.borrow().clone();
    if let Some(value) = object.internal::<Parsed>() {
        use Property::*;
        for property in [Scheme, Username, Password, Host, Port, Path, Query, Fragment] {
            shown.set_str(property.name(), component(interp, &value, property, true)?);
        }
    }
    Ok(Value::array(shown))
}

/// The key of a private property of a builder.
fn private(class: &str, name: &str) -> Key {
    Key::from_bytes(&mangle(name.as_bytes(), Some(class.as_bytes())))
}

fn property(object: &Object, class: &str, name: &str) -> Value {
    object.props.borrow().get(&private(class, name)).unwrap_or_default()
}

fn set_property(object: &Object, class: &str, name: &str, value: Value) {
    let old = object.props.borrow().get(&private(class, name));
    object.props.borrow_mut().set(private(class, name), value);
    drop(old);
}
