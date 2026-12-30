//! Documents and nodes. A [`Node`] is a shared handle: there is one per
//! node, the document that owns the node knows it, and it keeps that document
//! alive. See the crate's documentation for why this makes the raw pointers
//! sound.

use crate::ffi::{self, bytes, cstring, pointer, xmlNode};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::ffi::{c_int, c_void};
use std::rc::{Rc, Weak};

/// `xmlElementType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeType {
    Element,
    Attribute,
    Text,
    CData,
    EntityRef,
    Entity,
    Pi,
    Comment,
    Document,
    DocumentType,
    Fragment,
    Notation,
    HtmlDocument,
    Dtd,
    ElementDecl,
    AttributeDecl,
    EntityDecl,
    NamespaceDecl,
    XInclude,
}

impl NodeType {
    fn from_raw(kind: c_int) -> NodeType {
        use NodeType::*;
        match kind {
            1 => Element,
            2 => Attribute,
            3 => Text,
            4 => CData,
            5 => EntityRef,
            6 => Entity,
            7 => Pi,
            8 => Comment,
            9 => Document,
            10 => DocumentType,
            11 => Fragment,
            12 => Notation,
            13 => HtmlDocument,
            14 => Dtd,
            15 => ElementDecl,
            16 => AttributeDecl,
            17 => EntityDecl,
            18 => NamespaceDecl,
            _ => XInclude,
        }
    }
}

/// A namespace: the URI and the prefix that stands for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ns {
    pub prefix: Option<Vec<u8>>,
    pub href: Vec<u8>,
}

/// A document: its tree and the nodes taken out of it.
pub(crate) struct Owner {
    pub(crate) doc: *mut ffi::xmlDoc,
    /// The handles in use, by node address.
    handles: RefCell<HashMap<usize, Weak<Handle>>>,
    /// Nodes that were taken out of the tree or never put into it.
    orphans: RefCell<BTreeSet<usize>>,
    /// Namespace declarations taken off their element.
    old_ns: RefCell<Vec<*mut ffi::xmlNs>>,
    /// The nodes made for the notations of a doctype, by doctype and name.
    notations: RefCell<HashMap<(usize, Vec<u8>), *mut ffi::xmlEntity>>,
    /// Documents that nodes moved to from here.
    moved_to: RefCell<Vec<Rc<Owner>>>,
    /// The contents of the `template` elements of an HTML document, by the
    /// element's address: fragments that are no one's children.
    templates: RefCell<HashMap<usize, *mut xmlNode>>,
    /// What the user of the crate keeps with the document.
    data: RefCell<Option<Rc<dyn Any>>>,
    /// The changes made to the trees of this document so far.
    changes: Cell<u64>,
    /// The elements by their ID, as of the change counted here.
    ids: RefCell<Option<(u64, HashMap<Vec<u8>, usize>)>>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: no handle is left (each holds its owner). An orphan that
        // has no parent is in no tree, so it is freed here and only here.
        unsafe {
            let roots: Vec<*mut xmlNode> = self
                .orphans
                .get_mut()
                .iter()
                .map(|&a| a as *mut xmlNode)
                .filter(|&n| (*n).parent.is_null())
                .collect();
            for node in roots {
                match NodeType::from_raw((*node).kind) {
                    NodeType::Attribute => ffi::xmlFreeProp(node),
                    NodeType::Dtd | NodeType::DocumentType => ffi::xmlFreeDtd(node.cast()),
                    _ => ffi::xmlFreeNode(node),
                }
            }
            for &notation in self.notations.get_mut().values() {
                ffi::xmlFree((*notation).name as *mut c_void);
                ffi::xmlFree((*notation).ExternalID as *mut c_void);
                ffi::xmlFree((*notation).SystemID as *mut c_void);
                ffi::xmlFree(notation.cast::<c_void>());
            }
            for &ns in self.old_ns.get_mut().iter() {
                ffi::xmlFreeNs(ns);
            }
            ffi::xmlFreeDoc(self.doc);
        }
    }
}

struct Handle {
    ptr: *mut xmlNode,
    owner: RefCell<Rc<Owner>>,
    user: RefCell<Option<Box<dyn Any>>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        let this: *const Handle = self;
        let key = self.ptr as usize;
        let mut handles = self.owner.get_mut().handles.borrow_mut();
        // Another handle may have taken this one's place.
        if handles.get(&key).is_some_and(|known| std::ptr::eq(known.as_ptr(), this)) {
            handles.remove(&key);
        }
    }
}

#[derive(Clone)]
pub struct Node(Rc<Handle>);

/// A moment of a document, to tell whether what was found in its trees still
/// holds.
pub struct Stamp {
    // Keeps the address from being taken by another document.
    owner: Weak<Owner>,
    changes: u64,
}

impl PartialEq for Node {
    fn eq(&self, other: &Node) -> bool {
        self.0.ptr == other.0.ptr
    }
}

impl Eq for Node {}

/// Gathers what is in one of the tables of a doctype.
unsafe extern "C" fn gather(payload: *mut c_void, data: *mut c_void, _name: *const u8) {
    // SAFETY: `data` is the list given to the scan.
    unsafe { (*data.cast::<Vec<*mut c_void>>()).push(payload) }
}

fn handle(owner: &Rc<Owner>, ptr: *mut xmlNode) -> Node {
    let known = owner.handles.borrow().get(&(ptr as usize)).and_then(Weak::upgrade);
    if let Some(handle) = known {
        return Node(handle);
    }
    let handle = Rc::new(Handle { ptr, owner: RefCell::new(owner.clone()), user: RefCell::new(None) });
    owner.handles.borrow_mut().insert(ptr as usize, Rc::downgrade(&handle));
    Node(handle)
}

/// Takes ownership of a document the library has just made.
pub(crate) fn adopt_document(doc: *mut ffi::xmlDoc) -> Node {
    let owner = Rc::new(Owner {
        doc,
        handles: RefCell::default(),
        orphans: RefCell::default(),
        old_ns: RefCell::default(),
        notations: RefCell::default(),
        moved_to: RefCell::default(),
        templates: RefCell::default(),
        data: RefCell::default(),
        changes: Cell::new(0),
        ids: RefCell::default(),
    });
    handle(&owner, doc.cast())
}

pub fn valid_name(name: &[u8]) -> bool {
    // SAFETY: a terminated string.
    !name.contains(&0) && unsafe { ffi::xmlValidateName(cstring(name).as_ptr().cast(), 0) == 0 }
}

pub fn valid_ncname(name: &[u8]) -> bool {
    // SAFETY: a terminated string.
    !name.contains(&0) && unsafe { ffi::xmlValidateNCName(cstring(name).as_ptr().cast(), 0) == 0 }
}

pub fn valid_qname(name: &[u8]) -> bool {
    // SAFETY: a terminated string.
    !name.contains(&0) && unsafe { ffi::xmlValidateQName(cstring(name).as_ptr().cast(), 0) == 0 }
}

/// SAFETY for callers: `ns` is null or a live namespace.
unsafe fn read_ns(ns: *const ffi::xmlNs) -> Option<Ns> {
    if ns.is_null() {
        return None;
    }
    // SAFETY: a live namespace; its strings are terminated or null.
    unsafe {
        Some(Ns {
            prefix: (!(*ns).prefix.is_null()).then(|| bytes((*ns).prefix).to_vec()),
            href: bytes((*ns).href).to_vec(),
        })
    }
}

impl Node {
    /// A new empty XML document.
    pub fn new_document(version: &[u8]) -> Node {
        // SAFETY: the version is terminated; the new document is ours.
        unsafe { adopt_document(ffi::xmlNewDoc(cstring(version).as_ptr().cast())) }
    }

    /// A new empty HTML document without a doctype.
    pub fn new_html_document() -> Node {
        // SAFETY: the new document is ours.
        unsafe { adopt_document(ffi::htmlNewDocNoDtD(std::ptr::null(), std::ptr::null())) }
    }

    pub(crate) fn ptr(&self) -> *mut xmlNode {
        self.0.ptr
    }

    fn owner(&self) -> Rc<Owner> {
        self.0.owner.borrow().clone()
    }

    pub(crate) fn doc_ptr(&self) -> *mut ffi::xmlDoc {
        self.owner().doc
    }

    /// A node of the same document as this one.
    pub(crate) fn wrap(&self, ptr: *mut xmlNode) -> Option<Node> {
        (!ptr.is_null()).then(|| handle(&self.owner(), ptr))
    }

    /// A node the library has just made for this document, in no tree yet.
    pub(crate) fn wrap_new(&self, ptr: *mut xmlNode) -> Option<Node> {
        let node = self.wrap(ptr)?;
        self.owner().orphans.borrow_mut().insert(ptr as usize);
        Some(node)
    }

    /// Where the node is in memory: an order among unrelated nodes.
    pub fn address(&self) -> usize {
        self.ptr() as usize
    }

    pub fn kind(&self) -> NodeType {
        // SAFETY: a live node; every node structure starts alike.
        NodeType::from_raw(unsafe { (*self.ptr()).kind })
    }

    pub fn is_document(&self) -> bool {
        matches!(self.kind(), NodeType::Document | NodeType::HtmlDocument)
    }

    /// Whether the node has the fields after `doc` of an element node.
    fn has_node_fields(&self) -> bool {
        use NodeType::*;
        matches!(self.kind(), Element | Text | CData | EntityRef | Pi | Comment | Fragment | XInclude)
    }

    /// A declaration belongs to its DTD's tables and stays where it is.
    pub fn is_declaration(&self) -> bool {
        use NodeType::*;
        matches!(self.kind(), Entity | EntityDecl | ElementDecl | AttributeDecl | Notation)
    }

    pub fn document(&self) -> Node {
        let owner = self.owner();
        handle(&owner, owner.doc.cast())
    }

    pub fn same_document(&self, other: &Node) -> bool {
        Rc::ptr_eq(&self.owner(), &other.owner())
    }

    /// What the user keeps with this node, made on first use.
    pub fn user_data(&self) -> &RefCell<Option<Box<dyn Any>>> {
        &self.0.user
    }

    /// What the user keeps with this node's document, made on first use.
    pub fn document_data<T: Default + 'static>(&self) -> Rc<T> {
        let owner = self.owner();
        let mut data = owner.data.borrow_mut();
        let entry = data.get_or_insert_with(|| Rc::new(T::default()));
        entry.clone().downcast::<T>().expect("one type of document data")
    }

    pub fn set_document_data(&self, data: Rc<dyn Any>) {
        *self.owner().data.borrow_mut() = Some(data);
    }

    pub fn stamp(&self) -> Stamp {
        let owner = self.owner();
        Stamp { owner: Rc::downgrade(&owner), changes: owner.changes.get() }
    }

    /// Whether the node is still in the document it was in at `stamp`, and no
    /// tree of that document has changed since.
    pub fn unchanged_since(&self, stamp: &Stamp) -> bool {
        let owner = self.owner();
        std::ptr::eq(stamp.owner.as_ptr(), Rc::as_ptr(&owner)) && stamp.changes == owner.changes.get()
    }

    /// Everything that changes a tree, a name, a namespace or an ID says so.
    pub(crate) fn changed(&self) {
        let owner = self.owner();
        owner.changes.set(owner.changes.get() + 1);
    }

    /// The name as stored: the local name of an element or attribute, the
    /// target of a processing instruction.
    pub fn name(&self) -> Vec<u8> {
        if self.is_document() {
            return Vec::new();
        }
        // SAFETY: the name of a live node.
        unsafe { bytes((*self.ptr()).name).to_vec() }
    }

    /// The namespace of an element or attribute.
    pub fn ns(&self) -> Option<Ns> {
        match self.kind() {
            // SAFETY: both have `ns` at the same place.
            NodeType::Element | NodeType::Attribute => unsafe { read_ns((*self.ptr()).ns) },
            _ => None,
        }
    }

    /// The fragment holding what is inside a `template` element, if it has
    /// one.
    pub fn template_contents(&self) -> Option<Node> {
        let contents = self.owner().templates.borrow().get(&(self.ptr() as usize)).copied()?;
        self.wrap(contents)
    }

    /// As `template_contents`, making the fragment on first use.
    pub fn ensure_template_contents(&self) -> Node {
        if let Some(contents) = self.template_contents() {
            return contents;
        }
        let contents = self.document().new_fragment();
        self.owner().templates.borrow_mut().insert(self.ptr() as usize, contents.ptr());
        contents
    }

    /// The value of an attribute of an element that has it or whose DTD gives
    /// it a default (`xmlGetNsProp`).
    pub fn attribute_or_default(&self, local: &[u8], href: Option<&[u8]>) -> Option<Vec<u8>> {
        if self.kind() != NodeType::Element {
            return None;
        }
        let (local, href) = (cstring(local), href.map(cstring));
        // SAFETY: a live element and terminated strings; the result is new.
        unsafe { ffi::take(ffi::xmlGetNsProp(self.ptr(), local.as_ptr().cast(), pointer(&href))) }
    }

    /// The namespaces declared on an element.
    pub fn declarations(&self) -> Vec<Ns> {
        let mut out = Vec::new();
        if self.kind() == NodeType::Element {
            // SAFETY: the declarations of a live element form a list.
            unsafe {
                let mut ns = (*self.ptr()).nsDef;
                while !ns.is_null() {
                    out.extend(read_ns(ns));
                    ns = (*ns).next;
                }
            }
        }
        out
    }

    /// `dom_entity_reference_fetch_and_sync_declaration`: a reference does
    /// not learn that its declaration has gone, so it is looked up again
    /// before it is read.
    fn sync_declaration(&self) {
        if self.kind() != NodeType::EntityRef {
            return;
        }
        let node = self.ptr();
        // SAFETY: a live reference with a terminated name; the declaration
        // found, if any, is one the document has now.
        unsafe {
            let entity = ffi::xmlGetDocEntity((*node).doc, (*node).name.cast());
            (*node).children = entity.cast();
            (*node).last = entity.cast();
            (*node).content = if entity.is_null() { std::ptr::null_mut() } else { (*entity).content.cast() };
        }
    }

    /// The text of the node and everything below it.
    pub fn content(&self) -> Vec<u8> {
        self.sync_declaration();
        // SAFETY: the library returns a new string.
        unsafe { ffi::take(ffi::xmlNodeGetContent(self.ptr())).unwrap_or_default() }
    }

    pub fn parent(&self) -> Option<Node> {
        if self.is_document() {
            return None;
        }
        // SAFETY: a live node of this document.
        let parent = unsafe { (*self.ptr()).parent };
        self.wrap(parent)
    }

    pub fn first_child(&self) -> Option<Node> {
        if matches!(self.kind(), NodeType::Notation) {
            return None;
        }
        self.sync_declaration();
        // SAFETY: as above.
        let child = unsafe { (*self.ptr()).children };
        self.wrap(child)
    }

    pub fn last_child(&self) -> Option<Node> {
        if matches!(self.kind(), NodeType::Notation) {
            return None;
        }
        self.sync_declaration();
        // SAFETY: as above.
        let child = unsafe { (*self.ptr()).last };
        self.wrap(child)
    }

    pub fn next_sibling(&self) -> Option<Node> {
        if self.is_document() {
            return None;
        }
        // SAFETY: as above.
        let next = unsafe { (*self.ptr()).next };
        self.wrap(next)
    }

    pub fn previous_sibling(&self) -> Option<Node> {
        if self.is_document() {
            return None;
        }
        // SAFETY: as above.
        let prev = unsafe { (*self.ptr()).prev };
        self.wrap(prev)
    }

    pub fn children(&self) -> Vec<Node> {
        let mut out = Vec::new();
        // An entity reference does not own what it refers to.
        if self.kind() == NodeType::EntityRef {
            return out;
        }
        let mut next = self.first_child();
        while let Some(node) = next {
            next = node.next_sibling();
            out.push(node);
        }
        out
    }

    pub fn attributes(&self) -> Vec<Node> {
        let mut out = Vec::new();
        if self.kind() == NodeType::Element {
            // SAFETY: the attributes of a live element form a list.
            let mut next = self.wrap(unsafe { (*self.ptr()).properties });
            while let Some(attr) = next {
                next = attr.next_sibling();
                out.push(attr);
            }
        }
        out
    }

    /// The entities a doctype declares, or nodes standing for its notations,
    /// in the order of the library's table.
    pub fn declared(&self, notations: bool) -> Vec<Node> {
        if !matches!(self.kind(), NodeType::Dtd | NodeType::DocumentType) {
            return Vec::new();
        }
        let mut found: Vec<*mut c_void> = Vec::new();
        // SAFETY: a live doctype; its tables are its own or null.
        unsafe {
            let dtd = &*self.ptr().cast::<ffi::xmlDtd>();
            let table = if notations { dtd.notations } else { dtd.entities };
            if !table.is_null() {
                ffi::xmlHashScan(table, gather, (&raw mut found).cast());
            }
        }
        let wrapped = found.into_iter().filter_map(|payload| match notations {
            true => self.notation(payload.cast()),
            false => self.wrap(payload.cast()),
        });
        wrapped.collect()
    }

    /// The node for a notation of this doctype, as PHP's `create_notation`
    /// makes one: an entity record of the notation kind.
    fn notation(&self, notation: *const ffi::xmlNotation) -> Option<Node> {
        // SAFETY: a notation of the live doctype; its strings are terminated
        // or null. The record is zeroed before its fields are set and is
        // freed with the document.
        let made = unsafe {
            let key = (self.ptr() as usize, bytes((*notation).name).to_vec());
            let owner = self.owner();
            let mut made = owner.notations.borrow_mut();
            *made.entry(key).or_insert_with(|| {
                let record = ffi::xmlMalloc(size_of::<ffi::xmlEntity>()).cast::<ffi::xmlEntity>();
                record.write_bytes(0, 1);
                (*record).kind = 12;
                (*record).name = ffi::xmlStrdup((*notation).name);
                (*record).ExternalID = ffi::xmlStrdup((*notation).PublicID);
                (*record).SystemID = ffi::xmlStrdup((*notation).SystemID);
                (*record).parent = self.ptr().cast();
                (*record).doc = owner.doc;
                record
            })
        };
        self.wrap(made.cast())
    }

    pub fn line(&self) -> i64 {
        // SAFETY: a live node.
        unsafe { ffi::xmlGetLineNo(self.ptr()) as i64 }
    }

    /// The line of an element, text, comment or processing instruction, as
    /// far as the field for it reaches. A text node keeps a line past that in
    /// `psvi`, where `xmlGetLineNo` looks for it.
    pub fn set_line(&self, line: u64) {
        use NodeType::*;
        let kind = self.kind();
        if matches!(kind, Element | Text | CData | Comment | Pi) {
            let short = u16::try_from(line).unwrap_or(u16::MAX);
            // SAFETY: a live node of a kind that has these fields; the library
            // reads a number, not an address, from `psvi` of such a text.
            unsafe {
                (*self.ptr()).line = short;
                if short == u16::MAX && kind == Text {
                    (*self.ptr()).psvi = std::ptr::without_provenance_mut(line as usize);
                }
            }
        }
    }

    pub fn path(&self) -> Option<Vec<u8>> {
        // SAFETY: a live node; the result is a new string.
        unsafe { ffi::take(ffi::xmlGetNodePath(self.ptr())) }
    }

    pub fn base_uri(&self) -> Option<Vec<u8>> {
        // SAFETY: a live node of its document.
        unsafe { ffi::take(ffi::xmlNodeGetBase(self.doc_ptr(), self.ptr())) }
    }

    /// Whether `self` is `other` or one of its ancestors.
    pub fn contains(&self, other: &Node) -> bool {
        let mut next = Some(other.clone());
        while let Some(node) = next {
            if node == *self {
                return true;
            }
            next = node.parent();
        }
        false
    }

    /// Takes the node out of its parent; the document keeps it.
    pub fn unlink(&self) {
        self.changed();
        if self.is_document() || self.is_declaration() {
            return;
        }
        let node = self.ptr();
        let owner = self.owner();
        // SAFETY: the neighbours of a live node are live nodes of the same
        // tree, and each pointer to `node` is replaced.
        unsafe {
            if (*node).parent.is_null() {
                return;
            }
            let parent = (*node).parent;
            let attribute = self.kind() == NodeType::Attribute;
            if attribute {
                if (*node.cast::<ffi::xmlAttr>()).atype == 2 {
                    ffi::xmlRemoveID(owner.doc, node);
                }
                if (*parent).properties == node {
                    (*parent).properties = (*node).next;
                }
            } else {
                if (*parent).children == node {
                    (*parent).children = (*node).next;
                }
                if (*parent).last == node {
                    (*parent).last = (*node).prev;
                }
            }
            if (*owner.doc).intSubset == node.cast() {
                (*owner.doc).intSubset = std::ptr::null_mut();
            }
            if !(*node).prev.is_null() {
                (*(*node).prev).next = (*node).next;
            }
            if !(*node).next.is_null() {
                (*(*node).next).prev = (*node).prev;
            }
            (*node).parent = std::ptr::null_mut();
            (*node).prev = std::ptr::null_mut();
            (*node).next = std::ptr::null_mut();
        }
        owner.orphans.borrow_mut().insert(node as usize);
    }

    /// Puts `child` into this node, before `before` or at the end. False
    /// when the tree cannot take it: another document, a cycle, or a kind of
    /// node that has no place there. Adjacent texts stay separate.
    pub fn insert(&self, child: &Node, before: Option<&Node>) -> bool {
        self.changed();
        use NodeType::*;
        let holds = matches!(self.kind(), Element | Document | HtmlDocument | Fragment | Attribute);
        let fits = !matches!(child.kind(), Document | HtmlDocument | Attribute | Fragment);
        if !holds || !fits || child.is_declaration() || !self.same_document(child) || child.contains(self) {
            return false;
        }
        if let Some(before) = before {
            if before == child {
                return true;
            }
            if before.parent().as_ref() != Some(self) || before.kind() == Attribute {
                return false;
            }
        }
        child.unlink();
        let (parent, node) = (self.ptr(), child.ptr());
        let owner = self.owner();
        // SAFETY: all three are live nodes of one document, `node` is in no
        // tree, and `before` is a child of `parent`.
        unsafe {
            let next = before.map_or(std::ptr::null_mut(), Node::ptr);
            let prev = if next.is_null() { (*parent).last } else { (*next).prev };
            (*node).parent = parent;
            (*node).next = next;
            (*node).prev = prev;
            if prev.is_null() {
                (*parent).children = node;
            } else {
                (*prev).next = node;
            }
            if next.is_null() {
                (*parent).last = node;
            } else {
                (*next).prev = node;
            }
            if matches!(child.kind(), Dtd | DocumentType) && self.is_document() {
                (*owner.doc).intSubset = node.cast();
            }
        }
        owner.orphans.borrow_mut().remove(&(node as usize));
        true
    }

    /// Puts an attribute node on this element, at the end; the one of the
    /// same name and namespace must have been taken off.
    pub fn add_attribute(&self, attr: &Node) -> bool {
        self.changed();
        if self.kind() != NodeType::Element || attr.kind() != NodeType::Attribute || !self.same_document(attr) {
            return false;
        }
        attr.unlink();
        let (element, node) = (self.ptr(), attr.ptr());
        // SAFETY: a live element and a live attribute that is on no element.
        unsafe {
            let mut last = (*element).properties;
            while !last.is_null() && !(*last).next.is_null() {
                last = (*last).next;
            }
            (*node).parent = element;
            (*node).prev = last;
            if last.is_null() {
                (*element).properties = node;
            } else {
                (*last).next = node;
            }
        }
        self.owner().orphans.borrow_mut().remove(&(node as usize));
        true
    }

    /// Moves the node, out of its parent, to the document of `document`.
    pub fn move_to(&self, document: &Node) -> bool {
        if self.is_document() || self.is_declaration() {
            return false;
        }
        self.unlink();
        let (from, to) = (self.owner(), document.owner());
        if Rc::ptr_eq(&from, &to) {
            return true;
        }
        // The library does not adopt a fragment: its children move one by
        // one and go back into it.
        let fragment = self.kind() == NodeType::Fragment;
        let children = if fragment { self.children() } else { Vec::new() };
        children.iter().for_each(Node::unlink);
        // SAFETY: the node is in no tree and both documents are live. The
        // library does not move doctypes; one without declarations, like an
        // empty fragment, only needs its document field set.
        let moved = unsafe {
            if fragment {
                (*self.ptr()).doc = to.doc;
                0
            } else if self.kind() == NodeType::Dtd {
                if (*self.ptr()).children.is_null() {
                    (*self.ptr()).doc = to.doc;
                    0
                } else {
                    -1
                }
            } else {
                ffi::xmlDOMWrapAdoptNode(std::ptr::null_mut(), from.doc, self.ptr(), to.doc, std::ptr::null_mut(), 0)
            }
        };
        if moved != 0 {
            return false;
        }
        // Handles that are not reached below still keep the new document.
        from.moved_to.borrow_mut().push(to.clone());
        from.orphans.borrow_mut().remove(&(self.ptr() as usize));
        to.orphans.borrow_mut().insert(self.ptr() as usize);
        let mut list = vec![self.clone()];
        let mut templates = Vec::new();
        while let Some(node) = list.pop() {
            let key = node.ptr() as usize;
            let entry = from.handles.borrow_mut().remove(&key);
            if let Some(weak) = entry {
                if let Some(handle) = weak.upgrade() {
                    *handle.owner.borrow_mut() = to.clone();
                }
                to.handles.borrow_mut().insert(key, weak);
            }
            // The handles made here are dropped again with their entries.
            *node.0.owner.borrow_mut() = to.clone();
            to.handles.borrow_mut().entry(key).or_insert_with(|| Rc::downgrade(&node.0));
            list.extend(node.attributes());
            list.extend(node.children());
            templates.extend(from.templates.borrow_mut().remove(&key).map(|contents| (key, contents)));
        }
        for (element, contents) in templates {
            handle(&from, contents).move_to(document);
            to.templates.borrow_mut().insert(element, contents);
        }
        for child in &children {
            child.move_to(document);
            self.insert(child, None);
        }
        true
    }

    /// Declares the namespaces the subtree uses and no ancestor declares.
    pub fn reconcile_ns(&self) {
        self.changed();
        if self.kind() == NodeType::Element {
            // SAFETY: a live element of its document.
            unsafe { ffi::xmlReconciliateNs(self.doc_ptr(), self.ptr()) };
        }
    }

    /// A copy of this node for the document of `document`, in no tree; `deep`
    /// copies the children too.
    pub fn copy_to(&self, document: &Node, deep: bool) -> Option<Node> {
        if self.is_document() {
            // SAFETY: a live document; the copy is new and ours.
            let copy = unsafe { ffi::xmlCopyDoc(self.doc_ptr(), c_int::from(deep)) };
            let copy = (!copy.is_null()).then(|| adopt_document(copy))?;
            // Whether the declaration says `standalone`, and what, stays.
            copy.copy_standalone(self);
            if deep {
                self.copy_templates(&copy);
            }
            return Some(copy);
        }
        // SAFETY: a live node and a live document.
        let copy = unsafe {
            if self.kind() == NodeType::Dtd {
                // As `dom_clone_node`: a doctype is copied with its subset.
                let dtd = ffi::xmlCopyDtd(self.ptr().cast());
                if !dtd.is_null() {
                    ffi::xmlSetTreeDoc(dtd.cast(), document.doc_ptr());
                }
                dtd.cast()
            } else {
                ffi::xmlDocCopyNode(self.ptr(), document.doc_ptr(), if deep { 1 } else { 2 })
            }
        };
        let copy = document.wrap_new(copy)?;
        if deep {
            self.copy_templates(&copy);
        }
        Some(copy)
    }

    /// Gives the elements of a deep copy of this node what is inside the
    /// templates they were copied from.
    fn copy_templates(&self, copy: &Node) {
        if self.owner().templates.borrow().is_empty() {
            return;
        }
        let mut pending = vec![(self.clone(), copy.clone())];
        while let Some((original, copy)) = pending.pop() {
            if let Some(contents) = original.template_contents() {
                let made = copy.ensure_template_contents();
                for child in contents.children() {
                    if let Some(child) = child.copy_to(&copy.document(), true) {
                        made.insert(&child, None);
                    }
                }
            }
            pending.extend(original.children().into_iter().zip(copy.children()));
        }
    }

    /// Replaces the content of a text, CDATA section, comment or processing
    /// instruction.
    pub fn set_text(&self, text: &[u8]) {
        self.changed();
        use NodeType::*;
        if matches!(self.kind(), Text | CData | Comment | Pi) {
            // SAFETY: these hold nothing but their content.
            unsafe { ffi::xmlNodeSetContentLen(self.ptr(), text.as_ptr(), text.len() as c_int) };
        }
    }

    /// Replaces the children of an element, attribute or fragment with one
    /// text node, or with nothing for empty text.
    pub fn set_children_text(&self, text: &[u8]) {
        use NodeType::*;
        if !matches!(self.kind(), Element | Attribute | Fragment) {
            return;
        }
        // SAFETY: `atype` of a live attribute.
        let id = self.kind() == Attribute && unsafe { (*self.ptr().cast::<ffi::xmlAttr>()).atype == 2 };
        if id {
            self.set_id(false);
        }
        for child in self.children() {
            child.unlink();
        }
        if !text.is_empty() {
            let child = self.document().new_text(text);
            self.insert(&child, None);
        }
        if id {
            self.set_id(true);
        }
    }

    /// Has a text node written as it is, without escaping.
    pub fn keep_raw(&self) {
        if self.kind() == NodeType::Text {
            // SAFETY: a live text node, whose name the library never frees; it
            // knows this one by its address.
            unsafe { (*self.ptr()).name = (&raw const ffi::xmlStringTextNoenc).cast() };
        }
    }

    pub fn set_name(&self, name: &[u8]) {
        self.changed();
        if self.has_node_fields() || self.kind() == NodeType::Attribute {
            // SAFETY: the library replaces the name of a live node.
            unsafe { ffi::xmlNodeSetName(self.ptr(), cstring(name).as_ptr().cast()) };
        }
    }

    pub fn new_element(&self, name: &[u8]) -> Node {
        let name = cstring(name);
        // SAFETY: a live document and a terminated name.
        let ptr = unsafe {
            ffi::xmlNewDocNode(self.doc_ptr(), std::ptr::null_mut(), name.as_ptr().cast(), std::ptr::null())
        };
        self.wrap_new(ptr).expect("a new element")
    }

    /// An element whose content is read as `xmlNewDocNode` reads it: entity
    /// references are resolved, and a stray `&` is an error it reports.
    pub fn new_element_with(&self, name: &[u8], content: &[u8]) -> Node {
        let (name, content) = (cstring(name), cstring(content));
        // SAFETY: a live document and terminated strings.
        let ptr = unsafe {
            ffi::xmlNewDocNode(self.doc_ptr(), std::ptr::null_mut(), name.as_ptr().cast(), content.as_ptr().cast())
        };
        self.wrap_new(ptr).expect("a new element")
    }

    pub fn new_text(&self, text: &[u8]) -> Node {
        // SAFETY: a live document; the length is the buffer's.
        let ptr = unsafe { ffi::xmlNewDocTextLen(self.doc_ptr(), text.as_ptr(), text.len() as c_int) };
        let node = self.wrap_new(ptr).expect("a new text");
        // An empty text has no content string; DOM's has an empty one.
        if text.is_empty() {
            node.set_text(b"");
        }
        node
    }

    pub fn new_comment(&self, text: &[u8]) -> Node {
        // SAFETY: a live document and a terminated string.
        let ptr = unsafe { ffi::xmlNewDocComment(self.doc_ptr(), cstring(text).as_ptr().cast()) };
        self.wrap_new(ptr).expect("a new comment")
    }

    pub fn new_cdata(&self, text: &[u8]) -> Node {
        // SAFETY: a live document; the length is the buffer's.
        let ptr = unsafe { ffi::xmlNewCDataBlock(self.doc_ptr(), text.as_ptr(), text.len() as c_int) };
        self.wrap_new(ptr).expect("a new CDATA section")
    }

    pub fn new_pi(&self, target: &[u8], data: &[u8]) -> Node {
        let (target, data) = (cstring(target), cstring(data));
        // SAFETY: a live document and terminated strings.
        let value = if data.as_bytes().is_empty() { std::ptr::null() } else { data.as_ptr().cast() };
        let ptr = unsafe { ffi::xmlNewDocPI(self.doc_ptr(), target.as_ptr().cast(), value) };
        self.wrap_new(ptr).expect("a new processing instruction")
    }

    /// A doctype as the internal subset of this document, which has none yet.
    pub fn new_doctype(&self, name: &[u8], public_id: &[u8], system_id: &[u8]) -> Option<Node> {
        self.changed();
        let name = cstring(name);
        let public_id = (!public_id.is_empty()).then(|| cstring(public_id));
        let system_id = (!system_id.is_empty()).then(|| cstring(system_id));
        // SAFETY: a live document and terminated or null strings. The library
        // makes nothing when the document has a subset already.
        let ptr = unsafe {
            if !(*self.doc_ptr()).intSubset.is_null() {
                return None;
            }
            ffi::xmlCreateIntSubset(self.doc_ptr(), name.as_ptr().cast(), pointer(&public_id), pointer(&system_id))
        };
        self.wrap(ptr)
    }

    pub fn new_fragment(&self) -> Node {
        // SAFETY: a live document.
        let ptr = unsafe { ffi::xmlNewDocFragment(self.doc_ptr()) };
        self.wrap_new(ptr).expect("a new fragment")
    }

    pub fn new_entity_reference(&self, name: &[u8]) -> Option<Node> {
        // SAFETY: a live document and a terminated name.
        let ptr = unsafe { ffi::xmlNewReference(self.doc_ptr(), cstring(name).as_ptr().cast()) };
        self.wrap_new(ptr)
    }

    /// An attribute on no element, its value taken as text.
    pub fn new_attribute(&self, name: &[u8], value: &[u8]) -> Node {
        let name = cstring(name);
        // SAFETY: a live document and a terminated name.
        let ptr = unsafe { ffi::xmlNewDocProp(self.doc_ptr(), name.as_ptr().cast(), std::ptr::null()) };
        let attr = self.wrap_new(ptr).expect("a new attribute");
        attr.set_children_text(value);
        attr
    }

    /// Declares a namespace on this element. `None` when the prefix is
    /// already declared here.
    pub fn declare_ns(&self, ns: &Ns) -> Option<()> {
        self.changed();
        if self.kind() != NodeType::Element {
            return None;
        }
        let href = cstring(&ns.href);
        let prefix = ns.prefix.as_deref().map(cstring);
        // SAFETY: a live element and terminated strings.
        let made = unsafe { ffi::xmlNewNs(self.ptr(), href.as_ptr().cast(), pointer(&prefix)) };
        (!made.is_null()).then_some(())
    }

    /// Changes the URI of the declaration for `prefix` on this element; the
    /// nodes in the namespace follow. False when there is no such one.
    pub fn redeclare_ns(&self, ns: &Ns) -> bool {
        self.changed();
        if self.kind() != NodeType::Element {
            return false;
        }
        // SAFETY: the declaration list of a live element; the old URI is the
        // library's string and is replaced by one of its own.
        unsafe {
            let mut next = (*self.ptr()).nsDef;
            while !next.is_null() {
                if read_ns(next).is_some_and(|n| n.prefix == ns.prefix) {
                    ffi::xmlFree((*next).href as *mut c_void);
                    (*next).href = ffi::xmlStrdup(cstring(&ns.href).as_ptr().cast());
                    return true;
                }
                next = (*next).next;
            }
        }
        false
    }

    /// The namespace `prefix` stands for at this node.
    pub fn lookup_ns(&self, prefix: Option<&[u8]>) -> Option<Ns> {
        let prefix = prefix.map(cstring);
        // SAFETY: a live node of its document.
        unsafe { read_ns(ffi::xmlSearchNs(self.doc_ptr(), self.ptr(), pointer(&prefix))) }
    }

    /// A declaration in scope for the namespace `href`.
    pub fn lookup_prefix(&self, href: &[u8]) -> Option<Ns> {
        // SAFETY: as above.
        unsafe { read_ns(ffi::xmlSearchNsByHref(self.doc_ptr(), self.ptr(), cstring(href).as_ptr().cast())) }
    }

    /// Puts the element or attribute in the namespace that is declared for
    /// `prefix` in scope (of an attribute: at its element). False when
    /// `prefix` is not declared as `href` there.
    pub fn use_ns(&self, prefix: Option<&[u8]>, href: &[u8]) -> bool {
        let scope = match self.kind() {
            NodeType::Element => self.ptr(),
            // SAFETY: the parent of a live attribute.
            NodeType::Attribute => unsafe { (*self.ptr()).parent },
            _ => return false,
        };
        self.use_ns_at(scope, prefix, href)
    }

    /// As `use_ns`, with the declaration looked for at `element`, which need
    /// not be where the node is.
    pub fn use_ns_of(&self, element: &Node, prefix: Option<&[u8]>, href: &[u8]) -> bool {
        matches!(self.kind(), NodeType::Element | NodeType::Attribute)
            && self.same_document(element)
            && self.use_ns_at(element.ptr(), prefix, href)
    }

    fn use_ns_at(&self, scope: *mut ffi::xmlNode, prefix: Option<&[u8]>, href: &[u8]) -> bool {
        self.changed();
        if scope.is_null() {
            return false;
        }
        let prefix = prefix.map(cstring);
        // SAFETY: a live element of this document.
        unsafe {
            let ns = ffi::xmlSearchNs(self.doc_ptr(), scope, pointer(&prefix));
            if ns.is_null() || bytes((*ns).href) != href {
                return false;
            }
            (*self.ptr()).ns = ns;
        }
        true
    }

    pub fn clear_ns(&self) {
        self.changed();
        if matches!(self.kind(), NodeType::Element | NodeType::Attribute) {
            // SAFETY: a live element or attribute.
            unsafe { (*self.ptr()).ns = std::ptr::null_mut() };
        }
    }

    /// Puts the element or attribute in a namespace that no element declares:
    /// the document keeps one for each prefix and URI.
    pub fn set_ns_kept(&self, prefix: Option<&[u8]>, href: &[u8]) {
        self.changed();
        if !matches!(self.kind(), NodeType::Element | NodeType::Attribute) {
            return;
        }
        let owner = self.owner();
        // SAFETY: a live document; the list holds live namespaces that the
        // document keeps until it is freed.
        unsafe {
            let ns = if prefix == Some(b"xml") {
                ffi::xmlSearchNs(owner.doc, owner.doc.cast(), c"xml".as_ptr().cast())
            } else {
                let kept = owner.old_ns.borrow().iter().copied().find(|&ns| {
                    read_ns(ns).is_some_and(|n| n.prefix.as_deref() == prefix && n.href == href)
                });
                kept.unwrap_or_else(|| {
                    let (href, prefix) = (cstring(href), prefix.map(cstring));
                    let made = ffi::xmlNewNs(std::ptr::null_mut(), href.as_ptr().cast(), pointer(&prefix));
                    if !made.is_null() {
                        owner.old_ns.borrow_mut().push(made);
                    }
                    made
                })
            };
            (*self.ptr()).ns = ns;
        }
    }

    /// Turns the namespace declarations of an element into attributes in the
    /// namespace of `xmlns`, before its other attributes, as the DOM of the
    /// web has them. Nodes keep the namespaces they are in.
    pub fn declarations_to_attributes(&self) {
        self.changed();
        const XMLNS: &[u8] = b"http://www.w3.org/2000/xmlns/";
        let declared = self.declarations();
        if declared.is_empty() {
            return;
        }
        // SAFETY: the declaration list of a live element, moved whole to the
        // document, which frees it.
        unsafe {
            let mut ns = (*self.ptr()).nsDef;
            (*self.ptr()).nsDef = std::ptr::null_mut();
            while !ns.is_null() {
                let next = (*ns).next;
                (*ns).next = std::ptr::null_mut();
                self.owner().old_ns.borrow_mut().push(ns);
                ns = next;
            }
        }
        // SAFETY: a live element.
        let first_other = unsafe { (*self.ptr()).properties };
        let mut first_made = None;
        let document = self.document();
        for ns in declared {
            let attribute = match &ns.prefix {
                Some(prefix) => {
                    let attribute = document.new_attribute(prefix, &ns.href);
                    attribute.set_ns_kept(Some(b"xmlns"), XMLNS);
                    attribute
                }
                None => {
                    let attribute = document.new_attribute(b"xmlns", &ns.href);
                    attribute.set_ns_kept(None, XMLNS);
                    attribute
                }
            };
            self.add_attribute(&attribute);
            first_made.get_or_insert(attribute);
        }
        let Some(first_made) = first_made.filter(|_| !first_other.is_null()) else { return };
        // SAFETY: the attribute list of a live element, its two parts swapped.
        unsafe {
            let (element, first) = (self.ptr(), first_made.ptr());
            (*(*first).prev).next = std::ptr::null_mut();
            (*first).prev = std::ptr::null_mut();
            let mut last = first;
            while !(*last).next.is_null() {
                last = (*last).next;
            }
            (*last).next = first_other;
            (*first_other).prev = last;
            (*element).properties = first;
        }
    }

    /// Takes a declaration off the element. Nodes may still refer to it, so
    /// the document keeps it.
    pub fn remove_declaration(&self, prefix: Option<&[u8]>) -> bool {
        self.detach_declaration(prefix).is_some()
    }

    /// `dom_remove_attribute` for a declaration: what is below and used it
    /// gets a declaration again, on the highest element that needs one.
    pub fn remove_declaration_redeclaring(&self, prefix: Option<&[u8]>) -> bool {
        let Some(removed) = self.detach_declaration(prefix) else { return false };
        let mut pending: Vec<(*mut xmlNode, *mut ffi::xmlNs)> = vec![(self.ptr(), std::ptr::null_mut())];
        while let Some((element, mut made)) = pending.pop() {
            // SAFETY: live elements of this tree; `removed` is kept by the
            // document.
            unsafe {
                let redeclare = |made: &mut *mut ffi::xmlNs, element| {
                    if made.is_null() {
                        *made = ffi::xmlNewNs(element, (*removed).href, (*removed).prefix);
                    }
                    *made
                };
                if (*element).ns == removed {
                    (*element).ns = redeclare(&mut made, element);
                }
                let mut attribute = (*element).properties;
                while !attribute.is_null() {
                    if (*attribute).ns == removed {
                        (*attribute).ns = redeclare(&mut made, element);
                    }
                    attribute = (*attribute).next;
                }
                let mut child = (*element).last;
                while !child.is_null() {
                    if NodeType::from_raw((*child).kind) == NodeType::Element {
                        pending.push((child, made));
                    }
                    child = (*child).prev;
                }
            }
        }
        true
    }

    /// `dom_eliminate_ns`: the declaration goes, and what used it is in no
    /// namespace.
    pub fn eliminate_declaration(&self, prefix: Option<&[u8]>) -> bool {
        let Some(removed) = self.detach_declaration(prefix) else { return false };
        let mut pending = vec![self.ptr()];
        while let Some(element) = pending.pop() {
            // SAFETY: as above.
            unsafe {
                if (*element).ns == removed {
                    (*element).ns = std::ptr::null_mut();
                }
                let mut attribute = (*element).properties;
                while !attribute.is_null() {
                    if (*attribute).ns == removed {
                        (*attribute).ns = std::ptr::null_mut();
                    }
                    attribute = (*attribute).next;
                }
                let mut child = (*element).children;
                while !child.is_null() {
                    if NodeType::from_raw((*child).kind) == NodeType::Element {
                        pending.push(child);
                    }
                    child = (*child).next;
                }
            }
        }
        true
    }

    /// Puts an attribute in the very namespace another node of the document is
    /// in: `cloneNode` of an attribute, which the library leaves in none.
    pub fn share_ns(&self, other: &Node) {
        self.changed();
        let attributes = self.kind() == NodeType::Attribute && other.kind() == NodeType::Attribute;
        if attributes && self.same_document(other) {
            // SAFETY: both are live attributes of one document, which keeps
            // its namespaces.
            unsafe { (*self.ptr()).ns = (*other.ptr()).ns };
        }
    }

    fn detach_declaration(&self, prefix: Option<&[u8]>) -> Option<*mut ffi::xmlNs> {
        self.changed();
        if self.kind() != NodeType::Element {
            return None;
        }
        // SAFETY: the declaration list of a live element.
        unsafe {
            let mut link: *mut *mut ffi::xmlNs = &mut (*self.ptr()).nsDef;
            while !(*link).is_null() {
                let ns = *link;
                if ((*ns).prefix.is_null() && prefix.is_none()) || prefix == Some(bytes((*ns).prefix)) {
                    *link = (*ns).next;
                    (*ns).next = std::ptr::null_mut();
                    self.owner().old_ns.borrow_mut().push(ns);
                    return Some(ns);
                }
                link = &mut (*ns).next;
            }
        }
        None
    }

    /// Makes an attribute an ID, or stops it being one.
    pub fn set_id(&self, is_id: bool) {
        self.changed();
        if self.kind() != NodeType::Attribute {
            return;
        }
        let value = cstring(&self.content());
        // SAFETY: a live attribute of its document.
        unsafe {
            let attr = self.ptr().cast::<ffi::xmlAttr>();
            if is_id {
                ffi::xmlAddIDSafe(self.ptr(), value.as_ptr().cast());
                (*attr).atype = 2;
            } else if (*attr).atype == 2 {
                ffi::xmlRemoveID(self.doc_ptr(), self.ptr());
                (*attr).atype = 0;
            }
        }
    }

    /// Makes an attribute of an element an ID if it is one by its name or by
    /// the DTD, as `xmlSetProp` does.
    pub fn register_id(&self, element: &Node) {
        if self.kind() != NodeType::Attribute || !self.same_document(element) {
            return;
        }
        // SAFETY: a live element and attribute of one document.
        if unsafe { ffi::xmlIsID(self.doc_ptr(), element.ptr(), self.ptr()) } == 1 {
            self.set_id(true);
        }
    }

    /// Whether an attribute is an ID.
    pub fn is_id(&self) -> bool {
        // SAFETY: `atype` of a live attribute.
        self.kind() == NodeType::Attribute && unsafe { (*self.ptr().cast::<ffi::xmlAttr>()).atype == 2 }
    }

    /// The first element of a document, in document order, that has an ID
    /// attribute with this value. The library's own table keeps the first
    /// element that registered one, which changes in the tree do not follow,
    /// so one is made here and kept until something changes.
    pub fn element_by_id(&self, id: &[u8]) -> Option<Node> {
        let owner = self.owner();
        let mut ids = owner.ids.borrow_mut();
        let now = owner.changes.get();
        if ids.as_ref().is_none_or(|(then, _)| *then != now) {
            *ids = Some((now, self.ids()));
        }
        let address = *ids.as_ref()?.1.get(id)?;
        self.wrap(address as *mut xmlNode)
    }

    /// The elements of the document by their ID.
    fn ids(&self) -> HashMap<Vec<u8>, usize> {
        let mut ids = HashMap::new();
        let mut pending = self.document().children();
        pending.reverse();
        while let Some(node) = pending.pop() {
            if node.kind() != NodeType::Element {
                continue;
            }
            for attribute in node.attributes().into_iter().filter(Node::is_id) {
                ids.entry(attribute.content()).or_insert(node.ptr() as usize);
            }
            pending.extend(node.children().into_iter().rev());
        }
        ids
    }

    // The document's own fields. All are for document nodes.

    fn doc_fields(&self) -> &ffi::xmlDoc {
        // SAFETY: the owner's document is live as long as the handle.
        unsafe { &*self.doc_ptr() }
    }

    pub fn version(&self) -> Option<Vec<u8>> {
        let text = self.doc_fields().version;
        // SAFETY: a terminated string or null.
        (!text.is_null()).then(|| unsafe { bytes(text).to_vec() })
    }

    pub fn encoding(&self) -> Option<Vec<u8>> {
        let text = self.doc_fields().encoding;
        // SAFETY: as above.
        (!text.is_null()).then(|| unsafe { bytes(text).to_vec() })
    }

    pub fn url(&self) -> Option<Vec<u8>> {
        let text = self.doc_fields().URL;
        // SAFETY: as above.
        (!text.is_null()).then(|| unsafe { bytes(text).to_vec() })
    }

    /// The `standalone` of the XML declaration, if it says.
    pub fn standalone_declared(&self) -> Option<bool> {
        match self.doc_fields().standalone {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn standalone(&self) -> bool {
        self.doc_fields().standalone > 0
    }

    fn replace_string(slot: *mut *mut u8, value: Option<&[u8]>) {
        // SAFETY: the slot holds a string of the library's allocator or null.
        unsafe {
            if !(*slot).is_null() {
                ffi::xmlFree((*slot).cast::<c_void>());
            }
            *slot = value.map_or(std::ptr::null_mut(), |v| ffi::xmlStrdup(cstring(v).as_ptr().cast()));
        }
    }

    pub fn set_version(&self, version: Option<&[u8]>) {
        // SAFETY: a field of the live document.
        Self::replace_string(unsafe { &mut (*self.doc_ptr()).version }, version);
    }

    pub fn set_encoding(&self, encoding: Option<&[u8]>) {
        // SAFETY: as above.
        Self::replace_string(unsafe { &mut (*self.doc_ptr()).encoding }, encoding);
    }

    pub fn set_url(&self, url: Option<&[u8]>) {
        // SAFETY: as above.
        Self::replace_string(unsafe { &mut (*self.doc_ptr()).URL }, url);
    }

    pub fn set_standalone(&self, standalone: bool) {
        // SAFETY: a field of the live document.
        unsafe { (*self.doc_ptr()).standalone = c_int::from(standalone) };
    }

    /// Takes from another document whether its declaration says
    /// `standalone`, and what.
    pub fn copy_standalone(&self, from: &Node) {
        let standalone = from.doc_fields().standalone;
        // SAFETY: a field of the live document.
        unsafe { (*self.doc_ptr()).standalone = standalone };
    }

    /// The doctype of a document.
    pub fn doctype(&self) -> Option<Node> {
        self.children().into_iter().find(|n| matches!(n.kind(), NodeType::Dtd | NodeType::DocumentType))
    }

    /// The public and system identifiers of a doctype or an entity
    /// declaration.
    pub fn external_ids(&self) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        // SAFETY: the structure matches the node's kind; strings are
        // terminated or null.
        unsafe {
            let (public, system): (*const u8, *const u8) = match self.kind() {
                NodeType::Dtd | NodeType::DocumentType => {
                    let dtd = &*self.ptr().cast::<ffi::xmlDtd>();
                    (dtd.ExternalID, dtd.SystemID)
                }
                NodeType::EntityDecl | NodeType::Notation => {
                    let entity = &*self.ptr().cast::<ffi::xmlEntity>();
                    (entity.ExternalID, entity.SystemID)
                }
                _ => return (None, None),
            };
            (
                (!public.is_null()).then(|| bytes(public).to_vec()),
                (!system.is_null()).then(|| bytes(system).to_vec()),
            )
        }
    }

    /// The notation of an unparsed entity declaration.
    pub fn entity_notation(&self) -> Option<Vec<u8>> {
        if self.kind() != NodeType::EntityDecl {
            return None;
        }
        // SAFETY: an entity declaration.
        unsafe {
            let entity = &*self.ptr().cast::<ffi::xmlEntity>();
            // XML_EXTERNAL_GENERAL_UNPARSED_ENTITY
            let content = || if entity.content.is_null() { Vec::new() } else { bytes(entity.content).to_vec() };
            (entity.etype == 3).then(content)
        }
    }
}
