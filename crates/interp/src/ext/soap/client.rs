//! `SoapClient`. Its state is in its private properties, as PHP has it.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::fail::Fail;
use super::objects::{new_fault, FaultParts};
use super::packet::{self, Call};
use super::sdl::Sdl;
use super::state::SoapState;
use super::typemap;
use super::wsdl::Reader;
use super::encoding::{Coder, TypeMap};
use crate::builtin::Args;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::object::mangle;
use blitz_runtime::{Array, Key, Object, Value};
use std::rc::Rc;

const SOAP_1_1: i64 = 1;
const SOAP_1_2: i64 = 2;
const RPC: i64 = 1;
const DOCUMENT: i64 = 2;
const ENCODED: i64 = 1;
const LITERAL: i64 = 2;
const AUTHENTICATION_DIGEST: i64 = 1;

fn key(name: &str) -> Key {
    Key::from_bytes(&mangle(name.as_bytes(), Some(b"SoapClient")))
}

/// A private property of the client; null when it was never set.
pub fn get(client: &Object, name: &str) -> Value {
    client.props.borrow().get(&key(name)).unwrap_or_default()
}

pub fn set(client: &Object, name: &str, value: Value) {
    client.props.borrow_mut().set(key(name), value);
}

pub fn text(client: &Object, name: &str) -> Option<Vec<u8>> {
    match get(client, name) {
        Value::String(text) => Some(text.to_vec()),
        _ => None,
    }
}

fn number(client: &Object, name: &str) -> Option<i64> {
    match get(client, name) {
        Value::Int(number) => Some(number),
        _ => None,
    }
}

fn this(args: &Args) -> Object {
    args.this.clone().expect("a method has its object")
}

fn uses_exceptions(client: &Object) -> bool {
    !matches!(get(client, "_exceptions"), Value::Bool(false))
}

/// What a client keeps that no property can hold.
#[derive(Default)]
struct Native {
    typemap: Option<Rc<TypeMap>>,
}

fn sdl_of(client: &Object) -> Option<Rc<Sdl>> {
    match get(client, "sdl") {
        Value::Object(holder) => holder.internal::<Rc<Sdl>>().map(|sdl| (*sdl).clone()),
        _ => None,
    }
}

/// An error that PHP makes fatal while a client is at work: a `SoapFault`
/// unless the client was told not to throw.
fn client_error(interp: &Interp, client: &Object, code: &str, message: &[u8]) -> Unwind {
    if !uses_exceptions(client) {
        return interp.fatal(message);
    }
    let parts = FaultParts { code: Some(code.as_bytes()), message, lang: b"en", ..FaultParts::default() };
    match new_fault(interp, parts) {
        Ok(fault) => {
            set(client, "__soap_fault", Value::Object(fault.clone()));
            Unwind::Throw(fault)
        }
        Err(unwind) => unwind,
    }
}

/// Records a fault of this call, to be thrown or returned when it ends.
pub fn add_fault(interp: &Interp, client: &Object, parts: FaultParts<'_>) -> Result<()> {
    let fault = new_fault(interp, parts)?;
    set(client, "__soap_fault", Value::Object(fault));
    Ok(())
}

pub fn fault(interp: &Interp, client: &Object, code: &str, message: &str) -> Result<()> {
    let parts =
        FaultParts { code: Some(code.as_bytes()), message: message.as_bytes(), lang: b"en", ..FaultParts::default() };
    add_fault(interp, client, parts)
}

fn option(options: &Array, name: &str) -> Option<Value> {
    options.get(&Key::from(name))
}

fn string_option(options: &Array, name: &str) -> Option<Value> {
    option(options, name).filter(|value| matches!(value, Value::String(_)))
}

fn is_off(value: &Value) -> bool {
    matches!(value, Value::Bool(false) | Value::Int(0))
}

fn apply_options(interp: &Interp, client: &Object, options: &Array, has_wsdl: bool) -> Result<i64> {
    let error = |message: &str| client_error(interp, client, "Client", message.as_bytes());
    if !has_wsdl {
        match string_option(options, "uri") {
            Some(uri) => set(client, "uri", uri),
            None => return Err(error("SoapClient::__construct(): 'uri' option is required in nonWSDL mode")),
        }
        if let Some(Value::Int(style @ (RPC | DOCUMENT))) = option(options, "style") {
            set(client, "style", Value::Int(style));
        }
        if let Some(Value::Int(usage @ (ENCODED | LITERAL))) = option(options, "use") {
            set(client, "use", Value::Int(usage));
        }
    }
    match string_option(options, "location") {
        Some(location) => set(client, "location", location),
        None if !has_wsdl => {
            return Err(error("SoapClient::__construct(): 'location' option is required in nonWSDL mode"));
        }
        None => {}
    }
    let version = match option(options, "soap_version") {
        Some(Value::Int(version @ (SOAP_1_1 | SOAP_1_2))) => version,
        _ => SOAP_1_1,
    };
    if let Some(login) = string_option(options, "login") {
        set(client, "_login", login);
        if let Some(password) = string_option(options, "password") {
            set(client, "_password", password);
        }
        if let Some(Value::Int(AUTHENTICATION_DIGEST)) = option(options, "authentication") {
            set(client, "_use_digest", Value::Bool(true));
        }
    }
    if let Some(host) = string_option(options, "proxy_host") {
        set(client, "_proxy_host", host);
        if let Some(port) = option(options, "proxy_port") {
            set(client, "_proxy_port", Value::Int(blitz_runtime::convert::to_int(&port)));
        }
        if let Some(login) = string_option(options, "proxy_login") {
            set(client, "_proxy_login", login);
            if let Some(password) = string_option(options, "proxy_password") {
                set(client, "_proxy_password", password);
            }
        }
    }
    if matches!(option(options, "trace"), Some(Value::Bool(true) | Value::Int(1))) {
        set(client, "trace", Value::Bool(true));
    }
    if option(options, "exceptions").is_some_and(|value| is_off(&value)) {
        set(client, "_exceptions", Value::Bool(false));
    }
    #[cfg(feature = "zlib")]
    if let Some(Value::Int(compression)) = option(options, "compression") {
        set(client, "compression", Value::Int(compression));
    }
    if let Some(Value::String(encoding)) = option(options, "encoding") {
        if !blitz_libxml::known_encoding(&encoding) {
            return Err(error(&format!(
                "SoapClient::__construct(): Invalid 'encoding' option - '{}'",
                String::from_utf8_lossy(&encoding)
            )));
        }
        set(client, "_encoding", Value::String(encoding));
    }
    if let Some(classmap @ Value::Array(_)) = option(options, "classmap") {
        set(client, "_classmap", classmap);
    }
    let context = match option(options, "stream_context") {
        Some(context @ Value::Resource(_)) => context,
        _ => interp.call_value(&Value::from("stream_context_create"), Vec::new())?,
    };
    if let Some(certificate) = string_option(options, "local_cert") {
        crate::ext::standard::file::set_context_option(&context, "ssl", "local_cert", certificate);
        if let Some(passphrase) = string_option(options, "passphrase") {
            crate::ext::standard::file::set_context_option(&context, "ssl", "passphrase", passphrase);
        }
    }
    set(client, "_stream_context", context);
    if let Some(Value::Int(features)) = option(options, "features") {
        set(client, "_features", Value::Int(features));
    }
    if let Some(timeout) = option(options, "connection_timeout") {
        let timeout = blitz_runtime::convert::to_int(&timeout);
        if timeout > 0 {
            set(client, "_connection_timeout", Value::Int(timeout));
        }
    }
    if let Some(agent) = string_option(options, "user_agent") {
        set(client, "_user_agent", agent);
    }
    if option(options, "keep_alive").is_some_and(|value| is_off(&value)) {
        set(client, "_keep_alive", Value::Bool(false));
    }
    if let Some(Value::Int(method)) = option(options, "ssl_method") {
        set(client, "_ssl_method", Value::Int(method));
        interp.deprecated(
            "SoapClient::__construct(): The \"ssl_method\" option is deprecated. \
             Use \"ssl\" stream context options instead",
        )?;
    }
    if let Some(Value::Array(headers)) = option(options, "keep_headers") {
        let mut kept = 0;
        for header in headers.values() {
            let Value::String(name) = header else { continue };
            for (known, bit) in [("authorization", 1), ("proxy-authorization", 2), ("cookie", 4)] {
                if name.eq_ignore_ascii_case(known.as_bytes()) {
                    kept |= bit;
                }
            }
        }
        set(client, "_keep_headers", Value::Int(kept));
    }
    Ok(version)
}

pub fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let client = this(args);
    let wsdl = match args.get(0) {
        Value::String(wsdl) => Some(wsdl.to_vec()),
        _ => None,
    };
    let options = args.array(1);
    if let Some(classmap) = option(&options, "classmap") {
        let Value::Array(classmap) = classmap else {
            return Err(interp.type_error(format!(
                "SoapClient::__construct(): Argument #2 ($options) \"classmap\" option must be of type array, {} given",
                classmap.type_name()
            )));
        };
        if classmap.keys().any(|key| !matches!(key, Key::Str(_))) {
            return Err(interp.argument_value_error(args, 1, "\"classmap\" option must be an associative array"));
        }
    }
    if args.len() < 2 && wsdl.is_none() {
        let message = b"SoapClient::__construct(): 'location' and 'uri' options are required in nonWSDL mode";
        return Err(client_error(interp, &client, "Client", message));
    }
    let version = match args.len() < 2 {
        true => SOAP_1_1,
        false => apply_options(interp, &client, &options, wsdl.is_some())?,
    };
    set(&client, "_soap_version", Value::Int(version));

    let state = interp.state::<SoapState>();
    let mut sdl = None;
    if let Some(wsdl) = wsdl {
        let old = state.version.replace(version);
        let loaded = load(interp, &client, wsdl);
        state.version.set(old);
        let loaded = Rc::new(loaded?);
        let class = interp.require_class(b"Soap\\Sdl")?;
        let holder = interp.instantiate(&class)?;
        holder.set_internal(Rc::new(loaded.clone()));
        set(&client, "sdl", Value::Object(holder));
        sdl = Some(loaded);
    }
    if let Some(Value::Array(entries)) = option(&options, "typemap")
        && !entries.is_empty()
    {
        let empty = Sdl::new(Vec::new());
        let typemap = typemap::create(interp, sdl.as_deref().unwrap_or(&empty), &entries)?;
        client.set_internal(Rc::new(Native { typemap: typemap.map(Rc::new) }));
    }
    Ok(Value::Null)
}

fn load(interp: &Interp, client: &Object, wsdl: Vec<u8>) -> Result<Sdl> {
    let context = get(client, "_stream_context");
    let keep = number(client, "_keep_headers").unwrap_or(0);
    let read = || match Reader::new(interp, wsdl, context, keep, "SoapClient::__construct").read() {
        Ok(sdl) => Ok(Ok(sdl)),
        Err(Fail::Soap(message)) => Ok(Err(message)),
        Err(Fail::Unwind(unwind)) => Err(unwind),
    };
    // A client that throws says nothing of what led up to its fault.
    let result = if uses_exceptions(client) { interp.discarding(read)? } else { read()? };
    result.map_err(|message| client_error(interp, client, "WSDL", &message))
}

/// The settings of a client that the encoders need.
fn coder<'a>(interp: &'a Interp, client: &Object, sdl: Rc<Sdl>, version: i64) -> Coder<'a> {
    let mut coder = Coder::new(interp, sdl, version);
    coder.encoding = text(client, "_encoding");
    coder.class_map = match get(client, "_classmap") {
        Value::Array(map) => Some(map),
        _ => None,
    };
    coder.typemap = client.internal::<Native>().and_then(|native| native.typemap.clone());
    coder.features = number(client, "_features").unwrap_or(0);
    coder
}

/// What a call is made with.
struct Request {
    name: Vec<u8>,
    args: Vec<Value>,
    location: Option<Vec<u8>>,
    action: Option<Vec<u8>>,
    uri: Option<Vec<u8>>,
    headers: Option<Vec<Value>>,
}

/// Sends the request through `__doRequest`, which a subclass may replace.
fn send(
    interp: &Interp,
    client: &Object,
    body: Vec<u8>,
    location: Vec<u8>,
    action: Option<Vec<u8>>,
    version: i64,
    one_way: bool,
) -> Result<Option<Vec<u8>>> {
    let traced = matches!(get(client, "trace"), Value::Bool(true));
    let body = Value::str(body);
    if traced {
        set(client, "__last_request", body.clone());
    }
    let args = vec![
        body,
        Value::str(location),
        Value::str(action.unwrap_or_default()),
        Value::Int(version),
        Value::Bool(one_way),
    ];
    let response = interp.call_named_method(client, "__doRequest", args)?;
    let faulted = matches!(get(client, "__soap_fault"), Value::Object(_));
    let Value::String(response) = response else {
        if !faulted {
            fault(interp, client, "Client", "SoapClient::__doRequest() returned non string value")?;
        }
        return Ok(None);
    };
    if traced {
        set(client, "__last_response", Value::String(response.clone()));
    }
    Ok((!faulted).then(|| response.to_vec()))
}

/// The request and the reading of its answer. `None` when a fault was
/// recorded instead.
fn exchange(
    interp: &Interp,
    client: &Object,
    request: &Request,
    outputs: &mut Array,
) -> Result<Option<Value>> {
    let version = match number(client, "_soap_version") {
        Some(SOAP_1_2) => SOAP_1_2,
        _ => SOAP_1_1,
    };
    let given = request.location.clone().or_else(|| text(client, "location"));
    let sdl = sdl_of(client);
    let failed = |message: Vec<u8>| client_error(interp, client, "Client", &message);
    let (call, location, action, one_way, sdl, function) = match sdl {
        Some(sdl) => {
            let Some(index) = sdl.by_name.get(&request.name.to_ascii_lowercase()).copied() else {
                let name = String::from_utf8_lossy(&request.name);
                let message = format!("Function (\"{name}\") is not a valid method for this service");
                fault(interp, client, "Client", &message)?;
                return Ok(None);
            };
            let function = &sdl.functions[index];
            let one_way =
                function.response_name.is_none() && function.response.is_none() && request.headers.is_none();
            let binding = function.binding.map(|at| sdl.bindings[at].location.clone()).unwrap_or_default();
            let location = given.unwrap_or(binding);
            let (action, namespace) = match &function.soap {
                Some(soap) => (soap.action.clone(), soap.input.ns.clone()),
                None => (None, sdl.target_ns.clone()),
            };
            let call = Call { function: Some(index), name: function.name.clone(), uri: namespace };
            (call, location, action, one_way, sdl, Some(index))
        }
        None => {
            let Some(uri) = text(client, "uri") else {
                fault(interp, client, "Client", "Error finding \"uri\" property")?;
                return Ok(None);
            };
            let Some(location) = given else {
                fault(interp, client, "Client", "Error could not find \"location\" property")?;
                return Ok(None);
            };
            let uri = request.uri.clone().unwrap_or(uri);
            let action = match &request.action {
                Some(action) => action.clone(),
                None => [uri.as_slice(), b"#", &request.name].concat(),
            };
            let call = Call { function: None, name: request.name.clone(), uri: Some(uri) };
            (call, location, Some(action), false, Rc::new(Sdl::new(Vec::new())), None)
        }
    };
    let style = packet::ClientStyle {
        style: number(client, "style").unwrap_or(RPC),
        literal: number(client, "use") == Some(LITERAL),
    };
    let mut writer = coder(interp, client, sdl.clone(), version);
    let body = match packet::request(&mut writer, &call, style, &request.args, request.headers.as_deref()) {
        Ok(body) => body,
        Err(Fail::Soap(message)) => return Err(failed(message)),
        Err(Fail::Unwind(unwind)) => return Err(unwind),
    };
    let Some(response) = send(interp, client, body, location, action, version, one_way)? else {
        return Ok(None);
    };
    let mut reader = coder(interp, client, sdl, version);
    match packet::response(&mut reader, client, &response, function, outputs) {
        Ok(value) => Ok(value),
        Err(Fail::Soap(message)) => Err(failed(message)),
        Err(Fail::Unwind(unwind)) => Err(unwind),
    }
}

/// Makes a call and gives its result, or throws or returns its fault.
fn call(interp: &Interp, client: &Object, mut request: Request, outputs: &mut Array) -> Result<Value> {
    if let Value::Array(headers) = get(client, "__default_headers") {
        request.headers.get_or_insert_default().extend(headers.values());
    }
    if matches!(get(client, "trace"), Value::Bool(true)) {
        set(client, "__last_request", Value::Null);
        set(client, "__last_response", Value::Null);
    }
    set(client, "__soap_fault", Value::Null);
    let state = interp.state::<SoapState>();
    let old = state.version.replace(number(client, "_soap_version").unwrap_or(SOAP_1_1));
    let result = exchange(interp, client, &request, outputs);
    state.version.set(old);
    let result = result?;
    if !matches!(get(client, "__soap_fault"), Value::Object(_)) && result.is_none() {
        fault(interp, client, "Client", "Unknown Error")?;
    }
    match get(client, "__soap_fault") {
        Value::Object(fault) => match uses_exceptions(client) {
            true => Err(Unwind::Throw(fault)),
            false => Ok(Value::Object(fault)),
        },
        _ => Ok(result.unwrap_or_default()),
    }
}

pub fn call_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let request = Request {
        name: args.str(0).to_vec(),
        args: args.array(1).values().collect(),
        location: None,
        action: None,
        uri: None,
        headers: None,
    };
    call(interp, &this(args), request, &mut Array::new())
}

fn is_header(interp: &Interp, value: &Value) -> bool {
    matches!(value, Value::Object(o) if interp.instance_of_name(o.class_id(), b"SoapHeader"))
}

/// A `SoapHeader|array|null` argument as a list.
fn headers(interp: &Interp, args: &Args, index: usize) -> Result<Option<Vec<Value>>> {
    match args.get(index) {
        Value::Null => Ok(None),
        Value::Array(list) => {
            if !list.values().all(|header| is_header(interp, &header)) {
                return Err(interp.fatal(format!("{}(): Invalid SOAP header", args.function.name)));
            }
            Ok(Some(list.values().collect()))
        }
        header if is_header(interp, &header) => Ok(Some(vec![header])),
        other => Err(interp.type_error(format!(
            "{}(): Argument #{} must be of type SoapHeader|array|null, {} given",
            args.function.name,
            index + 1,
            other.type_name()
        ))),
    }
}

pub fn soap_call(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.array(2);
    let text_option = |name: &str| match options.get(&Key::from(name)) {
        Some(Value::String(text)) => Some(text.to_vec()),
        _ => None,
    };
    let request = Request {
        name: args.str(0).to_vec(),
        args: args.array(1).values().collect(),
        location: text_option("location"),
        action: text_option("soapaction"),
        uri: text_option("uri"),
        headers: headers(interp, args, 3)?,
    };
    let client = this(args);
    let mut outputs = Array::new();
    let wanted = args.len() > 4;
    let cell = wanted.then(|| args.cell(4));
    if let Some(cell) = &cell {
        *cell.borrow_mut() = Value::array(Array::new());
    }
    let result = call(interp, &client, request, &mut outputs);
    if let Some(cell) = &cell {
        *cell.borrow_mut() = Value::array(outputs);
    }
    result
}

pub fn get_functions(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(sdl) = sdl_of(&this(args)) else { return Ok(Value::Null) };
    let list = sdl.functions.iter().map(|function| Value::str(super::describe::function(&sdl, function)));
    Ok(Value::array(Array::from_values(list)))
}

pub fn get_types(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(sdl) = sdl_of(&this(args)) else { return Ok(Value::Null) };
    let list = sdl.listed.iter().map(|&id| Value::str(super::describe::schema_type(&sdl, id)));
    Ok(Value::array(Array::from_values(list)))
}

pub fn get_last_request(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(get(&this(args), "__last_request"))
}

pub fn get_last_response(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(get(&this(args), "__last_response"))
}

pub fn get_last_request_headers(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(get(&this(args), "__last_request_headers"))
}

pub fn get_last_response_headers(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(get(&this(args), "__last_response_headers"))
}

pub fn do_request(interp: &Interp, args: &mut Args) -> Result<Value> {
    let client = this(args);
    let features = number(&client, "_features").unwrap_or(0);
    let request = super::http::Request {
        body: args.str(0).to_vec(),
        location: args.str(1).to_vec(),
        action: args.str(2).to_vec(),
        version: args.int(3),
        // The `SOAP_WAIT_ONE_WAY_CALLS` feature.
        one_way: args.len() > 4 && args.bool(4) && features & 2 == 0,
    };
    super::http::send(interp, &client, &request)
}

fn cookies(client: &Object) -> Array {
    match get(client, "_cookies") {
        Value::Array(cookies) => (*cookies).clone(),
        _ => Array::new(),
    }
}

pub fn set_cookie(interp: &Interp, args: &mut Args) -> Result<Value> {
    let client = this(args);
    let name = interp.array_key(&args.get(0))?;
    let mut all = cookies(&client);
    match args.get(1) {
        Value::Null => {
            all.remove(&name);
        }
        value => all.set(name, Value::array(Array::from_values([value]))),
    }
    set(&client, "_cookies", Value::array(all));
    Ok(Value::Null)
}

pub fn get_cookies(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::array(cookies(&this(args))))
}

pub fn set_soap_headers(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = headers(interp, args, 0)?;
    let value = list.map_or(Value::Null, |list| Value::array(Array::from_values(list)));
    set(&this(args), "__default_headers", value);
    Ok(Value::Bool(true))
}

pub fn set_location(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let client = this(args);
    let old = get(&client, "location");
    let new = match args.get(0) {
        location @ Value::String(_) if !args.str(0).is_empty() => location,
        _ => Value::Null,
    };
    set(&client, "location", new);
    Ok(old)
}
