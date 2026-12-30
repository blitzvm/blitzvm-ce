//! Reading the request a server was sent.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::encoding::Coder;
use super::fail::Fail;
use super::ns;
use super::sdl::{Function, Header, Sdl, Style};
use super::state::SoapState;
use super::xml;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::Value;

const SOAP_1_1: i64 = 1;
const SOAP_1_2: i64 = 2;

/// Why a request is not carried out.
pub enum Stop {
    /// The fault code and string to answer with.
    Fault(&'static str, String),
    Fail(Fail),
}

impl From<Fail> for Stop {
    fn from(fail: Fail) -> Stop {
        Stop::Fail(fail)
    }
}

fn client(message: &str) -> Stop {
    Stop::Fault("Client", message.to_string())
}

/// A header of the request, and what its function answers; or one the script
/// added to the response.
pub struct MessageHeader {
    /// The function called for it; none for an added one.
    pub name: Option<Vec<u8>>,
    pub must_understand: bool,
    pub function: Option<usize>,
    pub declared: Option<Header>,
    pub params: Vec<Value>,
    pub answer: Value,
}

/// What the request asks for.
pub struct Call {
    pub function: Option<usize>,
    pub name: Vec<u8>,
    pub params: Vec<Value>,
    pub version: i64,
    pub headers: Vec<MessageHeader>,
}

/// The document style function whose parameters are the elements from
/// `first` on, or one without any when there are none.
fn document_function(sdl: &Sdl, elements: &[Node]) -> Option<usize> {
    sdl.functions.iter().position(|function| {
        if function.soap.as_ref().is_none_or(|soap| soap.style != Style::Document) {
            return false;
        }
        let parameters = function.request.as_deref().unwrap_or_default();
        if elements.is_empty() {
            return parameters.is_empty();
        }
        !parameters.is_empty()
            && parameters.iter().enumerate().all(|(position, param)| {
                let Some(node) = elements.get(position) else { return false };
                match param.element.map(|id| &sdl.types[id]) {
                    Some(element) => {
                        let namens = element.namens.as_deref().filter(|ns| !ns.is_empty());
                        element.name == node.name() && namens == node.ns().map(|ns| ns.href).as_deref()
                    }
                    None => param.name == node.name(),
                }
            })
    })
}

fn function_named(sdl: &Sdl, name: &[u8]) -> Option<usize> {
    sdl.by_name.get(&name.to_ascii_lowercase()).copied()
}

/// The function an element names, or else the one its siblings' shape fits.
fn find_function(sdl: &Sdl, node: &Node, from: &[Node]) -> Option<usize> {
    let mut found = function_named(sdl, &node.name());
    if let Some(index) = found {
        let function = &sdl.functions[index];
        let document = function.soap.as_ref().is_some_and(|soap| soap.style == Style::Document);
        let takes = function.request.as_ref().is_some_and(|params| !params.is_empty());
        if document && (node.first_child().is_some() || takes) {
            found = None;
        }
    }
    found.or_else(|| document_function(sdl, from))
}

fn function_of_action(sdl: &Sdl, action: &[u8]) -> Option<usize> {
    let action = match action.strip_prefix(b"\"") {
        Some(rest) => rest.strip_suffix(b"\"")?,
        None => action,
    };
    if action.is_empty() {
        return None;
    }
    sdl.functions
        .iter()
        .position(|function| function.soap.as_ref().is_some_and(|soap| soap.action.as_deref() == Some(action)))
}

/// The values of the parameters found in `elements`.
/// `bare` says that what holds the parameters has nothing in it, not even text.
fn parameters(
    coder: &mut Coder<'_>,
    elements: &[Node],
    bare: bool,
    function: Option<&Function>,
) -> Result<Vec<Value>, Stop> {
    let sdl = coder.sdl.clone();
    let encoder = |index: Option<usize>| index.map(|index| sdl.encoders[index].clone());
    if let Some(function) = function {
        let Some(declared) = &function.request else { return Ok(Vec::new()) };
        let named = |name: &[u8]| elements.iter().find(|node| node.name() == name);
        if declared.iter().any(|param| named(&param.name).is_some()) {
            let mut values = Vec::new();
            for param in declared {
                values.push(match named(&param.name) {
                    Some(node) => coder.to_value(encoder(param.encoder), node)?,
                    None => Value::Null,
                });
            }
            return Ok(values);
        }
        // A document operation with no parameters may be named by an element.
        if let [only] = elements
            && function.soap.as_ref().is_some_and(|soap| soap.style == Style::Document)
            && declared.is_empty()
            && only.name() == function.name
        {
            return Ok(Vec::new());
        }
    }
    let mut values = Vec::new();
    for (position, node) in elements.iter().enumerate() {
        let param = match function {
            Some(function) => match function.request.as_deref().unwrap_or_default().get(position) {
                Some(param) => Some(param),
                None => return Err(client("Error cannot find parameter")),
            },
            None => None,
        };
        values.push(coder.to_value(encoder(param.and_then(|param| param.encoder)), node)?);
    }
    let declared = function.and_then(|function| function.request.as_ref()).map_or(0, Vec::len);
    // Only an element with nothing in it lacks parameters; fewer are passed on.
    if bare && declared > 0 {
        return Err(client("Missing parameter"));
    }
    Ok(values)
}

fn check(node: &Node, part: &str, version: i64, unqualified_allowed: bool) -> Result<(), Stop> {
    match super::packet::check_attributes(node, part, version, unqualified_allowed) {
        Some(message) => Err(client(&message)),
        None => Ok(()),
    }
}

/// The `encodingStyle` of a function or header element must be the one of the
/// version.
fn check_encoding(node: &Node, version: i64) -> Result<(), Stop> {
    let (envelope, encoding, code) = if version == SOAP_1_1 {
        (ns::SOAP_1_1_ENVELOPE, ns::SOAP_1_1_ENCODING, "Client")
    } else {
        (ns::SOAP_1_2_ENVELOPE, ns::SOAP_1_2_ENCODING, "DataEncodingUnknown")
    };
    match xml::attribute_in(node, "encodingStyle", envelope) {
        Some(style) if style != encoding => Err(Stop::Fault(code, "Unknown Data Encoding Style".to_string())),
        _ => Ok(()),
    }
}

/// Whether a header is meant for this server, by its actor or role.
fn addressed(node: &Node, version: i64, actor: Option<&[u8]>) -> bool {
    let (name, envelope, accepted): (&str, &[u8], &[&str]) = if version == SOAP_1_1 {
        ("actor", ns::SOAP_1_1_ENVELOPE, &["http://schemas.xmlsoap.org/soap/actor/next"])
    } else {
        (
            "role",
            ns::SOAP_1_2_ENVELOPE,
            &[
                "http://www.w3.org/2003/05/soap-envelope/role/ultimateReceiver",
                "http://www.w3.org/2003/05/soap-envelope/role/next",
            ],
        )
    };
    match xml::attribute_in(node, name, envelope) {
        Some(value) => accepted.iter().any(|a| a.as_bytes() == value) || actor == Some(value.as_slice()),
        None => true,
    }
}

fn read_header(
    coder: &mut Coder<'_>,
    node: &Node,
    from: &[Node],
    called: Option<usize>,
) -> Result<MessageHeader, Stop> {
    let version = coder.version;
    let envelope = if version == SOAP_1_1 { ns::SOAP_1_1_ENVELOPE } else { ns::SOAP_1_2_ENVELOPE };
    let must_understand = match xml::attribute_in(node, "mustUnderstand", envelope).as_deref() {
        None | Some(b"0" | b"false") => false,
        Some(b"1" | b"true") => true,
        Some(_) => return Err(client("mustUnderstand value is not boolean")),
    };
    let sdl = coder.sdl.clone();
    let function = find_function(&sdl, node, from);
    let name = function.map_or_else(|| node.name(), |index| sdl.functions[index].name.clone());
    let mut declared = None;
    if function.is_none()
        && let Some(soap) = called.and_then(|index| sdl.functions[index].soap.as_ref())
    {
        let key = match node.ns() {
            Some(ns) => [ns.href.as_slice(), b":", &name].concat(),
            None => name.clone(),
        };
        declared = soap.input.headers.get(&key).cloned();
    }
    let params = match &declared {
        Some(header) => {
            let encoder = header.encoder.map(|index| sdl.encoders[index].clone());
            vec![coder.to_value(encoder, node)?]
        }
        None => {
            let function = function.map(|index| &sdl.functions[index]);
            let rpc = function.and_then(|f| f.soap.as_ref()).is_some_and(|soap| soap.style == Style::Rpc);
            let elements = match rpc {
                true => xml::elements(node),
                false => from.to_vec(),
            };
            let bare = rpc && node.first_child().is_none();
            parameters(coder, &elements, bare, function)?
        }
    };
    Ok(MessageHeader { name: Some(name), must_understand, function, declared, params, answer: Value::Null })
}

/// Reads the envelope of a request.
pub fn read(
    coder: &mut Coder<'_>,
    document: &Node,
    actor: Option<&[u8]>,
    action: Option<&[u8]>,
) -> Result<Call, Stop> {
    let mut envelope = None;
    if let Some(node) = document.children().into_iter().find(|node| node.kind() == NodeType::Element) {
        let version = if xml::is_element(&node, "Envelope", Some(ns::SOAP_1_1_ENVELOPE)) {
            SOAP_1_1
        } else if xml::is_element(&node, "Envelope", Some(ns::SOAP_1_2_ENVELOPE)) {
            SOAP_1_2
        } else {
            return Err(Stop::Fault("VersionMismatch", "Wrong Version".to_string()));
        };
        envelope = Some((node, version));
    }
    let Some((envelope, version)) = envelope else {
        return Err(client("looks like we got XML without \"Envelope\" element"));
    };
    coder.version = version;
    coder.interp.state::<SoapState>().version.set(version);
    let envelope_ns = if version == SOAP_1_1 { ns::SOAP_1_1_ENVELOPE } else { ns::SOAP_1_2_ENVELOPE };
    check(&envelope, "Envelope", version, false)?;
    let mut parts = xml::elements(&envelope).into_iter().peekable();
    let head = parts.next_if(|node| xml::is_element(node, "Header", Some(envelope_ns)));
    let Some(body) = parts.next_if(|node| xml::is_element(node, "Body", Some(envelope_ns))) else {
        return Err(client("Body must be present in a SOAP envelope"));
    };
    check(&body, "Body", version, version == SOAP_1_1)?;
    if parts.next().is_some() && version == SOAP_1_2 {
        return Err(client("A SOAP 1.2 envelope can contain only Header and Body"));
    }
    let sdl = coder.sdl.clone();
    let wsdl = sdl.has_wsdl();
    let elements = xml::elements(&body);
    let mut function = action.filter(|_| wsdl).and_then(|action| function_of_action(&sdl, action));
    let name = match elements.first() {
        None => {
            function = function.or_else(|| document_function(&sdl, &[]));
            let Some(index) = function else {
                return Err(client("looks like we got \"Body\" without function call"));
            };
            sdl.functions[index].name.clone()
        }
        Some(first) => {
            check_encoding(first, version)?;
            function = function.or_else(|| find_function(&sdl, first, &elements));
            match function {
                Some(index) => sdl.functions[index].name.clone(),
                None if wsdl && version == SOAP_1_2 => {
                    return Err(Stop::Fault("rpc:ProcedureNotPresent", "Procedure not present".to_string()));
                }
                None if wsdl => {
                    let name = String::from_utf8_lossy(&first.name()).into_owned();
                    let message = format!("Procedure '{name}' not present");
                    return Err(Stop::Fail(Fail::Soap(message.into_bytes())));
                }
                None => first.name(),
            }
        }
    };
    let mut headers = Vec::new();
    if let Some(head) = head {
        check(&head, "Header", version, false)?;
        let nodes = xml::elements(&head);
        for (position, node) in nodes.iter().enumerate() {
            check_encoding(node, version)?;
            if addressed(node, version, actor) {
                headers.push(read_header(coder, node, &nodes[position..], function)?);
            }
        }
    }
    let described = function.map(|index| &sdl.functions[index]);
    // In an RPC call the parameters are inside the element that names it.
    let rpc = described.and_then(|f| f.soap.as_ref()).is_some_and(|soap| soap.style == Style::Rpc);
    let params = match elements.first() {
        Some(first) if described.and_then(|f| f.soap.as_ref()).is_none() || rpc => {
            parameters(coder, &xml::elements(first), first.first_child().is_none(), described)?
        }
        _ => parameters(coder, &elements, body.first_child().is_none(), described)?,
    };
    Ok(Call { function, name, params, version, headers })
}
