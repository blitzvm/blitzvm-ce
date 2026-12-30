//! XML serialization as the DOM parsing standard does it, and HTML
//! serialization, after php-src ext/dom/xml_serializer.c, html5_serializer.c
//! and inner_outer_html_mixin.c (BSD-3-Clause).

use super::{in_html_document, is_html_element, namespace_of, raise};
use crate::control::Result;
use crate::ext::dom::{DomError, XMLNS_NAMESPACE, XML_NAMESPACE};
use crate::interp::Interp;
use blitz_libxml::{options, valid_ncname, Input, Node, NodeType, Resource};
use std::collections::{HashMap, HashSet};

/// The elements of HTML that have no content.
pub const VOID_ELEMENTS: &[&[u8]] = &[
    b"area", b"base", b"basefont", b"bgsound", b"br", b"col", b"embed", b"frame", b"hr", b"img", b"input", b"keygen",
    b"link", b"menuitem", b"meta", b"param", b"source", b"track", b"wbr",
];

/// The XML is not well formed, and that was asked for.
struct Malformed;

type Step = std::result::Result<(), Malformed>;

/// Namespace to the prefixes declared for it, the last declared last.
type Prefixes = HashMap<Vec<u8>, Vec<Vec<u8>>>;

/// The prefixes an element declares itself, and their namespaces.
type Local = HashMap<Vec<u8>, Vec<u8>>;

pub struct XmlWriter {
    out: Vec<u8>,
    well_formed: bool,
    /// Empty elements get an end tag.
    no_empty: bool,
    /// No XML declaration for a document.
    no_declaration: bool,
    next_prefix: u32,
}

fn escape(out: &mut Vec<u8>, text: &[u8], attribute: bool) {
    for &byte in text {
        match byte {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' if attribute => out.extend_from_slice(b"&quot;"),
            b'\t' if attribute => out.extend_from_slice(b"&#9;"),
            b'\n' if attribute => out.extend_from_slice(b"&#10;"),
            b'\r' if attribute => out.extend_from_slice(b"&#13;"),
            _ => out.push(byte),
        }
    }
}

/// Whether all characters are ones XML allows.
fn allowed_characters(text: &[u8]) -> bool {
    std::str::from_utf8(text).is_ok_and(|s| {
        s.chars().all(|c| {
            matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
        })
    })
}

fn contains(text: &[u8], part: &[u8]) -> bool {
    text.windows(part.len()).any(|w| w == part)
}

fn attribute_value_text(out: &mut Vec<u8>, attribute: &Node) {
    for child in attribute.children() {
        match child.kind() {
            NodeType::EntityRef => {
                out.push(b'&');
                out.extend(child.name());
                out.push(b';');
            }
            _ => escape(out, &child.content(), true),
        }
    }
}

fn candidates<'a>(map: &'a Prefixes, namespace: &[u8]) -> &'a [Vec<u8>] {
    map.get(namespace).map_or(&[], Vec::as_slice)
}

fn preferred_prefix(map: &Prefixes, local: &Local, preferred: &[u8], namespace: &[u8]) -> Option<Vec<u8>> {
    let mut last = None;
    for prefix in candidates(map, namespace).iter().rev() {
        if local.get(prefix).is_some_and(|ns| ns != namespace) {
            continue;
        }
        if prefix == preferred {
            return Some(prefix.clone());
        }
        last.get_or_insert_with(|| prefix.clone());
    }
    last
}

fn declare(map: &mut Prefixes, local: &mut Local, prefix: &[u8], namespace: &[u8]) {
    map.entry(namespace.to_vec()).or_default().push(prefix.to_vec());
    local.insert(prefix.to_vec(), namespace.to_vec());
}

impl XmlWriter {
    pub fn new(well_formed: bool, no_empty: bool, no_declaration: bool) -> XmlWriter {
        XmlWriter { out: Vec::new(), well_formed, no_empty, no_declaration, next_prefix: 1 }
    }

    fn generate_prefix(&mut self, map: &mut Prefixes, local: &mut Local, namespace: &[u8]) -> Vec<u8> {
        loop {
            let prefix = format!("ns{}", self.next_prefix).into_bytes();
            self.next_prefix += 1;
            if !local.contains_key(&prefix) {
                declare(map, local, &prefix, namespace);
                return prefix;
            }
        }
    }

    fn put(&mut self, text: &[u8]) {
        self.out.extend_from_slice(text);
    }

    fn declaration(&mut self, prefix: Option<&[u8]>, namespace: &[u8]) {
        self.put(b" xmlns");
        if let Some(prefix) = prefix {
            self.put(b":");
            self.put(prefix);
        }
        self.put(b"=\"");
        escape(&mut self.out, namespace, true);
        self.put(b"\"");
    }

    fn indent(&mut self, depth: usize) {
        self.put(b"\n");
        for _ in 0..depth {
            self.put(b"  ");
        }
    }

    /// Writes a node; `depth` is set when formatting.
    fn node(&mut self, node: &Node, namespace: &[u8], map: &Prefixes, depth: Option<usize>) -> Step {
        match node.kind() {
            NodeType::Element => self.element(node, namespace, map, depth)?,
            NodeType::Fragment => self.children(node, namespace, map, depth)?,
            NodeType::Document | NodeType::HtmlDocument => {
                if !self.no_declaration {
                    self.xml_declaration(node);
                }
                self.children(node, namespace, map, depth)?;
            }
            NodeType::Text => {
                let text = node.content();
                if self.well_formed && !allowed_characters(&text) {
                    return Err(Malformed);
                }
                escape(&mut self.out, &text, false);
            }
            NodeType::Comment => {
                let text = node.content();
                if self.well_formed && (!allowed_characters(&text) || contains(&text, b"--") || text.ends_with(b"-")) {
                    return Err(Malformed);
                }
                self.put(b"<!--");
                self.put(&text);
                self.put(b"-->");
            }
            NodeType::Pi => {
                let (target, data) = (node.name(), node.content());
                if self.well_formed
                    && (target.contains(&b':')
                        || target.eq_ignore_ascii_case(b"xml")
                        || !allowed_characters(&data)
                        || contains(&data, b"?>"))
                {
                    return Err(Malformed);
                }
                self.put(b"<?");
                self.put(&target);
                self.put(b" ");
                self.put(&data);
                self.put(b"?>");
            }
            NodeType::CData => {
                let text = node.content();
                self.put(b"<![CDATA[");
                self.put(&text);
                self.put(b"]]>");
            }
            NodeType::EntityRef => {
                self.put(b"&");
                self.put(&node.name());
                self.put(b";");
            }
            NodeType::Attribute => {
                if let Some(prefix) = node.ns().and_then(|ns| ns.prefix) {
                    self.put(&prefix);
                    self.put(b":");
                }
                self.attribute_value(&node.name(), node);
            }
            kind => {
                let text = blitz_libxml::dump_xml(node, None, blitz_libxml::save_options::AS_XML);
                self.put(&text.unwrap_or_default());
                if matches!(kind, NodeType::Dtd | NodeType::DocumentType) {
                    self.put(b"\n");
                }
            }
        }
        Ok(())
    }

    fn xml_declaration(&mut self, document: &Node) {
        self.put(b"<?xml version=\"");
        self.put(&document.version().unwrap_or_else(|| b"1.0".to_vec()));
        self.put(b"\"");
        if let Some(encoding) = document.encoding() {
            self.put(b" encoding=\"");
            self.put(&encoding);
            self.put(b"\"");
        }
        match document.standalone_declared() {
            Some(true) => self.put(b" standalone=\"yes\""),
            Some(false) => self.put(b" standalone=\"no\""),
            None => {}
        }
        self.put(b"?>\n");
    }

    fn children(&mut self, node: &Node, namespace: &[u8], map: &Prefixes, depth: Option<usize>) -> Step {
        for child in node.children() {
            self.node(&child, namespace, map, depth)?;
        }
        Ok(())
    }

    fn attribute_value(&mut self, name: &[u8], attribute: &Node) {
        self.put(name);
        self.put(b"=\"");
        attribute_value_text(&mut self.out, attribute);
        self.put(b"\"");
    }

    fn element(&mut self, element: &Node, inherited: &[u8], map: &Prefixes, depth: Option<usize>) -> Step {
        let name = element.name();
        if self.well_formed && !valid_ncname(&name) {
            return Err(Malformed);
        }
        let children = inside(element);
        let format = depth.filter(|_| {
            !children.is_empty()
                && !children
                    .iter()
                    .any(|c| matches!(c.kind(), NodeType::Text | NodeType::EntityRef | NodeType::CData))
        });
        self.put(b"<");

        let mut map = map.clone();
        let mut local = Local::new();
        let attributes = element.attributes();
        // The namespace information of the element's own declarations.
        let mut local_default = None;
        for attribute in &attributes {
            let Some(ns) = attribute.ns().filter(|ns| ns.href == XMLNS_NAMESPACE) else { continue };
            let value = attribute.content();
            if ns.prefix.is_none() {
                local_default = Some(value);
                continue;
            }
            let prefix = attribute.name();
            if value == XML_NAMESPACE || candidates(&map, &value).contains(&prefix) {
                continue;
            }
            declare(&mut map, &mut local, &prefix, &value);
        }

        let namespace = namespace_of(element);
        let prefix = element.ns().and_then(|ns| ns.prefix);
        let mut inherited = inherited.to_vec();
        let mut ignore_default = false;
        let mut qualified = name.clone();
        let prefixed = |prefix: &[u8]| [prefix, b":", &name].concat();
        if inherited == namespace {
            ignore_default = local_default.is_some();
            if namespace == XML_NAMESPACE {
                qualified = prefixed(b"xml");
            }
            self.put(&qualified);
        } else {
            let wanted = prefix.clone().unwrap_or_default();
            let mut candidate = if prefix.is_none() && local_default.as_deref().unwrap_or_default() == namespace {
                None
            } else {
                preferred_prefix(&map, &local, &wanted, &namespace)
            };
            if wanted == b"xmlns" {
                if self.well_formed {
                    return Err(Malformed);
                }
                candidate = Some(wanted.clone());
            }
            let default = local_default.clone();
            if let Some(candidate) = candidate {
                qualified = prefixed(&candidate);
                if let Some(default) = default.filter(|d| d != XML_NAMESPACE) {
                    inherited = default;
                }
                self.put(&qualified);
            } else if let Some(prefix) = prefix {
                let prefix = if local.contains_key(&prefix) {
                    self.generate_prefix(&mut map, &mut local, &namespace)
                } else {
                    declare(&mut map, &mut local, &prefix, &namespace);
                    prefix
                };
                qualified = prefixed(&prefix);
                self.put(&qualified);
                self.declaration(Some(&prefix), &namespace);
                if let Some(default) = default {
                    inherited = default;
                }
            } else if default.as_ref().is_none_or(|d| *d != namespace) {
                ignore_default = true;
                inherited = namespace.clone();
                self.put(&qualified);
                self.declaration(None, &namespace);
            } else {
                inherited = namespace.clone();
                self.put(&qualified);
            }
        }

        self.attributes(element, &attributes, &mut map, &mut local, ignore_default)?;

        if children.is_empty() && !self.no_empty {
            if is_html_element(element) {
                if VOID_ELEMENTS.contains(&&name[..]) {
                    self.put(b" />");
                    return Ok(());
                }
            } else {
                self.put(b"/>");
                return Ok(());
            }
        }
        self.put(b">");
        for child in &children {
            if let Some(depth) = format {
                self.indent(depth + 1);
            }
            self.node(child, &inherited, &map, format.map(|d| d + 1))?;
        }
        if let Some(depth) = format {
            self.indent(depth);
        }
        self.put(b"</");
        self.put(&qualified);
        self.put(b">");
        Ok(())
    }

    fn attributes(
        &mut self,
        element: &Node,
        attributes: &[Node],
        map: &mut Prefixes,
        local: &mut Local,
        ignore_default: bool,
    ) -> Step {
        let mut seen = HashSet::new();
        for attribute in attributes {
            let name = attribute.name();
            let namespace = namespace_of(attribute);
            if self.well_formed && !seen.insert((namespace.clone(), name.clone())) {
                return Err(Malformed);
            }
            let own = attribute.ns().and_then(|ns| ns.prefix);
            let mut candidate = None;
            if !namespace.is_empty() {
                candidate = preferred_prefix(map, local, own.as_deref().unwrap_or_default(), &namespace);
                if namespace == XMLNS_NAMESPACE {
                    let value = attribute.content();
                    if value == XML_NAMESPACE || own.is_none() && ignore_default && namespace_of(element) != value {
                        continue;
                    }
                    if own.is_some()
                        && local.get(&name) != Some(&value)
                        && candidates(map, &value).contains(&name)
                    {
                        continue;
                    }
                    if own.as_deref() == Some(b"xmlns") {
                        candidate = own.clone();
                    }
                    if self.well_formed && (value == XMLNS_NAMESPACE || value.is_empty() && candidate.is_some()) {
                        return Err(Malformed);
                    }
                } else if candidate.is_none() {
                    let prefix = match own {
                        Some(own) if !local.contains_key(&own) => {
                            declare(map, local, &own, &namespace);
                            own
                        }
                        _ => self.generate_prefix(map, local, &namespace),
                    };
                    self.declaration(Some(&prefix), &namespace);
                    candidate = Some(prefix);
                }
            }
            self.put(b" ");
            if let Some(prefix) = candidate {
                self.put(&prefix);
                self.put(b":");
            }
            if self.well_formed && (!valid_ncname(&name) || name == b"xmlns" && namespace.is_empty()) {
                return Err(Malformed);
            }
            self.attribute_value(&name, attribute);
        }
        Ok(())
    }

    /// The text of the nodes; `None` when well-formed XML was asked for and
    /// cannot be written.
    pub fn write(mut self, nodes: &[Node], format: bool) -> Option<Vec<u8>> {
        let mut map = Prefixes::new();
        map.insert(XML_NAMESPACE.to_vec(), vec![b"xml".to_vec()]);
        for node in nodes {
            self.node(node, b"", &map, format.then_some(0)).ok()?;
        }
        Some(self.out)
    }
}

fn escape_html(out: &mut Vec<u8>, text: &[u8], attribute: bool) {
    let mut rest = text;
    while let Some(&byte) = rest.first() {
        rest = &rest[1..];
        match byte {
            b'&' => out.extend_from_slice(b"&amp;"),
            0xC2 if rest.first() == Some(&0xA0) => {
                out.extend_from_slice(b"&nbsp;");
                rest = &rest[1..];
            }
            b'"' if attribute => out.extend_from_slice(b"&quot;"),
            b'<' if !attribute => out.extend_from_slice(b"&lt;"),
            b'>' if !attribute => out.extend_from_slice(b"&gt;"),
            _ => out.push(byte),
        }
    }
}

fn html_tag_name(element: &Node) -> Vec<u8> {
    const PLAIN: &[&[u8]] = &[
        super::HTML_NAMESPACE,
        b"http://www.w3.org/1998/Math/MathML",
        b"http://www.w3.org/2000/svg",
    ];
    match element.ns() {
        Some(ns) if ns.prefix.is_some() && !PLAIN.contains(&&ns.href[..]) => {
            crate::ext::dom::qualified_name(element)
        }
        _ => element.name(),
    }
}

/// A node and everything below it, as HTML.
pub fn html(out: &mut Vec<u8>, node: &Node) {
    match node.kind() {
        NodeType::Dtd | NodeType::DocumentType => {
            out.extend_from_slice(b"<!DOCTYPE ");
            out.extend(node.name());
            out.push(b'>');
        }
        NodeType::Comment => {
            out.extend_from_slice(b"<!--");
            out.extend(node.content());
            out.extend_from_slice(b"-->");
        }
        NodeType::Pi => {
            out.extend_from_slice(b"<?");
            out.extend(node.name());
            out.push(b' ');
            out.extend(node.content());
            out.push(b'>');
        }
        NodeType::EntityRef => {
            out.push(b'&');
            out.extend(node.name());
            out.push(b';');
        }
        NodeType::Text | NodeType::CData => {
            const RAW: &[&[u8]] =
                &[b"style", b"script", b"xmp", b"iframe", b"noembed", b"noframes", b"plaintext"];
            let raw = node.parent().is_some_and(|p| is_html_element(&p) && RAW.contains(&&p.name()[..]));
            if raw {
                out.extend(node.content());
            } else {
                escape_html(out, &node.content(), false);
            }
        }
        NodeType::Element => {
            let name = html_tag_name(node);
            out.push(b'<');
            out.extend_from_slice(&name);
            for attribute in node.attributes() {
                out.push(b' ');
                let local = attribute.name();
                match attribute.ns() {
                    Some(ns) if ns.href == XML_NAMESPACE => out.extend_from_slice(b"xml:"),
                    Some(ns) if ns.href == XMLNS_NAMESPACE => {
                        if local != b"xmlns" {
                            out.extend_from_slice(b"xmlns:");
                        }
                    }
                    Some(ns) if ns.href == b"http://www.w3.org/1999/xlink" => out.extend_from_slice(b"xlink:"),
                    Some(ns) => {
                        if let Some(prefix) = ns.prefix {
                            out.extend(prefix);
                            out.push(b':');
                        }
                    }
                    None => {}
                }
                out.extend(local);
                out.extend_from_slice(b"=\"");
                for child in attribute.children() {
                    if child.kind() == NodeType::EntityRef {
                        out.push(b'&');
                        out.extend(child.name());
                        out.push(b';');
                    } else {
                        escape_html(out, &child.content(), true);
                    }
                }
                out.push(b'"');
            }
            out.push(b'>');
            if is_html_element(node) && VOID_ELEMENTS.contains(&&node.name()[..]) {
                return;
            }
            html_children(out, node);
            out.extend_from_slice(b"</");
            out.extend(name);
            out.push(b'>');
        }
        _ => html_children(out, node),
    }
}

/// What is serialized as the inside of a node: of an HTML `template` element
/// its contents, which are not its children.
fn inside(node: &Node) -> Vec<Node> {
    if is_html_element(node) && node.name() == b"template" {
        return node.template_contents().map_or_else(Vec::new, |contents| contents.children());
    }
    node.children()
}

pub fn html_children(out: &mut Vec<u8>, node: &Node) {
    for child in inside(node) {
        html(out, &child);
    }
}

fn not_well_formed(interp: &Interp) -> crate::control::Unwind {
    raise(interp, DomError::Syntax, "The resulting XML serialization is not well-formed")
}

/// The XML writer calls itself for each level of the tree; a tree deeper
/// than the stack allows is refused before it starts, as
/// `dom_xml_serialize_element_node` gives up.
pub fn check_depth(interp: &Interp, node: &Node) -> Result<()> {
    let mut pending = vec![(node.clone(), 0)];
    let mut deepest = 0;
    while let Some((node, depth)) = pending.pop() {
        deepest = deepest.max(depth);
        pending.extend(inside(&node).into_iter().map(|child| (child, depth + 1)));
    }
    if interp.check_nesting(deepest, 128).is_err() {
        return Err(interp.error("Maximum call stack size reached. Infinite recursion?"));
    }
    Ok(())
}

pub fn inner_markup(interp: &Interp, node: &Node) -> Result<Vec<u8>> {
    if in_html_document(node) {
        let mut out = Vec::new();
        if !(is_html_element(node) && VOID_ELEMENTS.contains(&&node.name()[..])) {
            html_children(&mut out, node);
        }
        return Ok(out);
    }
    check_depth(interp, node)?;
    XmlWriter::new(true, false, false).write(&inside(node), false).ok_or_else(|| not_well_formed(interp))
}

pub fn outer_markup(interp: &Interp, node: &Node) -> Result<Vec<u8>> {
    if in_html_document(node) {
        let mut out = Vec::new();
        html(&mut out, node);
        return Ok(out);
    }
    check_depth(interp, node)?;
    XmlWriter::new(true, false, false).write(std::slice::from_ref(node), false).ok_or_else(|| not_well_formed(interp))
}

/// The start tag an XML fragment is read inside: the element's name and the
/// namespaces in scope on it.
fn context_tag(element: &Node) -> (Vec<u8>, Vec<u8>) {
    let name = crate::ext::dom::qualified_name(element);
    let mut declared: Vec<Option<Vec<u8>>> = Vec::new();
    let mut tag = [b"<", &name[..]].concat();
    let mut add = |tag: &mut Vec<u8>, prefix: Option<Vec<u8>>, namespace: &[u8]| {
        if declared.contains(&prefix) || prefix.as_deref() == Some(b"xml") {
            return;
        }
        if !namespace.is_empty() {
            tag.extend_from_slice(b" xmlns");
            if let Some(prefix) = &prefix {
                tag.push(b':');
                tag.extend_from_slice(prefix);
            }
            tag.extend_from_slice(b"=\"");
            escape(tag, namespace, true);
            tag.push(b'"');
        }
        declared.push(prefix);
    };
    let mut current = Some(element.clone());
    while let Some(node) = current.filter(|n| n.kind() == NodeType::Element) {
        match node.ns() {
            Some(ns) => add(&mut tag, ns.prefix.clone(), &ns.href),
            None => add(&mut tag, None, b""),
        }
        for attribute in node.attributes() {
            let Some(ns) = attribute.ns().filter(|ns| ns.href == XMLNS_NAMESPACE) else { continue };
            add(&mut tag, ns.prefix.map(|_| attribute.name()), &attribute.content());
        }
        current = node.parent();
    }
    tag.push(b'>');
    (tag, name)
}

/// The nodes a piece of markup makes as content of `context`.
pub fn parse_markup(interp: &Interp, context: &Node, markup: &[u8]) -> Result<Vec<Node>> {
    if in_html_document(context) {
        return Ok(super::html::parse_fragment(context, markup));
    }
    let (start, name) = context_tag(context);
    let text = [&start[..], markup, b"</", &name, b">"].concat();
    // What is wrong with the markup is told by the exception only.
    let (parsed, _errors) = blitz_libxml::capture(|| {
        let input = Input::Text { data: &text, url: None };
        let options = options::NOERROR | options::NOWARNING;
        blitz_libxml::parse_xml(input, Some(b"UTF-8"), options, &mut |_| Resource::Refuse)
    });
    let root = parsed.as_ref().and_then(super::properties::document_element);
    let Some(root) = root.filter(|r| r.next_sibling().is_none() && crate::ext::dom::qualified_name(r) == name)
    else {
        return Err(raise(interp, DomError::Syntax, "XML fragment is not well-formed"));
    };
    let document = context.document();
    Ok(root.children().iter().map(|c| super::mutation::copy(c, &document, true)).collect())
}

pub fn set_inner_markup(interp: &Interp, node: &Node, markup: &[u8]) -> Result<()> {
    let element = match node.kind() {
        NodeType::Element => node.clone(),
        _ => node.document().new_element(b"body"),
    };
    let nodes = parse_markup(interp, &element, markup)?;
    let target = match is_html_element(node) && node.name() == b"template" {
        true => node.ensure_template_contents(),
        false => node.clone(),
    };
    for child in target.children() {
        child.unlink();
    }
    for new in nodes {
        target.insert(&new, None);
    }
    Ok(())
}

pub fn set_outer_markup(interp: &Interp, node: &Node, markup: &[u8]) -> Result<()> {
    let Some(parent) = node.parent() else { return Ok(()) };
    let context = match parent.kind() {
        NodeType::Document | NodeType::HtmlDocument => {
            return Err(crate::ext::dom::exception(interp, DomError::InvalidModification));
        }
        NodeType::Fragment => {
            let body = node.document().new_element(b"body");
            body.set_ns_kept(None, super::HTML_NAMESPACE);
            body
        }
        _ => parent.clone(),
    };
    let nodes = parse_markup(interp, &context, markup)?;
    for new in nodes {
        parent.insert(&new, Some(node));
    }
    node.unlink();
    Ok(())
}
