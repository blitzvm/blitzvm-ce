//! The push parser with SAX callbacks, set up as PHP's ext/xml sets it up.
//! Follows the libxml2 layer of that extension (`ext/xml/compat.c`), see
//! THIRD_PARTY_NOTICES.md.
//!
//! Why the lifetimes hold: the context is freed only when the parser drops.
//! The callbacks reach Rust through `State`, which is boxed and lives as long
//! as the context, and the handler it points to is set only for the time of a
//! `parse` call. What an event lends is read before the callback returns.

use crate::ffi::{self, bytes};
use std::cell::Cell;
use std::ffi::{c_int, c_void};
use std::ptr::{null, null_mut};

const OLDSAX: c_int = 1 << 20;
const NOENT: c_int = 1 << 1;
const HUGE: c_int = 1 << 19;
const SAX2_MAGIC: u32 = 0xDEED_BEAF;
/// `XML_PARSER_CONTENT`.
const IN_CONTENT: c_int = 7;
// `xmlEntityType`.
const INTERNAL: c_int = 1;
const EXTERNAL_PARSED: c_int = 2;
const INTERNAL_PARAMETER: c_int = 4;
const PREDEFINED: c_int = 6;
/// PHP's `XML_ERROR_EXTERNAL_ENTITY_HANDLING`.
const EXTERNAL_ENTITY_HANDLING: c_int = 21;

#[derive(Clone, Copy, Debug)]
pub struct Position {
    pub line: i64,
    pub column: i64,
    pub byte: i64,
}

/// A name, with the namespace it is in when the parser tells namespaces.
#[derive(Debug)]
pub struct Name<'a> {
    pub uri: Option<&'a [u8]>,
    pub prefix: Option<&'a [u8]>,
    pub local: &'a [u8],
}

#[derive(Debug)]
pub enum Event<'a> {
    /// The namespaces an element declares, prefix and URI, before it starts.
    Namespace(Option<&'a [u8]>, Option<&'a [u8]>),
    StartElement {
        name: Name<'a>,
        attributes: Vec<(Name<'a>, &'a [u8])>,
        /// The start tag as written.
        tag: Vec<u8>,
    },
    EndElement(Name<'a>),
    /// Character data or a CDATA section.
    Text(&'a [u8]),
    Instruction(&'a [u8], Option<&'a [u8]>),
    Comment(&'a [u8]),
    /// A reference to an entity outside the DTD: in content, or anywhere when
    /// nothing declares it.
    Entity { name: &'a [u8], entity: Entity<'a> },
    Notation { name: &'a [u8], public: Option<&'a [u8]>, system: Option<&'a [u8]> },
    UnparsedEntity { name: &'a [u8], public: Option<&'a [u8]>, system: Option<&'a [u8]>, notation: Option<&'a [u8]> },
}

/// What a referenced entity is.
#[derive(Debug)]
pub enum Entity<'a> {
    Undeclared,
    Predefined(&'a [u8]),
    Internal(&'a [u8]),
    External { system: Option<&'a [u8]>, public: Option<&'a [u8]> },
    Unparsed,
}

/// The handler returns false to stop the parser, which is then left with
/// `XML_ERROR_EXTERNAL_ENTITY_HANDLING`.
type Handler<'h> = &'h mut dyn FnMut(Event<'_>) -> bool;

struct State {
    ctxt: Cell<*mut ffi::xmlParserCtxtFields>,
    /// Points to the `Handler` of the `parse` call that is running.
    handler: Cell<*mut c_void>,
}

pub struct SaxParser {
    state: Box<State>,
}

impl SaxParser {
    /// A parser that tells the namespaces of names, or one that leaves names
    /// as written.
    pub fn new(namespaces: bool) -> Option<SaxParser> {
        let none = null();
        let sax = ffi::xmlSAXHandler {
            unused_first: [none; 5],
            getEntity: Some(get_entity),
            entityDecl: none,
            notationDecl: Some(notation),
            unused_declarations: [none; 2],
            unparsedEntityDecl: Some(unparsed_entity),
            unused_document: [none; 3],
            startElement: Some(start_element),
            endElement: Some(end_element),
            reference: none,
            characters: Some(text),
            ignorableWhitespace: none,
            processingInstruction: Some(instruction),
            comment: Some(comment),
            unused_errors: [none; 4],
            cdataBlock: Some(text),
            externalSubset: none,
            initialized: SAX2_MAGIC,
            _private: null_mut(),
            startElementNs: Some(start_element_ns),
            endElementNs: Some(end_element_ns),
            serror: none,
        };
        let state = Box::new(State { ctxt: Cell::new(null_mut()), handler: Cell::new(null_mut()) });
        let data: *const State = &*state;
        // SAFETY: the library copies the handler table, and `data` lives as
        // long as the context.
        let ctxt = unsafe { ffi::xmlCreatePushParserCtxt(&sax, data.cast_mut().cast(), null(), 0, null()) };
        if ctxt.is_null() {
            return None;
        }
        state.ctxt.set(ctxt);
        // SAFETY: a new context, with its own copy of the table.
        unsafe {
            ffi::xmlCtxtSetOptions(ctxt, OLDSAX | NOENT);
            (*ctxt).wellFormed = 0;
            if !namespaces {
                (*(*ctxt).sax).initialized = 1;
            }
        }
        Some(SaxParser { state })
    }

    /// Parses the next piece of the document and reports whether all is well
    /// so far. A handler may not parse with its own parser.
    pub fn parse(&self, data: &[u8], last: bool, huge: bool, mut handler: Handler<'_>) -> bool {
        let ctxt = self.state.ctxt.get();
        let Ok(size) = c_int::try_from(data.len()) else { return false };
        if !self.state.handler.get().is_null() {
            return false;
        }
        self.state.handler.set((&raw mut handler).cast());
        // SAFETY: a live context, and `handler` outlives the call.
        let ok = unsafe {
            ffi::xmlCtxtSetOptions(ctxt, OLDSAX | NOENT | if huge { HUGE } else { 0 });
            let error = ffi::xmlParseChunk(ctxt, data.as_ptr().cast(), size, c_int::from(last));
            let last_error = ffi::xmlCtxtGetLastError(ctxt.cast());
            // Warnings do not count.
            error == 0 && (last_error.is_null() || (*last_error).level <= 1)
        };
        self.state.handler.set(null_mut());
        ok
    }

    pub fn error_code(&self) -> i64 {
        // SAFETY: a live context.
        unsafe { i64::from((*self.state.ctxt.get()).errNo) }
    }

    pub fn position(&self) -> Position {
        // SAFETY: a live context, whose input is null or live.
        unsafe {
            let input = (*self.state.ctxt.get()).input;
            if input.is_null() {
                return Position { line: 0, column: 0, byte: 0 };
            }
            let input = &*input;
            let read = if input.base.is_null() { 0 } else { input.cur.offset_from(input.base) as i64 };
            Position { line: input.line.into(), column: input.col.into(), byte: input.consumed as i64 + read }
        }
    }
}

impl Drop for SaxParser {
    fn drop(&mut self) {
        // SAFETY: the context is this parser's, and no callback is running:
        // `parse` borrows the parser.
        unsafe {
            let ctxt = self.state.ctxt.get();
            // Made by the library to keep declared entities.
            if !(*ctxt).myDoc.is_null() {
                ffi::xmlFreeDoc((*ctxt).myDoc);
                (*ctxt).myDoc = null_mut();
            }
            ffi::xmlFreeParserCtxt(ctxt.cast());
        }
    }
}

/// Hands an event to the handler of the running call.
///
/// # Safety
/// `data` is the pointer the context was made with.
unsafe fn emit(data: *mut c_void, event: Event<'_>) -> bool {
    // SAFETY: `State` lives as long as the context, and its handler for as long
    // as the call that is running now.
    unsafe {
        let handler = (*data.cast::<State>()).handler.get();
        handler.is_null() || (*handler.cast::<Handler<'_>>())(event)
    }
}

/// # Safety
/// `text` is null or a terminated string that lives for `'a`.
unsafe fn optional<'a>(text: *const u8) -> Option<&'a [u8]> {
    // SAFETY: as the caller promises.
    (!text.is_null()).then(|| unsafe { bytes(text) })
}

/// # Safety
/// As `optional`.
unsafe fn string<'a>(text: *const u8) -> &'a [u8] {
    // SAFETY: as the caller promises.
    unsafe { optional(text) }.unwrap_or_default()
}

/// The start tag that has just been read, found backwards from where the parser
/// is.
///
/// # Safety
/// The context is parsing a start tag.
unsafe fn written_tag(data: *mut c_void) -> Vec<u8> {
    // SAFETY: the parser keeps the whole tag in its buffer until the callback
    // returns.
    unsafe {
        let input = (*(*data.cast::<State>()).ctxt.get()).input;
        if input.is_null() || (*input).cur.is_null() {
            return Vec::new();
        }
        let end = (*input).cur;
        let mut start = end;
        while start > (*input).base && *start != b'<' {
            start = start.sub(1);
        }
        let mut tag = std::slice::from_raw_parts(start, end.offset_from(start) as usize + 1).to_vec();
        // An empty element is reported as a start and an end.
        if tag.last() == Some(&b'/') {
            *tag.last_mut().unwrap_or(&mut 0) = b'>';
        }
        tag
    }
}

// The callbacks. In each, the library passes the context's user data and
// strings that are live until the callback returns.

unsafe extern "C" fn start_element(data: *mut c_void, name: *const u8, mut list: *mut *const u8) {
    // SAFETY: `list` is null, or names and values in pairs up to a null.
    unsafe {
        let mut attributes = Vec::new();
        while !list.is_null() && !(*list).is_null() {
            let name = Name { uri: None, prefix: None, local: string(*list) };
            attributes.push((name, string(*list.add(1))));
            list = list.add(2);
        }
        let name = Name { uri: None, prefix: None, local: string(name) };
        emit(data, Event::StartElement { name, attributes, tag: written_tag(data) });
    }
}

unsafe extern "C" fn end_element(data: *mut c_void, name: *const u8) {
    // SAFETY: see above.
    unsafe { emit(data, Event::EndElement(Name { uri: None, prefix: None, local: string(name) })); }
}

unsafe extern "C" fn start_element_ns(
    data: *mut c_void,
    local: *const u8,
    prefix: *const u8,
    uri: *const u8,
    namespace_count: c_int,
    namespaces: *mut *const u8,
    attribute_count: c_int,
    _defaulted: c_int,
    list: *mut *const u8,
) {
    // SAFETY: `namespaces` holds pairs, and `list` five pointers per
    // attribute: name, prefix, URI, and the bounds of the value.
    unsafe {
        for i in 0..namespace_count.max(0) as usize {
            let pair = namespaces.add(i * 2);
            emit(data, Event::Namespace(optional(*pair), optional(*pair.add(1))));
        }
        let mut attributes = Vec::new();
        for i in 0..attribute_count.max(0) as usize {
            let fields = list.add(i * 5);
            let prefix = optional(*fields.add(1));
            let uri = if prefix.is_some() { optional(*fields.add(2)) } else { None };
            let (start, end) = (*fields.add(3), *fields.add(4));
            let value = std::slice::from_raw_parts(start, end.offset_from(start) as usize);
            attributes.push((Name { uri, prefix, local: string(*fields) }, value));
        }
        let name = Name { uri: optional(uri), prefix: optional(prefix), local: string(local) };
        emit(data, Event::StartElement { name, attributes, tag: written_tag(data) });
    }
}

unsafe extern "C" fn end_element_ns(data: *mut c_void, local: *const u8, prefix: *const u8, uri: *const u8) {
    // SAFETY: see above.
    unsafe {
        let name = Name { uri: optional(uri), prefix: optional(prefix), local: string(local) };
        emit(data, Event::EndElement(name));
    }
}

unsafe extern "C" fn text(data: *mut c_void, text: *const u8, length: c_int) {
    // SAFETY: `length` bytes at `text`.
    unsafe { emit(data, Event::Text(std::slice::from_raw_parts(text, length.max(0) as usize))); }
}

unsafe extern "C" fn instruction(data: *mut c_void, target: *const u8, content: *const u8) {
    // SAFETY: see above.
    unsafe { emit(data, Event::Instruction(string(target), optional(content))); }
}

unsafe extern "C" fn comment(data: *mut c_void, content: *const u8) {
    // SAFETY: see above.
    unsafe { emit(data, Event::Comment(string(content))); }
}

unsafe extern "C" fn notation(data: *mut c_void, name: *const u8, public: *const u8, system: *const u8) {
    // SAFETY: see above.
    unsafe {
        emit(data, Event::Notation { name: string(name), public: optional(public), system: optional(system) });
    }
}

unsafe extern "C" fn unparsed_entity(
    data: *mut c_void,
    name: *const u8,
    public: *const u8,
    system: *const u8,
    notation: *const u8,
) {
    // SAFETY: see above.
    unsafe {
        let event = Event::UnparsedEntity {
            name: string(name),
            public: optional(public),
            system: optional(system),
            notation: optional(notation),
        };
        emit(data, event);
    }
}

unsafe extern "C" fn get_entity(data: *mut c_void, name: *const u8) -> *mut ffi::xmlEntity {
    // SAFETY: the context is live, its document is null or its own, and the
    // entities of it and the predefined ones outlive the call.
    unsafe {
        let ctxt = (*data.cast::<State>()).ctxt.get();
        if (*ctxt).inSubset != 0 {
            return null_mut();
        }
        let mut found = ffi::xmlGetPredefinedEntity(name.cast());
        if found.is_null() {
            found = ffi::xmlGetDocEntity((*ctxt).myDoc, name.cast());
        }
        if found.is_null() || (*ctxt).instate == IN_CONTENT {
            let entity = match found.as_ref() {
                None => Entity::Undeclared,
                Some(e) => match e.etype {
                    EXTERNAL_PARSED => Entity::External {
                        system: optional(e.SystemID.cast()),
                        public: optional(e.ExternalID.cast()),
                    },
                    PREDEFINED => Entity::Predefined(string(e.content.cast())),
                    INTERNAL | INTERNAL_PARAMETER => Entity::Internal(string(e.content.cast())),
                    _ => Entity::Unparsed,
                },
            };
            if !emit(data, Event::Entity { name: string(name), entity }) {
                ffi::xmlStopParser(ctxt);
                (*ctxt).errNo = EXTERNAL_ENTITY_HANDLING;
            }
        }
        found
    }
}
