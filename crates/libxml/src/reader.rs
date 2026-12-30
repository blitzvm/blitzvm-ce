//! `xmlTextReader`, the pull parser, over text in memory or over a source of
//! bytes that the caller supplies for the time of each operation.

use crate::ffi::{self, bytes, cstring, take};
use crate::load::{with_process_loader, Loader};
use crate::tree::Node;
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::null_mut;

/// Fills the buffer and says how much of it, or `None` when reading failed.
pub type Source<'a> = dyn FnMut(&mut [u8]) -> Option<usize> + 'a;

/// What an attribute or a part of the document is asked for by.
pub enum Attribute<'a> {
    Name(&'a [u8]),
    Number(i32),
    Namespaced(&'a [u8], &'a [u8]),
}

/// The values that are numbers or yes-and-no.
#[derive(Clone, Copy)]
pub enum Number {
    AttributeCount,
    Depth,
    HasAttributes,
    HasValue,
    IsDefault,
    IsEmptyElement,
    NodeType,
}

/// The values that are strings of the current node.
#[derive(Clone, Copy)]
pub enum Text {
    BaseUri,
    LocalName,
    Name,
    NamespaceUri,
    Prefix,
    Value,
    XmlLang,
}

/// The text of a subtree.
#[derive(Clone, Copy)]
pub enum Content {
    InnerXml,
    OuterXml,
    String,
}

pub struct Reader {
    reader: *mut ffi::xmlTextReader,
    /// Where the library reads from: points to the source of the operation
    /// now running. Boxed: the library holds its address.
    slot: *mut *mut c_void,
    /// The document read from memory, which the library reads in place.
    _text: Vec<u8>,
    relaxng: *mut ffi::xmlSchema,
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: the reader goes first: it uses the schema and the slot.
        unsafe {
            ffi::xmlFreeTextReader(self.reader);
            if !self.relaxng.is_null() {
                ffi::xmlRelaxNGFree(self.relaxng);
            }
            drop(Box::from_raw(self.slot));
        }
    }
}

unsafe extern "C" fn read_source(slot: *mut c_void, buffer: *mut c_char, length: c_int) -> c_int {
    // SAFETY: the slot of the reader; it holds a pointer to the source only
    // while the operation that borrowed it runs.
    unsafe {
        let source = *slot.cast::<*mut c_void>();
        if source.is_null() {
            return -1;
        }
        let source = &mut *source.cast::<&mut Source<'_>>();
        let length = usize::try_from(length).unwrap_or(0);
        let buffer = std::slice::from_raw_parts_mut(buffer.cast::<u8>(), length);
        source(buffer).map_or(-1, |read| c_int::try_from(read.min(length)).unwrap_or(-1))
    }
}

/// Runs `operation` with `source` behind the slot.
unsafe fn installed<T>(slot: *mut *mut c_void, source: &mut Source<'_>, operation: impl FnOnce() -> T) -> T {
    let mut source: &mut Source<'_> = source;
    // SAFETY: a live slot; the pointer is taken out before `source` ends.
    unsafe {
        let before = *slot;
        *slot = (&raw mut source).cast();
        let result = operation();
        *slot = before;
        result
    }
}

fn optional(text: Option<&[u8]>) -> Option<CString> {
    text.map(cstring)
}

fn raw(text: &Option<CString>) -> *const c_char {
    text.as_ref().map_or(std::ptr::null(), |t| t.as_ptr())
}

impl Reader {
    /// A reader of a document held in memory; `url` is its base.
    pub fn from_text(
        text: Vec<u8>,
        url: Option<&[u8]>,
        encoding: Option<&[u8]>,
        options: i32,
        loader: &mut Loader<'_>,
    ) -> Option<Reader> {
        let (url, encoding) = (optional(url), optional(encoding));
        let length = c_int::try_from(text.len()).ok()?;
        with_process_loader(loader, || {
            // SAFETY: the reader keeps the text it reads.
            let reader = unsafe {
                ffi::xmlReaderForMemory(text.as_ptr().cast(), length, raw(&url), raw(&encoding), options)
            };
            Reader::new(reader, Box::into_raw(Box::new(null_mut())), text)
        })
    }

    /// A reader of what `source` gives, which every later operation is given
    /// again.
    pub fn from_source(
        source: &mut Source<'_>,
        url: Option<&[u8]>,
        encoding: Option<&[u8]>,
        options: i32,
        loader: &mut Loader<'_>,
    ) -> Option<Reader> {
        let (url, encoding) = (optional(url), optional(encoding));
        let slot: *mut *mut c_void = Box::into_raw(Box::new(null_mut()));
        with_process_loader(loader, || {
            // SAFETY: the slot lives as long as the reader.
            let reader = unsafe {
                installed(slot, source, || {
                    ffi::xmlReaderForIO(read_source, None, slot.cast(), raw(&url), raw(&encoding), options)
                })
            };
            Reader::new(reader, slot, Vec::new())
        })
    }

    fn new(reader: *mut ffi::xmlTextReader, slot: *mut *mut c_void, text: Vec<u8>) -> Option<Reader> {
        if reader.is_null() {
            // SAFETY: nothing else holds the slot.
            drop(unsafe { Box::from_raw(slot) });
            return None;
        }
        Some(Reader { reader, slot, _text: text, relaxng: null_mut() })
    }

    /// Runs an operation that may read more of the input and load external
    /// resources.
    fn feeding<T>(&mut self, source: &mut Source<'_>, loader: &mut Loader<'_>, operation: impl FnOnce(*mut ffi::xmlTextReader) -> T) -> T {
        let (slot, reader) = (self.slot, self.reader);
        // SAFETY: the slot lives as long as the reader.
        with_process_loader(loader, || unsafe { installed(slot, source, || operation(reader)) })
    }

    /// 1 on the next node, 0 at the end, -1 after an error.
    pub fn read(&mut self, source: &mut Source<'_>, loader: &mut Loader<'_>) -> i32 {
        // SAFETY: a live reader.
        self.feeding(source, loader, |r| unsafe { ffi::xmlTextReaderRead(r) })
    }

    /// As `read`, passing over the subtree.
    pub fn next(&mut self, source: &mut Source<'_>, loader: &mut Loader<'_>) -> i32 {
        // SAFETY: a live reader.
        self.feeding(source, loader, |r| unsafe { ffi::xmlTextReaderNext(r) })
    }

    pub fn content(&mut self, content: Content, source: &mut Source<'_>, loader: &mut Loader<'_>) -> Option<Vec<u8>> {
        // SAFETY: a live reader; the string is ours.
        self.feeding(source, loader, |r| unsafe {
            take(match content {
                Content::InnerXml => ffi::xmlTextReaderReadInnerXml(r),
                Content::OuterXml => ffi::xmlTextReaderReadOuterXml(r),
                Content::String => ffi::xmlTextReaderReadString(r),
            })
        })
    }

    /// A copy of the current node and what is in it, for the document of
    /// `document`: `None` if the node cannot be read, `Some(None)` if it cannot
    /// be copied.
    pub fn expand(&mut self, document: &Node, source: &mut Source<'_>, loader: &mut Loader<'_>) -> Option<Option<Node>> {
        // SAFETY: the node is the reader's until its next move, and is copied
        // at once.
        self.feeding(source, loader, |r| unsafe {
            let node = ffi::xmlTextReaderExpand(r);
            (!node.is_null()).then(|| document.wrap_new(ffi::xmlDocCopyNode(node, document.doc_ptr(), 1)))
        })
    }

    pub fn attribute(&self, which: Attribute<'_>) -> Option<Vec<u8>> {
        let r = self.reader;
        // SAFETY: a live reader and terminated names; the string is ours.
        unsafe {
            take(match which {
                Attribute::Name(name) => ffi::xmlTextReaderGetAttribute(r, cstring(name).as_ptr().cast()),
                Attribute::Number(number) => ffi::xmlTextReaderGetAttributeNo(r, number),
                Attribute::Namespaced(name, uri) => ffi::xmlTextReaderGetAttributeNs(
                    r,
                    cstring(name).as_ptr().cast(),
                    cstring(uri).as_ptr().cast(),
                ),
            })
        }
    }

    pub fn move_to(&mut self, which: Attribute<'_>) -> bool {
        let r = self.reader;
        // SAFETY: a live reader and terminated names.
        let moved = unsafe {
            match which {
                Attribute::Name(name) => ffi::xmlTextReaderMoveToAttribute(r, cstring(name).as_ptr().cast()),
                Attribute::Number(number) => ffi::xmlTextReaderMoveToAttributeNo(r, number),
                Attribute::Namespaced(name, uri) => ffi::xmlTextReaderMoveToAttributeNs(
                    r,
                    cstring(name).as_ptr().cast(),
                    cstring(uri).as_ptr().cast(),
                ),
            }
        };
        moved == 1
    }

    pub fn move_to_element(&mut self) -> bool {
        // SAFETY: a live reader.
        unsafe { ffi::xmlTextReaderMoveToElement(self.reader) == 1 }
    }

    pub fn move_to_first_attribute(&mut self) -> bool {
        // SAFETY: a live reader.
        unsafe { ffi::xmlTextReaderMoveToFirstAttribute(self.reader) == 1 }
    }

    pub fn move_to_next_attribute(&mut self) -> bool {
        // SAFETY: a live reader.
        unsafe { ffi::xmlTextReaderMoveToNextAttribute(self.reader) == 1 }
    }

    pub fn lookup_namespace(&self, prefix: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: a live reader; the string is ours.
        unsafe { take(ffi::xmlTextReaderLookupNamespace(self.reader, cstring(prefix).as_ptr().cast())) }
    }

    /// -1 when the reader cannot say.
    pub fn number(&self, number: Number) -> i32 {
        let r = self.reader;
        // SAFETY: a live reader.
        unsafe {
            match number {
                Number::AttributeCount => ffi::xmlTextReaderAttributeCount(r),
                Number::Depth => ffi::xmlTextReaderDepth(r),
                Number::HasAttributes => ffi::xmlTextReaderHasAttributes(r),
                Number::HasValue => ffi::xmlTextReaderHasValue(r),
                Number::IsDefault => ffi::xmlTextReaderIsDefault(r),
                Number::IsEmptyElement => ffi::xmlTextReaderIsEmptyElement(r),
                Number::NodeType => ffi::xmlTextReaderNodeType(r),
            }
        }
    }

    pub fn text(&self, text: Text) -> Vec<u8> {
        let r = self.reader;
        // SAFETY: a live reader; the string is the reader's and copied at once.
        unsafe {
            bytes(match text {
                Text::BaseUri => ffi::xmlTextReaderConstBaseUri(r),
                Text::LocalName => ffi::xmlTextReaderConstLocalName(r),
                Text::Name => ffi::xmlTextReaderConstName(r),
                Text::NamespaceUri => ffi::xmlTextReaderConstNamespaceUri(r),
                Text::Prefix => ffi::xmlTextReaderConstPrefix(r),
                Text::Value => ffi::xmlTextReaderConstValue(r),
                Text::XmlLang => ffi::xmlTextReaderConstXmlLang(r),
            })
            .to_vec()
        }
    }

    pub fn is_valid(&self) -> bool {
        // SAFETY: a live reader.
        unsafe { ffi::xmlTextReaderIsValid(self.reader) == 1 }
    }

    /// `None` for a property the parser does not have.
    pub fn property(&self, property: i32) -> Option<bool> {
        // SAFETY: a live reader.
        let value = unsafe { ffi::xmlTextReaderGetParserProp(self.reader, property) };
        (value != -1).then_some(value != 0)
    }

    pub fn set_property(&mut self, property: i32, value: bool) -> bool {
        // SAFETY: a live reader.
        unsafe { ffi::xmlTextReaderSetParserProp(self.reader, property, c_int::from(value)) != -1 }
    }

    /// Validates against the XML Schema at `url`, or no longer for `None`.
    pub fn set_schema(&mut self, url: Option<&[u8]>, loader: &mut Loader<'_>) -> bool {
        let url = optional(url);
        let reader = self.reader;
        with_process_loader(loader, || {
            // SAFETY: a live reader and a terminated or null URL.
            unsafe { ffi::xmlTextReaderSchemaValidate(reader, raw(&url)) == 0 }
        })
    }

    /// Validates against a RELAX NG schema, or no longer for `None`.
    pub fn set_relaxng(&mut self, schema: Option<crate::validate::Source<'_>>, loader: &mut Loader<'_>) -> bool {
        let parsed = match &schema {
            Some(source) => match crate::validate::parse_relaxng(source, loader) {
                Some(parsed) => parsed,
                None => return false,
            },
            None => null_mut(),
        };
        // SAFETY: a live reader; the schema is kept until the reader is freed
        // or given another one.
        unsafe {
            if ffi::xmlTextReaderRelaxNGSetSchema(self.reader, parsed) != 0 {
                if !parsed.is_null() {
                    ffi::xmlRelaxNGFree(parsed);
                }
                return false;
            }
            if !self.relaxng.is_null() {
                ffi::xmlRelaxNGFree(self.relaxng);
            }
        }
        self.relaxng = parsed;
        true
    }
}
