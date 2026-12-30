//! `DOMDocument`: loading, saving, making nodes and validating.
//!
//! Follows `ext/dom/document.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{
    arg_node, attach, fail, optional_node, settings, this_node, this_object, wrap, wrap_option, DomError, Methods,
    Settings,
};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::libxml::{self, Report};
use crate::interp::Interp;
use blitz_libxml::{options, save_options, valid_name, Input, Node, NodeType, Source};
use blitz_runtime::{Object, Value};
use std::rc::Rc;

const LIBXML_NOXMLDECL: i64 = 2;
const LIBXML_NOEMPTYTAG: i64 = 4;
const LIBXML_SCHEMA_CREATE: i64 = 1;

pub(super) fn methods(table: &mut Methods) {
    let document: &[&str] = &["DOMDocument"];
    table.add(document, "__construct", construct);
    table.add(document, "createAttribute", create_attribute);
    table.add(document, "createAttributeNS", create_attribute_ns);
    table.add(document, "createCDATASection", create_cdata);
    table.add(document, "createComment", create_comment);
    table.add(document, "createDocumentFragment", create_fragment);
    table.add(document, "createElement", create_element);
    table.add(document, "createElementNS", create_element_ns);
    table.add(document, "createEntityReference", create_entity_reference);
    table.add(&["Dom\\XMLDocument"], "createEntityReference", create_entity_reference);
    table.add(document, "createProcessingInstruction", create_pi);
    table.add(document, "createTextNode", create_text);
    table.add(document, "getElementById", get_element_by_id);
    table.add(document, "getElementsByTagName", get_elements_by_tag_name);
    table.add(document, "getElementsByTagNameNS", get_elements_by_tag_name_ns);
    table.add(document, "importNode", import_node);
    table.add(document, "adoptNode", adopt_node);
    table.add(document, "load", load);
    table.add(document, "loadXML", load_xml);
    table.add(document, "loadHTML", load_html);
    table.add(document, "loadHTMLFile", load_html_file);
    table.add(document, "save", save);
    table.add(document, "saveXML", save_xml);
    table.add(document, "saveHTML", save_html);
    table.add(document, "saveHTMLFile", save_html_file);
    table.add(document, "normalizeDocument", normalize_document);
    table.add(document, "registerNodeClass", register_node_class);
    table.add(document, "schemaValidate", schema_validate);
    table.add(document, "schemaValidateSource", schema_validate_source);
    table.add(document, "relaxNGValidate", relaxng_validate);
    table.add(document, "relaxNGValidateSource", relaxng_validate_source);
    table.add(document, "validate", validate);
    table.add(document, "xinclude", xinclude);
    let modern: &[&str] = &["Dom\\Document"];
    table.add(modern, "schemaValidate", schema_validate);
    table.add(modern, "schemaValidateSource", schema_validate_source);
    table.add(modern, "relaxNgValidate", relaxng_validate);
    table.add(modern, "relaxNgValidateSource", relaxng_validate_source);
    let xml: &[&str] = &["Dom\\XMLDocument"];
    table.add(xml, "validate", validate);
    table.add(xml, "xinclude", xinclude);
    table.add(&["DOMDocumentFragment"], "appendXML", append_xml);
    table.add(&["Dom\\DocumentFragment"], "appendXml", append_xml);
    table.add(&["DOMImplementation"], "createDocument", create_document);
    table.add(&["DOMImplementation"], "createDocumentType", create_document_type);
}

/// A document to hold a node made with `new`.
pub fn without_document() -> Node {
    let document = Node::new_document(b"1.0");
    settings(&document).hidden.set(true);
    document
}

/// Makes `object` stand for another document, which takes over the settings
/// of the one it stood for.
fn replace_document(object: &Object, document: &Node) {
    if let Some(state) = object.internal::<super::NodeObject>() {
        let old = state.0.borrow().clone();
        document.set_document_data(Rc::new(Settings::clone(&settings(&old))));
        *old.user_data().borrow_mut() = None;
        *state.0.borrow_mut() = document.clone();
        *document.user_data().borrow_mut() = Some(Box::new(object.downgrade()));
    } else {
        attach(object, document);
    }
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    let version = args.non_null(0).map_or_else(|| b"1.0".to_vec(), |_| args.str(0).to_vec());
    let document = Node::new_document(&version);
    if args.non_null(1).is_some() && !args.str(1).is_empty() {
        document.set_encoding(Some(&args.str(1)));
    }
    if object.internal::<super::NodeObject>().is_some() {
        replace_document(&object, &document);
    } else {
        attach(&object, &document);
    }
    Ok(Value::Null)
}

/// The parser options the document's settings add to the given ones.
fn parse_options(document: Option<&Node>, given: i64) -> i32 {
    let mut chosen = given as i32 | options::BIG_LINES;
    if let Some(document) = document {
        let settings = settings(document);
        let flags = [
            (settings.validate_on_parse.get(), options::DTDVALID),
            (settings.resolve_externals.get(), options::DTDATTR),
            (settings.substitute_entities.get(), options::NOENT),
            (!settings.preserve_white_space.get(), options::NOBLANKS),
            (settings.recover.get(), options::RECOVER),
        ];
        for (set, flag) in flags {
            if set {
                chosen |= flag;
            }
        }
    }
    chosen
}

/// The directory new documents are relative to.
fn current_directory() -> Vec<u8> {
    let mut path = std::env::current_dir().map_or_else(|_| Vec::new(), |p| p.into_os_string().into_encoded_bytes());
    path.push(b'/');
    path
}

/// `path` made absolute; a URL stays as it is.
pub fn absolute_path(path: &[u8]) -> Vec<u8> {
    let path = path.strip_prefix(b"file://").unwrap_or(path);
    if path.starts_with(b"/") || path.windows(3).any(|w| w == b"://") {
        return path.to_vec();
    }
    let mut full = current_directory();
    full.extend_from_slice(path);
    full
}

/// `dom_get_valid_file_path`: the path to open, unless a local one is too
/// long to be expanded.
fn valid_file_path(source: &[u8]) -> Option<Vec<u8>> {
    const MAXPATHLEN: usize = 4096;
    let path = absolute_path(source);
    let local = !path.windows(3).any(|w| w == b"://");
    (!local || path.len() < MAXPATHLEN).then_some(path)
}

/// The four loading methods.
fn load_into(interp: &Interp, args: &mut Args, html: bool, file: bool) -> Result<Value> {
    let object = this_object(interp, args)?;
    let function = args.function.name.clone();
    let source = args.str(0).to_vec();
    let name = if file { "filename" } else { "source" };
    if source.is_empty() {
        return Err(interp.value_error(format!("{function}(): Argument #1 (${name}) must not be empty")));
    }
    if file && source.contains(&0) {
        return Err(interp.value_error(format!("{function}(): Argument #1 (${name}) must not contain any null bytes")));
    }
    let current = object.internal::<super::NodeObject>().map(|s| s.0.borrow().clone());
    let chosen = parse_options(current.as_ref(), args.int_or(1, 0));

    let path = match file {
        true => match valid_file_path(&source) {
            Some(path) => path,
            None => return Ok(Value::Bool(false)),
        },
        false => Vec::new(),
    };
    let streamed = file && path.windows(3).any(|w| w == b"://");
    let data = if streamed {
        match libxml::read_file(interp, &function, &path)? {
            Some(data) => Some(data),
            None => return Ok(Value::Bool(false)),
        }
    } else {
        None
    };
    let document = libxml::run(interp, &function, Report::Parser, |loader| {
        let input = match &data {
            Some(data) => Input::Text { data, url: Some(&path) },
            None if file => Input::File(&path),
            None => Input::Text { data: &source, url: None },
        };
        if html {
            blitz_libxml::parse_html(input, None, chosen, loader)
        } else {
            blitz_libxml::parse_xml(input, None, chosen, loader)
        }
    })?;
    let Some(document) = document else { return Ok(Value::Bool(false)) };
    if !file {
        document.set_url(Some(&current_directory()));
    }
    replace_document(&object, &document);
    Ok(Value::Bool(true))
}

fn load(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_into(interp, args, false, true)
}

fn load_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_into(interp, args, false, false)
}

fn load_html(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_into(interp, args, true, false)
}

fn load_html_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    load_into(interp, args, true, true)
}

/// The XML of a document or of one of its nodes.
fn xml_text(document: &Node, node: Option<&Node>, options: i64) -> Option<Vec<u8>> {
    let mut chosen = save_options::AS_XML;
    if settings(document).format_output.get() {
        chosen |= save_options::FORMAT;
    }
    if options & LIBXML_NOEMPTYTAG != 0 {
        chosen |= save_options::NO_EMPTY;
    }
    if options & LIBXML_NOXMLDECL != 0 {
        chosen |= save_options::NO_DECL;
    }
    match node {
        Some(node) => blitz_libxml::dump_xml(node, Some(b"UTF-8"), chosen),
        None => blitz_libxml::dump_xml(document, document.encoding().as_deref(), chosen),
    }
}

fn save_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = optional_node(interp, args, 0)?;
    if node.as_ref().is_some_and(|n| !n.same_document(&document)) {
        return fail(interp, &document, args, DomError::WrongDocument);
    }
    let node = node.filter(|n| !n.is_document());
    Ok(xml_text(&document, node.as_ref(), args.int_or(1, 0)).map_or(Value::Bool(false), Value::str))
}

/// Writes what `text` gives to the file of the first argument.
fn write_to(interp: &Interp, args: &mut Args, text: Option<Vec<u8>>) -> Result<Value> {
    let path = args.str(0).to_vec();
    if path.is_empty() {
        return Err(interp.value_error(format!("{}(): Argument #1 ($filename) must not be empty", args.function.name)));
    }
    let Some(text) = text else { return Ok(Value::Bool(false)) };
    let written = libxml::write_file(interp, &args.function.name, &path, &text)?;
    Ok(written.map_or(Value::Bool(false), |n| Value::Int(n as i64)))
}

fn save(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let text = xml_text(&document, None, args.int_or(1, 0));
    write_to(interp, args, text)
}

fn save_html(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = optional_node(interp, args, 0)?;
    if node.as_ref().is_some_and(|n| !n.same_document(&document)) {
        return fail(interp, &document, args, DomError::WrongDocument);
    }
    let format = settings(&document).format_output.get();
    let node = node.unwrap_or(document);
    Ok(Value::str(blitz_libxml::dump_html(&node, format)))
}

fn save_html_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let text = blitz_libxml::dump_html(&document, settings(&document).format_output.get());
    write_to(interp, args, Some(text))
}

/// A name that must be valid, for the `create` methods.
fn check_name(interp: &Interp, args: &Args, document: &Node, name: &[u8]) -> Result<Option<Value>> {
    if valid_name(name) {
        return Ok(None);
    }
    fail(interp, document, args, DomError::InvalidCharacter).map(Some)
}

fn create_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let name = args.str(0).to_vec();
    if let Some(failed) = check_name(interp, args, &document, &name)? {
        return Ok(failed);
    }
    let element = match args.non_null(1).map(|_| args.str(1)).filter(|v| !v.is_empty()) {
        Some(value) => libxml::quietly(interp, &args.function.name, || document.new_element_with(&name, &value))?,
        None => document.new_element(&name),
    };
    wrap(interp, &element)
}

fn create_element_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let uri = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let name = args.str(1).to_vec();
    let value = args.non_null(2).map(|_| args.str(2)).filter(|v| !v.is_empty());
    let (prefix, local) = match super::element::check_qualified(&uri, &name) {
        Ok(parts) => parts,
        Err(error) => return fail(interp, &document, args, error),
    };
    let element = match value {
        Some(value) => libxml::quietly(interp, &args.function.name, || document.new_element_with(local, &value))?,
        None => document.new_element(local),
    };
    if !uri.is_empty() && !super::element::put_in_namespace(&element, &element, prefix, &uri) {
        return fail(interp, &document, args, DomError::Namespace);
    }
    wrap(interp, &element)
}

fn create_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let name = args.str(0).to_vec();
    if let Some(failed) = check_name(interp, args, &document, &name)? {
        return Ok(failed);
    }
    wrap(interp, &document.new_attribute(&name, b""))
}

fn create_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let uri = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let name = args.str(1).to_vec();
    let Some(root) = document.children().into_iter().find(|n| n.kind() == NodeType::Element) else {
        interp.warning(format!("{}(): Document Missing Root Element", args.function.name))?;
        return Ok(Value::Bool(false));
    };
    let Ok((prefix, local)) = super::element::check_qualified(&uri, &name) else {
        return fail(interp, &document, args, DomError::Namespace);
    };
    let attribute = document.new_attribute(local, b"");
    // The namespace is declared on the root element.
    if !uri.is_empty() {
        let found = root.lookup_prefix(&uri);
        if &name[..] == b"xmlns" || prefix == Some(b"xml") {
            match found {
                Some(ns) => {
                    attribute.use_ns_of(&root, ns.prefix.as_deref(), &uri);
                }
                None => attribute.set_ns_kept(prefix, &uri),
            }
        } else {
            let ns = match found.filter(|ns| ns.prefix.is_some()) {
                Some(ns) => Some(ns),
                None => super::element::declare_or_default(&root, prefix.or(Some(b"default")), &uri),
            };
            let Some(ns) = ns else { return fail(interp, &document, args, DomError::Namespace) };
            attribute.use_ns_of(&root, ns.prefix.as_deref(), &uri);
        }
    }
    wrap(interp, &attribute)
}

fn create_cdata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap(interp, &document.new_cdata(&args.str(0)))
}

fn create_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap(interp, &document.new_comment(&args.str(0)))
}

fn create_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap(interp, &document.new_text(&args.str(0)))
}

fn create_fragment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap(interp, &document.new_fragment())
}

fn create_entity_reference(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let name = args.str(0).to_vec();
    if let Some(failed) = check_name(interp, args, &document, &name)? {
        return Ok(failed);
    }
    Ok(wrap_option(interp, document.new_entity_reference(&name))?)
}

fn create_pi(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let target = args.str(0).to_vec();
    if let Some(failed) = check_name(interp, args, &document, &target)? {
        return Ok(failed);
    }
    let data = args.non_null(1).map_or_else(Vec::new, |_| args.str(1).to_vec());
    wrap(interp, &document.new_pi(&target, &data))
}

fn get_element_by_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    wrap_option(interp, document.element_by_id(&args.str(0)))
}

fn get_elements_by_tag_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    super::element::get_elements_by_tag_name(interp, args)
}

fn get_elements_by_tag_name_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    super::element::get_elements_by_tag_name_ns(interp, args)
}

fn import_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = arg_node(interp, args, 0)?;
    if node.is_document() || node.kind() == NodeType::DocumentType {
        interp.warning(format!("{}(): Cannot import: Node Type Not Supported", args.function.name))?;
        return Ok(Value::Bool(false));
    }
    if node.same_document(&document) {
        return wrap(interp, &node);
    }
    let Some(copy) = node.copy_to(&document, args.bool(1)) else { return Ok(Value::Bool(false)) };
    // The copy of an attribute has lost its namespace, which is declared on
    // the root element.
    if node.kind() == NodeType::Attribute
        && copy.ns().is_none()
        && let Some(ns) = node.ns()
    {
        match document.children().into_iter().find(|n| n.kind() == NodeType::Element) {
            Some(root) => {
                let found = root.lookup_prefix(&ns.href).filter(|n| n.prefix.is_some());
                let found = found.or_else(|| super::element::declare_or_default(&root, ns.prefix.as_deref(), &ns.href));
                if let Some(found) = found {
                    copy.use_ns_of(&root, found.prefix.as_deref(), &ns.href);
                }
            }
            None => copy.set_ns_kept(ns.prefix.as_deref(), &ns.href),
        }
    }
    wrap(interp, &copy)
}

fn adopt_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let node = arg_node(interp, args, 0)?;
    if node.is_document() || matches!(node.kind(), NodeType::DocumentType | NodeType::Dtd) {
        return fail(interp, &document, args, DomError::NotSupported);
    }
    node.unlink();
    super::mutation::move_to(&node, &document);
    wrap(interp, &node)
}

fn normalize_document(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_object(interp, args)?;
    interp.call_named_method(&document, "normalize", Vec::new())?;
    Ok(Value::Null)
}

fn register_node_class(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let function = args.function.name.clone();
    let base_name = args.str(0);
    let node = interp.require_class(b"DOMNode")?;
    let Some(base) = interp.autoload_class(&base_name)?.filter(|c| interp.instance_of_name(c.id, &node.name)) else {
        return Err(interp.type_error(format!(
            "{function}(): Argument #1 ($baseClass) must be a class name derived from DOMNode, \"{}\" given",
            String::from_utf8_lossy(&base_name)
        )));
    };
    if base.is_abstract {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($baseClass) must not be an abstract class")));
    }
    let settings = settings(&document);
    if args.non_null(1).is_none() {
        settings.classes.borrow_mut().remove(&base.name.to_vec());
        return Ok(Value::Bool(true));
    }
    let extended_name = args.str(1);
    let Some(extended) = interp.autoload_class(&extended_name)?.filter(|c| interp.instance_of_name(c.id, &base.name)) else {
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
    Ok(Value::Bool(true))
}

/// The schema validation methods.
fn validate_by(interp: &Interp, args: &mut Args, relaxng: bool, file: bool) -> Result<Value> {
    let document = this_node(interp, args)?;
    let function = args.function.name.clone();
    let source = args.str(0).to_vec();
    let name = if file { "filename" } else { "source" };
    if source.is_empty() {
        return Err(interp.value_error(format!("{function}(): Argument #1 (${name}) must not be empty")));
    }
    if file && source.contains(&0) {
        return Err(interp.value_error(format!("{function}(): Argument #1 (${name}) must not contain any null bytes")));
    }
    let create = !relaxng && args.int_or(1, 0) & LIBXML_SCHEMA_CREATE != 0;
    let what = if relaxng { "RelaxNG" } else { "Schema" };
    let path = match file {
        true => match valid_file_path(&source) {
            Some(path) => path,
            None => {
                interp.warning(format!("{function}(): Invalid {what} file source"))?;
                return Ok(Value::Bool(false));
            }
        },
        false => Vec::new(),
    };
    // What the parser of the schema's XML says is printed as the library
    // prints it, with the input around the place.
    let relink = super::modern::is_modern(&document);
    let valid = libxml::run(interp, &function, Report::Reader, |loader| {
        let schema = if file { Source::Url(&path) } else { Source::Text(&source) };
        if relaxng {
            blitz_libxml::validate_relaxng(&document, schema, relink, loader)
        } else {
            blitz_libxml::validate_schema(&document, schema, create, relink, loader)
        }
    })?;
    if valid.is_none() {
        interp.warning(format!("{function}(): Invalid {what}"))?;
    }
    Ok(Value::Bool(valid == Some(true)))
}

fn schema_validate(interp: &Interp, args: &mut Args) -> Result<Value> {
    validate_by(interp, args, false, true)
}

fn schema_validate_source(interp: &Interp, args: &mut Args) -> Result<Value> {
    validate_by(interp, args, false, false)
}

fn relaxng_validate(interp: &Interp, args: &mut Args) -> Result<Value> {
    validate_by(interp, args, true, true)
}

fn relaxng_validate_source(interp: &Interp, args: &mut Args) -> Result<Value> {
    validate_by(interp, args, true, false)
}

fn validate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let function = args.function.name.clone();
    let relink = super::modern::is_modern(&document);
    let valid = libxml::run(interp, &function, Report::Plain, |loader| {
        blitz_libxml::validate_dtd(&document, relink, loader)
    })?;
    Ok(Value::Bool(valid))
}

fn xinclude(interp: &Interp, args: &mut Args) -> Result<Value> {
    let document = this_node(interp, args)?;
    let function = args.function.name.clone();
    let given = args.int_or(0, 0);
    let Ok(chosen) = i32::try_from(given) else {
        if super::modern::is_modern(&document) {
            return Err(interp.value_error(format!("{function}(): Argument #1 ($options) is too large")));
        }
        interp.warning(format!("{function}(): Invalid flags"))?;
        return Ok(Value::Bool(false));
    };
    super::strip_include_references(&document);
    let count = libxml::run(interp, &function, Report::Parser, |loader| {
        blitz_libxml::xinclude(&document, chosen, loader)
    })?;
    Ok(if count == 0 { Value::Bool(false) } else { Value::Int(i64::from(count)) })
}

fn append_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    let fragment = this_node(interp, args)?;
    let text = args.str(0).to_vec();
    if settings(&fragment).hidden.get() {
        return fail(interp, &fragment, args, DomError::NoModificationAllowed);
    }
    let function = args.function.name.clone();
    let parsed = libxml::run(interp, &function, Report::Parser, |_| {
        blitz_libxml::parse_fragment(&fragment.document(), &text)
    })?;
    let Some(nodes) = parsed else { return Ok(Value::Bool(false)) };
    for node in nodes {
        fragment.insert(&node, None);
    }
    Ok(Value::Bool(true))
}

fn create_document(interp: &Interp, args: &mut Args) -> Result<Value> {
    let uri = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let name = args.non_null(1).map_or_else(Vec::new, |_| args.str(1).to_vec());
    let doctype = optional_node(interp, args, 2)?;
    if doctype.as_ref().is_some_and(|d| !settings(d).hidden.get()) {
        return Err(super::exception(interp, DomError::WrongDocument));
    }
    let document = Node::new_document(b"1.0");
    if let Some(doctype) = doctype {
        super::mutation::move_to(&doctype, &document);
        document.insert(&doctype, None);
    }
    if !name.is_empty() {
        let (prefix, local) = super::element::check_qualified(&uri, &name).map_err(|e| super::exception(interp, e))?;
        let element = document.new_element(local);
        document.insert(&element, None);
        if !uri.is_empty() && !super::element::put_in_namespace(&element, &element, prefix, &uri) {
            return Err(super::exception(interp, DomError::Namespace));
        }
    } else if !uri.is_empty() {
        return Err(super::exception(interp, DomError::Namespace));
    }
    wrap(interp, &document)
}

fn create_document_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    if name.is_empty() {
        return Err(interp.value_error(format!("{}(): Argument #1 ($qualifiedName) must not be empty", args.function.name)));
    }
    if name.windows(3).any(|w| w == b"%00") {
        interp.warning(format!("{}(): URI must not contain percent-encoded NUL bytes", args.function.name))?;
        return Ok(Value::Bool(false));
    }
    // Of a URI such as `urn:name` the part after the scheme is the name.
    let local = match name.iter().position(|&b| b == b':') {
        Some(colon)
            if name[0].is_ascii_alphabetic()
                && name[..colon].iter().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(b))
                && name.get(colon + 1).is_some_and(|&b| b != b'/')
                && !name.contains(&b' ') =>
        {
            let opaque = &name[colon + 1..];
            if opaque.contains(&b':') {
                return Err(super::exception(interp, DomError::Namespace));
            }
            opaque
        }
        _ => &name[..],
    };
    let public = args.non_null(1).map_or_else(Vec::new, |_| args.str(1).to_vec());
    let system = args.non_null(2).map_or_else(Vec::new, |_| args.str(2).to_vec());
    let doctype = without_document().new_doctype(local, &public, &system);
    wrap_option(interp, doctype)
}
