//! XPath evaluation.

use crate::ffi::{self, bytes, cstring, xmlNode};
use crate::tree::{adopt_document, Node, Ns};
use std::cell::RefCell;
use std::ffi::c_int;

/// One member of a node set.
pub enum Item {
    Node(Node),
    /// The namespace axis gives declarations, which are not nodes of the tree.
    Ns { ns: Ns, parent: Option<Node> },
}

pub enum XPathValue {
    Nodes(Vec<Item>),
    Bool(bool),
    Number(f64),
    String(Vec<u8>),
}

/// Which of the caller's functions an expression calls.
pub enum Call<'a> {
    /// `php:function` (`strings` false) or `php:functionString`, which gets
    /// node sets as strings. The first argument names what to run.
    Php { strings: bool },
    /// One of the functions of `XPath::custom`.
    Custom { uri: &'a [u8], name: &'a [u8] },
}

/// The functions PHP code provides to expressions.
pub type Functions<'a> = dyn FnMut(Call<'_>, Vec<XPathValue>) -> Option<XPathValue> + 'a;

pub struct XPath<'a> {
    pub context: &'a Node,
    pub namespaces: &'a [(Vec<u8>, Vec<u8>)],
    pub functions: Option<&'a mut Functions<'a>>,
    /// Further functions, by namespace and name.
    pub custom: &'a [(Vec<u8>, Vec<u8>)],
}

/// The call of one evaluation: its functions, and the nodes they returned,
/// which must live until the result is read.
struct Frame {
    functions: *mut std::ffi::c_void,
    context: Node,
    returned: Vec<Node>,
}

// The library calls a registered function without any data of ours, so the
// evaluations under way are kept by thread; one may run inside another.
thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

const PHP_NS: &[u8] = b"http://php.net/xpath";

unsafe fn item(context: &Node, returned: &[Node], node: *mut xmlNode) -> Option<Item> {
    // SAFETY: a member of a node set: a node, or a copy of a namespace whose
    // `next` points to the element.
    unsafe {
        if (*node.cast::<ffi::xmlNs>()).kind == 18 {
            let ns = &*node.cast::<ffi::xmlNs>();
            let element = ns.next.cast::<xmlNode>();
            // The element may be of a document the library loaded and drops.
            let parent = if element.is_null() || (*element).doc == context.doc_ptr() {
                context.wrap(element)
            } else if let Some(other) = of_document(returned, element) {
                other.wrap(element)
            } else {
                copy_into(context, element)
            };
            return Some(Item::Ns {
                ns: Ns {
                    prefix: (!ns.prefix.is_null()).then(|| bytes(ns.prefix).to_vec()),
                    href: bytes(ns.href).to_vec(),
                },
                parent,
            });
        }
        match returned.iter().find(|n| n.ptr() == node) {
            Some(known) => Some(Item::Node(known.clone())),
            None if (*node).doc == context.doc_ptr() => context.wrap(node).map(Item::Node),
            // Below a node a function returned: it stays in its own
            // document, which the handle keeps alive.
            None => match of_document(returned, node) {
                Some(other) => other.wrap(node).map(Item::Node),
                None => copy_into(context, node).map(Item::Node),
            },
        }
    }
}

/// A returned node of the document `node` is in.
unsafe fn of_document(returned: &[Node], node: *mut xmlNode) -> Option<&Node> {
    // SAFETY: a live node.
    let doc = unsafe { (*node).doc };
    returned.iter().find(|n| n.doc_ptr() == doc)
}

/// A copy of a node of another document, such as a stylesheet's, which may
/// be gone by the time it is looked at.
unsafe fn copy_into(context: &Node, node: *mut xmlNode) -> Option<Node> {
    // SAFETY: a live node; a copied document is new and nobody else's.
    unsafe {
        let copy = ffi::xmlDocCopyNode(node, context.doc_ptr(), 1);
        if copy.is_null() {
            return None;
        }
        // XML_DOCUMENT_NODE, XML_HTML_DOCUMENT_NODE: a result tree fragment.
        if matches!((*copy).kind, 9 | 13) {
            return Some(adopt_document(copy.cast()));
        }
        context.wrap_new(copy)
    }
}

/// Runs `operation`, during which the registered functions reach
/// `functions`, their nodes being those of `context`'s document.
#[cfg(feature = "xslt")]
pub(crate) fn with_functions<'a, T>(
    context: &Node,
    functions: &'a mut Functions<'a>,
    operation: impl FnOnce() -> T,
) -> T {
    let mut functions = functions;
    FRAMES.with_borrow_mut(|frames| {
        frames.push(Frame {
            functions: (&raw mut functions).cast(),
            context: context.clone(),
            returned: Vec::new(),
        });
    });
    let result = operation();
    drop(FRAMES.with_borrow_mut(Vec::pop));
    result
}

unsafe fn read(context: &Node, returned: &[Node], object: *mut ffi::xmlXPathObject) -> XPathValue {
    // SAFETY: a live result of an evaluation in `context`'s document.
    unsafe {
        let object = &*object;
        match object.kind {
            // XPATH_NODESET, XPATH_XSLT_TREE
            1 | 9 => {
                let mut items = Vec::new();
                if let Some(set) = object.nodesetval.as_ref() {
                    for i in 0..set.nodeNr.max(0) as usize {
                        items.extend(item(context, returned, *set.nodeTab.add(i)));
                    }
                }
                XPathValue::Nodes(items)
            }
            2 => XPathValue::Bool(object.boolval != 0),
            3 => XPathValue::Number(object.floatval),
            _ => XPathValue::String(bytes(object.stringval).to_vec()),
        }
    }
}

pub(crate) unsafe extern "C" fn function(parser: *mut ffi::xmlXPathParserContext, arguments: c_int) {
    // SAFETY: the library's own parser context.
    unsafe { call(parser, arguments, Call::Php { strings: false }) }
}

pub(crate) unsafe extern "C" fn function_custom(parser: *mut ffi::xmlXPathParserContext, arguments: c_int) {
    // SAFETY: as above; the library sets both names for the length of the call.
    unsafe {
        let context = &*(*parser).context;
        let (uri, name) = (bytes(context.function_uri).to_vec(), bytes(context.function).to_vec());
        call(parser, arguments, Call::Custom { uri: &uri, name: &name });
    }
}

pub(crate) unsafe extern "C" fn function_string(parser: *mut ffi::xmlXPathParserContext, arguments: c_int) {
    // SAFETY: as above.
    unsafe { call(parser, arguments, Call::Php { strings: true }) }
}

unsafe fn call(parser: *mut ffi::xmlXPathParserContext, arguments: c_int, which: Call<'_>) {
    let strings = matches!(which, Call::Php { strings: true });
    let Some((functions, context)) =
        FRAMES.with_borrow(|frames| frames.last().map(|f| (f.functions, f.context.clone())))
    else {
        return;
    };
    let mut values = Vec::new();
    // SAFETY: the arguments are on the parser's stack; each popped object is
    // ours to read and free.
    unsafe {
        for _ in 0..arguments {
            let object = ffi::xmlXPathValuePop(parser);
            if object.is_null() {
                break;
            }
            let value = if strings && matches!((*object).kind, 1 | 9) {
                XPathValue::String(ffi::take(ffi::xmlXPathCastToString(object)).unwrap_or_default())
            } else {
                read(&context, &[], object)
            };
            values.push(value);
            // Namespace members are copies owned by the set; the nodes are not.
            ffi::xmlXPathFreeObject(object);
        }
    }
    values.reverse();
    // SAFETY: `functions` points to the `&mut Functions` of the evaluation
    // under way, which is the frame on top.
    let result = unsafe { (*functions.cast::<&mut Functions<'_>>())(which, values) };
    // SAFETY: the new object is given to the parser's stack.
    unsafe {
        let object = match result {
            Some(XPathValue::Bool(b)) => ffi::xmlXPathNewBoolean(c_int::from(b)),
            Some(XPathValue::Number(n)) => ffi::xmlXPathNewFloat(n),
            Some(XPathValue::String(s)) => ffi::xmlXPathNewString(cstring(&s).as_ptr().cast()),
            Some(XPathValue::Nodes(items)) => {
                let set = ffi::xmlXPathNewNodeSet(std::ptr::null_mut());
                for item in items {
                    if let Item::Node(node) = item {
                        ffi::xmlXPathNodeSetAdd((*set).nodesetval, node.ptr());
                        FRAMES.with_borrow_mut(|frames| {
                            if let Some(frame) = frames.last_mut() {
                                frame.returned.push(node);
                            }
                        });
                    }
                }
                set
            }
            None => ffi::xmlXPathNewString(cstring(b"").as_ptr().cast()),
        };
        ffi::xmlXPathValuePush(parser, object);
    }
}

impl<'a> XPath<'a> {
    /// The value of `expression`, or `None` when it cannot be evaluated.
    pub fn evaluate(mut self, expression: &[u8]) -> Option<XPathValue> {
        let doc = self.context.doc_ptr();
        // SAFETY: the context and the result are freed here; the document and
        // the functions live through the call.
        unsafe {
            let ctxt = ffi::xmlXPathNewContext(doc);
            if ctxt.is_null() {
                return None;
            }
            for (prefix, uri) in self.namespaces {
                ffi::xmlXPathRegisterNs(ctxt, cstring(prefix).as_ptr().cast(), cstring(uri).as_ptr().cast());
            }
            ffi::xmlXPathSetContextNode(self.context.ptr(), ctxt);
            let mut functions = self.functions.take();
            let installed = functions.as_mut().map(|functions| {
                let uri = cstring(PHP_NS);
                let name = cstring(b"function");
                ffi::xmlXPathRegisterFuncNS(ctxt, name.as_ptr().cast(), uri.as_ptr().cast(), Some(function));
                let name = cstring(b"functionString");
                ffi::xmlXPathRegisterFuncNS(ctxt, name.as_ptr().cast(), uri.as_ptr().cast(), Some(function_string));
                for (uri, name) in self.custom {
                    let (uri, name) = (cstring(uri), cstring(name));
                    ffi::xmlXPathRegisterFuncNS(ctxt, name.as_ptr().cast(), uri.as_ptr().cast(), Some(function_custom));
                }
                FRAMES.with_borrow_mut(|frames| {
                    frames.push(Frame {
                        functions: (&raw mut *functions).cast(),
                        context: self.context.clone(),
                        returned: Vec::new(),
                    });
                });
            });
            let object = ffi::xmlXPathEvalExpression(cstring(expression).as_ptr().cast(), ctxt);
            let frame = installed.and_then(|()| FRAMES.with_borrow_mut(Vec::pop));
            let returned = frame.map(|f| f.returned).unwrap_or_default();
            let result = (!object.is_null()).then(|| {
                let value = read(self.context, &returned, object);
                ffi::xmlXPathFreeObject(object);
                value
            });
            ffi::xmlXPathFreeContext(ctxt);
            result
        }
    }
}
