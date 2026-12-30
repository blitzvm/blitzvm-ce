//! `DOMNodeList` and `DOMNamedNodeMap`. They are live: what was found in a
//! tree is kept until the document changes, as `cache_tag` does in php_dom.h.

use super::modern::{has_class, find_named, in_html_document, is_html_element, is_modern};
use super::{this_object, wrap, wrap_option, Methods, NodeObject};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType, Stamp};
use blitz_runtime::{Object, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// Which namespace elements found by tag name must be in.
pub enum NsFilter {
    /// The name is the one written, prefix included.
    Written,
    Any,
    Uri(Vec<u8>),
    /// The written name, for HTML elements in an HTML document in lower case.
    Html,
    /// Elements with all of these classes.
    Classes(Vec<Vec<u8>>),
    /// The element children only.
    ChildElements,
}

fn node_of_object(object: &Object) -> Option<Node> {
    Some(object.internal::<NodeObject>()?.0.borrow().clone())
}

/// The nodes last found for a list, and when.
#[derive(Default)]
pub struct Found(RefCell<Option<(Stamp, Rc<Vec<Node>>)>>);

impl Found {
    /// What `find` gives for the tree around `root`.
    fn below(&self, root: &Node, find: impl FnOnce() -> Vec<Node>) -> Rc<Vec<Node>> {
        if let Some((stamp, nodes)) = &*self.0.borrow()
            && root.unchanged_since(stamp)
        {
            return nodes.clone();
        }
        let stamp = root.stamp();
        let nodes = Rc::new(find());
        self.0.replace(Some((stamp, nodes.clone())));
        nodes
    }
}

pub enum List {
    Children(Node, Found),
    /// The elements below `root` with a tag name. The object is held, not its
    /// node: a document that is loaded again has another.
    Tagged { root: Object, uri: NsFilter, local: Vec<u8>, found: Found },
    /// What a query found.
    Fixed(Vec<Value>),
    Attributes(Node),
    /// The entities of a doctype, or its notations.
    Declarations(Node, bool),
}

impl List {
    pub fn object(interp: &Interp, list: List) -> Result<Value> {
        let modern = match &list {
            List::Children(node, _) | List::Attributes(node) | List::Declarations(node, _) => is_modern(node),
            List::Tagged { root, .. } => node_of_object(root).is_some_and(|root| is_modern(&root)),
            List::Fixed(_) => false,
        };
        let class: &[u8] = match (&list, modern) {
            (List::Attributes(_) | List::Declarations(..), false) => b"DOMNamedNodeMap",
            (_, false) => b"DOMNodeList",
            (List::Attributes(_), true) => b"Dom\\NamedNodeMap",
            (_, true) => b"Dom\\NodeList",
        };
        List::object_as(interp, list, class)
    }

    /// The elements below `root` with a tag name.
    pub fn tagged(interp: &Interp, root: &Node, uri: NsFilter, local: Vec<u8>) -> Result<List> {
        let Value::Object(root) = wrap(interp, root)? else { unreachable!("a node has an object") };
        Ok(List::Tagged { root, uri, local, found: Found::default() })
    }

    pub fn object_as(interp: &Interp, list: List, class: &[u8]) -> Result<Value> {
        let object = interp.new_internal_object(class)?;
        object.set_internal(Rc::new(list));
        Ok(Value::Object(object))
    }

    pub fn children(node: &Node) -> List {
        List::Children(node.clone(), Found::default())
    }

    pub fn nodes(&self) -> Rc<Vec<Node>> {
        match self {
            List::Children(node, found) => found.below(node, || match node.kind() {
                // A reference lists its declaration, which it does not own.
                NodeType::EntityRef => node.first_child().into_iter().collect(),
                _ => node.children(),
            }),
            List::Attributes(node) => Rc::new(node.attributes()),
            List::Declarations(doctype, notations) => Rc::new(doctype.declared(*notations)),
            List::Fixed(_) => Rc::default(),
            List::Tagged { root, uri, local, found } => match node_of_object(root) {
                Some(root) => found.below(&root, || tagged_below(&root, uri, local)),
                None => Rc::default(),
            },
        }
    }

    pub fn len(&self) -> usize {
        match self {
            List::Fixed(values) => values.len(),
            _ => self.nodes().len(),
        }
    }

    /// The node `foreach` goes to after `node`. The child nodes and the
    /// attributes follow the node's own sibling, so removing it ends the loop.
    pub fn next(&self, interp: &Interp, node: &Node, index: i64) -> Result<Value> {
        match self {
            List::Children(..) | List::Attributes(_) => wrap_option(interp, node.next_sibling()),
            _ => self.item(interp, index),
        }
    }

    /// `$list[$key]`: by position, or in a map by name.
    pub fn dimension(&self, interp: &Interp, key: &Value) -> Result<Value> {
        // A map of the `Dom` namespace folds case as `getNamedItem` does.
        if let (List::Attributes(element), Value::String(name)) = (self, key)
            && is_modern(element)
            && blitz_runtime::numeric::parse(name).is_none()
        {
            return wrap_option(interp, crate::ext::dom::modern::attribute_by_name(element, name));
        }
        if let (List::Attributes(_) | List::Declarations(..), Value::String(name)) = (self, key)
            && blitz_runtime::numeric::parse(name).is_none()
        {
            return wrap_option(interp, self.nodes().iter().find(|n| n.name() == **name).cloned());
        }
        // An `HTMLCollection` also reads by name.
        if let (List::Tagged { root, .. }, Value::String(name)) = (self, key)
            && node_of_object(root).is_some_and(|root| is_modern(&root))
            && blitz_runtime::numeric::parse(name).is_none()
        {
            return wrap_option(interp, find_named(self, name));
        }
        // A node list has no lookup by name.
        if let Value::String(name) = key
            && blitz_runtime::numeric::parse(name).is_none()
        {
            return Ok(Value::Null);
        }
        // A float that loses something on the way is reported.
        let index = match key {
            Value::Float(_) => interp.int_operand(key)?,
            _ => blitz_runtime::convert::to_int(key),
        };
        let named_map = matches!(self, List::Attributes(_) | List::Declarations(..));
        // A map of the `Dom` namespace has nothing before its first entry.
        let modern_map = match self {
            List::Attributes(node) | List::Declarations(node, _) => is_modern(node),
            _ => false,
        };
        if modern_map && index < 0 {
            return Ok(Value::Null);
        }
        if named_map && !(0..=i64::from(i32::MAX)).contains(&index) {
            return Err(interp.value_error(format!("must be between 0 and {}", i32::MAX)));
        }
        self.item(interp, index)
    }

    fn item(&self, interp: &Interp, index: i64) -> Result<Value> {
        let Ok(index) = usize::try_from(index) else { return Ok(Value::Null) };
        match self {
            List::Fixed(values) => Ok(values.get(index).cloned().unwrap_or_default()),
            _ => wrap_option(interp, self.nodes().get(index).cloned()),
        }
    }
}

/// The elements below `root` that a tag list holds, in document order.
fn tagged_below(root: &Node, uri: &NsFilter, local: &[u8]) -> Vec<Node> {
    if matches!(uri, NsFilter::ChildElements) {
        return root.children().into_iter().filter(|n| n.kind() == NodeType::Element).collect();
    }
    let lower = local.to_ascii_lowercase();
    let folding = matches!(uri, NsFilter::Html) && in_html_document(root);
    let mut found = Vec::new();
    let mut stack: Vec<Node> = root.children();
    stack.reverse();
    while let Some(node) = stack.pop() {
        if node.kind() != NodeType::Element {
            continue;
        }
        let any = local == b"*";
        let matches = match uri {
            // Only the DOM of the web looks at the prefix.
            NsFilter::Written if super::modern::is_modern(&node) => any || super::qualified_name(&node) == local,
            NsFilter::Written => any || node.name() == local,
            NsFilter::Any => any || node.name() == local,
            NsFilter::Html => {
                let wanted = if folding && is_html_element(&node) { &lower[..] } else { local };
                any || super::qualified_name(&node) == wanted
            }
            NsFilter::Classes(names) => has_class(&node, names),
            NsFilter::ChildElements => false,
            NsFilter::Uri(uri) => {
                node.ns().map(|n| n.href).unwrap_or_default() == *uri && (any || node.name() == local)
            }
        };
        if matches {
            found.push(node.clone());
        }
        stack.extend(node.children().into_iter().rev());
    }
    found
}

pub(super) fn methods(table: &mut Methods) {
    let lists: &[&str] = &[
        "DOMNodeList",
        "DOMNamedNodeMap",
        "Dom\\NodeList",
        "Dom\\NamedNodeMap",
        "Dom\\DtdNamedNodeMap",
        "Dom\\HTMLCollection",
    ];
    table.add(lists, "count", count);
    table.add(lists, "item", item);
    table.add(lists, "__next", next);
    table.add(&["DOMNamedNodeMap"], "getNamedItem", get_named_item);
    table.add(&["DOMNamedNodeMap"], "getNamedItemNS", get_named_item_ns);
    table.add(&["Dom\\DtdNamedNodeMap"], "getNamedItem", get_named_item);
    table.add(&["Dom\\DtdNamedNodeMap"], "getNamedItemNS", get_named_item_ns);
}

/// The list of `$this`; one made with `new` is empty.
fn list(interp: &Interp, args: &Args) -> Result<Rc<List>> {
    let object = this_object(interp, args)?;
    Ok(object.internal::<List>().unwrap_or_else(|| Rc::new(List::Fixed(Vec::new()))))
}

fn count(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(list(interp, args)?.len() as i64))
}

fn next(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(interp, args)?;
    let index = blitz_runtime::convert::to_int(&args.get(1));
    match *list {
        List::Children(..) | List::Attributes(_) => list.next(interp, &super::arg_node(interp, args, 0)?, index),
        // What is in the other lists need not be a node: namespaces.
        _ => list.item(interp, index),
    }
}

fn item(interp: &Interp, args: &mut Args) -> Result<Value> {
    list(interp, args)?.item(interp, args.int(0))
}

fn get_named_item(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let found = list(interp, args)?.nodes().iter().find(|n| n.name() == *name).cloned();
    match found {
        Some(node) => wrap(interp, &node),
        None => Ok(Value::Null),
    }
}

fn get_named_item_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    // An empty string is a namespace nothing is in, where null is no namespace.
    if args.non_null(0).is_some() && args.str(0).is_empty() {
        return Ok(Value::Null);
    }
    let uri = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let local = args.str(1);
    let found = list(interp, args)?
        .nodes()
        .iter()
        .find(|n| n.name() == *local && n.ns().map(|ns| ns.href).unwrap_or_default() == uri)
        .cloned();
    wrap_option(interp, found)
}
