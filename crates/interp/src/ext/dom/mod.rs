//! The dom extension on libxml2. The classes are declared in PHP
//! (`dom.php`), with virtual properties and methods that are implemented here.
//!
//! A node has at most one object at a time: the node's handle remembers it,
//! so the same node is the same object. An object keeps its node, and the
//! node keeps its document.

pub(crate) mod callbacks;
mod chardata;
mod collections;
mod document;
mod element;
pub mod modern;
mod mutation;
mod node;
mod properties;
mod xpath;

pub use document::absolute_path;
pub use xpath::namespaces_in_scope;

use crate::builtin::{declared, Args, Builtin, Handler, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType, Ns};
use blitz_runtime::object::WeakObject;
use blitz_runtime::{Array, Key, Object, Str, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("dom.php");

pub const XML_NAMESPACE: &[u8] = b"http://www.w3.org/XML/1998/namespace";
pub const XMLNS_NAMESPACE: &[u8] = b"http://www.w3.org/2000/xmlns/";

/// The codes of `DOMException`.
#[derive(Clone, Copy)]
pub enum DomError {
    IndexSize = 1,
    HierarchyRequest = 3,
    WrongDocument = 4,
    InvalidCharacter = 5,
    NoModificationAllowed = 7,
    NotFound = 8,
    NotSupported = 9,
    InuseAttribute = 10,
    InvalidState = 11,
    Syntax = 12,
    InvalidModification = 13,
    Namespace = 14,
}

impl DomError {
    fn message(self) -> &'static str {
        match self {
            DomError::IndexSize => "Index Size Error",
            DomError::HierarchyRequest => "Hierarchy Request Error",
            DomError::WrongDocument => "Wrong Document Error",
            DomError::InvalidCharacter => "Invalid Character Error",
            DomError::NoModificationAllowed => "No Modification Allowed Error",
            DomError::NotFound => "Not Found Error",
            DomError::NotSupported => "Not Supported Error",
            DomError::InuseAttribute => "In Use Attribute Error",
            DomError::InvalidState => "Invalid State Error",
            DomError::Syntax => "Syntax Error",
            DomError::InvalidModification => "Invalid Modification Error",
            DomError::Namespace => "Namespace Error",
        }
    }
}

/// What a `DOMDocument` object keeps with its document.
#[derive(Clone)]
pub struct Settings {
    pub format_output: Cell<bool>,
    pub preserve_white_space: Cell<bool>,
    pub recover: Cell<bool>,
    pub substitute_entities: Cell<bool>,
    pub strict_error_checking: Cell<bool>,
    pub validate_on_parse: Cell<bool>,
    pub resolve_externals: Cell<bool>,
    /// The holder of nodes made with `new`, which have no document.
    pub hidden: Cell<bool>,
    /// A document of the `Dom` namespace.
    pub modern: Cell<bool>,
    /// A document that has had a `DOM` object.
    pub classic: Cell<bool>,
    /// An HTML document without a doctype that asks for the standard rules.
    pub quirks: Cell<bool>,
    /// The `implementation` of such a document, made on first use.
    pub implementation: RefCell<Option<Object>>,
    /// `registerNodeClass`: the class to use instead of each base class.
    pub classes: RefCell<HashMap<Vec<u8>, Str>>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            format_output: Cell::new(false),
            preserve_white_space: Cell::new(true),
            recover: Cell::new(false),
            substitute_entities: Cell::new(false),
            strict_error_checking: Cell::new(true),
            validate_on_parse: Cell::new(false),
            resolve_externals: Cell::new(false),
            hidden: Cell::new(false),
            modern: Cell::new(false),
            classic: Cell::new(false),
            quirks: Cell::new(false),
            implementation: RefCell::default(),
            classes: RefCell::default(),
        }
    }
}

pub fn settings(node: &Node) -> Rc<Settings> {
    node.document_data::<Settings>()
}

/// The state of a `DOMNode` object.
pub struct NodeObject(
    pub RefCell<Node>,
    /// The `classList` object, once made.
    pub RefCell<Option<Object>>,
    /// The `children` object, once made.
    pub RefCell<Option<Object>>,
);

impl Drop for NodeObject {
    /// PHP frees a detached subtree with the last object of its root, which
    /// leaves the nodes below that still have objects on their own.
    fn drop(&mut self) {
        let node = self.0.get_mut();
        if !node.is_document() && node.parent().is_none() {
            release(node);
        }
    }
}

/// `dom_remove_attribute`: an attribute without an object is freed, which
/// takes the children that have objects off it.
fn drop_attribute(attribute: &Node) {
    attribute.unlink();
    if existing(attribute).is_none() {
        release(attribute);
    }
}

/// `dom_xinclude_strip_fallback_references`: XInclude replaces its `include`
/// elements, so the objects of what is in one stand for nothing afterwards.
fn strip_include_references(node: &Node) {
    for child in node.children() {
        let include = child.name() == b"include"
            && child.ns().is_some_and(|ns| {
                ns.href == b"http://www.w3.org/2001/XInclude" || ns.href == b"http://www.w3.org/2003/XInclude"
            });
        if include {
            strip_references(&child);
        } else {
            strip_include_references(&child);
        }
    }
}

fn strip_references(node: &Node) {
    for child in node.attributes().into_iter().chain(node.children()) {
        strip_references(&child);
    }
    if let Some(object) = existing(node) {
        object.set_internal(Rc::new(()));
        *node.user_data().borrow_mut() = None;
    }
}

fn release(node: &Node) {
    for child in node.attributes().into_iter().chain(node.children()) {
        if existing(&child).is_some() {
            child.unlink();
        } else {
            release(&child);
        }
    }
}

/// The state of a `DOMNameSpaceNode` object: a declaration, seen from the
/// element it is in scope for.
pub struct NsObject {
    pub ns: Ns,
    pub parent: Node,
}

pub fn class_name_of(node: &Node) -> &'static str {
    match node.kind() {
        NodeType::Element => "DOMElement",
        NodeType::Attribute => "DOMAttr",
        NodeType::Text => "DOMText",
        NodeType::CData => "DOMCdataSection",
        NodeType::EntityRef => "DOMEntityReference",
        NodeType::Entity | NodeType::EntityDecl => "DOMEntity",
        NodeType::Pi => "DOMProcessingInstruction",
        NodeType::Comment => "DOMComment",
        NodeType::Document | NodeType::HtmlDocument => "DOMDocument",
        NodeType::DocumentType | NodeType::Dtd => "DOMDocumentType",
        NodeType::Fragment => "DOMDocumentFragment",
        NodeType::Notation => "DOMNotation",
        _ => "DOMNode",
    }
}

/// The object standing for the node, if there is one now.
fn existing(node: &Node) -> Option<Object> {
    node.user_data().borrow().as_ref()?.downcast_ref::<WeakObject>()?.upgrade()
}

/// Whether an object stands for a node below `node`.
pub fn held_below(node: &Node) -> bool {
    node.children().into_iter().any(|child| existing(&child).is_some() || held_below(&child))
}

/// Makes `object` stand for `node`.
pub fn attach(object: &Object, node: &Node) {
    let settings = settings(node);
    if !settings.modern.get() {
        settings.classic.set(true);
    }
    object.set_internal(Rc::new(NodeObject(RefCell::new(node.clone()), RefCell::default(), RefCell::default())));
    *node.user_data().borrow_mut() = Some(Box::new(object.downgrade()));
}

/// The object for a node.
pub fn wrap(interp: &Interp, node: &Node) -> Result<Value> {
    if let Some(object) = existing(node) {
        return Ok(Value::Object(object));
    }
    let base = if modern::is_modern(node) { modern::class_name(node) } else { class_name_of(node) };
    let registered = settings(node).classes.borrow().get(base.as_bytes()).cloned();
    let class = registered.as_ref().map_or(base.as_bytes(), |c| c.as_slice());
    let object = interp.new_internal_object(class)?;
    attach(&object, node);
    Ok(Value::Object(object))
}

pub fn wrap_option(interp: &Interp, node: Option<Node>) -> Result<Value> {
    match node {
        Some(node) => wrap(interp, &node),
        None => Ok(Value::Null),
    }
}

pub fn this_object(interp: &Interp, args: &Args) -> Result<Object> {
    args.this.clone().ok_or_else(|| interp.error(format!("Non-static method {}() cannot be called statically", args.function.name)))
}

pub fn node_of(interp: &Interp, object: &Object) -> Result<Node> {
    match object.internal::<NodeObject>() {
        Some(state) => Ok(state.0.borrow().clone()),
        None => Err(interp.error(format!("Couldn't fetch {}", String::from_utf8_lossy(&object.class_name())))),
    }
}

/// The node of `$this`.
pub fn this_node(interp: &Interp, args: &Args) -> Result<Node> {
    let object = this_object(interp, args)?;
    node_of(interp, &object)
}

/// The node of an argument that the signature has checked to be a node.
pub fn arg_node(interp: &Interp, args: &Args, index: usize) -> Result<Node> {
    match args.object(index) {
        Some(object) => node_of(interp, &object),
        None => Err(interp.type_error(format!(
            "{}(): Argument #{} must be of type DOMNode, {} given",
            args.function.name,
            index + 1,
            args.get(index).type_name()
        ))),
    }
}

/// An optional node argument.
pub fn optional_node(interp: &Interp, args: &Args, index: usize) -> Result<Option<Node>> {
    match args.object(index) {
        Some(object) => node_of(interp, &object).map(Some),
        None => Ok(None),
    }
}

pub fn exception(interp: &Interp, error: DomError) -> Unwind {
    crate::ext::libxml::exception_with_code(interp, "DOMException", error.message(), error as i64)
}

/// A DOM error: an exception, or with `strictErrorChecking` off a warning and
/// false.
pub fn fail(interp: &Interp, node: &Node, args: &Args, error: DomError) -> Result<Value> {
    fail_with(interp, node, args, error, error.message())
}

pub fn fail_with(interp: &Interp, node: &Node, args: &Args, error: DomError, message: &str) -> Result<Value> {
    if settings(node).strict_error_checking.get() {
        return Err(crate::ext::libxml::exception_with_code(interp, "DOMException", message, error as i64));
    }
    interp.warning(format!("{}(): {message}", args.function.name))?;
    Ok(Value::Bool(false))
}

/// The name with its prefix, as `nodeName` of an element gives it.
pub fn qualified_name(node: &Node) -> Vec<u8> {
    match node.ns().and_then(|ns| ns.prefix) {
        Some(mut name) => {
            name.push(b':');
            name.extend(node.name());
            name
        }
        None => node.name(),
    }
}

/// `prefix:local` in its two parts.
pub fn split_name(name: &[u8]) -> (Option<&[u8]>, &[u8]) {
    match name.iter().position(|&b| b == b':') {
        Some(colon) if colon > 0 && colon + 1 < name.len() => (Some(&name[..colon]), &name[colon + 1..]),
        _ => (None, name),
    }
}

pub fn string_or_null(text: Option<Vec<u8>>) -> Value {
    text.map_or(Value::Null, Value::str)
}

/// The one function of the extension. Without SimpleXML only a node of a
/// document can be given.
pub fn register(table: &mut Table) {
    table.add("dom_import_simplexml", import_simplexml);
    table.add("Dom\\import_simplexml", modern::import_simplexml);
}

fn import_simplexml(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(node) = args.object(0).and_then(|object| crate::ext::simplexml::node_of(&object))
        && matches!(node.kind(), NodeType::Element | NodeType::Attribute)
    {
        if settings(&node).modern.get() {
            return Err(interp.type_error("dom_import_simplexml(): Argument #1 ($node) must not be already imported as a Dom\\Node"));
        }
        return wrap(interp, &node);
    }
    if let Some(object) = args.object(0)
        && let Some(state) = object.internal::<NodeObject>()
        && matches!(state.0.borrow().kind(), NodeType::Element | NodeType::Attribute)
    {
        return Ok(Value::Object(object));
    }
    Err(interp.type_error("dom_import_simplexml(): Argument #1 ($node) is not a valid node type"))
}

/// Whether `$object[$key]` reads from the object itself: the node lists.
pub fn has_dimensions(object: &Object) -> bool {
    object.internal::<collections::List>().is_some() || object.internal::<modern::Tokens>().is_some()
}

/// The error of `$list[]` for the lists and sets of the `Dom` namespace.
pub fn append_error(interp: &Interp, object: &Object) -> Option<Unwind> {
    if !strict_offsets(object) {
        return None;
    }
    let class = object.class_name();
    Some(interp.error(format!("Cannot append to {}", String::from_utf8_lossy(&class))))
}

/// The error of `$list[][...]` for the node lists of the old classes.
pub fn without_offset_error(interp: &Interp, object: &Object) -> Option<Unwind> {
    object.internal::<collections::List>()?;
    let class = object.class_name();
    Some(interp.error(format!("Cannot access {} without offset", String::from_utf8_lossy(&class))))
}

/// Whether an object is one of the `Dom` namespace, which takes only some
/// kinds of offset.
fn strict_offsets(object: &Object) -> bool {
    has_dimensions(object) && object.class_name().starts_with(b"Dom\\")
}

/// `$list[$key]`, for the node lists, which do not implement ArrayAccess.
pub fn read_dimension(interp: &Interp, object: &Object, key: &Value) -> Result<Option<Value>> {
    if strict_offsets(object) {
        check_offset(interp, object, key, false)?;
    }
    if let Some(list) = object.internal::<collections::List>() {
        return list.dimension(interp, key).map(Some);
    }
    match object.internal::<modern::Tokens>() {
        Some(tokens) => modern::token_at(interp, &tokens, key).map(Some),
        None => Ok(None),
    }
}

/// An array or object is no offset at all, and some lists take no names.
pub fn check_offset(interp: &Interp, object: &Object, key: &Value, isset: bool) -> Result<()> {
    if !strict_offsets(object) {
        return Ok(());
    }
    // Neither a set of tokens nor a `NodeList` can be asked by name.
    let no_name = (object.internal::<modern::Tokens>().is_some() || object.class_name().as_slice() == b"Dom\\NodeList")
        && matches!(key, Value::String(s) if !matches!(Key::from_str_value(s), Key::Int(_)));
    let number_or_name = matches!(key, Value::Int(_) | Value::Float(_) | Value::String(_));
    // A set of tokens takes booleans and resources too.
    let taken = match object.internal::<modern::Tokens>() {
        Some(_) => !matches!(key, Value::Array(_) | Value::Object(_)),
        None => number_or_name,
    };
    if !no_name && taken {
        return Ok(());
    }
    let kind = match key {
        Value::Bool(_) => "bool".into(),
        key => key.type_name(),
    };
    let message = match isset {
        true => format!("Cannot access offset of type {kind} in isset or empty"),
        false => format!("Cannot access offset of type {kind} on {}", String::from_utf8_lossy(&object.class_name())),
    };
    Err(interp.type_error(message))
}

/// What `var_dump` shows of a DOM object: its properties, those of its own
/// class before those of the parents, with objects left out.
pub fn debug_properties(interp: &Interp, object: &Object) -> Result<Option<Array>> {
    let ours = object.internal::<NodeObject>().is_some()
        || object.internal::<NsObject>().is_some()
        || object.internal::<collections::List>().is_some()
        || object.internal::<modern::Tokens>().is_some()
        || object.internal::<xpath::XPathObject>().is_some();
    if !ours {
        return Ok(None);
    }
    let mut shown = object.props.borrow().clone();
    // `dom_node_owner_document_read` fails for a node without a document,
    // which leaves the property out.
    let without_document =
        object.internal::<NodeObject>().is_some_and(|state| {
            let node = state.0.borrow();
            !node.is_document() && settings(&node).hidden.get()
        });
    let mut class = Some(interp.class_of(object));
    while let Some(current) = class {
        if current.internal {
            for (name, info) in &current.properties {
                if info.class_id != current.id || info.is_static || !info.is_virtual
                    || without_document && &name[..] == b"ownerDocument"
                {
                    continue;
                }
                let name = String::from_utf8_lossy(name).into_owned();
                let value = match properties::read(interp, object, &name) {
                    Ok(Value::Object(_)) => Value::from("(object value omitted)"),
                    Ok(value) => value,
                    Err(_) => continue,
                };
                shown.set_str(&name, value);
            }
        }
        class = current.parent.clone();
    }
    Ok(Some(shown))
}

/// Registers the methods of one class.
pub(super) struct Methods<'a>(&'a mut IndexMap<String, Rc<Builtin>>);

impl Methods<'_> {
    pub fn add(&mut self, classes: &[&str], name: &str, handler: Handler) {
        for class in classes {
            let full = format!("{class}::{name}");
            self.0.insert(full.clone(), Rc::new(declared(&full, handler)));
        }
    }
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut methods = Methods(table);
    properties::methods(&mut methods);
    node::methods(&mut methods);
    mutation::methods(&mut methods);
    element::methods(&mut methods);
    chardata::methods(&mut methods);
    document::methods(&mut methods);
    collections::methods(&mut methods);
    xpath::methods(&mut methods);
    modern::methods(&mut methods);
}
