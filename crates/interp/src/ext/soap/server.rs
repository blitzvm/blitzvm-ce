//! `SoapServer`.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::encoding::{Coder, TypeMap};
use super::fail::Fail;
use super::incoming::{self, MessageHeader, Stop};
use super::objects::{new_fault, FaultParts};
use super::outgoing::{self, Response};
use super::sdl::Sdl;
use super::state::SoapState;
use super::typemap;
use super::wsdl::Reader;
use super::xml;
use crate::builtin::Args;
use crate::control::{Result, Unwind};
use crate::ext::standard::file::{context_or_default, open_with_context, read_whole};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SOAP_1_1: i64 = 1;
const SOAP_1_2: i64 = 2;
const PERSISTENCE_SESSION: i64 = 1;
const PERSISTENCE_REQUEST: i64 = 2;
const FUNCTIONS_ALL: i64 = 999;

/// What answers the requests.
enum Handler {
    /// Functions by lower-case name.
    Functions(IndexMap<Vec<u8>, Vec<u8>>),
    AllFunctions,
    Class { name: Vec<u8>, args: Vec<Value> },
    Object(Object),
}

struct Server {
    version: i64,
    sdl: Option<Rc<Sdl>>,
    uri: Vec<u8>,
    actor: Option<Vec<u8>>,
    encoding: Option<Vec<u8>>,
    class_map: Option<Rc<Array>>,
    typemap: Option<Rc<TypeMap>>,
    features: i64,
    send_errors: bool,
    trace: bool,
    persistence: Cell<i64>,
    handler: RefCell<Handler>,
    /// The headers of the response, while a request is carried out.
    headers: RefCell<Option<Vec<MessageHeader>>>,
    last_response: RefCell<Option<Vec<u8>>>,
}

fn this(args: &Args) -> Object {
    args.this.clone().expect("a method has its object")
}

fn server_of(interp: &Interp, args: &Args) -> Result<Rc<Server>> {
    this(args)
        .internal::<Server>()
        .ok_or_else(|| interp.error("Cannot fetch SoapServer object"))
}

fn coder<'a>(interp: &'a Interp, server: &Server) -> Coder<'a> {
    let sdl = server.sdl.clone().unwrap_or_else(|| Rc::new(Sdl::new(Vec::new())));
    let mut coder = Coder::new(interp, sdl, server.version);
    coder.encoding = server.encoding.clone();
    coder.class_map = server.class_map.clone();
    coder.typemap = server.typemap.clone();
    coder.features = server.features;
    coder
}

fn options_string(interp: &Interp, args: &Args, options: &Array, name: &str) -> Result<Option<Vec<u8>>> {
    match options.get(&Key::from(name)) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.to_vec())),
        Some(other) => Err(option_type(interp, args, name, "string", &other)),
    }
}

fn option_type(interp: &Interp, args: &Args, name: &str, wanted: &str, given: &Value) -> Unwind {
    interp.type_error(format!(
        "{}(): Argument #2 ($options) \"{name}\" option must be of type {wanted}, {} given",
        args.function.name,
        given.type_name()
    ))
}

fn options_int(interp: &Interp, args: &Args, options: &Array, name: &str) -> Result<Option<i64>> {
    match options.get(&Key::from(name)) {
        None => Ok(None),
        Some(Value::Int(number)) => Ok(Some(number)),
        Some(other) => Err(option_type(interp, args, name, "int", &other)),
    }
}

fn options_bool(interp: &Interp, args: &Args, options: &Array, name: &str) -> Result<Option<bool>> {
    match options.get(&Key::from(name)) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(value)),
        Some(Value::Int(value)) => Ok(Some(value != 0)),
        Some(other) => Err(option_type(interp, args, name, "bool", &other)),
    }
}

pub fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let wsdl = match args.get(0) {
        Value::String(wsdl) => Some(wsdl.to_vec()),
        _ => None,
    };
    let options = args.array(1);
    let invalid = |message: &str| interp.argument_value_error(args, 1, message);
    let version = match options_int(interp, args, &options, "soap_version")? {
        None => SOAP_1_1,
        Some(version @ (SOAP_1_1 | SOAP_1_2)) => version,
        Some(_) => return Err(invalid("\"soap_version\" option must be SOAP_1_1 or SOAP_1_2")),
    };
    let uri = options_string(interp, args, &options, "uri")?;
    if uri.is_none() && wsdl.is_none() {
        return Err(invalid("\"uri\" option is required when argument #1 ($wsdl) is null"));
    }
    let actor = options_string(interp, args, &options, "actor")?;
    let encoding = options_string(interp, args, &options, "encoding")?;
    if let Some(encoding) = &encoding
        && !blitz_libxml::known_encoding(encoding)
    {
        let name = String::from_utf8_lossy(encoding);
        return Err(invalid(&format!("\"encoding\" option must be a valid encoding, \"{name}\" given")));
    }
    let class_map = match options.get(&Key::from("classmap")) {
        None => None,
        Some(Value::Array(map)) => {
            if map.keys().any(|key| !matches!(key, Key::Str(_))) {
                return Err(invalid("\"classmap\" option must be an associative array"));
            }
            Some(map)
        }
        Some(other) => return Err(option_type(interp, args, "classmap", "array", &other)),
    };
    let entries = match options.get(&Key::from("typemap")) {
        None => None,
        Some(Value::Array(entries)) => Some(entries).filter(|entries| !entries.is_empty()),
        Some(other) => return Err(option_type(interp, args, "typemap", "array", &other)),
    };
    let features = options_int(interp, args, &options, "features")?.unwrap_or(0);
    options_int(interp, args, &options, "cache_wsdl")?;
    let send_errors = options_bool(interp, args, &options, "send_errors")?.unwrap_or(true);
    let trace = options_bool(interp, args, &options, "trace")?.unwrap_or(false);

    let sdl = at_work(interp, version, || match wsdl {
        Some(wsdl) => match Reader::new(interp, wsdl, Value::Null, 0, "SoapServer::__construct").read() {
            Ok(sdl) => Ok(Some(Rc::new(sdl))),
            Err(Fail::Soap(message)) => Err(die(interp, "WSDL", &message, version)),
            Err(Fail::Unwind(unwind)) => Err(unwind),
        },
        None => Ok(None),
    })?;
    let uri = uri.unwrap_or_else(|| {
        let target = sdl.as_ref().and_then(|sdl| sdl.target_ns.clone());
        target.unwrap_or_else(|| b"http://unknown-uri/".to_vec())
    });
    let typemap = match entries {
        Some(entries) => {
            let empty = Sdl::new(Vec::new());
            typemap::create(interp, sdl.as_deref().unwrap_or(&empty), &entries)?.map(Rc::new)
        }
        None => None,
    };
    this(args).set_internal(Rc::new(Server {
        version,
        sdl,
        uri,
        actor,
        encoding,
        class_map,
        typemap,
        features,
        send_errors,
        trace,
        persistence: Cell::new(PERSISTENCE_REQUEST),
        handler: RefCell::new(Handler::Functions(IndexMap::new())),
        headers: RefCell::new(None),
        last_response: RefCell::new(None),
    }));
    Ok(Value::Null)
}

pub fn set_persistence(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    if !matches!(*server.handler.borrow(), Handler::Class { .. }) {
        return Err(interp.error(
            "SoapServer::setPersistence(): Persistence cannot be set when the SOAP server is used in function mode",
        ));
    }
    match args.int(0) {
        mode @ (PERSISTENCE_SESSION | PERSISTENCE_REQUEST) => server.persistence.set(mode),
        _ => {
            return Err(interp.argument_value_error(
                args,
                0,
                "must be either SOAP_PERSISTENCE_SESSION or SOAP_PERSISTENCE_REQUEST when the SOAP server is used in \
                 class mode",
            ));
        }
    }
    Ok(Value::Null)
}

pub fn set_class(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    let name = args.str(0).to_vec();
    let Some(class) = interp.autoload_class(&name)? else {
        let message = format!("must be a valid class name, {} given", String::from_utf8_lossy(&name));
        return Err(interp.type_error(format!("SoapServer::setClass(): Argument #1 ($class) {message}")));
    };
    server.persistence.set(PERSISTENCE_REQUEST);
    let handler = Handler::Class { name: class.name.to_vec(), args: args.rest(1) };
    drop(server.handler.replace(handler));
    Ok(Value::Null)
}

pub fn set_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    if let Some(object) = args.object(0) {
        drop(server.handler.replace(Handler::Object(object)));
    }
    Ok(Value::Null)
}

/// The name a function was declared with.
fn declared_name(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    use crate::call::callable::Target;
    match interp.find_function(name)? {
        Target::Function(function) => Some(function.name.to_vec()),
        Target::Builtin(function) => Some(function.name.as_bytes().to_vec()),
        _ => None,
    }
}

pub fn get_functions(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    let public = |class: &crate::class::Class| {
        let methods = class.methods.values().filter(|m| m.visibility == blitz_syntax::ast::Visibility::Public);
        methods.map(|method| method.name.to_vec()).collect()
    };
    let names: Vec<Vec<u8>> = match &*server.handler.borrow() {
        Handler::Functions(table) => table.values().cloned().collect(),
        Handler::AllFunctions => {
            let builtins = interp.builtins.keys().filter(|name| !name.starts_with(b"__")).cloned();
            let user = interp.functions.borrow().keys().cloned().collect::<Vec<_>>();
            builtins.chain(user).collect()
        }
        Handler::Class { name, .. } => public(&*interp.require_class(name)?),
        Handler::Object(object) => public(&interp.class_of(object)),
    };
    Ok(Value::array(Array::from_values(names.into_iter().map(Value::str))))
}

pub fn add_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    let add = |name: &[u8], declared: Vec<u8>| {
        let mut handler = server.handler.borrow_mut();
        if let Handler::AllFunctions = *handler {
            *handler = Handler::Functions(IndexMap::new());
        }
        if let Handler::Functions(table) = &mut *handler {
            table.insert(name.to_ascii_lowercase(), declared);
        }
    };
    match args.get(0) {
        Value::Array(list) => {
            if !matches!(*server.handler.borrow(), Handler::Functions(_) | Handler::AllFunctions) {
                return Ok(Value::Null);
            }
            for item in list.values() {
                let Value::String(name) = item else {
                    return Err(interp.type_error("SoapServer::addFunction(): Argument #1 ($functions) must contain only strings"));
                };
                let Some(declared) = declared_name(interp, &name) else {
                    return Err(interp.type_error(format!(
                        "SoapServer::addFunction(): Function \"{}\" not found",
                        String::from_utf8_lossy(&name)
                    )));
                };
                add(&name, declared);
            }
        }
        Value::String(name) => {
            let Some(declared) = declared_name(interp, &name) else {
                let message = format!(
                    "must be a valid function name, function \"{}\" not found",
                    String::from_utf8_lossy(&name)
                );
                return Err(interp.type_error(format!("SoapServer::addFunction(): Argument #1 ($functions) {message}")));
            };
            add(&name, declared);
        }
        Value::Int(FUNCTIONS_ALL) => {
            interp.deprecated(
                "SoapServer::addFunction(): Enabling all functions via SOAP_FUNCTIONS_ALL is deprecated since 8.4, \
                 due to possible security concerns. If all PHP functions should be enabled, the flattened return \
                 value of get_defined_functions() can be used",
            )?;
            drop(server.handler.replace(Handler::AllFunctions));
        }
        Value::Int(_) => {
            return Err(interp.argument_value_error(args, 0, "must be SOAP_FUNCTIONS_ALL when an integer is passed"));
        }
        other => {
            return Err(interp.type_error(format!(
                "SoapServer::addFunction(): Argument #1 ($functions) must be of type array|string|int, {} given",
                other.type_name()
            )));
        }
    }
    Ok(Value::Null)
}

pub fn add_soap_header(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    let mut headers = server.headers.borrow_mut();
    let Some(headers) = headers.as_mut() else {
        return Err(interp.error("SoapServer::addSoapHeader() may be called only during SOAP request processing"));
    };
    headers.push(MessageHeader {
        name: None,
        must_understand: false,
        function: None,
        declared: None,
        params: Vec::new(),
        answer: args.get(0),
    });
    Ok(Value::Null)
}

pub fn get_last_response(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    let last = server.last_response.borrow();
    Ok(last.clone().map_or(Value::Null, Value::str))
}

fn send_header(interp: &Interp, line: &str) -> Result<()> {
    crate::web::response::header(interp, line.as_bytes(), true, 0)?;
    Ok(())
}

fn send_document(interp: &Interp, version: i64, document: &[u8]) -> Result<()> {
    send_header(
        interp,
        match version {
            SOAP_1_2 => "Content-Type: application/soap+xml; charset=utf-8",
            _ => "Content-Type: text/xml; charset=utf-8",
        },
    )?;
    send_header(interp, &format!("Content-Length: {}", document.len()))?;
    interp.echo(document)
}

/// Sends a `SoapFault` as the response.
fn send_fault(interp: &Interp, coder: &mut Coder<'_>, call: (Option<usize>, &[MessageHeader]), fault: Object) -> Result<()> {
    let value = Value::Object(fault);
    let response = Response { function: call.0, name: b"", uri: None, result: &value };
    let document = match outgoing::write(coder, response, call.1) {
        Ok(document) => document.unwrap_or_default(),
        Err(Fail::Soap(message)) => return Err(interp.fatal(message)),
        Err(Fail::Unwind(unwind)) => return Err(unwind),
    };
    let agent = interp.global_value(b"_SERVER");
    let flash = matches!(&agent, Some(Value::Array(server))
        if matches!(server.get(&Key::from("HTTP_USER_AGENT")), Some(Value::String(a)) if a.as_slice() == b"Shockwave Flash"));
    if !flash {
        send_header(interp, "HTTP/1.1 500 Internal Server Error")?;
    }
    send_document(interp, coder.version, &document)
}

/// Answers with a fault of the server's own and ends the script.
fn die(interp: &Interp, code: &str, message: &[u8], version: i64) -> Unwind {
    interp.state::<SoapState>().version.set(version);
    let parts = FaultParts { code: Some(code.as_bytes()), message, lang: b"en", ..FaultParts::default() };
    let sent = new_fault(interp, parts).and_then(|fault| {
        let mut coder = Coder::new(interp, Rc::new(Sdl::new(Vec::new())), version);
        send_fault(interp, &mut coder, (None, &[]), fault)
    });
    match sent {
        Ok(()) => Unwind::Exit,
        Err(unwind) => unwind,
    }
}

/// An error PHP makes fatal while a request is carried out: what was printed
/// goes along as the detail, and the script ends.
fn fatal_fault(interp: &Interp, server: &Server, code: &str, message: &[u8]) -> Unwind {
    let mut detail = None;
    let message = if server.send_errors {
        match take_output(interp) {
            Ok(output) => detail = Some(output).filter(|o| !o.is_empty()),
            Err(unwind) => return unwind,
        }
        message
    } else {
        b"Internal Error"
    };
    let parts = FaultParts {
        code: Some(code.as_bytes()),
        message,
        detail: detail.map(Value::str),
        lang: b"en",
        ..FaultParts::default()
    };
    let state = interp.state::<SoapState>();
    let version = state.version.get();
    // In the version of the request (`SOAP_GLOBAL(soap_version)`).
    let mut writer = coder(interp, server);
    writer.version = version;
    let sent = new_fault(interp, parts).and_then(|fault| send_fault(interp, &mut writer, (None, &[]), fault));
    state.version.set(version);
    match sent {
        Ok(()) => Unwind::Exit,
        Err(unwind) => unwind,
    }
}

fn start_output(interp: &Interp) -> Result<()> {
    interp.call_value(&Value::from("ob_start"), Vec::new())?;
    Ok(())
}

/// Ends the buffer of the request and gives what was in it.
fn take_output(interp: &Interp) -> Result<Vec<u8>> {
    let output = interp.call_value(&Value::from("ob_get_contents"), Vec::new())?;
    interp.ob_end(false)?;
    Ok(match output {
        Value::String(text) => text.to_vec(),
        _ => Vec::new(),
    })
}

/// The fault to answer with for something thrown; anything else goes on.
fn thrown_fault(interp: &Interp, server: &Server, unwind: Unwind) -> Result<Object> {
    let Unwind::Throw(object) = unwind else { return Err(unwind) };
    if interp.instance_of_name(object.class_id(), b"SoapFault") {
        return Ok(object);
    }
    if !interp.instance_of_name(object.class_id(), b"Error") {
        return Err(Unwind::Throw(object));
    }
    let message = match server.send_errors {
        true => interp.to_string(&interp.throwable_property(&object, "message"))?.to_vec(),
        false => b"Internal Error".to_vec(),
    };
    new_fault(interp, FaultParts { code: Some(b"Server"), message: &message, lang: b"en", ..FaultParts::default() })
}

/// The body of the HTTP request, uncompressed.
fn request_body(interp: &Interp) -> Result<Option<Vec<u8>>> {
    let body = interp.request_body();
    let entry = |name: &str| match interp.global_value(b"_SERVER") {
        Some(Value::Array(server)) => server.get(&Key::from(name)),
        _ => None,
    };
    match entry("HTTP_CONTENT_ENCODING") {
        Some(Value::String(encoding)) if [&b"gzip"[..], b"x-gzip", b"deflate"].contains(&encoding.as_slice()) => {
            match interp.call_value(&Value::from("zlib_decode"), vec![Value::str(body)])? {
                Value::String(data) => Ok(Some(data.to_vec())),
                _ => Ok(None),
            }
        }
        Some(Value::String(encoding)) => {
            let shown = String::from_utf8_lossy(&encoding).into_owned();
            interp.warning(format!("SoapServer::handle(): Request is compressed with unknown compression '{shown}'"))?;
            Ok(None)
        }
        _ => Ok(Some(body)),
    }
}

/// Answers `GET ?wsdl` with the description.
fn send_wsdl(interp: &Interp, server: &Server) -> Result<()> {
    let Some(sdl) = &server.sdl else {
        return Err(die(interp, "Server", b"WSDL generation is not supported yet", server.version));
    };
    send_header(interp, "Content-Type: text/xml; charset=utf-8")?;
    let context = context_or_default(interp, &Value::Null);
    let function = "SoapServer::handle";
    match open_with_context(interp, function, &sdl.source, b"rb", false, &context)? {
        Some(stream) => interp.echo(&read_whole(interp, stream)?),
        None => Err(die(interp, "Server", b"Couldn't find WSDL", server.version)),
    }
}

fn parse_request(interp: &Interp, server: &Server, data: &[u8]) -> Result<blitz_libxml::Node> {
    let Some(document) = xml::parse(data, None) else {
        return Err(die(interp, "Client", b"Bad Request", server.version));
    };
    let top = document.children();
    let subset = |node: &blitz_libxml::Node| {
        matches!(node.kind(), blitz_libxml::NodeType::Dtd | blitz_libxml::NodeType::DocumentType)
    };
    if top.iter().any(subset) {
        let envelope = top.iter().find(|n| n.kind() == blitz_libxml::NodeType::Element && n.name() == b"Envelope");
        let version = match envelope.and_then(|n| n.ns()) {
            Some(ns) if ns.href == super::ns::SOAP_1_1_ENVELOPE => SOAP_1_1,
            Some(ns) if ns.href == super::ns::SOAP_1_2_ENVELOPE => SOAP_1_2,
            _ => server.version,
        };
        return Err(die(interp, "Server", b"DTD are not supported by SOAP", version));
    }
    Ok(document)
}

/// The object or the functions that answer one request.
enum Target {
    Functions,
    Object(Object),
}

impl Target {
    /// What to call for `name`, if there is anything.
    fn callable(&self, interp: &Interp, server: &Server, name: &[u8]) -> Option<Value> {
        match self {
            Target::Object(object) => {
                let class = interp.class_of(object);
                let found = class.methods.contains_key(&name.to_ascii_lowercase())
                    || class.methods.contains_key(b"__call".as_slice());
                let pair = [Value::Object(object.clone()), Value::str(name.to_vec())];
                found.then(|| Value::array(Array::from_values(pair)))
            }
            Target::Functions => {
                let found = match &*server.handler.borrow() {
                    Handler::Functions(table) => table.contains_key(&name.to_ascii_lowercase()),
                    _ => interp.find_function(name).is_some(),
                };
                found.then(|| Value::str(name.to_vec()))
            }
        }
    }
}

fn target(interp: &Interp, server: &Server) -> Result<Target> {
    let (name, args) = match &*server.handler.borrow() {
        Handler::Object(object) => return Ok(Target::Object(object.clone())),
        Handler::Class { name, args } => (name.clone(), args.clone()),
        _ => return Ok(Target::Functions),
    };
    let class = interp.require_class(&name)?;
    let kept = server.persistence.get() == PERSISTENCE_SESSION;
    if kept && let Some(object) = session_object(interp)? {
        if object.class_id() == class.id {
            return Ok(Target::Object(object));
        }
        if interp.class_of(&object).name.as_slice() == b"__PHP_Incomplete_Class" {
            let message = b"SoapServer class was deserialized from the session prior to loading the class passed to \
                SoapServer::setClass(). Start the session after loading all classes to resolve this issue.";
            return Err(die(interp, "Server", message, server.version));
        }
    }
    let object = interp.instantiate(&class)?;
    if class.methods.contains_key(b"__construct".as_slice()) {
        interp.call_named_method(&object, "__construct", args)?;
    }
    if kept {
        keep_in_session(interp, &object);
    }
    Ok(Target::Object(object))
}

/// The `$_SESSION` entry of an object that lives as long as its session.
const SESSION_KEY: &str = "_bogus_session_name";

/// The object kept in the session, which is started for it.
fn session_object(interp: &Interp) -> Result<Option<Object>> {
    // PHP_SESSION_NONE
    if matches!(interp.call_value(&Value::from("session_status"), Vec::new())?, Value::Int(1)) {
        interp.call_value(&Value::from("session_start"), Vec::new())?;
    }
    Ok(match interp.global_value(b"_SESSION") {
        Some(Value::Array(session)) => match session.get(&Key::from(SESSION_KEY)) {
            Some(Value::Object(object)) => Some(object),
            _ => None,
        },
        _ => None,
    })
}

fn keep_in_session(interp: &Interp, object: &Object) {
    let cell = interp.globals.borrow().get(b"_SESSION".as_slice()).cloned();
    if let Some(cell) = cell
        && let Value::Array(session) = &mut *cell.borrow_mut()
    {
        Rc::make_mut(session).set(Key::from(SESSION_KEY), Value::Object(object.clone()));
    }
}

/// Carries out the request. The response headers are in the server meanwhile.
fn carry_out(interp: &Interp, server: &Server, call: &mut incoming::Call) -> Result<()> {
    let mut coder = coder(interp, server);
    coder.version = call.version;
    let function = call.function;
    macro_rules! answer_with {
        ($fault:expr) => {{
            // What is not a fault goes on with the output still in place.
            let fault = $fault;
            take_output(interp)?;
            let headers = server.headers.borrow_mut().take().unwrap_or_default();
            return send_fault(interp, &mut coder, (function, &headers), fault);
        }};
    }
    let target = match target(interp, server) {
        Ok(target) => target,
        Err(unwind) => answer_with!(thrown_fault(interp, server, unwind)?),
    };
    let count = server.headers.borrow().as_ref().map_or(0, Vec::len);
    for position in 0..count {
        let (name, params, must_understand) = match server.headers.borrow().as_ref().and_then(|h| h.get(position)) {
            Some(header) => (header.name.clone().unwrap_or_default(), header.params.clone(), header.must_understand),
            None => break,
        };
        let Some(callable) = target.callable(interp, server, &name) else {
            if must_understand {
                return Err(die(interp, "MustUnderstand", b"Header not understood", call.version));
            }
            continue;
        };
        let answer = match interp.call_value(&callable, params) {
            Ok(answer) => answer,
            Err(unwind) => answer_with!(thrown_fault(interp, server, unwind)?),
        };
        if let Value::Object(object) = &answer
            && interp.instance_of_name(object.class_id(), b"SoapFault")
        {
            // The fault is that of this header, which goes first.
            take_output(interp)?;
            let mut headers = server.headers.borrow_mut().take().unwrap_or_default();
            headers.drain(..position);
            return send_fault(interp, &mut coder, (function, &headers), object.clone());
        }
        if let Some(header) = server.headers.borrow_mut().as_mut().and_then(|h| h.get_mut(position)) {
            header.answer = answer;
        }
    }
    let Some(callable) = target.callable(interp, server, &call.name) else {
        let message = format!("Function '{}' doesn't exist", String::from_utf8_lossy(&call.name));
        return Err(fatal_fault(interp, server, "Server", message.as_bytes()));
    };
    let result = match interp.call_value(&callable, std::mem::take(&mut call.params)) {
        Ok(result) => result,
        Err(unwind) => answer_with!(thrown_fault(interp, server, unwind)?),
    };
    drop(target);
    if let Value::Object(object) = &result
        && interp.instance_of_name(object.class_id(), b"SoapFault")
    {
        answer_with!(object.clone());
    }
    let name = match function.zip(server.sdl.as_ref()).and_then(|(at, sdl)| sdl.functions[at].response_name.clone()) {
        Some(name) => name,
        None => [call.name.as_slice(), b"Response"].concat(),
    };
    let headers = server.headers.borrow_mut().take().unwrap_or_default();
    let response = Response { function, name: &name, uri: Some(&server.uri), result: &result };
    let document = match outgoing::write(&mut coder, response, &headers) {
        Ok(document) => document,
        Err(Fail::Soap(message)) => return Err(fatal_fault(interp, server, "Server", &message)),
        Err(Fail::Unwind(unwind)) => answer_with!(thrown_fault(interp, server, unwind)?),
    };
    take_output(interp)?;
    match document {
        Some(document) => {
            send_document(interp, call.version, &document)?;
            if server.trace {
                server.last_response.replace(Some(document));
            }
        }
        None => {
            send_header(interp, "HTTP/1.1 202 Accepted")?;
            send_header(interp, "Content-Length: 0")?;
        }
    }
    Ok(())
}

fn handle_request(interp: &Interp, server: &Server, given: Option<Vec<u8>>) -> Result<()> {
    let request = interp.web.request.borrow().clone();
    if request.method == b"GET" && request.query_string.eq_ignore_ascii_case(b"wsdl") {
        return send_wsdl(interp, server);
    }
    start_output(interp)?;
    let mut action = None;
    let data = match given {
        Some(data) => data,
        None => {
            if let Some(Value::Array(entries)) = interp.global_value(b"_SERVER")
                && let Some(Value::String(value)) = entries.get(&Key::from("HTTP_SOAPACTION"))
            {
                action = Some(value.to_vec()).filter(|value| !value.is_empty());
            }
            match request_body(interp)? {
                Some(data) => data,
                None => return Ok(()),
            }
        }
    };
    let document = parse_request(interp, server, &data)?;
    let mut reader = coder(interp, server);
    let mut call = match incoming::read(&mut reader, &document, server.actor.as_deref(), action.as_deref()) {
        Ok(call) => call,
        Err(Stop::Fault(code, message)) => {
            take_output(interp)?;
            return Err(die(interp, code, message.as_bytes(), reader.version));
        }
        Err(Stop::Fail(Fail::Soap(message))) => return Err(fatal_fault(interp, server, "Server", &message)),
        Err(Stop::Fail(Fail::Unwind(unwind))) => {
            let fault = thrown_fault(interp, server, unwind)?;
            take_output(interp)?;
            return send_fault(interp, &mut reader, (None, &[]), fault);
        }
    };
    server.headers.replace(Some(std::mem::take(&mut call.headers)));
    let result = carry_out(interp, server, &mut call);
    server.headers.replace(None);
    result
}

/// While a server is at work, PHP logs what goes wrong but shows none of it,
/// so that the response stays a SOAP message.
fn at_work<T>(interp: &Interp, version: i64, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let state = interp.state::<SoapState>();
    let old_version = state.version.replace(version);
    let shown = interp.ini.get("display_errors").unwrap_or_default();
    interp.ini.set("display_errors", b"0".to_vec());
    let result = work();
    interp.ini.set("display_errors", shown.to_vec());
    state.version.set(old_version);
    result
}

pub fn handle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    let given = match args.get(0) {
        Value::String(data) => Some(data.to_vec()),
        _ => None,
    };
    at_work(interp, server.version, || handle_request(interp, &server, given))?;
    Ok(Value::Null)
}

pub fn fault(interp: &Interp, args: &mut Args) -> Result<Value> {
    let server = server_of(interp, args)?;
    let text = |index| match args.get(index) {
        Value::String(text) => Some(text.to_vec()),
        _ => None,
    };
    let (code, message) = (args.str(0).to_vec(), args.str(1).to_vec());
    let actor = text(2).filter(|_| args.len() > 2);
    let name = text(4).filter(|name| !name.is_empty());
    let lang = text(5).unwrap_or_default();
    let parts = FaultParts {
        code: Some(&code),
        message: &message,
        actor: actor.as_deref(),
        detail: Some(args.get(3)).filter(|detail| !detail.is_null()),
        name: name.as_deref(),
        lang: &lang,
        ..FaultParts::default()
    };
    at_work(interp, server.version, || {
        let fault = new_fault(interp, parts)?;
        send_fault(interp, &mut coder(interp, &server), (None, &[]), fault)
    })?;
    Err(Unwind::Exit)
}
