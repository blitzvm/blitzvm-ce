//! `Dom\XMLDocument` and `Dom\HTMLDocument`: making, loading and saving
//! them, and the methods that make nodes, after php-src ext/dom/xml_document.c,
//! html_document.c, document.c and domimplementation.c (BSD-3-Clause).

use super::serialize::{html as write_html, html_children, XmlWriter};
use super::{html, raise, validate_and_extract, HTML_NAMESPACE};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::dom::{
    arg_node, exception, optional_node, settings, this_node, wrap, wrap_option, DomError, Methods,
};
use crate::ext::libxml::{self, Report};
use crate::interp::Interp;
use blitz_libxml::{valid_name, Input, Node, NodeType};
use blitz_runtime::Value;

const LIBXML_NOEMPTYTAG: i64 = 4;
const LIBXML_NOXMLDECL: i64 = 2;
const IGNORE_ENCODING: i32 = 1 << 21;
const NOIMPLIED: i64 = 1 << 13;
const NO_DEFAULT_NS: i64 = 1 << 31;
/// The parser options an XML document may be loaded with.
const XML_OPTIONS: i64 = 1 | 2 | 4 | 8 | 16 | 32 | 64 | 128 | 256 | 2048 | 8192 | 16384 | 65536 | 1 << 19 | 1 << 22 | 1 << 23;
const HTML_OPTIONS: i64 = 32 | 65536 | NOIMPLIED | NO_DEFAULT_NS;

pub(super) fn methods(table: &mut Methods) {
    let xml: &[&str] = &["Dom\\XMLDocument"];
    table.add(xml, "createEmpty", xml_empty);
    table.add(xml, "createFromString", xml_from_string);
    table.add(xml, "createFromFile", xml_from_file);
    let html: &[&str] = &["Dom\\HTMLDocument"];
    table.add(html, "createEmpty", html_empty);
    table.add(html, "createFromString", html_from_string);
    table.add(html, "createFromFile", html_from_file);
    let both: &[&str] = &["Dom\\XMLDocument", "Dom\\HTMLDocument"];
    table.add(both, "saveXml", save_xml);
    table.add(both, "saveXmlFile", save_xml_file);
    table.add(html, "saveHtml", save_html);
    table.add(html, "saveHtmlFile", save_html_file);
    let document: &[&str] = &["Dom\\Document"];
    table.add(document, "createElement", create_element);
    table.add(document, "createElementNS", create_element_ns);
    table.add(document, "createDocumentFragment", create_fragment);
    table.add(document, "createTextNode", create_text);
    table.add(document, "createCDATASection", create_cdata);
    table.add(document, "createComment", create_comment);
    table.add(document, "createProcessingInstruction", create_pi);
    table.add(document, "createAttribute", create_attribute);
    table.add(document, "createAttributeNS", create_attribute_ns);
    table.add(document, "getElementById", get_element_by_id);
    table.add(document, "importNode", import_node);
    table.add(document, "importLegacyNode", import_legacy_node);
    table.add(document, "adoptNode", adopt_node);
    table.add(document, "registerNodeClass", register_node_class);
    let implementation: &[&str] = &["Dom\\Implementation"];
    table.add(implementation, "createDocumentType", create_document_type);
    table.add(implementation, "createDocument", create_document);
    table.add(implementation, "createHTMLDocument", create_html_document);
}

/// Marks a new document as one of this namespace and gives it its object.
/// `Dom\import_simplexml`: the node of a SimpleXML element, whose document
/// becomes one of the `Dom` namespace.
pub fn import_simplexml(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = args.object(0).and_then(|object| crate::ext::simplexml::node_of(&object));
    let Some(node) = node.filter(|n| matches!(n.kind(), NodeType::Element | NodeType::Attribute)) else {
        return Err(interp.type_error("Dom\\import_simplexml(): Argument #1 ($node) is not a valid node type"));
    };
    let document = node.document();
    if settings(&document).classic.get() {
        return Err(interp.type_error("Dom\\import_simplexml(): Argument #1 ($node) must not be already imported as a DOMNode"));
    }
    if !settings(&document).modern.get() {
        settings(&document).modern.set(true);
        convert_declarations(&document);
    }
    wrap(interp, &node)
}

fn modern_document(interp: &Interp, document: &Node) -> Result<Value> {
    settings(document).modern.set(true);
    wrap(interp, document)
}

fn checked_encoding(interp: &Interp, args: &Args, index: usize, name: &[u8]) -> Result<()> {
    if blitz_libxml::known_encoding(name) {
        return Ok(());
    }
    let function = &args.function.name;
    let which = index + 1;
    let name = ["version", "encoding"][index.min(1)];
    Err(interp.value_error(format!("{function}(): Argument #{which} (${name}) is not a valid document encoding")))
}

fn xml_empty(interp: &Interp, args: &mut Args) -> Result<Value> {
    let version = args.non_null(0).map_or_else(|| b"1.0".to_vec(), |_| args.str(0).to_vec());
    let encoding = args.non_null(1).map_or_else(|| b"UTF-8".to_vec(), |_| args.str(1).to_vec());
    checked_encoding(interp, args, 1, &encoding)?;
    let document = Node::new_document(&version);
    document.set_encoding(Some(&encoding));
    modern_document(interp, &document)
}

/// Turns the declarations of every element into attributes.
fn convert_declarations(node: &Node) {
    for child in node.children() {
        if child.kind() == NodeType::Element {
            child.declarations_to_attributes();
            convert_declarations(&child);
        }
    }
}

struct Load {
    source: Vec<u8>,
    options: i64,
    encoding: Option<Vec<u8>>,
}

/// The arguments of the `createFrom` methods.
fn load_arguments(interp: &Interp, args: &Args, file: bool, allowed: i64, list: &str) -> Result<Load> {
    let function = args.function.name.clone();
    let source = args.str(0).to_vec();
    let name = if file { "path" } else { "source" };
    if file && source.contains(&0) {
        return Err(interp.value_error(format!("{function}(): Argument #1 (${name}) must not contain any null bytes")));
    }
    if file && source.windows(3).any(|w| w == b"%00") {
        let message = "must not contain percent-encoded NUL bytes";
        return Err(interp.value_error(format!("{function}(): Argument #1 (${name}) {message}")));
    }
    let options = args.int_or(1, 0);
    if options & !allowed != 0 {
        return Err(interp.value_error(format!(
            "{function}(): Argument #2 ($options) contains invalid flags (allowed flags: {list})"
        )));
    }
    let encoding = args.non_null(2).map(|_| args.str(2).to_vec());
    Ok(Load { source, options, encoding })
}

fn cannot_open(interp: &Interp, path: &[u8]) -> crate::control::Unwind {
    libxml::exception_with_code(interp, "Exception", &format!("Cannot open file '{}'", String::from_utf8_lossy(path)), 0)
}

/// The URL of a document loaded from a file.
fn file_url(path: &[u8]) -> Vec<u8> {
    let absolute = crate::ext::dom::absolute_path(path);
    if absolute.windows(3).any(|w| w == b"://") {
        absolute
    } else {
        [b"file://", &absolute[..]].concat()
    }
}

fn load_xml(interp: &Interp, args: &mut Args, file: bool) -> Result<Value> {
    let list = "LIBXML_RECOVER, LIBXML_NOENT, LIBXML_NO_XXE, LIBXML_DTDLOAD, LIBXML_DTDATTR, LIBXML_DTDVALID, \
                LIBXML_NOERROR, LIBXML_NOWARNING, LIBXML_NOBLANKS, LIBXML_NSCLEAN, LIBXML_NOCDATA, LIBXML_NONET, \
                LIBXML_PEDANTIC, LIBXML_COMPACT, LIBXML_PARSEHUGE, LIBXML_BIGLINES";
    let function = args.function.name.clone();
    if !file && args.str(0).is_empty() {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($source) must not be empty")));
    }
    let load = load_arguments(interp, args, file, XML_OPTIONS, list)?;
    let mut chosen = load.options as i32;
    if let Some(encoding) = &load.encoding {
        if !blitz_libxml::known_encoding(encoding) {
            return Err(interp.value_error(format!(
                "{function}(): Argument #3 ($overrideEncoding) must be a valid document encoding"
            )));
        }
        chosen |= IGNORE_ENCODING;
    }
    let path = if file { crate::ext::dom::absolute_path(&load.source) } else { Vec::new() };
    // As `DOMDocument::load`: the library opens a local file itself, and says
    // when it cannot.
    let data = if path.windows(3).any(|w| w == b"://") {
        match libxml::read_file(interp, &function, &path)? {
            Some(data) => Some(data),
            None => return Err(cannot_open(interp, &load.source)),
        }
    } else {
        None
    };
    let url = file.then(|| file_url(&load.source));
    let (document, unread) = libxml::run_noting_unread(interp, &function, Report::Parser, |loader| {
        let input = match &data {
            Some(data) => Input::Text { data, url: Some(&path) },
            None if file => Input::File(&path),
            None => Input::Text { data: &load.source, url: None },
        };
        blitz_libxml::parse_xml(input, load.encoding.as_deref(), chosen, loader)
    })?;
    let Some(document) = document else {
        if unread {
            return Err(cannot_open(interp, &load.source));
        }
        return Err(raise(interp, DomError::Syntax, "XML fragment is not well-formed"));
    };
    if document.encoding().is_none() {
        document.set_encoding(Some(load.encoding.as_deref().unwrap_or(b"UTF-8")));
    }
    document.set_url(url.as_deref());
    convert_declarations(&document);
    modern_document(interp, &document)
}

fn xml_from_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_xml(interp, args, false)
}

fn xml_from_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_xml(interp, args, true)
}

/// The encoding of an HTML document by one of its labels.
fn html_encoding(label: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    encoding_rs::Encoding::for_label(label)
}

fn html_empty(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = args.non_null(0).map_or_else(|| b"UTF-8".to_vec(), |_| args.str(0).to_vec());
    if html_encoding(&encoding).is_none() {
        let function = &args.function.name;
        return Err(interp.value_error(format!("{function}(): Argument #1 ($encoding) must be a valid document encoding")));
    }
    let document = Node::new_html_document();
    document.set_encoding(Some(&encoding));
    modern_document(interp, &document)
}

fn load_html(interp: &Interp, args: &mut Args, file: bool) -> Result<Value> {
    let list = "LIBXML_NOERROR, LIBXML_COMPACT, LIBXML_HTML_NOIMPLIED, Dom\\HTML_NO_DEFAULT_NS";
    if file && args.str(0).is_empty() {
        return Err(interp.value_error("Path must not be empty"));
    }
    let load = load_arguments(interp, args, file, HTML_OPTIONS, list)?;
    let function = args.function.name.clone();
    let given = match &load.encoding {
        Some(label) => Some(html_encoding(label).ok_or_else(|| {
            interp.value_error(format!(
                "{function}(): Argument #3 ($overrideEncoding) must be a valid document encoding"
            ))
        })?),
        None => None,
    };
    let data = if file {
        let path = crate::ext::dom::absolute_path(&load.source);
        match libxml::read_file(interp, &function, &path)? {
            Some(data) => data,
            None => return Err(cannot_open(interp, &load.source)),
        }
    } else {
        load.source.clone()
    };
    let (text, encoding) = html::decode(&data, given);
    let (document, quirks) = html::parse_document(&text, load.options & NO_DEFAULT_NS == 0);
    if load.options & NOIMPLIED != 0 {
        html::drop_implied(&document, &data);
    }
    settings(&document).quirks.set(quirks);
    document.set_encoding(Some(encoding.as_bytes()));
    if file {
        document.set_url(Some(&file_url(&load.source)));
    }
    modern_document(interp, &document)
}

fn html_from_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_html(interp, args, false)
}

fn html_from_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_html(interp, args, true)
}

/// The node a `save` method is to write, which must be of this document.
fn saved_node(interp: &Interp, args: &Args, document: &Node, index: usize) -> Result<Node> {
    let node = optional_node(interp, args, index)?;
    if node.as_ref().is_some_and(|n| !n.same_document(document)) {
        return Err(exception(interp, DomError::WrongDocument));
    }
    Ok(node.unwrap_or_else(|| document.clone()))
}

/// The XML of a node in the encoding of its document.
pub(crate) fn xml_bytes(document: &Node, node: &Node, options: i64) -> Option<Vec<u8>> {
    let writer = XmlWriter::new(false, options & LIBXML_NOEMPTYTAG != 0, options & LIBXML_NOXMLDECL != 0);
    let format = settings(document).format_output.get();
    let text = writer.write(std::slice::from_ref(node), format)?;
    match document.encoding() {
        Some(encoding) if !encoding.eq_ignore_ascii_case(b"UTF-8") => blitz_libxml::encode(&text, &encoding),
        _ => Some(text),
    }
}

fn save_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = saved_node(interp, args, &document, 0)?;
    super::serialize::check_depth(interp, &node)?;
    Ok(xml_bytes(&document, &node, args.int_or(1, 0)).map_or(Value::Bool(false), Value::str))
}

fn write_file(interp: &Interp, args: &Args, text: Option<Vec<u8>>) -> Result<Value> {
    let path = args.str(0).to_vec();
    if path.is_empty() {
        return Err(interp.value_error(format!("{}(): Argument #1 ($filename) must not be empty", args.function.name)));
    }
    let Some(text) = text else { return Ok(Value::Bool(false)) };
    let written = libxml::write_file(interp, &args.function.name, &path, &text)?;
    Ok(written.map_or(Value::Bool(false), |n| Value::Int(n as i64)))
}

fn save_xml_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let text = xml_bytes(&document, &document, args.int_or(1, 0));
    write_file(interp, args, text)
}

/// `text` in an encoding of the web, with `?` for what it cannot hold.
fn encode_html(encoding: &'static encoding_rs::Encoding, text: &str) -> Vec<u8> {
    // These two have no encoder among the rest.
    if encoding == encoding_rs::UTF_16LE {
        return text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    }
    if encoding == encoding_rs::UTF_16BE {
        return text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    }
    let mut encoder = encoding.new_encoder();
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        let needed = encoder.max_buffer_length_from_utf8_without_replacement(rest.len());
        out.reserve(needed.unwrap_or(rest.len()) + 1);
        let (result, read) = encoder.encode_from_utf8_to_vec_without_replacement(rest, &mut out, true);
        rest = &rest[read..];
        match result {
            encoding_rs::EncoderResult::InputEmpty => return out,
            encoding_rs::EncoderResult::Unmappable(_) => out.push(b'?'),
            encoding_rs::EncoderResult::OutputFull => {}
        }
    }
}

/// The HTML of a document or a node, in the encoding of the document.
fn html_bytes(document: &Node, node: &Node) -> Vec<u8> {
    let mut out = Vec::new();
    if node.is_document() {
        html_children(&mut out, node);
    } else {
        write_html(&mut out, node);
    }
    let encoding = document.encoding().and_then(|e| html_encoding(&e));
    match encoding {
        Some(encoding) if encoding != encoding_rs::UTF_8 => encode_html(encoding, &String::from_utf8_lossy(&out)),
        // What is not UTF-8 is replaced.
        Some(_) => String::from_utf8_lossy(&out).into_owned().into_bytes(),
        None => out,
    }
}

fn save_html(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = saved_node(interp, args, &document, 0)?;
    Ok(Value::str(html_bytes(&document, &node)))
}

fn save_html_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let text = html_bytes(&document, &document);
    write_file(interp, args, Some(text))
}

fn checked_name(interp: &Interp, name: &[u8]) -> Result<()> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(exception(interp, DomError::InvalidCharacter))
    }
}

fn create_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let name = args.str(0).to_vec();
    checked_name(interp, &name)?;
    let element = if document.kind() == NodeType::HtmlDocument {
        let element = document.new_element(&name.to_ascii_lowercase());
        element.set_ns_kept(None, HTML_NAMESPACE);
        element
    } else {
        document.new_element(&name)
    };
    wrap(interp, &element)
}

/// An element in a namespace.
fn element_in(document: &Node, namespace: &[u8], prefix: Option<&[u8]>, local: &[u8]) -> Node {
    let element = document.new_element(local);
    if !namespace.is_empty() {
        element.set_ns_kept(prefix, namespace);
    }
    element
}

fn create_element_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let namespace = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let name = args.str(1);
    let (prefix, local) = validate_and_extract(interp, &namespace, &name)?;
    wrap(interp, &element_in(&document, &namespace, prefix, local))
}

fn create_fragment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap(interp, &document.new_fragment())
}

fn create_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap(interp, &document.new_text(&args.str(0)))
}

fn create_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap(interp, &document.new_comment(&args.str(0)))
}

fn create_cdata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    if document.kind() == NodeType::HtmlDocument {
        let message = "This operation is not supported for HTML documents";
        return Err(raise(interp, DomError::NotSupported, message));
    }
    let data = args.str(0);
    if data.windows(3).any(|w| w == b"]]>") {
        let message = "Invalid character sequence \"]]>\" in CDATA section";
        return Err(raise(interp, DomError::InvalidCharacter, message));
    }
    wrap(interp, &document.new_cdata(&data))
}

fn create_pi(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let (target, data) = (args.str(0), args.str(1));
    checked_name(interp, &target)?;
    if data.windows(2).any(|w| w == b"?>") {
        let message = "Invalid character sequence \"?>\" in processing instruction";
        return Err(raise(interp, DomError::InvalidCharacter, message));
    }
    wrap(interp, &document.new_pi(&target, &data))
}

fn create_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let mut name = args.str(0).to_vec();
    checked_name(interp, &name)?;
    if document.kind() == NodeType::HtmlDocument {
        name.make_ascii_lowercase();
    }
    wrap(interp, &document.new_attribute(&name, b""))
}

fn create_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let namespace = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let name = args.str(1);
    let (prefix, local) = validate_and_extract(interp, &namespace, &name)?;
    let attribute = document.new_attribute(local, b"");
    if !namespace.is_empty() {
        attribute.set_ns_kept(prefix, &namespace);
    }
    wrap(interp, &attribute)
}

fn get_element_by_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let id = args.str(0);
    let found = if id.is_empty() { None } else { document.element_by_id(&id) };
    wrap_option(interp, found)
}

fn import(interp: &Interp, document: &Node, node: &Node, deep: bool) -> Result<Value> {
    if node.is_document() {
        return Err(exception(interp, DomError::NotSupported));
    }
    // A node of this document is given back as it is.
    if node.same_document(document) {
        return wrap(interp, node);
    }
    wrap(interp, &super::mutation::copy(node, document, deep))
}

fn import_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let Some(node) = optional_node(interp, args, 0)? else {
        return Err(exception(interp, DomError::NotSupported));
    };
    import(interp, &document, &node, args.bool(1))
}

fn import_legacy_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = arg_node(interp, args, 0)?;
    import(interp, &document, &node, args.bool(1))
}

/// The namespaces of a subtree, to give back after moving it.
fn namespaces(node: &Node, out: &mut Vec<(Node, Option<blitz_libxml::Ns>)>) {
    out.push((node.clone(), node.ns()));
    for child in node.attributes().into_iter().chain(node.children()) {
        namespaces(&child, out);
    }
}

fn adopt_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = arg_node(interp, args, 0)?;
    if node.is_document() {
        return Err(exception(interp, DomError::NotSupported));
    }
    node.unlink();
    if !node.same_document(&document) {
        let mut kept = Vec::new();
        namespaces(&node, &mut kept);
        if !node.move_to(&document) {
            return Err(exception(interp, DomError::NotSupported));
        }
        for (named, ns) in kept {
            if let Some(ns) = ns {
                named.set_ns_kept(ns.prefix.as_deref(), &ns.href);
            }
        }
    }
    wrap(interp, &node)
}

fn register_node_class(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let function = args.function.name.clone();
    let base_name = args.str(0);
    let node = interp.require_class(b"Dom\\Node")?;
    let Some(base) = interp.autoload_class(&base_name)?.filter(|c| interp.instance_of_name(c.id, &node.name)) else {
        return Err(interp.type_error(format!(
            "{function}(): Argument #1 ($baseClass) must be a class name derived from Dom\\Node, {} given",
            String::from_utf8_lossy(&base_name)
        )));
    };
    if base.is_abstract {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($baseClass) must not be an abstract class")));
    }
    let settings = settings(&document);
    if args.non_null(1).is_none() {
        settings.classes.borrow_mut().remove(&base.name.to_vec());
        return Ok(Value::Null);
    }
    let extended_name = args.str(1);
    let Some(extended) = interp.autoload_class(&extended_name)?.filter(|c| interp.instance_of_name(c.id, &base.name))
    else {
        return Err(interp.type_error(format!(
            "{function}(): Argument #2 ($extendedClass) must be a class name derived from {} or null, {} given",
            base.name_str(),
            String::from_utf8_lossy(&extended_name)
        )));
    };
    if extended.is_abstract {
        return Err(interp.value_error(format!("{function}(): Argument #2 ($extendedClass) must not be an abstract class")));
    }
    interp.update_class_constants(&extended)?;
    settings.classes.borrow_mut().insert(base.name.to_vec(), extended.name.clone());
    Ok(Value::Null)
}

/// A document to hold what an `Implementation` makes before it is used.
fn blank_document() -> Node {
    let document = Node::new_document(b"1.0");
    document.set_encoding(Some(b"UTF-8"));
    settings(&document).modern.set(true);
    document
}

fn create_document_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (name, public_id, system_id) = (args.str(0), args.str(1), args.str(2));
    if !blitz_libxml::valid_qname(&name) {
        return Err(exception(interp, DomError::Namespace));
    }
    // The doctype is in a document of its own until it is inserted.
    let holder = blank_document();
    settings(&holder).hidden.set(true);
    let doctype = holder.new_doctype(&name, &public_id, &system_id).expect("a new document");
    doctype.unlink();
    wrap(interp, &doctype)
}

fn create_document(interp: &Interp, args: &mut Args) -> Result<Value> {
    let namespace = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let name = args.str(1).to_vec();
    let doctype = optional_node(interp, args, 2)?;
    let document = blank_document();
    let element = if name.is_empty() {
        None
    } else {
        let (prefix, local) = validate_and_extract(interp, &namespace, &name)?;
        Some(element_in(&document, &namespace, prefix, local))
    };
    if let Some(doctype) = doctype {
        if !doctype.move_to(&document) {
            return Err(exception(interp, DomError::NotSupported));
        }
        document.insert(&doctype, None);
    }
    if let Some(element) = element {
        document.insert(&element, None);
    }
    wrap(interp, &document)
}

fn create_html_document(interp: &Interp, args: &mut Args) -> Result<Value> {
    let title = args.non_null(0).map(|_| args.str(0).to_vec());
    let document = Node::new_html_document();
    document.set_encoding(Some(b"UTF-8"));
    if let Some(doctype) = document.new_doctype(b"html", b"", b"") {
        document.insert(&doctype, None);
    }
    let element = |name: &[u8]| element_in(&document, HTML_NAMESPACE, None, name);
    let root = element(b"html");
    document.insert(&root, None);
    let head = element(b"head");
    root.insert(&head, None);
    if let Some(title) = title {
        let holder = element(b"title");
        head.insert(&holder, None);
        holder.insert(&document.new_text(&title), None);
    }
    root.insert(&element(b"body"), None);
    modern_document(interp, &document)
}
