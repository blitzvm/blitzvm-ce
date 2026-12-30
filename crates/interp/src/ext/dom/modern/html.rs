//! HTML5 parsing with html5ever into a libxml2 tree, and finding the
//! encoding of the bytes.

use super::HTML_NAMESPACE;
use blitz_libxml::{Node, NodeType};
use encoding_rs::Encoding;
use html5ever::interface::{ElementFlags, ExpandedName, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{Attribute, LocalName, Namespace, ParseOpts, Prefix, QualName};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

/// What the parser holds of a node: the node and, for an element, its name.
#[derive(Clone)]
struct Handle {
    node: Node,
    name: Option<Rc<QualName>>,
}

struct Sink {
    document: Node,
    /// Elements are put in the HTML namespace.
    namespace: bool,
    quirks: Cell<bool>,
    /// The line of the token at hand, the first being 0 as in PHP.
    line: Cell<u64>,
    /// Which of `html`, `head` and `body` the source writes; an element the
    /// parser implies is on line 0.
    written: [bool; 3],
}

impl Sink {
    fn new(document: Node, namespace: bool) -> Sink {
        Sink { document, namespace, quirks: Cell::new(false), line: Cell::new(0), written: [true; 3] }
    }

    fn plain(node: Node) -> Handle {
        Handle { node, name: None }
    }

    fn set_attributes(&self, element: &Node, attributes: Vec<Attribute>, only_missing: bool) {
        for attribute in attributes {
            let local = attribute.name.local.as_bytes();
            let namespace = attribute.name.ns.as_bytes();
            let present = || element.attributes().iter().any(|a| crate::ext::dom::qualified_name(a) == local);
            if only_missing && present() {
                continue;
            }
            let made = self.document.new_attribute(local, attribute.value.as_bytes());
            if !namespace.is_empty() {
                let prefix = attribute.name.prefix.as_ref().map(|p| p.as_bytes());
                made.set_ns_kept(prefix.filter(|p| !p.is_empty()), namespace);
            }
            element.add_attribute(&made);
        }
    }

    /// Puts a node or text into `parent`, joining adjacent text.
    fn put(&self, parent: &Node, child: NodeOrText<Handle>, before: Option<&Node>) {
        match child {
            NodeOrText::AppendNode(handle) => {
                parent.insert(&handle.node, before);
            }
            NodeOrText::AppendText(text) => {
                let previous = match before {
                    Some(before) => before.previous_sibling(),
                    None => parent.last_child(),
                };
                match previous.filter(|p| p.kind() == NodeType::Text) {
                    Some(previous) => {
                        let mut all = previous.content();
                        all.extend_from_slice(text.as_bytes());
                        previous.set_text(&all);
                    }
                    None => {
                        let node = self.document.new_text(text.as_bytes());
                        node.set_line(self.line.get());
                        parent.insert(&node, before);
                    }
                }
            }
        }
    }
}

impl TreeSink for Sink {
    type Handle = Handle;
    type Output = (Node, bool);
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) -> (Node, bool) {
        (self.document, self.quirks.get())
    }

    fn parse_error(&self, _message: Cow<'static, str>) {}

    fn set_current_line(&self, line: u64) {
        self.line.set(line.saturating_sub(1));
    }

    fn get_document(&self) -> Handle {
        Sink::plain(self.document.clone())
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        target.name.as_ref().expect("an element").expanded()
    }

    fn create_element(&self, name: QualName, attributes: Vec<Attribute>, _flags: ElementFlags) -> Handle {
        let element = self.document.new_element(name.local.as_bytes());
        let namespace = name.ns.as_bytes();
        if !namespace.is_empty() && (self.namespace || namespace != HTML_NAMESPACE) {
            element.set_ns_kept(None, namespace);
        }
        self.set_attributes(&element, attributes, false);
        let implied = ["html", "head", "body"].iter().zip(self.written).any(|(&tag, written)| !written && &*name.local == tag);
        element.set_line(if implied { 0 } else { self.line.get() });
        Handle { node: element, name: Some(Rc::new(name)) }
    }

    fn create_comment(&self, text: StrTendril) -> Handle {
        let comment = self.document.new_comment(text.as_bytes());
        comment.set_line(self.line.get());
        Sink::plain(comment)
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> Handle {
        Sink::plain(self.document.new_pi(target.as_bytes(), data.as_bytes()))
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.put(&parent.node, child, None);
    }

    fn append_based_on_parent_node(&self, element: &Handle, previous: &Handle, child: NodeOrText<Handle>) {
        match element.node.parent() {
            Some(parent) => self.put(&parent, child, Some(&element.node)),
            None => self.put(&previous.node, child, None),
        }
    }

    fn append_doctype_to_document(&self, name: StrTendril, public_id: StrTendril, system_id: StrTendril) {
        // The document has no subset yet; a second doctype is ignored.
        self.document.new_doctype(name.as_bytes(), public_id.as_bytes(), system_id.as_bytes());
    }

    fn get_template_contents(&self, target: &Handle) -> Handle {
        // Without the HTML namespace the contents are ordinary children.
        match self.namespace {
            true => Sink::plain(target.node.ensure_template_contents()),
            false => target.clone(),
        }
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        x.node == y.node
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.quirks.set(mode == QuirksMode::Quirks);
    }

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        if let Some(parent) = sibling.node.parent() {
            self.put(&parent, child, Some(&sibling.node));
        }
    }

    fn add_attrs_if_missing(&self, target: &Handle, attributes: Vec<Attribute>) {
        self.set_attributes(&target.node, attributes, true);
    }

    fn remove_from_parent(&self, target: &Handle) {
        target.node.unlink();
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        for child in node.node.children() {
            new_parent.node.insert(&child, None);
        }
    }
}

/// The document of an HTML text.
pub fn parse_document(text: &str, namespace: bool) -> (Node, bool) {
    let mut sink = Sink::new(Node::new_html_document(), namespace);
    sink.written = written_tags(text.as_bytes());
    let (document, quirks) = html5ever::parse_document(sink, options()).one(StrTendril::from_slice(text));
    register_ids(document.children());
    (document, quirks)
}

/// Makes the `id` attributes of parsed elements IDs. What a template holds is
/// not among their children and stays out.
fn register_ids(nodes: Vec<Node>) {
    let mut pending = nodes;
    while let Some(node) = pending.pop() {
        if node.kind() != NodeType::Element {
            continue;
        }
        for attribute in node.attributes() {
            super::register_id(&node, &attribute);
        }
        pending.extend(node.children());
    }
}

/// `LIBXML_HTML_NOIMPLIED`: of `html`, `head` and `body` only those written in
/// the source stay; what an implied one holds takes its place.
pub fn drop_implied(document: &Node, source: &[u8]) {
    let [html, head, body] = written_tags(source);
    let Some(root) = super::properties::document_element(document) else { return };
    let unwrap = |element: &Node| {
        let Some(parent) = element.parent().or_else(|| Some(document.clone())) else { return };
        for child in element.children() {
            child.unlink();
            parent.insert(&child, Some(element));
        }
        element.unlink();
    };
    for child in root.children() {
        let name = child.name();
        if (name == b"head" && !head) || (name == b"body" && !body) {
            unwrap(&child);
        }
    }
    if !html {
        unwrap(&root);
    }
}

/// Whether the source has a start tag of `html`, `head` and `body`.
fn written_tags(source: &[u8]) -> [bool; 3] {
    let source = source.to_ascii_lowercase();
    [b"<html".as_slice(), b"<head", b"<body"]
        .map(|tag| source.windows(tag.len() + 1).any(|w| w.starts_with(tag) && b" \t\r\n\x0c/>".contains(&w[tag.len()])))
}

/// PHP parses as a browser with scripts switched off would.
fn options() -> ParseOpts {
    let tree_builder = TreeBuilderOpts { scripting_enabled: false, ..Default::default() };
    ParseOpts { tree_builder, ..Default::default() }
}

/// The nodes a piece of markup makes as content of the element `context`, for
/// its document.
pub fn parse_fragment(context: &Node, markup: &[u8]) -> Vec<Node> {
    let namespace = super::namespace_of(context);
    let namespaced = !namespace.is_empty();
    let namespace = if namespaced { namespace } else { HTML_NAMESPACE.to_vec() };
    let name = QualName::new(
        None::<Prefix>,
        Namespace::from(&*String::from_utf8_lossy(&namespace)),
        LocalName::from(&*String::from_utf8_lossy(&context.name())),
    );
    let sink = Sink::new(Node::new_html_document(), namespaced);
    let text = String::from_utf8_lossy(markup);
    let scratch = html5ever::parse_fragment(sink, options(), name, Vec::new(), false)
        .one(StrTendril::from_slice(&text))
        .0;
    let Some(root) = super::properties::document_element(&scratch) else { return Vec::new() };
    let document = context.document();
    let nodes: Vec<Node> = root.children().iter().map(|c| super::mutation::copy(c, &document, true)).collect();
    let in_template = std::iter::successors(Some(context.clone()), Node::parent).any(|n| n.name() == b"template");
    if !in_template {
        register_ids(nodes.clone());
    }
    nodes
}

/// The encoding a `meta` element near the start declares.
fn declared_encoding(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = bytes[..bytes.len().min(1024)].to_ascii_lowercase();
    let mut rest = &head[..];
    while let Some(at) = rest.windows(5).position(|w| w == b"<meta") {
        rest = &rest[at + 5..];
        let tag = &rest[..rest.iter().position(|&b| b == b'>').unwrap_or(rest.len())];
        let Some(found) = tag.windows(7).position(|w| w == b"charset") else { continue };
        let value = tag[found + 7..].trim_ascii_start();
        let Some(value) = value.strip_prefix(b"=") else { continue };
        let value = value.trim_ascii_start();
        let value = value.strip_prefix(b"\"").or_else(|| value.strip_prefix(b"'")).unwrap_or(value);
        let end = value.iter().position(|b| b" \t\r\n\"';/".contains(b)).unwrap_or(value.len());
        if let Some(encoding) = Encoding::for_label(&value[..end]) {
            return Some(encoding);
        }
    }
    None
}

/// The text of the bytes of an HTML document and the name of their encoding:
/// that given, else a byte order mark's, else a `meta` element's, else UTF-8.
pub fn decode<'a>(bytes: &'a [u8], given: Option<&'static Encoding>) -> (Cow<'a, str>, &'static str) {
    let (encoding, skip) = match (given, Encoding::for_bom(bytes)) {
        (Some(given), Some((marked, length))) if given == marked => (given, length),
        (Some(given), _) => (given, 0),
        (None, Some((marked, length))) => (marked, length),
        (None, None) => {
            let declared = declared_encoding(bytes).map(|e| {
                // A declaration read as ASCII cannot be of a two-byte encoding.
                if e == encoding_rs::UTF_16BE || e == encoding_rs::UTF_16LE {
                    encoding_rs::UTF_8
                } else {
                    e
                }
            });
            (declared.unwrap_or(encoding_rs::UTF_8), 0)
        }
    };
    let (text, _) = encoding.decode_without_bom_handling(&bytes[skip..]);
    (text, encoding.name())
}
