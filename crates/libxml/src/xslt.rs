//! XSLT 1.0 by the system's libxslt and libexslt.
//!
//! A stylesheet is made from a copy of a document and a transformation reads
//! a copy of its source, so the library is free to change the trees it gets.
//!
//! Follows `ext/xsl/xsltprocessor.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::ffi::{self, bytes, cstring, xmlDoc};
use crate::load::{with_process_loader, Loader};
use crate::tree::{adopt_document, Node, NodeType};
use crate::xpath::{self, Functions};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::ffi::{c_char, c_int, c_void};
use std::ptr::null_mut;
use std::sync::{Mutex, Once, PoisonError};

#[repr(C)]
struct Stylesheet_ {
    _opaque: [u8; 0],
}

#[repr(C)]
struct TransformContext {
    _opaque: [u8; 0],
}

#[repr(C)]
struct SecurityPrefs {
    _opaque: [u8; 0],
}

type SecurityCheck =
    unsafe extern "C" fn(*mut SecurityPrefs, *mut TransformContext, *const c_char) -> c_int;

#[link(name = "libxslt.so.1", modifiers = "+verbatim")]
unsafe extern "C" {
    static mut xsltMaxDepth: c_int;
    static mut xsltMaxVars: c_int;
    static xsltLibxsltVersion: c_int;
    fn xsltParseStylesheetDoc(doc: *mut xmlDoc) -> *mut Stylesheet_;
    fn xsltFreeStylesheet(style: *mut Stylesheet_);
    fn xsltNewTransformContext(style: *mut Stylesheet_, doc: *mut xmlDoc) -> *mut TransformContext;
    fn xsltFreeTransformContext(context: *mut TransformContext);
    fn xsltQuoteOneUserParam(context: *mut TransformContext, name: *const u8, value: *const u8) -> c_int;
    fn xsltApplyStylesheetUser(
        style: *mut Stylesheet_,
        doc: *mut xmlDoc,
        params: *const *const c_char,
        output: *const c_char,
        profile: *mut c_void,
        context: *mut TransformContext,
    ) -> *mut xmlDoc;
    fn xsltSaveResultToString(
        text: *mut *mut u8,
        length: *mut c_int,
        result: *mut xmlDoc,
        style: *mut Stylesheet_,
    ) -> c_int;
    fn xsltRegisterExtFunction(
        context: *mut TransformContext,
        name: *const u8,
        uri: *const u8,
        function: ffi::XPathFunction,
    ) -> c_int;
    fn xsltNewSecurityPrefs() -> *mut SecurityPrefs;
    fn xsltFreeSecurityPrefs(prefs: *mut SecurityPrefs);
    fn xsltSetSecurityPrefs(prefs: *mut SecurityPrefs, option: c_int, check: SecurityCheck) -> c_int;
    fn xsltSetCtxtSecurityPrefs(prefs: *mut SecurityPrefs, context: *mut TransformContext) -> c_int;
    fn xsltSecurityForbid(
        prefs: *mut SecurityPrefs,
        context: *mut TransformContext,
        value: *const c_char,
    ) -> c_int;
    fn xsltSetXIncludeDefault(value: c_int);
}

#[link(name = "libexslt.so.0", modifiers = "+verbatim")]
unsafe extern "C" {
    static exsltLibexsltVersion: c_int;
    fn exsltRegisterAll();
}

unsafe extern "C" {
    fn blitz_xslt_catch_errors();
    fn fopen(path: *const c_char, mode: *const c_char) -> *mut c_void;
    fn fclose(file: *mut c_void) -> c_int;
}

const PHP_NS: &[u8] = b"http://php.net/xsl";

/// The versions of libxslt and libexslt, as their numbers.
pub fn versions() -> (i32, i32) {
    // SAFETY: constants of the libraries.
    unsafe { (xsltLibxsltVersion, exsltLibexsltVersion) }
}

thread_local! {
    /// The message being put together: the library sends it in pieces.
    static MESSAGE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
extern "C" fn blitz_xslt_report(text: *const c_char) {
    // SAFETY: the C handler passes a terminated string.
    let text = unsafe { bytes(text.cast::<u8>()) };
    MESSAGE.with_borrow_mut(|message| {
        message.extend_from_slice(text);
        if message.ends_with(b"\n") {
            // PHP words the limits by the properties that set them, not by
            // the options of the library's own command.
            let mut text = std::mem::take(message);
            replace(&mut text, b"xsltMaxDepth (--maxdepth)", b"$maxTemplateDepth");
            replace(&mut text, b"maxTemplateVars (--maxvars)", b"$maxTemplateVars");
            crate::error::report(text);
        }
    });
}

fn replace(text: &mut Vec<u8>, from: &[u8], to: &[u8]) {
    if let Some(at) = text.windows(from.len()).position(|w| w == from) {
        text.splice(at..at + from.len(), to.iter().copied());
    }
}

/// Whether transforming with this stylesheet may change the source document:
/// keys leave marks in it and `strip-space` takes nodes out of it. What is
/// imported is not looked into.
fn changes_source(stylesheet: &Node) -> bool {
    const XSLT: &[u8] = b"http://www.w3.org/1999/XSL/Transform";
    let elements = |node: &Node| node.children().into_iter().filter(|n| n.kind() == NodeType::Element);
    elements(&stylesheet.document()).any(|root| {
        elements(&root).any(|top| {
            top.ns().is_some_and(|ns| ns.href == XSLT)
                && [&b"key"[..], b"strip-space", b"import", b"include"].contains(&top.name().as_slice())
        })
    })
}

fn initialize() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: done once, before any stylesheet exists.
        unsafe { exsltRegisterAll() };
    });
    // SAFETY: sets this thread's handler to a static function.
    unsafe { blitz_xslt_catch_errors() };
}

/// The limits and the XInclude switch are process-wide in the library; they
/// are set and read while this is held.
static DEFAULTS: Mutex<()> = Mutex::new(());

fn copy_document(source: &Node) -> Option<*mut xmlDoc> {
    // SAFETY: a live document; the copy is new.
    let copy = unsafe { ffi::xmlCopyDoc(source.doc_ptr(), 1) };
    (!copy.is_null()).then_some(copy)
}

/// What a transformation is run with.
pub struct Settings<'a> {
    pub parameters: &'a [(Vec<u8>, Vec<u8>)],
    pub xinclude: bool,
    pub max_depth: i32,
    pub max_vars: i32,
    /// What is forbidden, as `XSL_SECPREF_*` bits.
    pub security: i64,
    /// The file the profile is written to.
    pub profile: Option<&'a [u8]>,
    /// Work on a copy of the source even if the stylesheet leaves it alone.
    pub copy_source: bool,
    /// Functions beside `php:function`, by namespace and name.
    pub custom: &'a [(Vec<u8>, Vec<u8>)],
}

pub struct Outcome {
    /// `None` when the transformation failed.
    pub result: Option<Node>,
    /// The first parameter the library would not take.
    pub refused_parameter: Option<Vec<u8>>,
    /// The security settings could not be made, so nothing was done.
    pub insecure: bool,
}

pub struct Stylesheet {
    raw: *mut Stylesheet_,
    changes_source: bool,
}

impl Drop for Stylesheet {
    fn drop(&mut self) {
        // SAFETY: from xsltParseStylesheetDoc, freed once with its document.
        unsafe { xsltFreeStylesheet(self.raw) };
    }
}

impl Stylesheet {
    /// Compiles the document that `source` belongs to.
    pub fn parse(source: &Node, loader: &mut Loader<'_>) -> Option<Stylesheet> {
        initialize();
        let copy = copy_document(source)?;
        let changes_source = changes_source(source);
        with_process_loader(loader, || {
            // SAFETY: the copy is ours; the stylesheet takes it over, and it
            // stays ours when there is none.
            unsafe {
                let style = xsltParseStylesheetDoc(copy);
                if style.is_null() {
                    ffi::xmlFreeDoc(copy);
                    return None;
                }
                Some(Stylesheet { raw: style, changes_source })
            }
        })
    }

    /// Transforms the document that `source` belongs to.
    pub fn apply<'a>(
        &self,
        source: &Node,
        data: &Rc<dyn Any>,
        settings: &Settings<'_>,
        functions: &'a mut Functions<'a>,
        loader: &mut Loader<'_>,
    ) -> Outcome {
        initialize();
        let mut outcome = Outcome { result: None, refused_parameter: None, insecure: false };
        let document = if settings.copy_source || self.changes_source {
            let Some(document) = duplicate(source) else {
                return outcome;
            };
            // What the caller keeps with a document goes with its copy.
            document.set_document_data(Rc::clone(data));
            document
        } else {
            source.document()
        };
        let copy = document.doc_ptr();
        let _defaults = DEFAULTS.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the globals are only touched under the lock; the context
        // takes their values when it is made.
        let context = unsafe {
            let (depth, vars) = (xsltMaxDepth, xsltMaxVars);
            xsltMaxDepth = settings.max_depth;
            xsltMaxVars = settings.max_vars;
            xsltSetXIncludeDefault(c_int::from(settings.xinclude));
            let context = xsltNewTransformContext(self.raw, copy);
            xsltMaxDepth = depth;
            xsltMaxVars = vars;
            xsltSetXIncludeDefault(0);
            context
        };
        drop(_defaults);
        if context.is_null() {
            return outcome;
        }
        // SAFETY: the context, the preferences and the profile file are
        // freed here; the strings are terminated; the result is new.
        unsafe {
            for (name, value) in settings.parameters {
                let (cname, cvalue) = (cstring(name), cstring(value));
                if xsltQuoteOneUserParam(context, cname.as_ptr().cast(), cvalue.as_ptr().cast()) < 0 {
                    outcome.refused_parameter = Some(name.clone());
                    break;
                }
            }
            let mut prefs = null_mut();
            if settings.security != 0 {
                prefs = xsltNewSecurityPrefs();
                // The library numbers the options from one, PHP gives them
                // the bits from 2 on.
                for option in 1..=5 {
                    if settings.security & (1 << option) != 0 {
                        outcome.insecure |= xsltSetSecurityPrefs(prefs, option, xsltSecurityForbid) != 0;
                    }
                }
                outcome.insecure |= xsltSetCtxtSecurityPrefs(prefs, context) != 0;
            }
            let register = |uri: &[u8], name: &[u8], function: ffi::XPathFunction| {
                let (uri, name) = (cstring(uri), cstring(name));
                xsltRegisterExtFunction(context, name.as_ptr().cast(), uri.as_ptr().cast(), function);
            };
            register(PHP_NS, b"function", xpath::function);
            register(PHP_NS, b"functionString", xpath::function_string);
            for (uri, name) in settings.custom {
                register(uri, name, xpath::function_custom);
            }
            if !outcome.insecure {
                let profile = settings.profile.map_or(null_mut(), |path| {
                    fopen(cstring(path).as_ptr().cast(), c"w".as_ptr())
                });
                let result = xpath::with_functions(&document, functions, || {
                    with_process_loader(loader, || {
                        xsltApplyStylesheetUser(
                            self.raw,
                            copy,
                            std::ptr::null(),
                            std::ptr::null(),
                            profile,
                            context,
                        )
                    })
                });
                if !profile.is_null() {
                    fclose(profile);
                }
                if !result.is_null() {
                    outcome.result = Some(adopt_document(result));
                }
            }
            xsltFreeTransformContext(context);
            if !prefs.is_null() {
                xsltFreeSecurityPrefs(prefs);
            }
        }
        outcome
    }

    /// The text of a result, as the stylesheet's output settings shape it.
    pub fn serialize(&self, result: &Node) -> Option<Vec<u8>> {
        let mut text: *mut u8 = null_mut();
        let mut length: c_int = 0;
        // SAFETY: the result is a live document; the text is ours to free.
        unsafe {
            let status = xsltSaveResultToString(&raw mut text, &raw mut length, result.doc_ptr(), self.raw);
            let out = (!text.is_null()).then(|| {
                std::slice::from_raw_parts(text, usize::try_from(length).unwrap_or(0)).to_vec()
            });
            if !text.is_null() {
                (ffi::xmlFree)(text.cast::<c_void>());
            }
            (status >= 0).then(|| out.unwrap_or_default())
        }
    }
}

/// A copy of the whole document that `source` belongs to.
pub fn duplicate(source: &Node) -> Option<Node> {
    copy_document(source).map(adopt_document)
}
