//! `xmlTextWriter`, writing into a buffer that the caller empties.

use crate::ffi::{self, cstring, pointer};
use crate::save::append;
use std::ffi::{c_int, CString};

pub struct Writer {
    writer: *mut ffi::xmlTextWriter,
    /// What the library has written and nobody has taken. Boxed: the library
    /// holds its address.
    output: *mut Vec<u8>,
}

impl Drop for Writer {
    fn drop(&mut self) {
        // SAFETY: the writer goes first, since it flushes into the buffer.
        unsafe {
            ffi::xmlFreeTextWriter(self.writer);
            drop(Box::from_raw(self.output));
        }
    }
}

fn owned(text: Option<&[u8]>) -> Option<CString> {
    text.map(cstring)
}

impl Writer {
    pub fn new() -> Option<Writer> {
        let output = Box::into_raw(Box::new(Vec::new()));
        // SAFETY: the buffer lives until the writer is freed, which closes the
        // output buffer it takes over.
        unsafe {
            let buffer = ffi::xmlOutputBufferCreateIO(Some(append), None, output.cast(), std::ptr::null_mut());
            let writer = if buffer.is_null() { std::ptr::null_mut() } else { ffi::xmlNewTextWriter(buffer) };
            if writer.is_null() {
                drop(Box::from_raw(output));
                return None;
            }
            Some(Writer { writer, output })
        }
    }

    /// Takes what has been written out so far.
    pub fn take(&mut self) -> Vec<u8> {
        // SAFETY: the library writes only during calls on the writer.
        unsafe { std::mem::take(&mut *self.output) }
    }

    /// Ends the writing and returns what was still to come.
    pub fn finish(mut self) -> Vec<u8> {
        // SAFETY: the writer is live; `drop` frees it below.
        unsafe { ffi::xmlTextWriterFlush(self.writer) };
        self.take()
    }

    /// Moves what the library holds back to the buffer: its count, or -1.
    pub fn flush(&mut self) -> i64 {
        // SAFETY: a live writer.
        i64::from(unsafe { ffi::xmlTextWriterFlush(self.writer) })
    }

    pub fn set_indent(&mut self, indent: bool) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterSetIndent(self.writer, c_int::from(indent)) >= 0 }
    }

    pub fn start_document(&mut self, version: Option<&[u8]>, encoding: Option<&[u8]>, standalone: Option<&[u8]>) -> bool {
        let (version, encoding, standalone) = (owned(version), owned(encoding), owned(standalone));
        let text = |s: &Option<CString>| s.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
        // SAFETY: a live writer and terminated or null strings.
        unsafe { ffi::xmlTextWriterStartDocument(self.writer, text(&version), text(&encoding), text(&standalone)) >= 0 }
    }

    pub fn start_dtd_entity(&mut self, parameter: bool, name: &[u8]) -> bool {
        let name = cstring(name);
        // SAFETY: a live writer and a terminated name.
        unsafe {
            ffi::xmlTextWriterStartDTDEntity(self.writer, c_int::from(parameter), name.as_ptr().cast()) >= 0
        }
    }

    pub fn write_dtd_entity(
        &mut self,
        parameter: bool,
        name: &[u8],
        content: Option<&[u8]>,
        public_id: Option<&[u8]>,
        system_id: Option<&[u8]>,
        notation: Option<&[u8]>,
    ) -> bool {
        let (name, content) = (cstring(name), owned(content));
        let (public_id, system_id, notation) = (owned(public_id), owned(system_id), owned(notation));
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteDTDEntity(
                self.writer,
                c_int::from(parameter),
                name.as_ptr().cast(),
                pointer(&public_id),
                pointer(&system_id),
                pointer(&notation),
                pointer(&content),
            ) >= 0
        }
    }

    pub fn end_document(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndDocument(self.writer) >= 0 }
    }

    pub fn start_comment(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterStartComment(self.writer) >= 0 }
    }

    pub fn end_comment(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndComment(self.writer) >= 0 }
    }

    pub fn end_element(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndElement(self.writer) >= 0 }
    }

    pub fn full_end_element(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterFullEndElement(self.writer) >= 0 }
    }

    pub fn end_attribute(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndAttribute(self.writer) >= 0 }
    }

    pub fn end_pi(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndPI(self.writer) >= 0 }
    }

    pub fn start_cdata(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterStartCDATA(self.writer) >= 0 }
    }

    pub fn end_cdata(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndCDATA(self.writer) >= 0 }
    }

    pub fn end_dtd(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndDTD(self.writer) >= 0 }
    }

    pub fn end_dtd_element(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndDTDElement(self.writer) >= 0 }
    }

    pub fn end_dtd_attlist(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndDTDAttlist(self.writer) >= 0 }
    }

    pub fn end_dtd_entity(&mut self) -> bool {
        // SAFETY: a live writer.
        unsafe { ffi::xmlTextWriterEndDTDEntity(self.writer) >= 0 }
    }

    pub fn write_comment(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterWriteComment(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn start_element(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterStartElement(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn start_attribute(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterStartAttribute(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn start_pi(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterStartPI(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn write_cdata(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterWriteCDATA(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn text(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterWriteString(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn raw(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterWriteRaw(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn start_dtd_element(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterStartDTDElement(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn start_dtd_attlist(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterStartDTDAttlist(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn set_indent_string(&mut self, text: &[u8]) -> bool {
        let text = cstring(text);
        // SAFETY: a live writer and a terminated string.
        unsafe { ffi::xmlTextWriterSetIndentString(self.writer, text.as_ptr().cast()) >= 0 }
    }

    pub fn start_element_ns(&mut self, prefix: Option<&[u8]>, name: &[u8], uri: Option<&[u8]>) -> bool {
        let prefix = owned(prefix);
        let name = cstring(name);
        let uri = owned(uri);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterStartElementNS(
                self.writer,
                pointer(&prefix),
                name.as_ptr().cast(),
                pointer(&uri),
            ) >= 0
        }
    }

    pub fn write_element(&mut self, name: &[u8], content: Option<&[u8]>) -> bool {
        let name = cstring(name);
        let content = owned(content);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteElement(
                self.writer,
                name.as_ptr().cast(),
                pointer(&content),
            ) >= 0
        }
    }

    pub fn write_element_ns(&mut self, prefix: Option<&[u8]>, name: &[u8], uri: Option<&[u8]>, content: Option<&[u8]>) -> bool {
        let prefix = owned(prefix);
        let name = cstring(name);
        let uri = owned(uri);
        let content = owned(content);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteElementNS(
                self.writer,
                pointer(&prefix),
                name.as_ptr().cast(),
                pointer(&uri),
                pointer(&content),
            ) >= 0
        }
    }

    pub fn write_attribute(&mut self, name: &[u8], content: &[u8]) -> bool {
        let name = cstring(name);
        let content = cstring(content);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteAttribute(
                self.writer,
                name.as_ptr().cast(),
                content.as_ptr().cast(),
            ) >= 0
        }
    }

    pub fn start_attribute_ns(&mut self, prefix: Option<&[u8]>, name: &[u8], uri: Option<&[u8]>) -> bool {
        let prefix = owned(prefix);
        let name = cstring(name);
        let uri = owned(uri);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterStartAttributeNS(
                self.writer,
                pointer(&prefix),
                name.as_ptr().cast(),
                pointer(&uri),
            ) >= 0
        }
    }

    pub fn write_attribute_ns(&mut self, prefix: Option<&[u8]>, name: &[u8], uri: Option<&[u8]>, content: &[u8]) -> bool {
        let prefix = owned(prefix);
        let name = cstring(name);
        let uri = owned(uri);
        let content = cstring(content);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteAttributeNS(
                self.writer,
                pointer(&prefix),
                name.as_ptr().cast(),
                pointer(&uri),
                content.as_ptr().cast(),
            ) >= 0
        }
    }

    pub fn write_pi(&mut self, target: &[u8], content: &[u8]) -> bool {
        let target = cstring(target);
        let content = cstring(content);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWritePI(
                self.writer,
                target.as_ptr().cast(),
                content.as_ptr().cast(),
            ) >= 0
        }
    }

    pub fn start_dtd(&mut self, name: &[u8], public_id: Option<&[u8]>, system_id: Option<&[u8]>) -> bool {
        let name = cstring(name);
        let public_id = owned(public_id);
        let system_id = owned(system_id);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterStartDTD(
                self.writer,
                name.as_ptr().cast(),
                pointer(&public_id),
                pointer(&system_id),
            ) >= 0
        }
    }

    pub fn write_dtd(&mut self, name: &[u8], public_id: Option<&[u8]>, system_id: Option<&[u8]>, subset: Option<&[u8]>) -> bool {
        let name = cstring(name);
        let public_id = owned(public_id);
        let system_id = owned(system_id);
        let subset = owned(subset);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteDTD(
                self.writer,
                name.as_ptr().cast(),
                pointer(&public_id),
                pointer(&system_id),
                pointer(&subset),
            ) >= 0
        }
    }

    pub fn write_dtd_element(&mut self, name: &[u8], content: &[u8]) -> bool {
        let name = cstring(name);
        let content = cstring(content);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteDTDElement(
                self.writer,
                name.as_ptr().cast(),
                content.as_ptr().cast(),
            ) >= 0
        }
    }

    pub fn write_dtd_attlist(&mut self, name: &[u8], content: &[u8]) -> bool {
        let name = cstring(name);
        let content = cstring(content);
        // SAFETY: a live writer and terminated or null strings.
        unsafe {
            ffi::xmlTextWriterWriteDTDAttlist(
                self.writer,
                name.as_ptr().cast(),
                content.as_ptr().cast(),
            ) >= 0
        }
    }
}
