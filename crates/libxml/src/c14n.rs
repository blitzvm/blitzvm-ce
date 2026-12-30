//! Canonical XML.
//!
//! Follows `ext/dom/namespace_compat.c` and `ext/dom/node.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::ffi::{self, cstring, xmlNode};
use crate::tree::{Node, NodeType};

const XMLNS_NAMESPACE: &[u8] = b"http://www.w3.org/2000/xmlns/";

/// The declarations made for the time of one canonicalization or validation,
/// for a tree whose `xmlns` declarations are attributes (`dom_relink_ns_decls`). The
/// tree is as before when this is dropped.
#[derive(Default)]
pub struct Declarations {
    /// Each made declaration with its element, and the attribute it stands
    /// for, or null.
    made: Vec<(*mut xmlNode, *mut xmlNode)>,
    /// Elements that had a default namespace, which the library would take
    /// for a declaration in scope.
    hidden: Vec<(*mut xmlNode, *mut ffi::xmlNs)>,
}

impl Declarations {
    /// Puts a declaration at the head of the list of `element`; false if there
    /// is no memory for one, and nothing is recorded.
    ///
    /// # Safety
    /// `element` is a live element and the strings are terminated or null.
    /// `href` and `prefix` are copied.
    unsafe fn declare(&mut self, element: *mut xmlNode, href: *const u8, prefix: *const u8, attribute: *mut xmlNode) -> bool {
        // SAFETY: the caller's promise; the record is zeroed before its
        // fields are set, and is freed by `drop`.
        unsafe {
            let ns = ffi::xmlMalloc(size_of::<ffi::xmlNs>()).cast::<ffi::xmlNs>();
            if ns.is_null() {
                return false;
            }
            ns.write_bytes(0, 1);
            // XML_NAMESPACE_DECL
            (*ns).kind = 18;
            (*ns).href = ffi::xmlStrdup(href.cast());
            (*ns).prefix = if prefix.is_null() { std::ptr::null_mut() } else { ffi::xmlStrdup(prefix.cast()) };
            (*ns).next = (*element).nsDef;
            (*element).nsDef = ns;
        }
        self.made.push((element, attribute));
        true
    }

    /// # Safety
    /// `element` is a live element.
    unsafe fn relink(&mut self, element: *mut xmlNode) {
        // SAFETY: the attributes of a live element form a list, and each
        // namespace they or the element use is live.
        unsafe {
            let is_declaration = |attribute: *mut xmlNode| {
                let ns = (*attribute).ns;
                !ns.is_null() && ffi::bytes((*ns).href) == XMLNS_NAMESPACE
            };
            let mut attribute = (*element).properties;
            while !attribute.is_null() {
                let next = (*attribute).next;
                // The attribute leaves the list only for a declaration that
                // will bring it back.
                if is_declaration(attribute) {
                    let value = ffi::take(ffi::xmlNodeGetContent(attribute)).unwrap_or_default();
                    let value = cstring(&value);
                    let prefixed = !(*(*attribute).ns).prefix.is_null();
                    let prefix = if prefixed { (*attribute).name.cast() } else { std::ptr::null() };
                    if self.declare(element, value.as_ptr().cast(), prefix, attribute) {
                        let previous = (*attribute).prev;
                        if previous.is_null() {
                            (*element).properties = next;
                        } else {
                            (*previous).next = next;
                        }
                        if !next.is_null() {
                            (*next).prev = previous;
                        }
                    }
                }
                attribute = next;
            }
            let own = (*element).ns;
            if !own.is_null() && (*own).prefix.is_null() {
                self.hidden.push((element, own));
                (*element).ns = ffi::xmlSearchNs((*element).doc, element, std::ptr::null());
            } else if !own.is_null() {
                self.declare(element, (*own).href.cast(), (*own).prefix.cast(), std::ptr::null_mut());
            }
            let mut attribute = (*element).properties;
            while !attribute.is_null() {
                let ns = (*attribute).ns;
                if !ns.is_null() && !is_declaration(attribute) {
                    let mut existing = (*element).nsDef;
                    let same = |a: *const u8, b: *const u8| match (a.is_null(), b.is_null()) {
                        (true, true) => true,
                        (false, false) => ffi::bytes(a) == ffi::bytes(b),
                        _ => false,
                    };
                    while !existing.is_null() && !same((*existing).prefix.cast(), (*ns).prefix.cast()) {
                        existing = (*existing).next;
                    }
                    if existing.is_null() {
                        self.declare(element, (*ns).href.cast(), (*ns).prefix.cast(), std::ptr::null_mut());
                    }
                }
                attribute = (*attribute).next;
            }
        }
    }

    /// Relinks every element of the document.
    pub fn of(document: &Node) -> Declarations {
        let mut declarations = Declarations::default();
        let mut pending = document.children();
        pending.reverse();
        while let Some(node) = pending.pop() {
            if node.kind() == NodeType::Element {
                // SAFETY: a live element.
                unsafe { declarations.relink(node.ptr()) };
                pending.extend(node.children().into_iter().rev());
            }
        }
        declarations
    }
}

impl Drop for Declarations {
    fn drop(&mut self) {
        // SAFETY: the elements are live, and each entry is undone once, the
        // last first.
        unsafe {
            for &(element, ns) in self.hidden.iter().rev() {
                (*element).ns = ns;
            }
            for &(element, attribute) in self.made.iter().rev() {
                let ns = (*element).nsDef;
                (*element).nsDef = (*ns).next;
                if !attribute.is_null() {
                    let (previous, next) = ((*attribute).prev, (*attribute).next);
                    if previous.is_null() {
                        (*element).properties = attribute;
                    } else {
                        (*previous).next = attribute;
                    }
                    if !next.is_null() {
                        (*next).prev = attribute;
                    }
                }
                ffi::xmlFreeNs(ns);
            }
        }
    }
}

/// The query given to choose what is written does not select nodes.
pub struct NotANodeSet;

/// The canonical form of a document, or of `node` and what is below it when
/// `node` is not the document. `None` when the library cannot make it.
pub fn canonicalize(
    node: &Node,
    selected: Option<(&[u8], &[(Vec<u8>, Vec<u8>)])>,
    exclusive: bool,
    with_comments: bool,
    inclusive_prefixes: Option<&[Vec<u8>]>,
    declared_by_attributes: bool,
) -> Result<Option<Vec<u8>>, NotANodeSet> {
    let subtree: &[u8] = b"(.//. | .//@* | .//namespace::*)";
    let query = match selected {
        Some((expression, namespaces)) => Some((expression, namespaces)),
        None if !node.is_document() => Some((subtree, &[][..])),
        None => None,
    };
    let prefixes: Vec<_> = inclusive_prefixes.unwrap_or_default().iter().map(|p| cstring(p)).collect();
    let mut pointers: Vec<*mut u8> = prefixes.iter().map(|p| p.as_ptr().cast_mut().cast()).collect();
    pointers.push(std::ptr::null_mut());
    let prefix_list = if inclusive_prefixes.is_some() { pointers.as_mut_ptr() } else { std::ptr::null_mut() };
    // Until the text is written.
    let _declarations = declared_by_attributes.then(|| Declarations::of(&node.document()));
    // SAFETY: the node and its document are live; the XPath context and
    // result are freed here; the prefix strings outlive the call.
    unsafe {
        let doc = node.doc_ptr();
        let mut context = std::ptr::null_mut();
        let mut object = std::ptr::null_mut();
        if let Some((expression, namespaces)) = query {
            context = ffi::xmlXPathNewContext(doc);
            for (prefix, uri) in namespaces {
                ffi::xmlXPathRegisterNs(context, cstring(prefix).as_ptr().cast(), cstring(uri).as_ptr().cast());
            }
            ffi::xmlXPathSetContextNode(node.ptr().cast::<xmlNode>(), context);
            object = ffi::xmlXPathEvalExpression(cstring(expression).as_ptr().cast(), context);
        }
        let failed = query.is_some() && (object.is_null() || (*object).kind != 1);
        let mut result = None;
        if !failed {
            let set = if object.is_null() { std::ptr::null_mut() } else { (*object).nodesetval };
            let mut text = std::ptr::null_mut();
            // XML_C14N_1_0 or XML_C14N_EXCLUSIVE_1_0
            let size = ffi::xmlC14NDocDumpMemory(
                doc,
                set,
                i32::from(exclusive),
                prefix_list,
                i32::from(with_comments),
                &mut text,
            );
            let out = ffi::take(text);
            if size >= 0 {
                result = Some(out.unwrap_or_default());
            }
        }
        if !object.is_null() {
            ffi::xmlXPathFreeObject(object);
        }
        if !context.is_null() {
            ffi::xmlXPathFreeContext(context);
        }
        match failed && selected.is_some() {
            true => Err(NotANodeSet),
            false => Ok(result),
        }
    }
}
