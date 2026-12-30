//! Validation against XML Schema, RELAX NG and DTDs, and XInclude.

use crate::c14n::Declarations;
use crate::ffi::{self, cstring};
use crate::load::{load, Loader, with_process_loader};
use crate::tree::{Node, NodeType};
use std::ffi::{c_char, c_int, c_void};

/// Where a schema is read from.
pub enum Source<'a> {
    Url(&'a [u8]),
    Text(&'a [u8]),
}

/// Whether the document is valid by the XML Schema, or `None` when the
/// schema cannot be read. `create` adds the defaults the schema names.
///
/// With `relink`, for a tree whose `xmlns` declarations are attributes, each
/// validation here sees them as declarations (`dom_validate_ns_guard_begin`).
pub fn validate_schema(
    document: &Node,
    source: Source,
    create: bool,
    relink: bool,
    loader: &mut Loader<'_>,
) -> Option<bool> {
    let mut loader: &mut Loader<'_> = loader;
    let data = (&raw mut loader).cast::<c_void>();
    // SAFETY: every context and the schema are freed here, while the loader,
    // the source and the document live.
    unsafe {
        let url;
        let parser = match source {
            Source::Url(path) => {
                url = cstring(path);
                ffi::xmlSchemaNewParserCtxt(url.as_ptr())
            }
            Source::Text(text) => {
                ffi::xmlSchemaNewMemParserCtxt(text.as_ptr().cast::<c_char>(), c_int::try_from(text.len()).ok()?)
            }
        };
        if parser.is_null() {
            return None;
        }
        ffi::xmlSchemaSetResourceLoader(parser, Some(load), data);
        let schema = ffi::xmlSchemaParse(parser);
        ffi::xmlSchemaFreeParserCtxt(parser);
        if schema.is_null() {
            return None;
        }
        let valid = ffi::xmlSchemaNewValidCtxt(schema);
        let mut result = None;
        if !valid.is_null() {
            if create {
                // XML_SCHEMA_VAL_VC_I_CREATE
                ffi::xmlSchemaSetValidOptions(valid, 1);
            }
            let _declarations = relink.then(|| Declarations::of(document));
            // Default attributes may be added and IDs taken note of.
            document.changed();
            result = Some(ffi::xmlSchemaValidateDoc(valid, document.doc_ptr()) == 0);
            ffi::xmlSchemaFreeValidCtxt(valid);
        }
        ffi::xmlSchemaFree(schema);
        result
    }
}

/// A RELAX NG schema, which the caller frees.
pub(crate) fn parse_relaxng(source: &Source, loader: &mut Loader<'_>) -> Option<*mut ffi::xmlSchema> {
    let mut loader: &mut Loader<'_> = loader;
    let data = (&raw mut loader).cast::<c_void>();
    // SAFETY: the context is freed here, while the loader and the source live.
    unsafe {
        let url;
        let parser = match source {
            Source::Url(path) => {
                url = cstring(path);
                ffi::xmlRelaxNGNewParserCtxt(url.as_ptr())
            }
            Source::Text(text) => {
                ffi::xmlRelaxNGNewMemParserCtxt(text.as_ptr().cast::<c_char>(), c_int::try_from(text.len()).ok()?)
            }
        };
        if parser.is_null() {
            return None;
        }
        ffi::xmlRelaxNGSetResourceLoader(parser, Some(load), data);
        let schema = ffi::xmlRelaxNGParse(parser);
        ffi::xmlRelaxNGFreeParserCtxt(parser);
        (!schema.is_null()).then_some(schema)
    }
}

/// As [`validate_schema`], for a RELAX NG schema.
pub fn validate_relaxng(document: &Node, source: Source, relink: bool, loader: &mut Loader<'_>) -> Option<bool> {
    let schema = parse_relaxng(&source, loader)?;
    // SAFETY: the context and the schema are freed here, while the document
    // lives.
    unsafe {
        let valid = ffi::xmlRelaxNGNewValidCtxt(schema);
        let mut result = None;
        if !valid.is_null() {
            let _declarations = relink.then(|| Declarations::of(document));
            // Default attributes may be added and IDs taken note of.
            document.changed();
            result = Some(ffi::xmlRelaxNGValidateDoc(valid, document.doc_ptr()) == 0);
            ffi::xmlRelaxNGFreeValidCtxt(valid);
        }
        ffi::xmlRelaxNGFree(schema);
        result
    }
}

/// Whether the document is valid by its own DTD.
pub fn validate_dtd(document: &Node, relink: bool, loader: &mut Loader<'_>) -> bool {
    with_process_loader(loader, || {
        let _declarations = relink.then(|| Declarations::of(document));
        // Default attributes may be added and IDs taken note of.
        document.changed();
        // SAFETY: a live document; the context is freed here.
        unsafe {
            let ctxt = ffi::xmlNewValidCtxt();
            if ctxt.is_null() {
                return false;
            }
            let valid = ffi::xmlValidateDocument(ctxt, document.doc_ptr()) == 1;
            ffi::xmlFreeValidCtxt(ctxt);
            valid
        }
    })
}

fn is_include(node: &Node) -> bool {
    node.kind() == NodeType::Element
        && node.name() == b"include"
        && node.ns().is_some_and(|ns| {
            ns.href == b"http://www.w3.org/2001/XInclude" || ns.href == b"http://www.w3.org/2003/XInclude"
        })
}

/// The library frees the `include` elements it replaces, which handles may
/// refer to: it is given copies, and the originals go out of the tree.
fn copy_includes(node: &Node) {
    for child in node.children() {
        if is_include(&child) {
            if let Some(copy) = child.copy_to(&node.document(), true) {
                // The copy becomes the library's to free: its handle goes
                // before the library runs.
                node.insert(&copy, Some(&child));
                child.unlink();
            }
        } else {
            copy_includes(&child);
        }
    }
}

/// Carries out the document's XIncludes: how many, or -1 after an error.
pub fn xinclude(document: &Node, options: i32, loader: &mut Loader<'_>) -> i32 {
    copy_includes(document);
    let Some(root) = document.children().into_iter().find(|n| n.kind() == NodeType::Element) else {
        return 0;
    };
    let mut loader: &mut Loader<'_> = loader;
    // SAFETY: the context is freed here, while the loader and the document
    // live. No handle refers to a node the library frees (`copy_includes`).
    unsafe {
        let ctxt = ffi::xmlXIncludeNewContext(document.doc_ptr());
        if ctxt.is_null() {
            return -1;
        }
        ffi::xmlXIncludeSetResourceLoader(ctxt, Some(load), (&raw mut loader).cast::<c_void>());
        // XML_PARSE_NOXINCNODE: no marker nodes around what is included.
        ffi::xmlXIncludeSetFlags(ctxt, options | (1 << 15));
        let root_ptr = root.ptr();
        drop(root);
        let count = ffi::xmlXIncludeProcessNode(ctxt, root_ptr);
        document.changed();
        ffi::xmlXIncludeFreeContext(ctxt);
        count
    }
}
