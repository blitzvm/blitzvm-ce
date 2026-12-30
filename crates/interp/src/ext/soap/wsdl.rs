//! Reading a WSDL document, and what it imports, into an `Sdl`.
//!
//! A close port of php-src ext/soap/php_sdl.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::fail::{fail, Fail, Result};
use super::ns;
use super::sdl::*;
use super::xml;
use crate::ext::standard::file as streams;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::Value;
use indexmap::IndexMap;
use std::collections::HashMap;

/// The headers a client keeps when a WSDL sends it to another server.
const KEEP_AUTHORIZATION: i64 = 1;
const KEEP_PROXY_AUTHORIZATION: i64 = 2;
const KEEP_COOKIES: i64 = 4;

/// What has been read so far.
pub(super) struct Reader<'a> {
    pub interp: &'a Interp,
    pub sdl: Sdl,
    /// The documents read, by location.
    pub documents: HashMap<Vec<u8>, Node>,
    /// The top-level attributes and attribute groups of the schemas.
    pub attributes: IndexMap<Vec<u8>, Attribute>,
    pub attribute_groups: IndexMap<Vec<u8>, TypeId>,
    messages: IndexMap<Vec<u8>, Node>,
    port_types: IndexMap<Vec<u8>, Node>,
    bindings: IndexMap<Vec<u8>, Node>,
    services: IndexMap<Vec<u8>, Node>,
    context: Value,
    headers_to_keep: i64,
    /// The function that asked, for its warnings.
    caller: &'a str,
}

fn error(message: impl AsRef<str>) -> Fail {
    fail(format!("Parsing WSDL: {}", message.as_ref()))
}

fn shown(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn unexpected(node: &Node) -> Fail {
    error(format!("Unexpected WSDL element <{}>", shown(&node.name())))
}

/// Whether an element is WSDL's own; an extension that must be understood is
/// an error.
fn is_wsdl_element(node: &Node) -> Result<bool> {
    let Some(ns) = node.ns().filter(|ns| ns.href != ns::WSDL) else { return Ok(true) };
    let required = xml::attribute_in(node, "required", ns::WSDL);
    if required.is_some_and(|value| value == b"1" || value == b"true") {
        return Err(error(format!("Unknown required WSDL extension '{}'", shown(&ns.href))));
    }
    Ok(false)
}

fn named(node: &Node, name: &str) -> bool {
    node.name() == name.as_bytes()
}

/// The child of this local name, in a namespace if one is given.
fn child(node: &Node, name: &str, href: Option<&[u8]>) -> Option<Node> {
    xml::child(node, name, href)
}

fn with_name(node: &Node, element: &str, name: &[u8]) -> Option<Node> {
    xml::elements(node).into_iter().find(|child| {
        named(child, element) && xml::attribute(child, "name").is_some_and(|value| value == name)
    })
}

fn local_part(qname: &[u8]) -> &[u8] {
    xml::split_qname(qname).1
}

/// The `use` and `encodingStyle` of a binding's element.
fn encoding_style(node: &Node) -> Result<EncodingStyle> {
    match xml::attribute(node, "encodingStyle") {
        Some(style) if style == ns::SOAP_1_1_ENCODING => Ok(EncodingStyle::Soap11),
        Some(style) if style == ns::SOAP_1_2_ENCODING => Ok(EncodingStyle::Soap12),
        Some(style) => Err(error(format!("Unknown encodingStyle '{}'", shown(&style)))),
        None => Err(error("Unspecified encodingStyle")),
    }
}

/// The scheme, host and port of a URL, the usual port left out.
fn origin(uri: &[u8]) -> Option<&[u8]> {
    let start = uri.windows(3).position(|w| w == b"://")? + 3;
    let end = uri[start..].iter().position(|&b| b == b'/').map_or(uri.len(), |at| start + at);
    let origin = &uri[..end];
    let usual: &[u8] = if uri.starts_with(b"https://") { b":443" } else { b":80" };
    Some(origin.strip_suffix(usual).unwrap_or(origin))
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        interp: &'a Interp,
        source: Vec<u8>,
        context: Value,
        headers_to_keep: i64,
        caller: &'a str,
    ) -> Reader<'a> {
        Reader {
            interp,
            sdl: Sdl::new(source),
            documents: HashMap::new(),
            attributes: IndexMap::new(),
            attribute_groups: IndexMap::new(),
            messages: IndexMap::new(),
            port_types: IndexMap::new(),
            bindings: IndexMap::new(),
            services: IndexMap::new(),
            context,
            headers_to_keep,
            caller,
        }
    }

    /// Takes the credentials out of the context's headers for a location on
    /// another server, and gives the headers to put back.
    fn withhold_credentials(&self, context: &Value, location: &[u8]) -> Option<Value> {
        let same = match (origin(&self.sdl.source), origin(location)) {
            (Some(source), Some(other)) => source == other,
            _ => true,
        };
        if same {
            return None;
        }
        let header = streams::context_option(context, "http", "header")?;
        let lines: Vec<Vec<u8>> = match &header {
            Value::String(text) => text.split_inclusive(|&b| b == b'\n').map(<[u8]>::to_vec).collect(),
            Value::Array(list) => list
                .values()
                .filter_map(|line| match line {
                    Value::String(line) if !line.is_empty() => Some([&line[..], b"\r\n"].concat()),
                    _ => None,
                })
                .collect(),
            _ => return None,
        };
        let secrets: [(&[u8], i64); 3] = [
            (b"authorization:", KEEP_AUTHORIZATION),
            (b"proxy-authorization:", KEEP_PROXY_AUTHORIZATION),
            (b"cookie:", KEEP_COOKIES),
        ];
        let kept: Vec<u8> = lines
            .into_iter()
            .filter(|line| {
                let lower = line.to_ascii_lowercase();
                !secrets.iter().any(|(name, keep)| self.headers_to_keep & keep == 0 && lower.starts_with(name))
            })
            .flatten()
            .collect();
        streams::set_context_option(context, "http", "header", Value::str(kept));
        Some(header)
    }

    /// Reads and parses a document; `None` when it cannot be had.
    pub(super) fn read_document(&mut self, location: &[u8]) -> Result<Option<Node>> {
        let context = streams::context_or_default(self.interp, &self.context);
        let withheld = self.withhold_credentials(&context, location);
        let data = self.read_location(location, &context);
        if let Some(header) = withheld {
            streams::set_context_option(&context, "http", "header", header);
        }
        Ok(data?.and_then(|data| xml::parse_description(&data, location)))
    }

    fn read_location(&self, location: &[u8], context: &Value) -> Result<Option<Vec<u8>>> {
        let opened = streams::open_with_context(self.interp, self.caller, location, b"rb", false, context)?;
        match opened {
            Some(stream) => Ok(Some(streams::read_in_pieces(self.interp, stream)?)),
            None => Ok(None),
        }
    }

    fn load(&mut self, location: &[u8], include: bool) -> Result<()> {
        if self.documents.contains_key(location) {
            return Ok(());
        }
        let Some(document) = self.read_document(location)? else {
            return Err(error(format!(
                "Couldn't load from '{0}' : failed to load external entity \"{0}\"\n",
                shown(location)
            )));
        };
        self.documents.insert(location.to_vec(), document.clone());
        let top = document.children();
        let Some(definitions) = xml::find(&top, "definitions", Some(ns::WSDL)) else {
            if include && let Some(schema) = xml::find(&top, "schema", Some(ns::XSD)) {
                return self.schema(&schema);
            }
            return Err(error(format!("Couldn't find <definitions> in '{}'", shown(location))));
        };
        if !include {
            self.sdl.target_ns = xml::attribute(&definitions, "targetNamespace");
        }
        for node in wsdl_elements_and_documentation(&definitions)? {
            if named(&node, "types") {
                for part in xml::elements(&node) {
                    if xml::is_element(&part, "schema", Some(ns::XSD)) {
                        self.schema(&part)?;
                    } else if is_wsdl_element(&part)? && !named(&part, "documentation") {
                        return Err(unexpected(&part));
                    }
                }
            } else if named(&node, "import") {
                if let Some(target) = xml::attribute(&node, "location") {
                    let target = self.location(&node, &target);
                    self.load(&target, true)?;
                }
            } else if named(&node, "message") {
                define(&mut self.messages, "message", &node)?;
            } else if named(&node, "portType") {
                define(&mut self.port_types, "portType", &node)?;
            } else if named(&node, "binding") {
                define(&mut self.bindings, "binding", &node)?;
            } else if named(&node, "service") {
                define(&mut self.services, "service", &node)?;
            } else if !named(&node, "documentation") {
                return Err(unexpected(&node));
            }
        }
        Ok(())
    }

    /// The encoder a `type` attribute of a message part names.
    fn encoder_from_prefix(&mut self, node: &Node, qname: &[u8]) -> Option<EncoderId> {
        let (prefix, local) = xml::split_qname(qname);
        match node.lookup_ns(prefix) {
            Some(ns) => self
                .declared_encoder(&ns.href, local)
                .or_else(|| self.encoder_keyed(local)),
            None => self.encoder_keyed(qname),
        }
    }

    fn encoder_keyed(&self, key: &[u8]) -> Option<EncoderId> {
        super::defaults::by_key(key).or_else(|| self.sdl.named.get(key).copied())
    }

    /// The top-level element an `element` attribute names.
    fn element_named(&self, node: &Node, qname: &[u8]) -> Option<TypeId> {
        let (prefix, local) = xml::split_qname(qname);
        match node.lookup_ns(prefix) {
            Some(ns) => self
                .sdl
                .elements
                .get(&[&ns.href, b":".as_slice(), local].concat())
                .or_else(|| self.sdl.elements.get(qname)),
            None => self.sdl.elements.get(qname),
        }
        .copied()
    }

    fn param(&mut self, part: &Node, name: Vec<u8>) -> Param {
        let mut param = Param { name, ..Param::default() };
        if let Some(type_name) = xml::attribute(part, "type") {
            param.encoder = self.encoder_from_prefix(part, &type_name);
        } else if let Some(element) = xml::attribute(part, "element") {
            param.element = self.element_named(part, &element);
            if let Some(element) = param.element {
                param.encoder = self.sdl.types[element].encoder;
            }
        }
        param
    }

    fn message(&self, qname: &[u8]) -> Result<Node> {
        let found = self.messages.get(local_part(qname)).cloned();
        found.ok_or_else(|| error(format!("Missing <message> with name '{}'", shown(qname))))
    }

    /// The parameters that a message's parts stand for.
    fn parameters(&mut self, qname: &[u8]) -> Result<Vec<Param>> {
        let message = self.message(qname)?;
        let mut parameters = Vec::new();
        for part in xml::elements(&message) {
            if part.ns().is_some_and(|ns| ns.href != ns::WSDL) {
                return Err(error(format!("Unexpected extensibility element <{}>", shown(&part.name()))));
            }
            if named(&part, "documentation") {
                continue;
            }
            if !named(&part, "part") {
                return Err(unexpected(&part));
            }
            let Some(name) = xml::attribute(&part, "name") else {
                return Err(error(format!("No name associated with <part> '{}'", shown(&message.name()))));
            };
            parameters.push(self.param(&part, name));
        }
        Ok(parameters)
    }

    fn header(&mut self, node: &Node, soap: &[u8], fault: bool) -> Result<(Vec<u8>, Header)> {
        let Some(message) = xml::attribute(node, "message") else {
            return Err(error("Missing message attribute for <header>"));
        };
        let message = self.message(&message)?;
        let Some(part_name) = xml::attribute(node, "part") else {
            return Err(error("Missing part attribute for <header>"));
        };
        let Some(part) = with_name(&message, "part", &part_name) else {
            return Err(error(format!("Missing part '{}' in <message>", shown(&part_name))));
        };
        let mut header = Header {
            name: part_name,
            usage: match xml::attribute(node, "use") {
                Some(usage) if usage == b"encoded" => Use::Encoded,
                _ => Use::Literal,
            },
            ns: xml::attribute(node, "namespace"),
            ..Header::default()
        };
        if header.usage == Use::Encoded {
            header.encoding_style = encoding_style(node)?;
        }
        if let Some(type_name) = xml::attribute(&part, "type") {
            header.encoder = self.encoder_from_prefix(&part, &type_name);
        } else if let Some(element) = xml::attribute(&part, "element") {
            header.element = self.element_named(&part, &element);
            if let Some(element) = header.element {
                let element = &self.sdl.types[element];
                header.encoder = element.encoder;
                if header.ns.is_none() {
                    header.ns = element.namens.clone();
                }
                if !element.name.is_empty() {
                    header.name = element.name.clone();
                }
            }
        }
        if !fault {
            for child in xml::elements(node) {
                if xml::is_element(&child, "headerfault", Some(soap)) {
                    let (key, inner) = self.header(&child, soap, true)?;
                    header.faults.entry(key).or_insert(inner);
                } else if is_wsdl_element(&child)? && !named(&child, "documentation") {
                    return Err(unexpected(&child));
                }
            }
        }
        let key = match &header.ns {
            Some(ns) => [ns.as_slice(), b":", &header.name].concat(),
            None => header.name.clone(),
        };
        Ok((key, header))
    }

    /// The `body` and `header` elements of an operation's input or output.
    fn body(&mut self, node: &Node, soap: &[u8], body: &mut Body, parameters: &mut Vec<Param>) -> Result<()> {
        for child in xml::elements(node) {
            if xml::is_element(&child, "body", Some(soap)) {
                body.usage = match xml::attribute(&child, "use") {
                    Some(usage) if usage == b"literal" => Use::Literal,
                    _ => Use::Encoded,
                };
                body.ns = xml::attribute(&child, "namespace");
                if let Some(parts) = xml::attribute(&child, "parts") {
                    // Only the parts named go in the body, in that order.
                    let mut chosen = Vec::new();
                    for name in parts.split(|&b| b == b' ').filter(|name| !name.is_empty()) {
                        let Some(at) = parameters.iter().position(|p| p.name == name) else {
                            return Err(error(format!("Missing part '{}' in <message>", shown(name))));
                        };
                        chosen.push(parameters.remove(at));
                    }
                    *parameters = chosen;
                }
                if body.usage == Use::Encoded {
                    body.encoding_style = encoding_style(&child)?;
                }
            } else if xml::is_element(&child, "header", Some(soap)) {
                let (key, header) = self.header(&child, soap, false)?;
                body.headers.entry(key).or_insert(header);
            } else if is_wsdl_element(&child)? && !named(&child, "documentation") {
                return Err(unexpected(&child));
            }
        }
        Ok(())
    }

    fn fault(&mut self, node: &Node, operation: &Node, soap: Option<&[u8]>, of: &str) -> Result<(Vec<u8>, Fault)> {
        let Some(name) = xml::attribute(node, "name") else {
            return Err(error(format!("Missing name for <fault> of '{of}'")));
        };
        let Some(message) = xml::attribute(node, "message") else {
            return Err(error(format!("Missing name for <output> of '{of}'")));
        };
        let details = self.parameters(&message)?;
        if details.len() > 1 {
            return Err(error(format!("The fault message '{}' must have a single part", shown(&message))));
        }
        let mut fault = Fault { details, binding: None };
        if let Some(soap) = soap
            && let Some(bound) = with_name(operation, "fault", &name)
        {
            for child in xml::elements(&bound) {
                if xml::is_element(&child, "fault", Some(soap)) {
                    let usage = match xml::attribute(&child, "use") {
                        Some(usage) if usage == b"encoded" => Use::Encoded,
                        _ => Use::Literal,
                    };
                    if usage == Use::Encoded {
                        encoding_style(&child)?;
                    }
                    fault.binding = Some(FaultBinding { usage, ns: xml::attribute(&child, "namespace") });
                } else if is_wsdl_element(&child)? && !named(&child, "documentation") {
                    return Err(unexpected(&child));
                }
            }
        }
        Ok((name, fault))
    }

    fn operation(
        &mut self,
        node: &Node,
        port_type: &Node,
        binding: usize,
        soap: Option<&[u8]>,
    ) -> Result<()> {
        let Some(name) = xml::attribute(node, "name") else {
            return Err(error("Missing 'name' attribute for <operation>"));
        };
        let of = shown(&name);
        for child in xml::elements(node) {
            if soap.is_some_and(|soap| xml::is_element(&child, "operation", Some(soap))) {
                continue;
            }
            if is_wsdl_element(&child)?
                && !["input", "output", "fault", "documentation"].iter().any(|n| named(&child, n))
            {
                return Err(unexpected(&child));
            }
        }
        let Some(declared) = with_name(port_type, "operation", &name) else {
            return Err(error(format!("Missing <portType>/<operation> with name '{of}'")));
        };
        let mut function = Function { name: name.clone(), binding: Some(binding), ..Function::default() };
        function.soap = soap.map(|soap| {
            let mut bound = SoapOperation { style: self.sdl.bindings[binding].style, ..SoapOperation::default() };
            if let Some(operation) = child(node, "operation", Some(soap)) {
                bound.action = xml::attribute(&operation, "soapAction");
                if let Some(style) = xml::attribute(&operation, "style") {
                    bound.style = if style == b"rpc" { Style::Rpc } else { Style::Document };
                }
            }
            bound
        });
        for side in ["input", "output"] {
            let Some(part) = child(&declared, side, Some(ns::WSDL)) else { continue };
            let Some(message) = xml::attribute(&part, "message") else {
                return Err(error(format!("Missing name for <{side}> of '{of}'")));
            };
            let mut parameters = self.parameters(&message)?;
            if let (Some(soap), Some(operation)) = (soap, function.soap.as_mut())
                && let Some(bound) = child(node, side, Some(ns::WSDL))
            {
                let body = if side == "input" { &mut operation.input } else { &mut operation.output };
                self.body(&bound, soap, body, &mut parameters)?;
            }
            if side == "input" {
                function.request = Some(parameters);
            } else {
                function.response = Some(parameters);
                function.response_name = Some([name.as_slice(), b"Response"].concat());
            }
        }
        for part in xml::elements(&declared) {
            if xml::is_element(&part, "fault", Some(ns::WSDL)) {
                let (key, fault) = self.fault(&part, node, soap, &of)?;
                if function.faults.contains_key(&key) {
                    return Err(error(format!(
                        "<fault> with name '{}' already defined in '{of}'",
                        shown(&key)
                    )));
                }
                function.faults.insert(key, fault);
            }
        }
        let index = self.sdl.functions.len();
        self.sdl.functions.push(function);
        self.sdl.by_name.entry(name.to_ascii_lowercase()).or_insert(index);
        Ok(())
    }

    /// A port of a service; `only_choice` says that no later port could serve.
    fn port(&mut self, port: &Node, has_soap_port: &mut bool, only_choice: bool) -> Result<()> {
        let Some(binding_name) = xml::attribute(port, "binding") else {
            return Err(error("No binding associated with <port>"));
        };
        let mut address = None;
        let mut soap = None;
        for child in xml::elements(port) {
            let ns = child.ns().map(|ns| ns.href).filter(|_| named(&child, "address"));
            match ns.as_deref() {
                Some(href) if [ns::WSDL_SOAP11, ns::WSDL_SOAP12, ns::RPC_SOAP12].contains(&href) => {
                    soap = Some(href.to_vec());
                    address = Some(child);
                }
                Some(href) if [ns::WSDL_HTTP11, ns::WSDL_HTTP12].contains(&href) => {
                    soap = None;
                    address = Some(child);
                }
                _ => {
                    if is_wsdl_element(&child)? && !named(&child, "documentation") {
                        return Err(unexpected(&child));
                    }
                }
            }
        }
        // A port with no address, or a plain HTTP one, only matters if there
        // is nothing else.
        if address.is_none() || soap.is_none() {
            if *has_soap_port || !only_choice {
                return Ok(());
            }
            if address.is_none() {
                return Err(error("No address associated with <port>"));
            }
        }
        *has_soap_port = true;
        let Some(location) = address.and_then(|address| xml::attribute(&address, "location")) else {
            return Err(error("No location associated with <port>"));
        };
        let local = local_part(&binding_name);
        let Some(binding) = self.bindings.get(local).cloned() else {
            return Err(error(format!("No <binding> element with name '{}'", shown(local))));
        };
        let mut bound = Binding {
            location,
            style: Style::Document,
            ..Binding::default()
        };
        if let Some(soap) = &soap
            && let Some(node) = child(&binding, "binding", Some(soap))
        {
            if xml::attribute(&node, "style").is_some_and(|style| style == b"rpc") {
                bound.style = Style::Rpc;
            }
            // Only HTTP can carry it; another binding may.
            if xml::attribute(&node, "transport").is_some_and(|t| t != ns::WSDL_HTTP_TRANSPORT) {
                return Ok(());
            }
        }
        let Some(name) = xml::attribute(&binding, "name") else {
            return Err(error("Missing 'name' attribute for <binding>"));
        };
        bound.name = name.clone();
        let Some(type_name) = xml::attribute(&binding, "type") else {
            return Err(error("Missing 'type' attribute for <binding>"));
        };
        let after_prefix = type_name.iter().position(|&b| b == b':').map_or(0, |colon| colon + 1);
        let Some(port_type) = self.port_types.get(&type_name[after_prefix..]).cloned() else {
            return Err(error(format!("Missing <portType> with name '{}'", shown(&name))));
        };
        let index = self.sdl.bindings.len();
        self.sdl.bindings.push(bound);
        for operation in xml::elements(&binding) {
            let own = soap.as_deref().is_some_and(|soap| xml::is_element(&operation, "binding", Some(soap)));
            if own || !is_wsdl_element(&operation)? || named(&operation, "documentation") {
                continue;
            }
            if !named(&operation, "operation") {
                return Err(unexpected(&operation));
            }
            self.operation(&operation, &port_type, index, soap.as_deref())?;
        }
        Ok(())
    }

    /// Reads the WSDL at the source and makes the functions of its services.
    pub(super) fn read(mut self) -> Result<Sdl> {
        let source = self.sdl.source.clone();
        self.load(&source, false)?;
        self.resolve_references()?;
        if self.services.is_empty() {
            return Err(error("Couldn't bind to service"));
        }
        let mut has_soap_port = false;
        let services: Vec<Node> = self.services.values().cloned().collect();
        for (number, service) in services.iter().enumerate() {
            let ports = xml::elements(service);
            for (position, port) in ports.iter().enumerate() {
                if !is_wsdl_element(port)? || named(port, "documentation") {
                    continue;
                }
                if !named(port, "port") {
                    return Err(unexpected(port));
                }
                let only_choice = position + 1 == ports.len() && number + 1 == services.len();
                self.port(port, &mut has_soap_port, only_choice)?;
            }
        }
        if self.sdl.bindings.is_empty() {
            return Err(error("Could not find any usable binding services in WSDL."));
        }
        Ok(self.sdl)
    }
}

/// The elements of WSDL below `node`, documentation included.
fn wsdl_elements_and_documentation(node: &Node) -> Result<Vec<Node>> {
    let mut found = Vec::new();
    for child in node.children() {
        // A CDATA section stands where only elements may, and has no name.
        if child.kind() == NodeType::CData {
            return Err(error("Unexpected WSDL element <>"));
        }
        if child.kind() == NodeType::Element && is_wsdl_element(&child)? {
            found.push(child);
        }
    }
    Ok(found)
}

/// Adds a named definition of the document.
fn define(map: &mut IndexMap<Vec<u8>, Node>, what: &str, node: &Node) -> Result<()> {
    let Some(name) = xml::attribute(node, "name").filter(|name| !name.is_empty()) else {
        return Err(error(format!("<{what}> has no name attribute")));
    };
    if map.contains_key(&name) {
        return Err(error(format!("<{what}> '{}' already defined", shown(&name))));
    }
    map.insert(name, node.clone());
    Ok(())
}
