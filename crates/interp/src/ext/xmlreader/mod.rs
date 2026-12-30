//! The xmlreader extension on libxml2's text reader. The methods are declared
//! in PHP (`xmlreader.php`); the properties are read from the reader when they
//! are asked for.
//!
//! Behaviour follows php-src ext/xmlreader (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod open;
mod properties;

pub use properties::{debug_properties, dump_failure, property, refuse_change};

use crate::builtin::{declared, Args, Builtin};
use crate::control::Result;
use crate::ext::dom;
use crate::ext::libxml::{self, Report};
use crate::ext::optional::Extension;
use crate::ext::standard::file::read_resource;
use crate::interp::Interp;
use blitz_libxml::{Attribute, Content, Loader, Node, Reader, ReaderSource};
use blitz_runtime::{Object, Resource, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "xmlreader",
    listed: true,
    functions: |_| {},
    methods,
    prelude: include_str!("xmlreader.php"),
    constants: "",
    ini: &[],
    owns: |_| false,
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// Where the rest of the document comes from.
enum Input {
    /// The reader holds all of it.
    Memory,
    /// The script's own stream, or that of a file or URL the reader opened.
    Resource(Rc<Resource>),
}

struct Open {
    reader: Reader,
    input: Input,
}

/// The state of an `XMLReader` object; empty until opened and after `close`.
#[derive(Default)]
struct ReaderObject(RefCell<Option<Open>>);

fn state_of(object: &Object) -> Option<Rc<ReaderObject>> {
    object.internal::<ReaderObject>()
}

fn this(interp: &Interp, args: &Args) -> Result<Object> {
    dom::this_object(interp, args)
}

/// Runs `operation` on the reader without letting it read; `None` when there
/// is no reader.
fn with<T>(interp: &Interp, args: &Args, operation: impl FnOnce(&mut Reader) -> T) -> Result<Option<T>> {
    let state = state_of(&this(interp, args)?);
    Ok(state.and_then(|state| state.0.try_borrow_mut().ok()?.as_mut().map(|open| operation(&mut open.reader))))
}

/// Runs `operation`, which may read more of the input, load external
/// resources and report errors; `None` when there is no reader.
fn feeding<T>(
    interp: &Interp,
    args: &Args,
    operation: impl FnOnce(&mut Reader, &mut ReaderSource<'_>, &mut Loader<'_>) -> T,
) -> Result<Option<T>> {
    let Some(state) = state_of(&this(interp, args)?) else { return Ok(None) };
    let Ok(mut open) = state.0.try_borrow_mut() else { return Ok(None) };
    let Some(open) = open.as_mut() else { return Ok(None) };
    let function = args.function.name.clone();
    let Open { reader, input } = open;
    let mut thrown = None;
    let mut source = |buffer: &mut [u8]| {
        let data = match input {
            Input::Memory => Some(Vec::new()),
            Input::Resource(resource) => {
                match read_resource(interp, &function, Some(resource.clone()), buffer.len()) {
                    Ok(data) => data,
                    Err(unwind) => {
                        thrown.get_or_insert(unwind);
                        None
                    }
                }
            }
        }?;
        let length = data.len().min(buffer.len());
        buffer[..length].copy_from_slice(&data[..length]);
        Some(length)
    };
    let result = libxml::run(interp, &args.function.name, Report::Reader, |loader| operation(reader, &mut source, loader))?;
    match thrown {
        Some(unwind) => Err(unwind),
        None => Ok(Some(result)),
    }
}

fn argument_error(interp: &Interp, args: &Args, index: usize, name: &str, what: &str) -> crate::control::Unwind {
    interp.value_error(format!("{}(): Argument #{} (${name}) {what}", args.function.name, index + 1))
}

/// A string argument that must say something.
fn named(interp: &Interp, args: &Args, index: usize, name: &str) -> Result<Vec<u8>> {
    let text = args.str(index).to_vec();
    if text.is_empty() {
        return Err(argument_error(interp, args, index, name, "must not be empty"));
    }
    Ok(text)
}

fn optional_string(value: Option<Vec<u8>>) -> Value {
    value.map_or(Value::Null, Value::str)
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(state) = state_of(&this(interp, args)?)
        && let Ok(mut open) = state.0.try_borrow_mut()
    {
        *open = None;
    }
    Ok(Value::Bool(true))
}

fn get_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = named(interp, args, 0, "name")?;
    let found = with(interp, args, |r| r.attribute(Attribute::Name(&name)))?;
    Ok(optional_string(found.flatten()))
}

fn get_attribute_no(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.int(0) as i32;
    let found = with(interp, args, |r| r.attribute(Attribute::Number(number)))?;
    Ok(optional_string(found.flatten()))
}

fn get_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = named(interp, args, 0, "name")?;
    let uri = named(interp, args, 1, "namespace")?;
    let found = with(interp, args, |r| r.attribute(Attribute::Namespaced(&name, &uri)))?;
    Ok(optional_string(found.flatten()))
}

fn lookup_namespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let prefix = named(interp, args, 0, "prefix")?;
    let found = with(interp, args, |r| r.lookup_namespace(&prefix))?;
    Ok(optional_string(found.flatten()))
}

fn move_to_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = named(interp, args, 0, "name")?;
    let moved = with(interp, args, |r| r.move_to(Attribute::Name(&name)))?;
    Ok(Value::Bool(moved == Some(true)))
}

fn move_to_attribute_no(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.int(0) as i32;
    let moved = with(interp, args, |r| r.move_to(Attribute::Number(number)))?;
    Ok(Value::Bool(moved == Some(true)))
}

fn move_to_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = named(interp, args, 0, "name")?;
    let uri = named(interp, args, 1, "namespace")?;
    let moved = with(interp, args, |r| r.move_to(Attribute::Namespaced(&name, &uri)))?;
    Ok(Value::Bool(moved == Some(true)))
}

fn move_to_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(with(interp, args, Reader::move_to_element)? == Some(true)))
}

fn move_to_first_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(with(interp, args, Reader::move_to_first_attribute)? == Some(true)))
}

fn move_to_next_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(with(interp, args, Reader::move_to_next_attribute)? == Some(true)))
}

fn is_valid(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(with(interp, args, |r| r.is_valid())? == Some(true)))
}

fn parser_property(interp: &Interp, args: &Args, value: Option<bool>) -> Result<Value> {
    let property = args.int(0) as i32;
    let found = with(interp, args, |r| match value {
        Some(value) => r.set_property(property, value).then_some(true),
        None => r.property(property),
    })?;
    match found {
        None => Err(interp.error("Cannot access parser properties before loading data")),
        Some(None) => Err(argument_error(interp, args, 0, "property", "must be a valid parser property")),
        Some(Some(value)) => Ok(Value::Bool(value)),
    }
}

fn get_parser_property(interp: &Interp, args: &mut Args) -> Result<Value> {
    parser_property(interp, args, None)
}

fn set_parser_property(interp: &Interp, args: &mut Args) -> Result<Value> {
    parser_property(interp, args, Some(args.bool(1)))
}

fn loading_first(interp: &Interp) -> crate::control::Unwind {
    interp.error("Data must be loaded before reading")
}

fn read(interp: &Interp, args: &mut Args) -> Result<Value> {
    match feeding(interp, args, |r, source, loader| r.read(source, loader))? {
        Some(result) => Ok(Value::Bool(result == 1)),
        None => Err(loading_first(interp)),
    }
}

fn next(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.non_null(0).map(|_| args.str(0).to_vec());
    let found = feeding(interp, args, |r, source, loader| {
        let mut result = r.next(source, loader);
        while let Some(name) = &name
            && result == 1
            && r.text(blitz_libxml::Text::LocalName) != *name
        {
            result = r.next(source, loader);
        }
        result
    })?;
    match found {
        Some(result) => Ok(Value::Bool(result == 1)),
        None => Err(loading_first(interp)),
    }
}

fn content(interp: &Interp, args: &Args, which: Content) -> Result<Value> {
    let text = feeding(interp, args, |r, source, loader| r.content(which, source, loader))?;
    Ok(Value::str(text.flatten().unwrap_or_default()))
}

fn read_inner_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    content(interp, args, Content::InnerXml)
}

fn read_outer_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    content(interp, args, Content::OuterXml)
}

fn read_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    content(interp, args, Content::String)
}

fn expand(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(node) = args.object(0)
        && dom::node_of(interp, &node).is_err()
    {
        let class = String::from_utf8_lossy(&node.class_name()).into_owned();
        interp.warning(format!("{}(): Couldn't fetch {class}", args.function.name))?;
        return Ok(Value::Bool(false));
    }
    let base = dom::optional_node(interp, args, 0)?;
    // Without a base node the copy has no document that the script sees.
    let document = match &base {
        Some(node) => node.document(),
        None => {
            let document = Node::new_document(b"1.0");
            dom::settings(&document).hidden.set(true);
            document
        }
    };
    match feeding(interp, args, |r, source, loader| r.expand(&document, source, loader))? {
        None => Err(interp.error("Data must be loaded before expanding")),
        Some(None) => {
            interp.warning(format!("{}(): An Error Occurred while expanding", args.function.name))?;
            Ok(Value::Bool(false))
        }
        Some(Some(None)) => {
            interp.notice(format!("{}(): Cannot expand this node type", args.function.name))?;
            Ok(Value::Bool(false))
        }
        Some(Some(Some(node))) => dom::wrap(interp, &node),
    }
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: &str, handler| {
        let full = format!("XMLReader::{name}");
        table.insert(full.clone(), Rc::new(declared(&full, handler)));
    };
    add("close", close);
    add("getAttribute", get_attribute);
    add("getAttributeNo", get_attribute_no);
    add("getAttributeNs", get_attribute_ns);
    add("getParserProperty", get_parser_property);
    add("isValid", is_valid);
    add("lookupNamespace", lookup_namespace);
    add("moveToAttribute", move_to_attribute);
    add("moveToAttributeNo", move_to_attribute_no);
    add("moveToAttributeNs", move_to_attribute_ns);
    add("moveToElement", move_to_element);
    add("moveToFirstAttribute", move_to_first_attribute);
    add("moveToNextAttribute", move_to_next_attribute);
    add("read", read);
    add("next", next);
    add("open", open::open);
    add("fromUri", open::from_uri);
    add("fromStream", open::from_stream);
    add("readInnerXml", read_inner_xml);
    add("readOuterXml", read_outer_xml);
    add("readString", read_string);
    add("setSchema", open::set_schema);
    add("setParserProperty", set_parser_property);
    add("setRelaxNGSchema", open::set_relaxng_schema);
    add("setRelaxNGSchemaSource", open::set_relaxng_schema_source);
    add("XML", open::xml);
    add("fromString", open::from_string);
    add("expand", expand);
}
