//! Collecting what the library reports while one operation runs.

use crate::ffi::{self, bytes};
use std::cell::RefCell;
use std::ffi::c_void;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Warning = 1,
    Error = 2,
    Fatal = 3,
}

#[derive(Clone, Debug)]
pub struct XmlError {
    pub level: Level,
    /// The part of the library that reports, an `xmlErrorDomain`.
    pub domain: i32,
    pub code: i32,
    /// The message as the library words it, ending in a newline.
    pub message: Vec<u8>,
    /// Empty for text that came from memory.
    pub file: Vec<u8>,
    pub line: i32,
    pub column: i32,
    /// The kind of parser message and the element it is about, as the
    /// library's own printing words them.
    pub element: Option<Vec<u8>>,
    /// The line of the input where the parser stood, and a second line that
    /// points into it.
    pub context: Option<(Vec<u8>, Vec<u8>)>,
}

// The library's handler is one per thread, so the lists are too. A list is
// pushed for each operation, which may run inside another one.
thread_local! {
    static COLLECTED: RefCell<Vec<Vec<XmlError>>> = const { RefCell::new(Vec::new()) };
}

/// The name of the element the error names, if any.
///
/// # Safety
/// `error` is one the library passed to its handler.
unsafe fn element(error: &ffi::xmlError) -> Option<Vec<u8>> {
    let node = error.node.cast::<ffi::xmlNode>();
    // SAFETY: the node of an error is live while the handler runs.
    unsafe { (!node.is_null() && (*node).kind == 1).then(|| bytes((*node).name).to_vec()) }
}

/// The part of the input around where the parser stands, as
/// `xmlParserPrintFileContext` shows it.
///
/// # Safety
/// `error` is one the library passed to its handler.
unsafe fn context(error: &ffi::xmlError) -> Option<(Vec<u8>, Vec<u8>)> {
    const WIDTH: usize = 80;
    // The parser, namespace, DTD and validity errors come with their parser.
    if !matches!(error.domain, 1 | 3 | 4 | 23) || error.ctxt.is_null() {
        return None;
    }
    // SAFETY: the parser is live, and its input runs from `base` to the
    // terminating zero at `end`, with `cur` between them.
    let (text, at) = unsafe {
        let input = (*error.ctxt.cast::<ffi::xmlParserCtxtFields>()).input;
        if input.is_null() || (*input).cur.is_null() {
            return None;
        }
        let length = (*input).end.offset_from((*input).base);
        let at = (*input).cur.offset_from((*input).base);
        (std::slice::from_raw_parts((*input).base, usize::try_from(length).ok()?), usize::try_from(at).ok()?)
    };
    let byte = |i: usize| text.get(i).copied().unwrap_or(0);
    let is_end = |b: u8| b == b'\n' || b == b'\r';
    let mut start = at;
    while start > 0 && is_end(byte(start)) {
        start -= 1;
    }
    let mut back = 0;
    while back < WIDTH && start > 0 && !is_end(byte(start)) {
        start -= 1;
        back += 1;
    }
    if back > 0 && is_end(byte(start)) {
        start += 1;
    } else {
        while start < at && byte(start) & 0xC0 == 0x80 {
            start += 1;
        }
    }
    let column = at.saturating_sub(start);
    let mut end = start;
    let mut characters = 0;
    while characters < WIDTH && byte(end) != 0 && !is_end(byte(end)) {
        end += 1;
        while byte(end) & 0xC0 == 0x80 {
            end += 1;
        }
        characters += 1;
    }
    let line = text.get(start..end.min(text.len()))?.to_vec();
    let mut pointer: Vec<u8> = line.iter().take(column).map(|&b| if b == b'\t' { b } else { b' ' }).collect();
    pointer.push(b'^');
    Some((line, pointer))
}

unsafe extern "C" fn collect(_: *mut c_void, error: *const ffi::xmlError) {
    // SAFETY: the library passes a live error with terminated strings.
    let error = unsafe {
        let e = &*error;
        XmlError {
            level: match e.level {
                1 => Level::Warning,
                2 => Level::Error,
                _ => Level::Fatal,
            },
            domain: e.domain,
            code: e.code,
            message: bytes(e.message).to_vec(),
            file: bytes(e.file).to_vec(),
            line: e.line,
            column: e.int2,
            element: element(e),
            context: context(e),
        }
    };
    COLLECTED.with_borrow_mut(|lists| {
        if let Some(list) = lists.last_mut() {
            list.push(error);
        }
    });
}

/// Runs `operation` and returns what the library reported during it. The
/// library prints nothing by itself meanwhile.
/// Adds a diagnostic of the caller's own to the innermost `capture`.
pub fn report(message: Vec<u8>) {
    COLLECTED.with_borrow_mut(|lists| {
        if let Some(list) = lists.last_mut() {
            list.push(XmlError {
                level: Level::Error,
                domain: 0,
                code: 1,
                message,
                file: Vec::new(),
                line: 0,
                column: 0,
                element: None,
                context: None,
            });
        }
    });
}

pub fn capture<T>(operation: impl FnOnce() -> T) -> (T, Vec<XmlError>) {
    COLLECTED.with_borrow_mut(|lists| lists.push(Vec::new()));
    // SAFETY: the handler is a static function and takes no data.
    unsafe { ffi::xmlSetStructuredErrorFunc(std::ptr::null_mut(), Some(collect)) };
    let result = operation();
    let errors = COLLECTED.with_borrow_mut(|lists| lists.pop().unwrap_or_default());
    if COLLECTED.with_borrow(Vec::is_empty) {
        // SAFETY: removes the handler.
        unsafe { ffi::xmlSetStructuredErrorFunc(std::ptr::null_mut(), None) };
    }
    (result, errors)
}
