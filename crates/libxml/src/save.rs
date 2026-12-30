//! Writing documents and nodes out as XML or HTML.

use crate::ffi::{self, cstring};
use crate::tree::{Node, NodeType};
use std::ffi::{c_char, c_int, c_void};

/// `xmlSaveOption`.
pub mod save_options {
    pub const FORMAT: i32 = 1 << 0;
    pub const NO_DECL: i32 = 1 << 1;
    pub const NO_EMPTY: i32 = 1 << 2;
    pub const AS_XML: i32 = 1 << 5;
}

/// A document or a node as XML, in `encoding` or UTF-8. `None` for an
/// encoding the library does not know.
pub fn dump_xml(node: &Node, encoding: Option<&[u8]>, options: i32) -> Option<Vec<u8>> {
    let encoding = encoding.map(cstring);
    let encoding = encoding.as_ref().map_or(std::ptr::null(), |e| e.as_ptr());
    // SAFETY: the buffer and the context are ours; the node is live.
    unsafe {
        let buffer = ffi::xmlBufferCreate();
        let ctxt = ffi::xmlSaveToBuffer(buffer, encoding, options);
        if ctxt.is_null() {
            ffi::xmlBufferFree(buffer);
            return None;
        }
        let written = if node.is_document() {
            ffi::xmlSaveDoc(ctxt, node.doc_ptr())
        } else {
            ffi::xmlSaveTree(ctxt, node.ptr())
        };
        let closed = ffi::xmlSaveClose(ctxt);
        let out = std::slice::from_raw_parts(ffi::xmlBufferContent(buffer), ffi::xmlBufferLength(buffer) as usize)
            .to_vec();
        ffi::xmlBufferFree(buffer);
        (written >= 0 && closed >= 0).then_some(out)
    }
}

pub(crate) unsafe extern "C" fn append(context: *mut c_void, buffer: *const c_char, length: c_int) -> c_int {
    // SAFETY: `context` is the `Vec` given to the library with this function,
    // and the buffer has `length` bytes.
    unsafe {
        let out = &mut *context.cast::<Vec<u8>>();
        out.extend_from_slice(std::slice::from_raw_parts(buffer.cast::<u8>(), length as usize));
    }
    length
}

/// A document or a node as HTML.
pub fn dump_html(node: &Node, format: bool) -> Vec<u8> {
    let format = c_int::from(format);
    if node.is_document() {
        let mut text = std::ptr::null_mut();
        let mut size = 0;
        // SAFETY: a live document; the result is a new buffer.
        unsafe {
            ffi::htmlDocDumpMemoryFormat(node.doc_ptr(), &mut text, &mut size, format);
            return ffi::take(text).unwrap_or_default();
        }
    }
    if node.kind() == NodeType::Fragment {
        return node.children().iter().flat_map(|c| dump_html(c, format != 0)).collect();
    }
    let mut out: Vec<u8> = Vec::new();
    // SAFETY: `out` outlives the output buffer, which is closed here.
    unsafe {
        let buffer = ffi::xmlOutputBufferCreateIO(Some(append), None, (&raw mut out).cast(), std::ptr::null_mut());
        if !buffer.is_null() {
            ffi::htmlNodeDumpFormatOutput(buffer, node.doc_ptr(), node.ptr(), std::ptr::null(), format);
            ffi::xmlOutputBufferClose(buffer);
        }
    }
    out
}

/// UTF-8 text in another character encoding, with character references for
/// what it lacks. `None` for an encoding the library does not know.
pub fn encode(text: &[u8], encoding: &[u8]) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    // SAFETY: a terminated name; the handler goes to the buffer, and `out`
    // outlives the buffer, which is closed here.
    unsafe {
        let handler = ffi::xmlFindCharEncodingHandler(cstring(encoding).as_ptr());
        if handler.is_null() {
            return None;
        }
        let buffer = ffi::xmlOutputBufferCreateIO(Some(append), None, (&raw mut out).cast(), handler);
        if buffer.is_null() {
            ffi::xmlCharEncCloseFunc(handler);
            return None;
        }
        let written = ffi::xmlOutputBufferWrite(buffer, text.len() as c_int, text.as_ptr().cast());
        let closed = ffi::xmlOutputBufferClose(buffer);
        (written >= 0 && closed >= 0).then_some(())?;
    }
    Some(out)
}

/// Text in another character encoding as UTF-8. `None` for an encoding the
/// library does not know and for text that is not in it.
pub fn decode(text: &[u8], encoding: &[u8]) -> Option<Vec<u8>> {
    let length = c_int::try_from(text.len()).ok()?;
    // SAFETY: a terminated name; the buffers and the handler are freed here.
    unsafe {
        let handler = ffi::xmlFindCharEncodingHandler(cstring(encoding).as_ptr());
        if handler.is_null() {
            return None;
        }
        let (input, output) = (ffi::xmlBufferCreate(), ffi::xmlBufferCreate());
        ffi::xmlBufferAdd(input, text.as_ptr(), length);
        let status = ffi::xmlCharEncInFunc(handler, output, input);
        let out = std::slice::from_raw_parts(ffi::xmlBufferContent(output), ffi::xmlBufferLength(output) as usize)
            .to_vec();
        ffi::xmlBufferFree(input);
        ffi::xmlBufferFree(output);
        ffi::xmlCharEncCloseFunc(handler);
        (status >= 0).then_some(out)
    }
}

/// Whether the library knows the character encoding `name`.
pub fn known_encoding(name: &[u8]) -> bool {
    // SAFETY: a terminated name; the handler is closed again.
    unsafe {
        let handler = ffi::xmlFindCharEncodingHandler(cstring(name).as_ptr());
        if handler.is_null() {
            return false;
        }
        ffi::xmlCharEncCloseFunc(handler);
        true
    }
}
