//! The xmlwriter extension on libxml2's text writer. Each operation is both a
//! method of `XMLWriter` and an `xmlwriter_` function that takes the writer
//! first.
//!
//! Follows `ext/xmlwriter/php_xmlwriter.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

mod operations;

use crate::builtin::{declared, Args, Builtin, Table};
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use crate::ext::standard::file::{write_resource, Backend, Stream};
use blitz_libxml::Writer;
use blitz_runtime::{Object, Resource, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("xmlwriter.php");

/// Where the text goes.
enum Sink {
    /// Kept until the script asks for it.
    Memory(Vec<u8>),
    /// The stream of the URI the writer opened.
    Own(Rc<Resource>),
    /// The script's own stream.
    Resource(Rc<Resource>),
}

struct Open {
    writer: Writer,
    sink: Sink,
    /// Set once a write has not arrived.
    failed: bool,
}

impl Open {
    /// Moves what the library has written to where it goes. Text for the
    /// script's stream is returned: writing it can run PHP code, so it is
    /// written when the writer is no longer borrowed.
    #[must_use]
    fn pass_on(&mut self, interp: &Interp) -> Option<(Rc<Resource>, Vec<u8>)> {
        let text = self.writer.take();
        if text.is_empty() {
            return None;
        }
        // A failed write is silent, as the library's own writes are.
        let written = match &mut self.sink {
            Sink::Memory(memory) => {
                memory.extend(text);
                true
            }
            Sink::Own(resource) => resource.data.try_borrow_mut().is_ok_and(|mut data| {
                data.as_mut()
                    .and_then(|d| d.downcast_mut::<Stream>())
                    .is_some_and(|stream| stream.write(interp, &text).is_ok())
            }),
            Sink::Resource(resource) => return Some((resource.clone(), text)),
        };
        self.failed |= !written;
        None
    }
}

/// Writes what `pass_on` returned.
fn deliver(interp: &Interp, state: &WriterObject, pending: Option<(Rc<Resource>, Vec<u8>)>) -> Result<()> {
    let Some((resource, text)) = pending else { return Ok(()) };
    let open = resource.data.try_borrow().is_ok_and(|d| d.is_some());
    let written = open && write_resource(interp, "XMLWriter", Some(resource), &text)?.is_some();
    if !written && let Some(open) = state.0.borrow_mut().as_mut() {
        open.failed = true;
    }
    Ok(())
}

/// The state of an `XMLWriter` object; empty until opened.
#[derive(Default)]
pub struct WriterObject(RefCell<Option<Open>>);

impl WriterObject {
    /// Writes what the library still holds back to the script's stream, which
    /// has to happen while PHP code can run.
    pub fn flush_to_stream(&self, interp: &Interp) -> Result<()> {
        let pending = match self.0.borrow_mut().as_mut() {
            Some(open) if matches!(open.sink, Sink::Resource(_)) => {
                open.writer.flush();
                open.pass_on(interp)
            }
            _ => None,
        };
        deliver(interp, self, pending)
    }
}

impl Drop for WriterObject {
    fn drop(&mut self) {
        // What is still held back reaches the file.
        let Some(Open { writer, sink, .. }) = self.0.get_mut().take() else { return };
        match sink {
            Sink::Own(resource) | Sink::Resource(resource) => {
                if let Ok(mut data) = resource.data.try_borrow_mut()
                    && let Some(stream) = data.as_mut().and_then(|d| d.downcast_mut::<Stream>())
                    && let Backend::File(file) = &mut stream.backend
                {
                    drop(file.write_all(&writer.finish()));
                }
            }
            _ => {}
        }
    }
}

/// The writer object a call is for, and the position of its first argument.
fn target(interp: &Interp, args: &Args) -> Result<(Object, usize)> {
    if let Some(this) = &args.this {
        return Ok((this.clone(), 0));
    }
    match args.object(0) {
        Some(object) => Ok((object, 1)),
        None => Err(interp.type_error(format!(
            "{}(): Argument #1 ($writer) must be of type XMLWriter, {} given",
            args.function.name,
            args.get(0).type_name()
        ))),
    }
}

/// Runs one operation on an open writer and passes on what it wrote.
fn with_writer(
    interp: &Interp,
    args: &mut Args,
    operation: impl FnOnce(&mut Writer) -> bool,
) -> Result<Value> {
    let (object, _) = target(interp, args)?;
    let state = object.internal::<WriterObject>();
    let function = args.function.name.clone();
    let done = crate::ext::libxml::quietly(interp, &function, || {
        let mut open = state.as_ref()?.0.borrow_mut();
        let open = open.as_mut()?;
        let done = operation(&mut open.writer);
        Some((done, open.pass_on(interp)))
    })?;
    match (state, done) {
        (Some(state), Some((done, pending))) => {
            deliver(interp, &state, pending)?;
            Ok(Value::Bool(done))
        }
        _ => Err(interp.error("Invalid or uninitialized XMLWriter object")),
    }
}

/// Makes a writer the state of `$this`, of the given object, or of a new one.
/// Returns what the opening call returns.
fn open(interp: &Interp, args: &mut Args, sink: Sink) -> Result<Value> {
    let function = args.function.name.clone();
    let Some(writer) = Writer::new() else { return Ok(Value::Bool(false)) };
    let state = Rc::new(WriterObject(RefCell::new(Some(Open { writer, sink, failed: false }))));
    match &args.this {
        Some(this) => {
            this.set_internal(state);
            Ok(Value::Bool(true))
        }
        None => {
            // A static factory makes an object of the class it was called on.
            let class = match interp.called_class.get() {
                Some(id) if function.contains("::") => interp.class(id),
                _ => interp.require_class(b"XMLWriter")?,
            };
            let object = interp.construct(&class, Vec::new())?;
            object.set_internal(state);
            Ok(Value::Object(object))
        }
    }
}

/// `toUri` refuses the argument, the other two only warn.
fn unresolved(interp: &Interp, function: &str) -> Result<Value> {
    if function.ends_with("::toUri") {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($uri) must resolve to a valid file path")));
    }
    interp.warning(format!("{function}(): Unable to resolve file path"))?;
    Ok(Value::Bool(false))
}

/// The path a `file:` URI names; anything else unchanged.
fn local_path(uri: &[u8]) -> &[u8] {
    let starts = |prefix: &str| uri.len() > prefix.len() && uri[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes());
    if starts("file:///") {
        &uri[7..]
    } else if starts("file://localhost/") {
        &uri[16..]
    } else {
        uri
    }
}

/// Refuses a string with a NUL byte, for the arguments that are paths.
fn refuse_nul(interp: &Interp, args: &Args, text: &[u8], index: usize, name: &str) -> Result<()> {
    if !text.contains(&0) {
        return Ok(());
    }
    Err(interp.value_error(format!(
        "{}(): Argument #{} (${name}) must not contain any null bytes",
        args.function.name,
        index + 1
    )))
}

fn open_memory(interp: &Interp, args: &mut Args) -> Result<Value> {
    open(interp, args, Sink::Memory(Vec::new()))
}

fn open_uri(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = args.function.name.clone();
    let uri = args.str(0).to_vec();
    refuse_nul(interp, args, &uri, 0, "uri")?;
    if uri.is_empty() {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($uri) must not be empty")));
    }
    let path = local_path(&uri);
    let no_path = [b"file:///".as_slice(), b"file://localhost/"].iter().any(|p| uri.eq_ignore_ascii_case(p));
    if no_path {
        return unresolved(interp, &function);
    }
    let wrapper = path.windows(3).any(|w| w == b"://");
    let stream = if wrapper {
        let context = Value::Null;
        crate::ext::standard::file::open_with_context(interp, &function, path, b"wb", false, &context)?
    } else {
        let Some(full) = basedir::checked(interp, &function, path)? else {
            return Ok(Value::Bool(false));
        };
        match basedir::open(interp, &full, std::fs::OpenOptions::new().write(true).create(true), true) {
            Ok(file) => Some(Stream::new(Backend::File(file), "wb", path)),
            Err(_) => None,
        }
    };
    let Some(mut stream) = stream else {
        return match wrapper {
            true => Ok(Value::Bool(false)),
            false => unresolved(interp, &function),
        };
    };
    stream.no_fclose = true;
    let resource = interp.new_resource("stream", Box::new(stream));
    open(interp, args, Sink::Own(resource))
}

fn to_stream(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(resource) = args.resource(0) else {
        return Err(interp.type_error(format!(
            "XMLWriter::toStream(): Argument #1 ($stream) must be of type resource, {} given",
            args.get(0).type_name()
        )));
    };
    let open_stream = resource.data.try_borrow().is_ok_and(|d| d.as_ref().is_some_and(|d| d.is::<Stream>()));
    if !open_stream {
        return Err(interp.type_error("XMLWriter::toStream(): supplied resource is not a valid stream resource"));
    }
    open(interp, args, Sink::Resource(resource))
}

/// `outputMemory` and `flush`: the text of a memory writer, or the number of
/// bytes a flush wrote.
fn take_output(interp: &Interp, args: &mut Args, always_text: bool) -> Result<Value> {
    let (object, offset) = target(interp, args)?;
    let empty = args.len() <= offset || args.bool(offset);
    let invalid = || interp.error("Invalid or uninitialized XMLWriter object");
    let Some(state) = object.internal::<WriterObject>() else { return Err(invalid()) };
    let (count, pending) = {
        let mut open = state.0.borrow_mut();
        let Some(open) = open.as_mut() else { return Err(invalid()) };
        if always_text && !matches!(open.sink, Sink::Memory(_)) {
            return Ok(Value::from(""));
        }
        let count = open.writer.flush();
        (count, open.pass_on(interp))
    };
    deliver(interp, &state, pending)?;
    let mut open = state.0.borrow_mut();
    let Some(open) = open.as_mut() else { return Err(invalid()) };
    Ok(match &mut open.sink {
        Sink::Memory(memory) if empty => Value::str(std::mem::take(memory)),
        Sink::Memory(memory) => Value::str(memory.clone()),
        _ if open.failed => Value::Int(-1),
        _ => Value::Int(count),
    })
}

fn output_memory(interp: &Interp, args: &mut Args) -> Result<Value> {
    take_output(interp, args, true)
}

fn flush(interp: &Interp, args: &mut Args) -> Result<Value> {
    take_output(interp, args, false)
}

pub fn register(table: &mut Table) {
    table.add("xmlwriter_open_uri", open_uri);
    table.add("xmlwriter_open_memory", open_memory);
    table.add("xmlwriter_set_indent", operations::set_indent);
    table.add("xmlwriter_set_indent_string", operations::set_indent_string);
    table.add("xmlwriter_start_comment", operations::start_comment);
    table.add("xmlwriter_end_comment", operations::end_comment);
    table.add("xmlwriter_start_attribute", operations::start_attribute);
    table.add("xmlwriter_end_attribute", operations::end_attribute);
    table.add("xmlwriter_write_attribute", operations::write_attribute);
    table.add("xmlwriter_start_attribute_ns", operations::start_attribute_ns);
    table.add("xmlwriter_write_attribute_ns", operations::write_attribute_ns);
    table.add("xmlwriter_start_element", operations::start_element);
    table.add("xmlwriter_end_element", operations::end_element);
    table.add("xmlwriter_full_end_element", operations::full_end_element);
    table.add("xmlwriter_start_element_ns", operations::start_element_ns);
    table.add("xmlwriter_write_element", operations::write_element);
    table.add("xmlwriter_write_element_ns", operations::write_element_ns);
    table.add("xmlwriter_start_pi", operations::start_pi);
    table.add("xmlwriter_end_pi", operations::end_pi);
    table.add("xmlwriter_write_pi", operations::write_pi);
    table.add("xmlwriter_start_cdata", operations::start_cdata);
    table.add("xmlwriter_end_cdata", operations::end_cdata);
    table.add("xmlwriter_write_cdata", operations::write_cdata);
    table.add("xmlwriter_text", operations::text);
    table.add("xmlwriter_write_raw", operations::write_raw);
    table.add("xmlwriter_start_document", operations::start_document);
    table.add("xmlwriter_end_document", operations::end_document);
    table.add("xmlwriter_write_comment", operations::write_comment);
    table.add("xmlwriter_start_dtd", operations::start_dtd);
    table.add("xmlwriter_end_dtd", operations::end_dtd);
    table.add("xmlwriter_write_dtd", operations::write_dtd);
    table.add("xmlwriter_start_dtd_element", operations::start_dtd_element);
    table.add("xmlwriter_end_dtd_element", operations::end_dtd_element);
    table.add("xmlwriter_write_dtd_element", operations::write_dtd_element);
    table.add("xmlwriter_start_dtd_attlist", operations::start_dtd_attlist);
    table.add("xmlwriter_end_dtd_attlist", operations::end_dtd_attlist);
    table.add("xmlwriter_write_dtd_attlist", operations::write_dtd_attlist);
    table.add("xmlwriter_start_dtd_entity", operations::start_dtd_entity);
    table.add("xmlwriter_end_dtd_entity", operations::end_dtd_entity);
    table.add("xmlwriter_write_dtd_entity", operations::write_dtd_entity);
    table.add("xmlwriter_output_memory", output_memory);
    table.add("xmlwriter_flush", flush);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: &str, handler| {
        let full = format!("XMLWriter::{name}");
        table.insert(full.clone(), Rc::new(declared(&full, handler)));
    };
    add("openUri", open_uri);
    add("openMemory", open_memory);
    add("setIndent", operations::set_indent);
    add("setIndentString", operations::set_indent_string);
    add("startComment", operations::start_comment);
    add("endComment", operations::end_comment);
    add("startAttribute", operations::start_attribute);
    add("endAttribute", operations::end_attribute);
    add("writeAttribute", operations::write_attribute);
    add("startAttributeNs", operations::start_attribute_ns);
    add("writeAttributeNs", operations::write_attribute_ns);
    add("startElement", operations::start_element);
    add("endElement", operations::end_element);
    add("fullEndElement", operations::full_end_element);
    add("startElementNs", operations::start_element_ns);
    add("writeElement", operations::write_element);
    add("writeElementNs", operations::write_element_ns);
    add("startPi", operations::start_pi);
    add("endPi", operations::end_pi);
    add("writePi", operations::write_pi);
    add("startCdata", operations::start_cdata);
    add("endCdata", operations::end_cdata);
    add("writeCdata", operations::write_cdata);
    add("text", operations::text);
    add("writeRaw", operations::write_raw);
    add("startDocument", operations::start_document);
    add("endDocument", operations::end_document);
    add("writeComment", operations::write_comment);
    add("startDtd", operations::start_dtd);
    add("endDtd", operations::end_dtd);
    add("writeDtd", operations::write_dtd);
    add("startDtdElement", operations::start_dtd_element);
    add("endDtdElement", operations::end_dtd_element);
    add("writeDtdElement", operations::write_dtd_element);
    add("startDtdAttlist", operations::start_dtd_attlist);
    add("endDtdAttlist", operations::end_dtd_attlist);
    add("writeDtdAttlist", operations::write_dtd_attlist);
    add("startDtdEntity", operations::start_dtd_entity);
    add("endDtdEntity", operations::end_dtd_entity);
    add("writeDtdEntity", operations::write_dtd_entity);
    add("outputMemory", output_memory);
    add("flush", flush);
    add("toUri", open_uri);
    add("toStream", to_stream);
    add("toMemory", open_memory);
}
