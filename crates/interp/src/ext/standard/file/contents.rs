//! Whole files at once: `file_get_contents`, `file_put_contents`, `file`,
//! `readfile`.
//!
//! Follows `ext/standard/file.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{close_stream, use_and_close};
use super::open::{check_path, open_with_context};
use super::stream::{io_failure, read_resource, Backend, Stream, CHUNK};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

const USE_INCLUDE_PATH: i64 = 1;
const IGNORE_NEW_LINES: i64 = 2;
const SKIP_EMPTY_LINES: i64 = 4;
const APPEND: i64 = 8;
const NO_DEFAULT_CONTEXT: i64 = 16;
const LOCK_EX: i64 = 2;

pub fn register(table: &mut Table) {
    table.add("file_get_contents", file_get_contents);
    table.add("file_put_contents", file_put_contents);
    table.add("file", file);
    table.add("readfile", readfile);
}

/// The rest of the stream; a failed read is noted and gives what there was.
fn read_all(interp: &Interp, function: &str, stream: &mut Stream, limit: usize) -> Result<Vec<u8>> {
    let read = stream.read_through(interp, limit);
    super::userstream::raise(interp)?;
    match read {
        Ok(data) => Ok(data),
        // An error without words has been told already.
        Err(e) if e.to_string().is_empty() => Ok(Vec::new()),
        Err(e) => {
            // PHP asks for the file's size and a chunk.
            let size = match &stream.backend {
                Backend::File(file) => file.metadata().map_or(0, |m| m.len() as usize),
                _ => 0,
            };
            interp.notice(format!("{function}(): {}", io_failure("Read", size + 8192, &e)))?;
            Ok(Vec::new())
        }
    }
}

/// Prints what `next` gives, a piece at a time, until it gives nothing: the
/// whole is never held, so it may be larger than `memory_limit`. Returns how
/// much was printed.
pub(crate) fn pass_through(interp: &Interp, mut next: impl FnMut() -> Result<Vec<u8>>) -> Result<usize> {
    const STEP: usize = 1024 * 1024;
    let mut length = 0;
    loop {
        let data = next()?;
        if data.is_empty() {
            return Ok(length);
        }
        interp.echo(&data)?;
        // An output buffer may be keeping it all.
        if (length + data.len()) / STEP > length / STEP {
            interp.check_buffered_output(STEP)?;
        }
        length += data.len();
    }
}

/// The whole of a file or stream, for a function that reads one; `None` after
/// the warning that it cannot be opened.
pub(crate) fn read_file(interp: &Interp, function: &str, path: &[u8], include_path: bool) -> Result<Option<Vec<u8>>> {
    check_path(interp, function, 1, "filename", path)?;
    let Some(mut stream) = open_with_context(interp, function, path, b"rb", include_path, &Value::Null)? else {
        return Ok(None);
    };
    let data = read_all(interp, function, &mut stream, usize::MAX)?;
    close_stream(interp, stream)?;
    Ok(Some(data))
}

fn file_get_contents(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "file_get_contents";
    let path = args.str(0);
    check_path(interp, function, 1, "filename", &path)?;
    let offset = args.int_or(3, 0);
    let length = args.non_null(4).map(|v| blitz_runtime::convert::to_int(&v));
    if length.is_some_and(|l| l < 0) {
        return Err(interp.value_error(format!("{function}(): Argument #5 ($length) must be greater than or equal to 0")));
    }
    let Some(stream) = open_with_context(interp, function, &path, b"rb", args.bool(1), &args.get(2))? else {
        return Ok(Value::Bool(false));
    };
    let limit = length.map_or(usize::MAX, |l| l as usize);
    use_and_close(interp, stream, |stream| {
        // A negative offset counts from the end.
        if offset != 0 && !stream.seek(interp, offset, if offset < 0 { 2 } else { 0 }) {
            interp.warning(format!("{function}(): Failed to seek to position {offset} in the stream"))?;
            return Ok(Value::Bool(false));
        }
        Ok(Value::str(read_all(interp, function, stream, limit)?))
    })
}

/// $data may be a string, an array of pieces or a stream.
fn contents_to_write(interp: &Interp, data: &Value) -> Result<Option<Vec<u8>>> {
    Ok(match data {
        Value::Array(pieces) => {
            let mut out = Vec::new();
            for piece in pieces.values() {
                out.extend_from_slice(&interp.to_string(&piece)?);
            }
            Some(out)
        }
        Value::Resource(r) if !r.data.borrow().as_ref().is_some_and(|d| d.downcast_ref::<Stream>().is_some()) => {
            return Err(interp.type_error("file_put_contents(): supplied resource is not a valid stream resource"));
        }
        // The first piece of a stream; the others are copied after it.
        Value::Resource(r) => read_resource(interp, "file_put_contents", Some(r.clone()), CHUNK)?,
        Value::Object(o) if interp.class_of(o).method(b"__tostring").is_none() => None,
        other => Some(interp.to_string(other)?.to_vec()),
    })
}

fn file_put_contents(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "file_put_contents";
    let path = args.str(0);
    check_path(interp, function, 1, "filename", &path)?;
    let flags = args.int_or(2, 0);
    let locked = flags & LOCK_EX != 0;
    // With a lock the file is emptied only after the lock is there.
    let mode: &[u8] = if flags & APPEND != 0 {
        b"ab"
    } else if locked {
        b"cb"
    } else {
        b"wb"
    };
    super::context::check(interp, function, &args.get(3))?;
    // An object without `__toString` is refused after the file is open.
    let data = contents_to_write(interp, &args.get(1))?;
    let wrapped = path.windows(3).any(|w| w == b"://");
    if mode == b"cb" && wrapped && !path.get(..7).is_some_and(|p| p.eq_ignore_ascii_case(b"file://")) {
        interp.warning(format!("{function}(): Exclusive locks may only be set for regular files"))?;
        return Ok(Value::Bool(false));
    }
    let use_include_path = flags & USE_INCLUDE_PATH != 0;
    let opened = open_with_context(interp, function, &path, mode, use_include_path, &args.get(3))?;
    let Some(mut stream) = opened else {
        return Ok(Value::Bool(false));
    };
    if locked {
        let done = match &stream.backend {
            Backend::User(_) => {
                // The object empties the file once it holds the lock.
                stream.user_lock(interp, 0)
                    && stream.user_lock(interp, LOCK_EX)
                    && (mode == b"ab" || stream.user_truncate(interp, 0) == Some(true))
            }
            Backend::File(file) => {
                super::handle::lock_file(file, LOCK_EX).is_ok() && (mode == b"ab" || file.set_len(0).is_ok())
            }
            // The standard descriptors can be locked, and there is nothing to
            // empty.
            Backend::Stdout | Backend::Stderr => true,
            _ => false,
        };
        super::userstream::raise(interp)?;
        if !done {
            interp.warning(format!("{function}(): Exclusive locks are not supported for this stream"))?;
            return Ok(Value::Bool(false));
        }
    }
    let Some(mut data) = data else {
        return Ok(Value::Bool(false));
    };
    let source = match args.get(1) {
        Value::Resource(resource) => Some(resource),
        _ => None,
    };
    let mut length = 0;
    loop {
        if matches!(stream.backend, Backend::Output) {
            interp.echo(&data)?;
        } else if !data.is_empty() {
            let written = stream.write(interp, &data);
            super::userstream::raise(interp)?;
            match written {
                Ok(count) if count == data.len() => {}
                Ok(count) => {
                    interp.warning(format!(
                        "{function}(): Only {count} of {} bytes written, possibly out of free disk space",
                        data.len()
                    ))?;
                    close_stream(interp, stream)?;
                    return Ok(Value::Bool(false));
                }
                Err(e) => {
                    if !stream.is_user() {
                        interp.notice(format!("{function}(): {}", io_failure("Write", data.len(), &e)))?;
                    }
                    close_stream(interp, stream)?;
                    return Ok(Value::Bool(false));
                }
            }
        }
        length += data.len();
        let Some(source) = source.as_ref().filter(|_| !data.is_empty()) else {
            break;
        };
        data = read_resource(interp, function, Some(source.clone()), CHUNK)?.unwrap_or_default();
    }
    let flushed = close_stream(interp, stream)?;
    Ok(if flushed { Value::Int(length as i64) } else { Value::Bool(false) })
}

fn file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    check_path(interp, "file", 1, "filename", &path)?;
    let flags = args.int_or(1, 0);
    if flags & !(USE_INCLUDE_PATH | IGNORE_NEW_LINES | SKIP_EMPTY_LINES | NO_DEFAULT_CONTEXT) != 0 {
        return Err(interp.value_error("file(): Argument #2 ($flags) must be a valid flag value"));
    }
    let Some(mut stream) = open_with_context(interp, "file", &path, b"rb", flags & USE_INCLUDE_PATH != 0, &args.get(2))? else {
        return Ok(Value::Bool(false));
    };
    let data = read_all(interp, "file", &mut stream, usize::MAX)?;
    close_stream(interp, stream)?;
    let mut lines = Array::new();
    for line in data.split_inclusive(|&b| b == b'\n') {
        let mut line = line;
        if flags & IGNORE_NEW_LINES != 0 {
            if let Some(rest) = line.strip_suffix(b"\n") {
                line = rest.strip_suffix(b"\r").unwrap_or(rest);
            }
            if flags & SKIP_EMPTY_LINES != 0 && line.is_empty() {
                continue;
            }
        }
        lines.push(Value::str(line));
    }
    Ok(Value::array(lines))
}

fn readfile(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    check_path(interp, "readfile", 1, "filename", &path)?;
    let Some(mut stream) = open_with_context(interp, "readfile", &path, b"rb", args.bool(1), &args.get(2))? else {
        return Ok(Value::Bool(false));
    };
    // A wrapper class is asked for more only after what it gave is printed.
    let length = pass_through(interp, || {
        let data = match stream.is_user() {
            true => stream.user_read(interp, CHUNK).unwrap_or_default(),
            false => read_all(interp, "readfile", &mut stream, CHUNK)?,
        };
        super::userstream::raise(interp)?;
        Ok(data)
    })?;
    close_stream(interp, stream)?;
    Ok(Value::Int(length as i64))
}
