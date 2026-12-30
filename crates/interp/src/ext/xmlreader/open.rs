//! The ways of giving a reader its document, and the schemas it checks it
//! against.
//!
//! Follows `ext/xmlreader/php_xmlreader.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{argument_error, named, this, Input, Open, ReaderObject};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::dom::absolute_path;
use crate::ext::libxml::{self, Report};
use crate::ext::standard::file::{open_with_context, Stream};
use crate::interp::Interp;
use blitz_libxml::{Reader, Source};
use blitz_runtime::{Object, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// Gives the reader to `$this` or to a new object, and returns what the
/// opening call returns. `of_caller` makes the new object one of the class the
/// method was called on.
fn attach(interp: &Interp, args: &Args, open: Open, of_caller: bool) -> Result<Value> {
    let state = Rc::new(ReaderObject(RefCell::new(Some(open))));
    if let Some(this) = &args.this {
        this.set_internal(state);
        return Ok(Value::Bool(true));
    }
    let class = match interp.called_class.get() {
        Some(id) if of_caller => interp.class(id),
        _ => interp.require_class(b"XMLReader")?,
    };
    let object: Object = interp.construct(&class, Vec::new())?;
    object.set_internal(state);
    Ok(Value::Object(object))
}

/// An instance call that fails leaves the object without a document.
fn release(interp: &Interp, args: &Args) -> Result<()> {
    if args.this.is_some()
        && let Some(state) = super::state_of(&this(interp, args)?)
        && let Ok(mut open) = state.0.try_borrow_mut()
    {
        *open = None;
    }
    Ok(())
}

/// The second argument, an encoding the library knows.
fn encoding(interp: &Interp, args: &Args) -> Result<Option<Vec<u8>>> {
    let Some(_) = args.non_null(1) else { return Ok(None) };
    let name = args.str(1).to_vec();
    if name.contains(&0) {
        return Err(argument_error(interp, args, 1, "encoding", "must not contain any null bytes"));
    }
    if !blitz_libxml::known_encoding(&name) {
        return Err(argument_error(interp, args, 1, "encoding", "must be a valid character encoding"));
    }
    Ok(Some(name))
}

fn failed(interp: &Interp, args: &Args, what: &str, throws: bool) -> Result<Value> {
    if throws {
        return Err(interp.error(what.to_string()));
    }
    interp.warning(format!("{}(): {what}", args.function.name))?;
    Ok(Value::Bool(false))
}

/// The path a URI names: a local one made absolute, a wrapper URL unchanged.
fn resolve(source: &[u8]) -> Vec<u8> {
    let starts = |prefix: &str| source.len() > prefix.len() && source[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes());
    let path = if starts("file:///") {
        &source[7..]
    } else if starts("file://localhost/") {
        &source[16..]
    } else {
        source
    };
    let path = absolute_path(path);
    if path.windows(3).any(|w| w == b"://") {
        return path;
    }
    match std::fs::canonicalize(crate::include::os_path(&path)) {
        Ok(real) => real.into_os_string().into_encoded_bytes(),
        Err(_) => path,
    }
}

fn from_path(interp: &Interp, args: &mut Args, throws: bool) -> Result<Value> {
    release(interp, args)?;
    let source = args.str(0).to_vec();
    if source.contains(&0) {
        return Err(argument_error(interp, args, 0, "uri", "must not contain any null bytes"));
    }
    named(interp, args, 0, "uri")?;
    let encoding = encoding(interp, args)?;
    let options = args.int_or(2, 0) as i32;
    let path = resolve(&source);
    let local = !path.windows(3).any(|w| w == b"://");
    let function = args.function.name.clone();
    let stream: Option<Stream> = if local && !crate::include::os_path(&path).is_file() {
        None
    } else {
        open_with_context(interp, &function, &path, b"rb", false, &Value::Null)?
    };
    let Some(mut stream) = stream else { return failed(interp, args, "Unable to open source data", throws) };
    let mut feed = |buffer: &mut [u8]| {
        let data = stream.read(interp, buffer.len()).ok()?;
        let length = data.len().min(buffer.len());
        buffer[..length].copy_from_slice(&data[..length]);
        Some(length)
    };
    let reader = libxml::run(interp, &function, Report::Reader, |loader| {
        Reader::from_source(&mut feed, Some(&path), encoding.as_deref(), options, loader)
    })?;
    let Some(reader) = reader else { return failed(interp, args, "Unable to open source data", throws) };
    // It is among the script's resources, but not for it to close.
    stream.no_fclose = true;
    let resource = interp.new_resource("stream", Box::new(stream));
    attach(interp, args, Open { reader, input: Input::Resource(resource) }, throws)
}

pub(super) fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_path(interp, args, false)
}

pub(super) fn from_uri(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_path(interp, args, true)
}

fn from_memory(interp: &Interp, args: &mut Args, throws: bool) -> Result<Value> {
    release(interp, args)?;
    let source = named(interp, args, 0, "source")?;
    let encoding = encoding(interp, args)?;
    let options = args.int_or(2, 0) as i32;
    // Relative addresses in the document start at the current directory.
    let base = absolute_path(b"");
    let function = args.function.name.clone();
    let reader = libxml::run(interp, &function, Report::Reader, |loader| {
        Reader::from_text(source, Some(&base), encoding.as_deref(), options, loader)
    })?;
    let Some(reader) = reader else { return failed(interp, args, "Unable to load source data", throws) };
    attach(interp, args, Open { reader, input: Input::Memory }, throws)
}

pub(super) fn xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_memory(interp, args, false)
}

pub(super) fn from_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    from_memory(interp, args, true)
}

pub(super) fn from_stream(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(resource) = args.resource(0) else {
        return Err(interp.type_error(format!(
            "XMLReader::fromStream(): Argument #1 ($stream) must be of type resource, {} given",
            args.get(0).type_name()
        )));
    };
    if !resource.data.try_borrow().is_ok_and(|d| d.as_ref().is_some_and(|d| d.is::<Stream>())) {
        return Err(interp.type_error("XMLReader::fromStream(): supplied resource is not a valid stream resource"));
    }
    let encoding = encoding(interp, args)?;
    let options = args.int_or(2, 0) as i32;
    let uri = args.non_null(3).map(|_| args.str(3).to_vec());
    if uri.as_ref().is_some_and(|u| u.contains(&0)) {
        return Err(argument_error(interp, args, 3, "documentUri", "must not contain any null bytes"));
    }
    let function = args.function.name.clone();
    let mut thrown = None;
    let mut feed = |buffer: &mut [u8]| {
        let data = match crate::ext::standard::file::read_resource(interp, &function, Some(resource.clone()), buffer.len()) {
            Ok(data) => data?,
            Err(unwind) => {
                thrown.get_or_insert(unwind);
                return None;
            }
        };
        let length = data.len().min(buffer.len());
        buffer[..length].copy_from_slice(&data[..length]);
        Some(length)
    };
    let reader = libxml::run(interp, &function, Report::Reader, |loader| {
        Reader::from_source(&mut feed, uri.as_deref(), encoding.as_deref(), options, loader)
    })?;
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    let Some(reader) = reader else { return Err(interp.error("Could not construct libxml reader")) };
    attach(interp, args, Open { reader, input: Input::Resource(resource) }, true)
}

/// The schema argument of the three methods that set one; `None` to remove it.
fn schema(interp: &Interp, args: &Args, name: &str) -> Result<Option<Vec<u8>>> {
    if args.non_null(0).is_none() {
        return Ok(None);
    }
    let text = args.str(0).to_vec();
    if text.contains(&0) {
        return Err(argument_error(interp, args, 0, name, "must not contain any null bytes"));
    }
    named(interp, args, 0, name).map(Some)
}

fn set_checked(interp: &Interp, args: &Args, operation: impl FnOnce(&mut Reader, &mut blitz_libxml::Loader<'_>) -> bool) -> Result<Value> {
    let done = super::feeding(interp, args, |reader, _, loader| operation(reader, loader))?;
    match done {
        None => Err(interp.error("Schema must be set prior to reading")),
        Some(true) => Ok(Value::Bool(true)),
        Some(false) => {
            interp.warning(format!("{}(): Schema contains errors", args.function.name))?;
            Ok(Value::Bool(false))
        }
    }
}

pub(super) fn set_schema(interp: &Interp, args: &mut Args) -> Result<Value> {
    let url = schema(interp, args, "filename")?;
    set_checked(interp, args, |reader, loader| reader.set_schema(url.as_deref(), loader))
}

pub(super) fn set_relaxng_schema(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = schema(interp, args, "filename")?.map(|path| resolve(&path));
    set_checked(interp, args, |reader, loader| reader.set_relaxng(path.as_deref().map(Source::Url), loader))
}

pub(super) fn set_relaxng_schema_source(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = schema(interp, args, "source")?;
    set_checked(interp, args, |reader, loader| reader.set_relaxng(text.as_deref().map(Source::Text), loader))
}
