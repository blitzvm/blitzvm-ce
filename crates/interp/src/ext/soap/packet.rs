//! The envelopes a client writes and reads.
//!
//! A close port of php-src ext/soap/php_packet_soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::client;
use super::encoding::Coder;
use super::fail::{fail, Result};
use super::ns;
use super::objects::FaultParts;
use super::sdl::{Function, Param, Style, Use};
use super::xml;
use blitz_libxml::{Node, NodeType, Ns};
use blitz_runtime::{Array, Key, Object, Value};

const SOAP_1_1: i64 = 1;
const SOAP_1_2: i64 = 2;
const DOCUMENT: i64 = 2;

/// What is being called: an operation of the WSDL, or a method by name.
pub struct Call {
    pub function: Option<usize>,
    pub name: Vec<u8>,
    /// The namespace of the method element.
    pub uri: Option<Vec<u8>>,
}

/// How a client without a binding writes: its `style` and `use` options.
pub struct ClientStyle {
    pub style: i64,
    pub literal: bool,
}

/// A new document with an envelope of this version.
pub(super) fn envelope(version: i64) -> Result<(Node, Node, Ns)> {
    let (href, prefix): (&[u8], &[u8]) = match version {
        SOAP_1_1 => (ns::SOAP_1_1_ENVELOPE, b"SOAP-ENV"),
        SOAP_1_2 => (ns::SOAP_1_2_ENVELOPE, b"env"),
        _ => return Err(fail("Unknown SOAP version")),
    };
    let document = Node::new_document(b"1.0");
    document.set_encoding(Some(b"UTF-8"));
    let envelope = document.new_element(b"Envelope");
    document.insert(&envelope, None);
    let ns = Ns { prefix: Some(prefix.to_vec()), href: href.to_vec() };
    envelope.declare_ns(&ns);
    envelope.use_ns(ns.prefix.as_deref(), &ns.href);
    Ok((document, envelope, ns))
}

pub(super) fn child_in(parent: &Node, ns: &Ns, name: &[u8]) -> Node {
    let child = xml::append_element(parent, name);
    child.use_ns(ns.prefix.as_deref(), &ns.href);
    child
}

/// The declarations and the encoding style of an encoded message.
pub(super) fn mark_encoded(envelope: &Node, envelope_ns: &Ns, method: Option<&Node>, version: i64) {
    let declare = |prefix: &str, href: &[u8]| {
        envelope.declare_ns(&Ns { prefix: Some(prefix.as_bytes().to_vec()), href: href.to_vec() });
    };
    declare("xsd", ns::XSD);
    if version == SOAP_1_1 {
        declare("SOAP-ENC", ns::SOAP_1_1_ENCODING);
        xml::set_attribute_ns(envelope, envelope_ns, "encodingStyle", ns::SOAP_1_1_ENCODING);
    } else {
        declare("enc", ns::SOAP_1_2_ENCODING);
        if let Some(method) = method {
            xml::set_attribute_ns(method, envelope_ns, "encodingStyle", ns::SOAP_1_2_ENCODING);
        }
    }
}

/// The attributes a `SoapHeader` object asks for on its element.
pub(super) fn set_header_attributes(node: &Node, header: &Object, envelope_ns: &Ns, version: i64) {
    let property = |name: &str| header.props.borrow().get(&Key::from(name)).unwrap_or_default();
    if matches!(property("mustUnderstand"), Value::Bool(true)) {
        let value: &[u8] = if version == SOAP_1_1 { b"1" } else { b"true" };
        xml::set_attribute_ns(node, envelope_ns, "mustUnderstand", value);
    }
    let actor = match property("actor") {
        Value::String(actor) => Some(actor.to_vec()),
        Value::Int(actor) => match (version, actor) {
            (SOAP_1_1, 1) => Some(b"http://schemas.xmlsoap.org/soap/actor/next".to_vec()),
            (SOAP_1_2, 1) => Some(b"http://www.w3.org/2003/05/soap-envelope/role/next".to_vec()),
            (SOAP_1_2, 2) => Some(b"http://www.w3.org/2003/05/soap-envelope/role/none".to_vec()),
            (SOAP_1_2, 3) => Some(b"http://www.w3.org/2003/05/soap-envelope/role/ultimateReceiver".to_vec()),
            _ => None,
        },
        _ => None,
    };
    if let Some(actor) = actor {
        let name = if version == SOAP_1_1 { "actor" } else { "role" };
        xml::set_attribute_ns(node, envelope_ns, name, &actor);
    }
}

/// Writes a parameter under the name the description, a `SoapParam`, the
/// caller or its position gives it.
pub(super) fn parameter(
    coder: &mut Coder<'_>,
    declared: Option<&Param>,
    value: Option<&Value>,
    position: usize,
    called: Option<&[u8]>,
    usage: Use,
    parent: &Node,
) -> Result<Node> {
    let mut value = value.cloned();
    let mut given = called.map(<[u8]>::to_vec);
    if let Some(Value::Object(param)) = &value
        && coder.interp.class_of(param).name.as_slice() == b"SoapParam"
    {
        let property = |name: &str| param.props.borrow().get(&Key::from(name));
        if let (Some(Value::String(name)), Some(data)) = (property("param_name"), property("param_data")) {
            given = Some(name.to_vec());
            value = Some(data);
        }
    }
    let name = match (declared, given) {
        (Some(declared), _) => declared.name.clone(),
        (None, Some(given)) => given,
        (None, None) => format!("param{position}").into_bytes(),
    };
    // A parameter that was not passed takes what its element says.
    if value.is_none()
        && let Some(element) = declared.and_then(|d| d.element)
    {
        let element = &coder.sdl.types[element];
        let default = element.default.as_ref().filter(|_| !element.nillable);
        value = element.fixed.as_ref().or(default).map(|text| Value::str(text.clone()));
    }
    let encoder = declared.and_then(|d| d.encoder).map(|index| coder.sdl.encoders[index].clone());
    let node = coder.to_xml(encoder, &value.unwrap_or_default(), usage, parent)?;
    if node.name() == b"BOGUS" {
        node.set_name(&name);
    }
    Ok(node)
}

/// The request document of a call.
pub fn request(
    coder: &mut Coder<'_>,
    call: &Call,
    options: ClientStyle,
    args: &[Value],
    headers: Option<&[Value]>,
) -> Result<Vec<u8>> {
    let version = coder.version;
    let (document, envelope, envelope_ns) = envelope(version)?;
    let head = headers.is_some().then(|| child_in(&envelope, &envelope_ns, b"Header"));
    let body = child_in(&envelope, &envelope_ns, b"Body");
    let sdl = coder.sdl.clone();
    let function: Option<&Function> = call.function.map(|index| &sdl.functions[index]);
    let bound = function.and_then(|function| function.soap.as_ref());
    let (style, mut usage) = match bound {
        Some(soap) => (soap.style, soap.input.usage),
        None => {
            let style = if options.style == DOCUMENT { Style::Document } else { Style::Rpc };
            (style, if options.literal { Use::Literal } else { Use::Encoded })
        }
    };
    let mut method = None;
    if style == Style::Rpc {
        // Without a namespace of its own it takes that of the body.
        let ns = call.uri.as_ref().map(|uri| coder.add_ns(&body, uri)).or_else(|| body.ns());
        let element = xml::append_element(&body, &call.name);
        if let Some(ns) = ns {
            element.use_ns(ns.prefix.as_deref(), &ns.href);
        }
        method = Some(element);
    } else if bound.is_none() {
        method = Some(body.clone());
    }
    let declared = function.and_then(|function| function.request.as_deref()).unwrap_or_default();
    for position in 0..args.len().max(declared.len()) {
        let param = declared.get(position);
        let parent = match (style, &method) {
            (Style::Rpc, Some(method)) => method,
            _ => &body,
        };
        let node = parameter(coder, param, args.get(position), position, None, usage, parent)?;
        // In a document the element of the description names the parameter.
        if style == Style::Document
            && bound.is_some()
            && let Some(element) = param.and_then(|param| param.element)
        {
            let element = &sdl.types[element];
            node.set_name(&element.name);
            match &element.namens {
                Some(namens) if !namens.is_empty() => {
                    let ns = coder.add_ns(&node, namens);
                    node.use_ns(ns.prefix.as_deref(), &ns.href);
                }
                _ => node.clear_ns(),
            }
        }
    }
    if let Some(head) = &head {
        for header in headers.unwrap_or_default() {
            let Value::Object(header) = header else { continue };
            if !coder.interp.instance_of_name(header.class_id(), b"SoapHeader") {
                continue;
            }
            let property = |name: &str| header.props.borrow().get(&Key::from(name));
            let (Some(Value::String(name)), Some(Value::String(href))) = (property("name"), property("namespace"))
            else {
                continue;
            };
            let mut header_use = Use::Literal;
            let mut encoder = None;
            let key = [href.as_slice(), b":", &name].concat();
            if let Some(declared) = bound.and_then(|soap| soap.input.headers.get(&key)) {
                header_use = declared.usage;
                encoder = declared.encoder.map(|index| sdl.encoders[index].clone());
                if header_use == Use::Encoded {
                    usage = Use::Encoded;
                }
            }
            let node = match property("data").filter(|data| !data.is_null()) {
                Some(data) => {
                    let node = coder.to_xml(encoder, &data, header_use, head)?;
                    node.set_name(&name);
                    node
                }
                None => xml::append_element(head, &name),
            };
            let ns = coder.add_ns(&node, &href);
            node.use_ns(ns.prefix.as_deref(), &ns.href);
            set_header_attributes(&node, header, &envelope_ns, version);
        }
    }
    if usage == Use::Encoded {
        mark_encoded(&envelope, &envelope_ns, method.as_ref(), version);
    }
    Ok(blitz_libxml::dump_xml(&document, Some(b"UTF-8"), 0).unwrap_or_default())
}

/// The first element child of this name.
fn element_named(node: &Node, name: &[u8]) -> Option<Node> {
    xml::elements(node).into_iter().find(|child| child.name() == name)
}

/// Why an element of the envelope cannot carry its attributes.
pub(super) fn check_attributes(node: &Node, part: &str, version: i64, unqualified_allowed: bool) -> Option<String> {
    for attribute in node.attributes() {
        match attribute.ns() {
            None if !unqualified_allowed => {
                return Some(format!("A SOAP {part} element cannot have non Namespace qualified attributes"));
            }
            Some(ns) if ns.href == ns::SOAP_1_2_ENVELOPE && attribute.name() == b"encodingStyle" => {
                if version == SOAP_1_2 {
                    let article = if part == "Envelope" { "on the Envelope" } else if part == "Body" { "on the Body" } else { "on the Header" };
                    return Some(format!("encodingStyle cannot be specified {article}"));
                }
                if attribute.content() != ns::SOAP_1_1_ENCODING {
                    return Some("Unknown data encoding style".to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// Records the fault a response carries.
fn response_fault(coder: &mut Coder<'_>, client: &Object, fault: &Node, version: i64) -> Result<()> {
    let text = |coder: &mut Coder<'_>, node: &Node| -> Result<Vec<u8>> {
        let encoder = coder.default_encoder(super::types::IS_STRING)?;
        let value = coder.to_value(Some(encoder), node)?;
        Ok(coder.interp.to_string(&value)?.to_vec())
    };
    let filled = |node: &Node, name: &str| element_named(node, name.as_bytes()).filter(|n| n.first_child().is_some());
    let code;
    let (mut message, mut actor, mut detail) = (None, None, None);
    let mut lang = Vec::new();
    if version == SOAP_1_1 {
        code = filled(fault, "faultcode").map(|node| node.content());
        if let Some(node) = filled(fault, "faultstring") {
            message = Some(text(coder, &node)?);
        }
        if let Some(node) = filled(fault, "faultactor") {
            actor = Some(text(coder, &node)?);
        }
        if let Some(node) = element_named(fault, b"detail") {
            detail = Some(coder.to_value(None, &node)?);
        }
    } else {
        code = filled(fault, "Code").and_then(|node| filled(&node, "Value")).map(|node| node.content());
        if let Some(node) = filled(fault, "Reason").and_then(|node| filled(&node, "Text")) {
            message = Some(text(coder, &node)?);
            lang = xml::attribute_in(&node, "lang", ns::XML).unwrap_or_default();
        }
        if let Some(node) = element_named(fault, b"Detail") {
            detail = Some(coder.to_value(None, &node)?);
        }
    }
    let parts = FaultParts {
        code: code.as_deref(),
        message: message.as_deref().unwrap_or_default(),
        actor: actor.as_deref(),
        detail: detail.filter(|detail| !detail.is_null()),
        lang: &lang,
        ..FaultParts::default()
    };
    client::add_fault(coder.interp, client, parts)?;
    Ok(())
}

/// The values of the parameters a description lists for the response.
fn described_values(
    coder: &mut Coder<'_>,
    function: &Function,
    responses: &[Node],
) -> Result<Array> {
    let mut values = Array::new();
    let Some(soap) = &function.soap else { return Ok(values) };
    let Some(parameters) = &function.response else { return Ok(values) };
    let sdl = coder.sdl.clone();
    for param in parameters {
        let element = param.element.map(|id| &sdl.types[id]);
        let (name, namens) = match soap.style {
            Style::Document => match element {
                Some(element) => (element.name.clone(), element.namens.as_deref()),
                None => (param.name.clone(), None),
            },
            Style::Rpc => (function.response_name.clone().unwrap_or_default(), None),
        };
        let found = |href: Option<&[u8]>| {
            responses
                .iter()
                .find(|node| {
                    node.name() == name
                        && href.is_none_or(|href| xml::namespace_of(node).is_some_and(|ns| ns.href == href))
                })
                .cloned()
        };
        let mut current = found(namens).or_else(|| found(None));
        if current.is_none() && soap.style == Style::Rpc {
            current = responses.first().cloned();
        }
        let value = match (current, soap.style) {
            (Some(current), Style::Document) => Some(current),
            (Some(current), Style::Rpc) => {
                let mut value = element_named(&current, &param.name);
                if parameters.len() == 1 {
                    value = value
                        .or_else(|| element_named(&current, b"return"))
                        .or_else(|| element_named(&current, b"result"))
                        .or_else(|| {
                            let mut children = current.children().into_iter();
                            let only = children.next();
                            only.filter(|_| children.next().is_none())
                        });
                }
                value
            }
            (None, _) => None,
        };
        let value = match value {
            Some(node) => {
                let encoder = param.encoder.map(|index| sdl.encoders[index].clone());
                coder.to_value(encoder, &node)?
            }
            None => Value::Null,
        };
        values.set(Key::from_bytes(&param.name), value);
    }
    Ok(values)
}

/// The values of a response that no description speaks for; a name that comes
/// more than once makes a list.
fn plain_values(coder: &mut Coder<'_>, response: &Node) -> Result<Array> {
    let mut values = Array::new();
    let items = xml::elements(response);
    for (position, item) in items.iter().enumerate() {
        if xml::is_element(item, "result", Some(ns::RPC_SOAP12)) {
            continue;
        }
        let value = coder.to_value(None, item)?;
        let name = item.name();
        let key = Key::from_bytes(&name);
        match values.get(&key) {
            Some(Value::Array(list)) => {
                let mut list = (*list).clone();
                list.push(value);
                values.set(key, Value::array(list));
            }
            Some(_) => values.set(key, value),
            None if items[position + 1..].iter().any(|later| later.name() == name) => {
                values.set(key, Value::array(Array::from_values([value])));
            }
            None => values.set(key, value),
        }
    }
    Ok(values)
}

/// Reads a response. `None` when it is a fault, or no response at all; the
/// client then holds the fault.
pub fn response(
    coder: &mut Coder<'_>,
    client: &Object,
    data: &[u8],
    function: Option<usize>,
    outputs: &mut Array,
) -> Result<Option<Value>> {
    // A one way operation has none.
    if data.is_empty() {
        return Ok(Some(Value::Null));
    }
    let interp = coder.interp;
    let refuse = |code: &str, message: &str| -> Result<Option<Value>> {
        client::fault(interp, client, code, message)?;
        Ok(None)
    };
    let Some(document) = xml::parse(data, None) else {
        return refuse("Client", "looks like we got no XML document");
    };
    let top = document.children();
    if top.iter().any(|node| matches!(node.kind(), NodeType::Dtd | NodeType::DocumentType)) {
        return refuse("Client", "DTD are not supported by SOAP");
    }
    let mut found = None;
    for node in top.iter().filter(|node| node.kind() == NodeType::Element) {
        let version = if xml::is_element(node, "Envelope", Some(ns::SOAP_1_1_ENVELOPE)) {
            SOAP_1_1
        } else if xml::is_element(node, "Envelope", Some(ns::SOAP_1_2_ENVELOPE)) {
            SOAP_1_2
        } else {
            return refuse("VersionMismatch", "Wrong Version");
        };
        if found.is_some() {
            return refuse("VersionMismatch", "Wrong Version");
        }
        found = Some((node.clone(), version));
    }
    let Some((envelope, version)) = found else {
        return refuse("Client", "looks like we got XML without \"Envelope\" element");
    };
    let envelope_ns = if version == SOAP_1_1 { ns::SOAP_1_1_ENVELOPE } else { ns::SOAP_1_2_ENVELOPE };
    if let Some(message) = check_attributes(&envelope, "Envelope", version, false) {
        return refuse("Client", &message);
    }
    let mut parts = xml::elements(&envelope).into_iter().peekable();
    let head = parts.next_if(|node| xml::is_element(node, "Header", Some(envelope_ns)));
    let Some(body) = parts.next_if(|node| xml::is_element(node, "Body", Some(envelope_ns))) else {
        return refuse("Client", "Body must be present in a SOAP envelope");
    };
    if let Some(message) = check_attributes(&body, "Body", version, version == SOAP_1_1) {
        return refuse("Client", &message);
    }
    if parts.next().is_some() && version == SOAP_1_2 {
        return refuse("Client", "A SOAP 1.2 envelope can contain only Header and Body");
    }
    if let Some(head) = &head
        && let Some(message) = check_attributes(head, "Header", version, false)
    {
        return refuse("Client", &message);
    }
    if let Some(fault) = xml::child(&body, "Fault", Some(envelope_ns)) {
        response_fault(coder, client, &fault, version)?;
        return Ok(None);
    }
    let sdl = coder.sdl.clone();
    let function = function.map(|index| &sdl.functions[index]).filter(|function| function.soap.is_some());
    let responses = xml::elements(&body);
    let values = match (responses.first(), function) {
        (None, _) => Array::new(),
        (Some(_), Some(function)) => described_values(coder, function, &responses)?,
        (Some(first), None) => plain_values(coder, first)?,
    };
    // A single parameter stands alone. Without a description every element is
    // one, though those of one name share an entry.
    let count = match function {
        Some(_) => values.len(),
        None => responses
            .first()
            .map_or(0, |first| xml::elements(first).iter().filter(|e| !xml::is_element(e, "result", Some(ns::RPC_SOAP12))).count()),
    };
    let result = match count {
        0 => Value::Null,
        1 => values.values().next().unwrap_or_default(),
        _ => Value::array(values),
    };
    if let Some(head) = head {
        let declared = function.and_then(|function| function.soap.as_ref()).map(|soap| &soap.output.headers);
        for node in xml::elements(&head) {
            let key = match node.ns() {
                Some(ns) => [ns.href.as_slice(), b":", &node.name()].concat(),
                None => node.name(),
            };
            let encoder = declared
                .and_then(|headers| headers.get(&key))
                .and_then(|header| header.encoder)
                .map(|index| sdl.encoders[index].clone());
            let value = coder.to_value(encoder, &node)?;
            outputs.set(Key::from_bytes(&node.name()), value);
        }
    }
    Ok(Some(result))
}
