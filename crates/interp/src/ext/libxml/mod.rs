//! The libxml extension: how errors of the library reach the script, and how
//! the library reads files, DTDs, entities and schema imports.

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_libxml::{capture, Level, Loader, Request, Resource, XmlError};
use blitz_runtime::{Array, Value};
use std::cell::{Cell, RefCell};

pub const PRELUDE: &str = include_str!("libxml.php");

/// What the script set, and the errors kept for it.
#[derive(Default)]
pub struct LibxmlState {
    internal_errors: Cell<bool>,
    errors: RefCell<Vec<XmlError>>,
    entity_loader: RefCell<Value>,
    streams_context: RefCell<Value>,
    loader_disabled: Cell<bool>,
}

pub fn register(table: &mut Table) {
    table.add("libxml_use_internal_errors", use_internal_errors);
    table.add("libxml_clear_errors", clear_errors);
    table.add("libxml_get_errors", get_errors);
    table.add("libxml_get_last_error", get_last_error);
    table.add("libxml_set_external_entity_loader", set_entity_loader);
    table.add("libxml_get_external_entity_loader", get_entity_loader);
    table.add("libxml_set_streams_context", set_streams_context);
    table.add("libxml_disable_entity_loader", disable_entity_loader);
}

/// How a diagnostic reads when it becomes a warning.
#[derive(Clone, Copy, PartialEq)]
pub enum Report {
    /// From a parser: with the file and line.
    Parser,
    /// From validation, XPath and the like: the message alone.
    Plain,
    /// From the text reader and SimpleXML, which leave the printing to the
    /// library: the place and the kind first, then the input around it.
    Reader,
}

/// Runs a library operation for `function`: the script's loader answers for
/// external resources, and what the library reports is kept for
/// `libxml_get_errors` or raised as warnings.
pub fn run<T>(
    interp: &Interp,
    function: &str,
    report: Report,
    operation: impl FnOnce(&mut Loader<'_>) -> T,
) -> Result<T> {
    run_noting_unread(interp, function, report, operation).map(|(result, _)| result)
}

/// As `run`, also telling whether all that went wrong was that input could not
/// be read.
pub fn run_noting_unread<T>(
    interp: &Interp,
    function: &str,
    report: Report,
    operation: impl FnOnce(&mut Loader<'_>) -> T,
) -> Result<(T, bool)> {
    let mut thrown = None;
    let mut loader = |request: Request<'_>| match load(interp, function, request) {
        Ok(resource) => resource,
        Err(unwind) => {
            thrown.get_or_insert(unwind);
            Resource::Refuse
        }
    };
    let (result, errors) = capture(|| operation(&mut loader));
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    // XML_FROM_IO.
    let unread = !errors.is_empty() && errors.iter().all(|error| error.domain == 8);
    raise(interp, function, report, errors)?;
    Ok((result, unread))
}

/// As `run`, for operations that read nothing from outside.
pub fn quietly<T>(interp: &Interp, function: &str, operation: impl FnOnce() -> T) -> Result<T> {
    let (result, errors) = capture(operation);
    raise(interp, function, Report::Plain, errors)?;
    Ok(result)
}

/// Keeps the errors for `libxml_get_errors` when the script asked for that,
/// and drops them otherwise.
pub fn collect(interp: &Interp, errors: Vec<XmlError>) {
    let state = interp.state::<LibxmlState>();
    if state.internal_errors.get() {
        state.errors.borrow_mut().extend(errors);
    }
}

pub fn raise(interp: &Interp, function: &str, report: Report, errors: Vec<XmlError>) -> Result<()> {
    let state = interp.state::<LibxmlState>();
    if state.internal_errors.get() {
        state.errors.borrow_mut().extend(errors);
        return Ok(());
    }
    // `php_libxml_internal_error_handler` holds a message of a parser until a
    // line ends, so one without a newline goes in front of the next.
    let mut held = Vec::new();
    for mut error in errors {
        if report == Report::Parser {
            held.extend_from_slice(&error.message);
            if !held.ends_with(b"\n") {
                continue;
            }
            error.message = std::mem::take(&mut held);
        }
        // A schema's own messages come without the place.
        if report == Report::Reader && matches!(error.domain, 1 | 3 | 4 | 8 | 23) {
            for line in as_printed(&error) {
                interp.warning([format!("{function}(): ").into_bytes(), line].concat())?;
            }
            continue;
        }
        let mut message = format!("{function}(): ").into_bytes();
        // XML_FROM_IO: a file that cannot be read, which has no place in it.
        let input_failed = error.domain == 8;
        if input_failed {
            message.extend_from_slice(b"I/O warning : ");
        }
        message.extend_from_slice(error.message.strip_suffix(b"\n").unwrap_or(&error.message));
        if report == Report::Parser && !input_failed {
            message.extend_from_slice(b" in ");
            message.extend_from_slice(if error.file.is_empty() { b"Entity" } else { &error.file });
            message.extend_from_slice(format!(", line: {}", error.line).as_bytes());
        }
        interp.warning(message)?;
    }
    Ok(())
}

/// The lines `xmlFormatError` prints for an error.
fn as_printed(error: &XmlError) -> Vec<Vec<u8>> {
    let mut first = Vec::new();
    if !error.file.is_empty() {
        first.extend_from_slice(&error.file);
        first.extend_from_slice(format!(":{}: ", error.line).as_bytes());
    } else if error.line != 0 && matches!(error.domain, 1 | 3 | 4 | 23) {
        first.extend_from_slice(format!("Entity: line {}: ", error.line).as_bytes());
    }
    if let Some(name) = &error.element {
        first.extend_from_slice(b"element ");
        first.extend_from_slice(name);
        first.extend_from_slice(b": ");
    }
    // The parts of the library an error comes from, as it names them.
    let part = match error.domain {
        1 => "parser ",
        3 => "namespace ",
        8 => "I/O ",
        23 => "validity ",
        _ => "",
    };
    let level = if error.level == Level::Warning { "warning : " } else { "error : " };
    first.extend_from_slice(part.as_bytes());
    first.extend_from_slice(level.as_bytes());
    first.extend_from_slice(error.message.strip_suffix(b"\n").unwrap_or(&error.message));
    let mut lines = vec![first];
    if let Some((line, pointer)) = &error.context {
        lines.push(line.clone());
        lines.push(pointer.clone());
    }
    lines
}

/// Reads all of a file or stream URL; `None` after a warning.
pub fn read_file(interp: &Interp, function: &str, path: &[u8]) -> Result<Option<Vec<u8>>> {
    let context = interp.state::<LibxmlState>().streams_context.borrow().clone();
    let opened = crate::ext::standard::file::open_with_context(interp, function, path, b"rb", false, &context)?;
    let Some(stream) = opened else { return Ok(None) };
    crate::ext::standard::file::read_in_pieces(interp, stream).map(Some)
}

/// Writes a whole file; `None` after a warning.
pub fn write_file(interp: &Interp, function: &str, path: &[u8], data: &[u8]) -> Result<Option<usize>> {
    let context = interp.state::<LibxmlState>().streams_context.borrow().clone();
    let opened = crate::ext::standard::file::open_with_context(interp, function, path, b"wb", false, &context)?;
    let Some(mut stream) = opened else { return Ok(None) };
    Ok(stream.write(interp, data).ok().map(|_| data.len()))
}

/// The scheme of a URL such as `phar:`, if it has one other than `file:`.
fn wrapper_scheme(url: &[u8]) -> bool {
    let Some(colon) = url.iter().position(|&b| b == b':') else { return false };
    let scheme = &url[..colon];
    url[colon..].starts_with(b"://")
        && scheme.len() > 1
        && scheme.iter().all(|&b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        && !scheme.eq_ignore_ascii_case(b"file")
}

/// Whether `open_basedir` lets the library open a local path or `file:` URI,
/// which it may or may not unescape.
fn may_open(interp: &Interp, url: &[u8]) -> bool {
    if !basedir::restricted(interp) {
        return true;
    }
    let prefixes: [&[u8]; 3] = [b"file://localhost/", b"file:///", b"file:"];
    let path = prefixes
        .iter()
        .find(|prefix| url.len() > prefix.len() && url[..prefix.len()].eq_ignore_ascii_case(prefix))
        .map_or(url, |prefix| &url[prefix.len() - usize::from(prefix.ends_with(b"/"))..]);
    let mut unescaped = Vec::with_capacity(path.len());
    let mut rest = path;
    while let Some((&byte, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| byte == b'%');
        let code = code.and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        unescaped.push(code.unwrap_or(byte));
        rest = &after[if code.is_some() { 2 } else { 0 }..];
    }
    basedir::permits(interp, path) && basedir::permits(interp, &unescaped)
}

/// What the library gets for an external resource.
fn load(interp: &Interp, function: &str, request: Request<'_>) -> Result<Resource> {
    let state = interp.state::<LibxmlState>();
    if state.loader_disabled.get() {
        return Ok(Resource::Refuse);
    }
    let loader = state.entity_loader.borrow().clone();
    let url = request.url.to_vec();
    if loader.is_null() {
        if !wrapper_scheme(&url) {
            if !basedir::restricted(interp) {
                return Ok(Resource::Default);
            }
            // PHP first asks quietly whether the file is there, which
            // `open_basedir` answers with no. A file it does allow is opened
            // as PHP's streams open it.
            if !may_open(interp, &url) {
                return Ok(Resource::Refuse);
            }
        }
        return Ok(match read_file(interp, function, &url)? {
            Some(data) => Resource::Content { data, url },
            None => Resource::Refuse,
        });
    }
    let text = |v: Option<&[u8]>| v.map_or(Value::Null, Value::str);
    let mut context = Array::new();
    let directory = url.iter().rposition(|&b| b == b'/').map(|i| &url[..i]).filter(|_| !request.validating);
    context.set_str("directory", text(directory));
    context.set_str("intSubName", Value::Null);
    context.set_str("extSubURI", Value::Null);
    context.set_str("extSubSystem", Value::Null);
    let arguments = vec![text(request.public_id), Value::str(url.clone()), Value::array(context)];
    match interp.call_value(&loader, arguments)? {
        Value::Null => {
            let what = request.public_id.map_or_else(
                || b"because the resolver function returned null".to_vec(),
                |id| [b"\"".as_slice(), id, b"\""].concat(),
            );
            blitz_libxml::report([b"Failed to load external entity ".as_slice(), &what, b"\n"].concat());
            Ok(Resource::Refuse)
        }
        Value::Resource(resource) if resource.kind != "stream" => {
            let name = match &loader {
                Value::Array(pair) => match (pair.get(&0.into()), pair.get(&1.into())) {
                    (Some(Value::Object(object)), Some(method)) => {
                        let method = interp.to_string(&method)?;
                        format!("{}::{}", String::from_utf8_lossy(&object.class_name()), String::from_utf8_lossy(&method))
                    }
                    _ => String::new(),
                },
                other => String::from_utf8_lossy(&interp.to_string(other).unwrap_or_default()).into_owned(),
            };
            Err(interp.type_error(format!(
                "{function}(): The user entity loader callback \"{name}\" has returned a resource, but it is not a stream"
            )))
        }
        Value::Resource(resource) => {
            let data = crate::ext::standard::file::read_resource(interp, function, Some(resource), usize::MAX)?;
            Ok(data.map_or(Resource::Refuse, |data| Resource::Content { data, url }))
        }
        path => {
            let path = interp.to_string(&path)?.to_vec();
            Ok(match read_file(interp, function, &path)? {
                Some(data) => Resource::Content { data, url: path },
                None => Resource::Refuse,
            })
        }
    }
}

fn error_object(interp: &Interp, error: &XmlError) -> Result<Value> {
    let object = interp.new_internal_object(b"LibXMLError")?;
    {
        let mut props = object.props.borrow_mut();
        props.set_str("level", Value::Int(error.level as i64));
        props.set_str("code", Value::Int(i64::from(error.code)));
        props.set_str("column", Value::Int(i64::from(error.column)));
        props.set_str("message", Value::str(error.message.clone()));
        props.set_str("file", Value::str(error.file.clone()));
        props.set_str("line", Value::Int(i64::from(error.line)));
    }
    Ok(Value::Object(object))
}

fn use_internal_errors(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = interp.state::<LibxmlState>();
    let before = state.internal_errors.get();
    if args.non_null(0).is_some() {
        state.internal_errors.set(args.bool(0));
        if !args.bool(0) {
            state.errors.borrow_mut().clear();
        }
    }
    Ok(Value::Bool(before))
}

fn clear_errors(interp: &Interp, _args: &mut Args) -> Result<Value> {
    interp.state::<LibxmlState>().errors.borrow_mut().clear();
    Ok(Value::Null)
}

fn get_errors(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let errors = interp.state::<LibxmlState>().errors.borrow().clone();
    let mut list = Array::new();
    for error in &errors {
        list.push(error_object(interp, error)?);
    }
    Ok(Value::array(list))
}

fn get_last_error(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let last = interp.state::<LibxmlState>().errors.borrow().last().cloned();
    match last {
        Some(error) => error_object(interp, &error),
        None => Ok(Value::Bool(false)),
    }
}

fn set_entity_loader(interp: &Interp, args: &mut Args) -> Result<Value> {
    let loader = args.get(0);
    if !loader.is_null()
        && let Err(reason) = interp.resolve_callable(&loader)?
    {
        let reason = crate::builtin::callback_reason(&loader, &reason);
        return Err(interp.type_error(format!(
            "libxml_set_external_entity_loader(): Argument #1 ($resolver_function) must be a valid callback or null, {reason}"
        )));
    }
    *interp.state::<LibxmlState>().entity_loader.borrow_mut() = loader;
    Ok(Value::Bool(true))
}

fn get_entity_loader(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(interp.state::<LibxmlState>().entity_loader.borrow().clone())
}

fn set_streams_context(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(context) = args.resource(0) else {
        return Err(interp.type_error(format!(
            "libxml_set_streams_context(): Argument #1 ($context) must be of type resource, {} given",
            args.get(0).type_name()
        )));
    };
    if context.kind != "stream-context" {
        return Err(interp.type_error("libxml_set_streams_context(): supplied resource is not a valid Stream-Context resource"));
    }
    *interp.state::<LibxmlState>().streams_context.borrow_mut() = Value::Resource(context);
    Ok(Value::Null)
}

fn disable_entity_loader(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = interp.state::<LibxmlState>();
    let before = state.loader_disabled.get();
    state.loader_disabled.set(args.is_empty() || args.bool(0));
    Ok(Value::Bool(before))
}

/// The thrown value of an exception class with a code, as DOM's are.
pub fn exception_with_code(interp: &Interp, class: &str, message: &str, code: i64) -> Unwind {
    let unwind = interp.throw_new(class, message);
    if let Unwind::Throw(exception) = &unwind {
        exception.props.borrow_mut().set_str("code", Value::Int(code));
    }
    unwind
}
