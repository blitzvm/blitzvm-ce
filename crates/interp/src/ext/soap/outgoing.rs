//! Writing what a server answers: a result or a fault.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::encoding::Coder;
use super::fail::Result;
use super::incoming::MessageHeader;
use super::ns;
use super::packet::{child_in, envelope, mark_encoded, parameter, set_header_attributes};
use super::sdl::{Fault, Function, Param, Style, Use};
use super::types::IS_STRING;
use super::xml;
use blitz_libxml::{Node, Ns};
use blitz_runtime::{Array, Key, Object, Value};

const SOAP_1_1: i64 = 1;
const SOAP_1_2: i64 = 2;

fn property(object: &Object, name: &str) -> Value {
    object.props.borrow().get(&Key::from(name)).unwrap_or_default()
}

fn string(object: &Object, name: &str) -> Option<Vec<u8>> {
    match property(object, name) {
        Value::String(text) => Some(text.to_vec()),
        _ => None,
    }
}

fn object_of(coder: &Coder<'_>, value: &Value, class: &[u8]) -> Option<Object> {
    match value {
        Value::Object(object) if coder.interp.instance_of_name(object.class_id(), class) => Some(object.clone()),
        _ => None,
    }
}

fn put_ns(coder: &mut Coder<'_>, node: &Node, href: Option<&[u8]>) {
    match href.filter(|href| !href.is_empty()) {
        Some(href) => {
            let ns = coder.add_ns(node, href);
            node.use_ns(ns.prefix.as_deref(), &ns.href);
        }
        None => node.clear_ns(),
    }
}

/// Gives a parameter the name and namespace of its element.
fn name_by_element(coder: &mut Coder<'_>, node: &Node, param: &Param) -> bool {
    let Some(element) = param.element else { return false };
    let element = coder.sdl.types[element].clone();
    node.set_name(&element.name);
    put_ns(coder, node, element.namens.as_deref());
    true
}

/// What wraps the values of an answer.
struct Answer<'a> {
    function: Option<&'a Function>,
    name: &'a [u8],
    uri: Option<&'a [u8]>,
    /// The body of the response, not a header of it.
    main: bool,
}

/// Writes the values a function returned into `body`. Gives the use and the
/// method element.
fn values(
    coder: &mut Coder<'_>,
    body: &Node,
    answer: Answer<'_>,
    result: Option<&Value>,
) -> Result<(Use, Option<Node>)> {
    let version = coder.version;
    let bound = answer.function.and_then(|function| function.soap.as_ref());
    let (style, usage) = match bound {
        Some(soap) => (soap.style, soap.output.usage),
        None if answer.main => (Style::Rpc, Use::Encoded),
        None => (Style::Document, Use::Literal),
    };
    let mut method = None;
    if style == Style::Rpc {
        let uri = match bound {
            Some(soap) => soap.output.ns.as_deref(),
            None => answer.uri,
        };
        let name = match answer.function.filter(|_| bound.is_some()) {
            Some(function) => function
                .response_name
                .as_deref()
                .or_else(|| function.response.is_some().then_some(function.name.as_slice())),
            None => Some(answer.name),
        };
        // Without a namespace of its own it takes that of what holds it.
        let ns = uri.map(|uri| coder.add_ns(body, uri)).or_else(|| body.ns());
        if let Some(name) = name {
            let element = xml::append_element(body, name);
            if let Some(ns) = ns {
                element.use_ns(ns.prefix.as_deref(), &ns.href);
            }
            method = Some(element);
        }
    }
    let declared = answer.function.map(|function| function.response.as_deref().unwrap_or_default());
    let count = declared.map_or(1, <[Param]>::len);
    let parent = match (&method, style) {
        (Some(method), Style::Rpc) => method.clone(),
        _ => body.clone(),
    };
    if count == 1 {
        let param = declared.and_then(<[Param]>::first);
        if style == Style::Rpc && answer.main && version == SOAP_1_2 {
            let rpc = Ns { prefix: Some(b"rpc".to_vec()), href: ns::RPC_SOAP12.to_vec() };
            body.declare_ns(&rpc);
            let marker = child_in(&parent, &rpc, b"result");
            let node = parameter(coder, param, result, 0, Some(b"return"), usage, &parent)?;
            xml::append_text(&marker, &node.name());
        } else {
            let node = parameter(coder, param, result, 0, Some(b"return"), usage, &parent)?;
            if style == Style::Document {
                if bound.is_some() {
                    if let Some(param) = param {
                        name_by_element(coder, &node, param);
                    }
                } else if node.name() == b"return" {
                    put_ns(coder, &node, answer.uri);
                    node.set_name(answer.name);
                }
            }
        }
    } else if count > 1
        && let Some(Value::Array(result)) = result
    {
        let declared = declared.unwrap_or_default();
        for (position, (key, value)) in result.pairs().into_iter().enumerate() {
            let (called, param) = match &key {
                Key::Str(name) => (Some(name.to_vec()), declared.iter().find(|p| p.name == name.as_slice())),
                Key::Int(index) => (None, usize::try_from(*index).ok().and_then(|index| declared.get(index))),
            };
            let node = parameter(coder, param, Some(&value), position, called.as_deref(), usage, &parent)?;
            if style == Style::Document
                && bound.is_some()
                && let Some(param) = param
            {
                name_by_element(coder, &node, param);
            }
        }
    }
    if usage == Use::Encoded
        && version == SOAP_1_2
        && let Some(method) = &method
        && let Some(envelope_ns) = body.ns()
    {
        xml::set_attribute_ns(method, &envelope_ns, "encodingStyle", ns::SOAP_1_2_ENCODING);
    }
    Ok((usage, method))
}

/// The `env:Header` entry of a value, described by the header declared for it.
struct HeaderValue {
    value: Option<Value>,
    name: Option<Vec<u8>>,
    ns: Option<Vec<u8>>,
    /// `ns:name`, to look its declaration up by.
    key: Vec<u8>,
    object: Option<Object>,
}

fn header_value(coder: &Coder<'_>, header: &MessageHeader, value: &Value) -> HeaderValue {
    let mut result = HeaderValue {
        value: Some(value.clone()),
        name: header.name.clone(),
        ns: header.declared.as_ref().and_then(|declared| declared.ns.clone()),
        key: Vec::new(),
        object: object_of(coder, value, b"SoapHeader"),
    };
    if let Some(object) = result.object.clone() {
        if let Some(namespace) = string(&object, "namespace") {
            result.key.extend_from_slice(&namespace);
            result.key.push(b':');
            result.ns = Some(namespace);
        }
        if let Some(name) = string(&object, "name") {
            result.key.extend_from_slice(&name);
            result.name = Some(name);
        }
        result.value = Some(property(&object, "data")).filter(|data| !data.is_null());
    }
    result
}

/// The declared fault that a `SoapFault` is, and how it is written.
fn declared_fault<'a>(function: Option<&'a Function>, name: Option<&[u8]>) -> Option<&'a Fault> {
    let faults = &function?.faults;
    match name {
        Some(name) => faults.get(name),
        None if faults.len() == 1 => faults.values().next(),
        None => None,
    }
}

/// Writes a `SoapFault` and its header. Gives the use of the fault.
#[allow(clippy::too_many_arguments)]
fn fault(
    coder: &mut Coder<'_>,
    root: &Node,
    envelope_ns: &Ns,
    function: Option<&Function>,
    uri: Option<&[u8]>,
    fault: &Object,
    headers: &[MessageHeader],
) -> Result<Use> {
    let version = coder.version;
    let header_fault = property(fault, "headerfault");
    if let Some(header) = headers.first()
        && !header_fault.is_null()
    {
        let head = child_in(root, envelope_ns, b"Header");
        let entry = header_value(coder, header, &header_fault);
        let sdl = coder.sdl.clone();
        match header.function {
            Some(index) => {
                let answer = Answer {
                    function: Some(&sdl.functions[index]),
                    name: header.name.as_deref().unwrap_or_default(),
                    uri,
                    main: false,
                };
                values(coder, &head, answer, entry.value.as_ref())?;
            }
            None => {
                let declared = header.declared.as_ref().and_then(|declared| declared.faults.get(&entry.key));
                let encoder = declared.and_then(|d| d.encoder).map(|index| sdl.encoders[index].clone());
                let usage = declared.map_or(Use::Literal, |declared| declared.usage);
                let node = coder.to_xml(encoder, &entry.value.unwrap_or_default(), usage, &head)?;
                if let Some(name) = &entry.name {
                    node.set_name(name);
                }
                if let Some(href) = &entry.ns {
                    put_ns(coder, &node, Some(href));
                }
            }
        }
    }
    let body = child_in(root, envelope_ns, b"Body");
    let element = child_in(&body, envelope_ns, b"Fault");
    let mut code_ns = string(fault, "faultcodens");
    let mut usage = Use::Literal;
    let declared = declared_fault(function, string(fault, "_name").as_deref());
    if let Some(binding) = declared.and_then(|declared| declared.binding.as_ref())
        && function.is_some_and(|function| function.soap.is_some())
    {
        usage = binding.usage;
        code_ns = code_ns.or_else(|| binding.ns.clone());
    }
    let only = declared.and_then(|declared| match declared.details.as_slice() {
        [only] => Some(only),
        _ => None,
    });
    if code_ns.is_none()
        && let Some(element) = only.and_then(|param| param.element)
    {
        code_ns = coder.sdl.types[element].namens.clone();
    }
    let code = string(fault, "faultcode");
    let message = string(fault, "faultstring");
    let string_encoder = coder.default_encoder(IS_STRING)?;
    let write_code = |coder: &mut Coder<'_>, node: &Node, code: &[u8]| {
        let text = match &code_ns {
            Some(href) => {
                let ns = coder.add_ns(node, href);
                [ns.prefix.unwrap_or_default().as_slice(), b":", code].concat()
            }
            None => code.to_vec(),
        };
        xml::append_text(node, &text);
    };
    let write_text = |coder: &mut Coder<'_>, parent: &Node, name: &[u8], text: &[u8]| -> Result<Node> {
        let value = Value::str(text.to_vec());
        let node = coder.to_xml(Some(string_encoder.clone()), &value, Use::Literal, parent)?;
        node.set_name(name);
        Ok(node)
    };
    let detail_name: &[u8] = if version == SOAP_1_1 {
        if let Some(code) = &code {
            let node = xml::append_element(&element, b"faultcode");
            write_code(coder, &node, code);
        }
        if let Some(message) = &message {
            write_text(coder, &element, b"faultstring", message)?;
        }
        if let Some(actor) = string(fault, "faultactor") {
            write_text(coder, &element, b"faultactor", &actor)?;
        }
        b"detail"
    } else {
        if let Some(code) = &code {
            let node = child_in(&child_in(&element, envelope_ns, b"Code"), envelope_ns, b"Value");
            write_code(coder, &node, code);
        }
        if let Some(message) = &message {
            let reason = child_in(&element, envelope_ns, b"Reason");
            let node = write_text(coder, &reason, b"Text", message)?;
            node.use_ns(envelope_ns.prefix.as_deref(), &envelope_ns.href);
            // `xml:lang` is required here.
            let lang = string(fault, "lang").unwrap_or_default();
            let xml_ns = Ns { prefix: Some(b"xml".to_vec()), href: ns::XML.to_vec() };
            xml::set_attribute_ns(&node, &xml_ns, "lang", &lang);
        }
        b"env:Detail"
    };
    let detail = property(fault, "detail");
    let Some(param) = only else {
        if !detail.is_null() {
            parameter(coder, None, Some(&detail), 0, Some(detail_name), usage, &element)?;
        }
        return Ok(usage);
    };
    let node = xml::append_element(&element, detail_name);
    let mut detail = Some(detail).filter(|detail| !detail.is_null());
    // An object whose only property is the element stands for it.
    if let Some(Value::Object(object)) = &detail
        && let Some(id) = param.element
    {
        let props: Array = object.props.borrow().clone();
        if props.len() == 1
            && let Some(inner) = props.get(&Key::from_bytes(&coder.sdl.types[id].name))
        {
            detail = Some(inner);
        }
    }
    let written = parameter(coder, Some(param), detail.as_ref(), 1, None, usage, &node)?;
    if let Some(soap) = function.and_then(|function| function.soap.as_ref()) {
        if soap.style == Style::Rpc && param.element.is_none() {
            if let Some(href) = declared.and_then(|d| d.binding.as_ref()).and_then(|binding| binding.ns.clone()) {
                put_ns(coder, &written, Some(&href));
            }
        } else {
            name_by_element(coder, &written, param);
        }
    }
    if usage == Use::Encoded && version == SOAP_1_2 {
        xml::set_attribute_ns(&written, envelope_ns, "encodingStyle", ns::SOAP_1_2_ENCODING);
    }
    Ok(usage)
}

/// The `env:Header` of a successful response.
fn answered_headers(
    coder: &mut Coder<'_>,
    root: &Node,
    envelope_ns: &Ns,
    function: Option<&Function>,
    uri: Option<&[u8]>,
    headers: &[MessageHeader],
) -> Result<(Use, Option<Node>)> {
    let version = coder.version;
    let head = child_in(root, envelope_ns, b"Header");
    let mut usage = Use::Literal;
    let sdl = coder.sdl.clone();
    for header in headers.iter().filter(|header| !header.answer.is_null()) {
        let entry = header_value(coder, header, &header.answer);
        match header.function {
            Some(index) => {
                let answer = Answer {
                    function: Some(&sdl.functions[index]),
                    name: header.name.as_deref().unwrap_or_default(),
                    uri,
                    main: false,
                };
                let (written, method) = values(coder, &head, answer, entry.value.as_ref())?;
                if written == Use::Encoded {
                    usage = Use::Encoded;
                }
                if let (Some(object), Some(method)) = (&entry.object, method) {
                    set_header_attributes(&method, object, envelope_ns, version);
                }
            }
            None => {
                let declared = entry
                    .object
                    .as_ref()
                    .and(function.and_then(|function| function.soap.as_ref()))
                    .and_then(|soap| soap.output.headers.get(&entry.key));
                let encoder = declared.and_then(|d| d.encoder).map(|index| sdl.encoders[index].clone());
                let written = declared.map_or(Use::Literal, |declared| declared.usage);
                let node = coder.to_xml(encoder, &entry.value.unwrap_or_default(), written, &head)?;
                if let Some(name) = &entry.name {
                    node.set_name(name);
                }
                if let Some(href) = &entry.ns {
                    put_ns(coder, &node, Some(href));
                }
                if let Some(object) = &entry.object {
                    set_header_attributes(&node, object, envelope_ns, version);
                }
            }
        }
    }
    if head.first_child().is_none() {
        head.unlink();
        return Ok((usage, None));
    }
    Ok((usage, Some(head)))
}

/// What a server answers with.
pub struct Response<'a> {
    pub function: Option<usize>,
    /// The name of the response element, without a description.
    pub name: &'a [u8],
    pub uri: Option<&'a [u8]>,
    pub result: &'a Value,
}

/// The response document; none for a one way operation.
pub fn write(coder: &mut Coder<'_>, response: Response<'_>, headers: &[MessageHeader]) -> Result<Option<Vec<u8>>> {
    let version = coder.version;
    let (document, root, envelope_ns) = envelope(version)?;
    let sdl = coder.sdl.clone();
    let function = response.function.map(|index| &sdl.functions[index]);
    let mut empty = false;
    let usage = match object_of(coder, response.result, b"SoapFault") {
        Some(object) => fault(coder, &root, &envelope_ns, function, response.uri, &object, headers)?,
        None => {
            let (mut usage, head) = match headers.is_empty() {
                true => (Use::Literal, None),
                false => answered_headers(coder, &root, &envelope_ns, function, response.uri, headers)?,
            };
            let body = child_in(&root, &envelope_ns, b"Body");
            let answer = Answer { function, name: response.name, uri: response.uri, main: true };
            let (written, _) = values(coder, &body, answer, Some(response.result))?;
            if written == Use::Encoded {
                usage = Use::Encoded;
            }
            empty = body.first_child().is_none() && head.is_none();
            usage
        }
    };
    if usage == Use::Encoded {
        mark_encoded(&root, &envelope_ns, None, version);
    }
    if empty && function.is_some_and(|function| function.response_name.is_none()) {
        return Ok(None);
    }
    Ok(Some(blitz_libxml::dump_xml(&document, Some(b"UTF-8"), 0).unwrap_or_default()))
}
