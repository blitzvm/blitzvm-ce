//! The XML and HTML parsers.

use crate::ffi::{self, cstring};
use crate::load::{load, Loader};
use crate::tree::{adopt_document, Node};
use std::ffi::{c_char, c_int, c_void, CString};

/// `xmlParserOption`, which PHP's `LIBXML_*` constants are.
pub mod options {
    pub const RECOVER: i32 = 1 << 0;
    pub const NOENT: i32 = 1 << 1;
    pub const DTDLOAD: i32 = 1 << 2;
    pub const DTDATTR: i32 = 1 << 3;
    pub const DTDVALID: i32 = 1 << 4;
    pub const NOERROR: i32 = 1 << 5;
    pub const NOWARNING: i32 = 1 << 6;
    pub const NOBLANKS: i32 = 1 << 8;
    pub const HUGE: i32 = 1 << 19;
    pub const BIG_LINES: i32 = 1 << 22;
}

/// What a parser reads.
pub enum Input<'a> {
    /// Text already read, and the URL it is known by.
    Text { data: &'a [u8], url: Option<&'a [u8]> },
    /// A file for the library to open itself.
    File(&'a [u8]),
}

fn parse(html: bool, input: Input<'_>, encoding: Option<&[u8]>, options: i32, loader: &mut Loader<'_>) -> Option<Node> {
    let encoding: Option<CString> = encoding.map(cstring);
    let text = |s: &Option<CString>| s.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
    let mut loader: &mut Loader<'_> = loader;
    // SAFETY: the context is freed before the loader goes; the buffer and the
    // strings live through the call.
    unsafe {
        let ctxt = if html { ffi::htmlNewParserCtxt() } else { ffi::xmlNewParserCtxt() };
        if ctxt.is_null() {
            return None;
        }
        ffi::xmlCtxtSetResourceLoader(ctxt, Some(load), (&raw mut loader).cast::<c_void>());
        let doc = match input {
            Input::Text { data, url } => {
                let url: Option<CString> = url.map(cstring);
                let read = if html { ffi::htmlCtxtReadMemory } else { ffi::xmlCtxtReadMemory };
                match c_int::try_from(data.len()) {
                    Ok(size) => {
                        read(ctxt, data.as_ptr().cast::<c_char>(), size, text(&url), text(&encoding), options)
                    }
                    Err(_) => std::ptr::null_mut(),
                }
            }
            Input::File(path) => {
                let read = if html { ffi::htmlCtxtReadFile } else { ffi::xmlCtxtReadFile };
                read(ctxt, cstring(path).as_ptr(), text(&encoding), options)
            }
        };
        if html {
            ffi::htmlFreeParserCtxt(ctxt);
        } else {
            ffi::xmlFreeParserCtxt(ctxt);
        }
        (!doc.is_null()).then(|| adopt_document(doc))
    }
}

/// The URI a reference in a document at `base` points to.
pub fn resolve_uri(reference: &[u8], base: Option<&[u8]>) -> Option<Vec<u8>> {
    let (reference, base) = (cstring(reference), base.map(cstring));
    let base = base.as_ref().map_or(std::ptr::null(), |b| b.as_ptr().cast());
    // SAFETY: terminated strings; the library returns a new one.
    unsafe { ffi::take(ffi::xmlBuildURI(reference.as_ptr().cast(), base)) }
}

pub fn parse_xml(input: Input<'_>, encoding: Option<&[u8]>, options: i32, loader: &mut Loader<'_>) -> Option<Node> {
    parse(false, input, encoding, options, loader)
}

pub fn parse_html(input: Input<'_>, encoding: Option<&[u8]>, options: i32, loader: &mut Loader<'_>) -> Option<Node> {
    parse(true, input, encoding, options, loader)
}

/// Reads well-balanced content for the document of `document`: the nodes, in
/// no tree, or `None` when the text is not well formed.
pub fn parse_fragment(document: &Node, text: &[u8]) -> Option<Vec<Node>> {
    let mut list = std::ptr::null_mut();
    // SAFETY: a live document and a terminated string; the list is new.
    let status = unsafe {
        ffi::xmlParseBalancedChunkMemory(
            document.doc_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            cstring(text).as_ptr().cast(),
            &mut list,
        )
    };
    let mut nodes = Vec::new();
    while !list.is_null() {
        // SAFETY: the list is ours; each node is taken off it in turn.
        let next = unsafe {
            let next = (*list).next;
            (*list).next = std::ptr::null_mut();
            (*list).prev = std::ptr::null_mut();
            (*list).parent = std::ptr::null_mut();
            next
        };
        nodes.extend(document.wrap_new(list));
        list = next;
    }
    (status == 0).then_some(nodes)
}
