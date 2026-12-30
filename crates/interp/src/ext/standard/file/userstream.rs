//! Streams, directories and file operations carried out by the methods of a
//! registered class. Follows php-src `main/streams/userspace.c` and the
//! buffering of `main/streams/streams.c` (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).
//!
//! A method may throw while a stream is in the middle of an operation: the
//! exception is kept here until the operation is over (`raise`).

use super::errors;
use super::stream::{Backend, Stream, CHUNK};
use super::wrappers::{locate, user_wrapper, Located, UserWrapper};
use crate::call::{Passed, PassedValue};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Resource, Str, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SEEK_SET: i64 = 0;
const SEEK_CUR: i64 = 1;

/// What the wrapper layer keeps between calls.
#[derive(Default)]
struct State {
    /// An exception thrown by a method, to be passed on.
    thrown: RefCell<Option<Unwind>>,
    /// The paths being opened, against endless recursion.
    opening: RefCell<Vec<Vec<u8>>>,
    /// The streams to close when the script ends.
    open: RefCell<Vec<Rc<Resource>>>,
    /// The last answer of `url_stat`, for files and then for links: the path
    /// and the fields.
    last_stat: RefCell<[Option<(Vec<u8>, [i64; 13])>; 2]>,
    /// Set while a local wrapper opens a file for `include`, when URLs that
    /// may not be included stay shut.
    in_include: Cell<bool>,
    /// The `include` word while it reads, which warnings then name.
    including: RefCell<Option<String>>,
}

pub fn in_include(interp: &Interp) -> bool {
    interp.state::<State>().in_include.get()
}

/// An object of a wrapper class that stands for an open file.
pub struct UserStream {
    object: Object,
    class: Str,
    /// Read from the object and not yet by the script.
    buffer: Vec<u8>,
    no_seek: bool,
    /// Every read goes to the object, as `include` reads.
    unbuffered: bool,
    /// Something was written, so closing flushes first.
    written: bool,
}

/// How a method call ended.
pub(super) enum Called {
    Missing,
    Threw,
    Returned(Value),
}

pub fn keep(interp: &Interp, unwind: Unwind) {
    interp.state::<State>().thrown.borrow_mut().get_or_insert(unwind);
}

pub(super) fn has_thrown(interp: &Interp) -> bool {
    interp.state::<State>().thrown.borrow().is_some()
}

/// Passes on what a wrapper method threw during the last operation.
pub fn raise(interp: &Interp) -> Result<()> {
    let thrown = interp.state::<State>().thrown.borrow_mut().take();
    thrown.map_or(Ok(()), Err)
}

/// The function at work, which warnings name.
fn operation(interp: &Interp) -> String {
    if let Some(word) = interp.state::<State>().including.borrow().clone() {
        return word;
    }
    let stack = interp.stack.borrow();
    let entry = stack.iter().rev().find(|entry| entry.internal);
    entry.map_or_else(|| "include".to_string(), |entry| String::from_utf8_lossy(&entry.function).into_owned())
}

pub(super) fn warn(interp: &Interp, message: String) {
    report(interp, "UserspaceInvalidReturn", message, false);
}

/// Adds to the errors of the stream operation at work.
fn report(interp: &Interp, code: &'static str, message: String, terminating: bool) {
    let function = operation(interp);
    let reported = errors::report(interp, &Value::Null, code, "user-space", &function, message, terminating);
    if let Err(unwind) = reported {
        keep(interp, unwind);
    }
}

pub(super) fn call_passed(interp: &Interp, object: &Object, method: &str, args: Vec<Passed>) -> Called {
    let callable = Value::array(Array::from_values([Value::Object(object.clone()), Value::from(method)]));
    let called = errors::outside(interp, || {
        interp.resolve_callable(&callable).and_then(|resolved| match resolved {
            Ok(target) => interp.call_with_values(&target, args).map(Some),
            Err(_) => Ok(None),
        })
    });
    match called {
        Ok(Some(value)) => Called::Returned(value),
        Ok(None) => Called::Missing,
        Err(unwind) => {
            keep(interp, unwind);
            Called::Threw
        }
    }
}

fn call<const N: usize>(interp: &Interp, object: &Object, method: &str, args: [Value; N]) -> Called {
    call_passed(interp, object, method, args.into_iter().map(Passed::value).collect())
}

fn truth(value: &Value) -> bool {
    blitz_runtime::convert::to_bool(value)
}

/// A new object of the wrapper's class with its `context` set and its
/// constructor run.
fn create(interp: &Interp, wrapper: &UserWrapper, context: &Value) -> Result<Object> {
    let object = interp.instantiate(&wrapper.class)?;
    interp.write_property(&object, &Rc::new(b"context".to_vec()), context.clone())?;
    if let Some(method) = wrapper.class.method(b"__construct").cloned() {
        interp.call_method(&method, Some(object.clone()), wrapper.class.id, Vec::new())?;
    }
    Ok(object)
}

fn class_name(wrapper: &UserWrapper) -> String {
    String::from_utf8_lossy(&wrapper.class.name).into_owned()
}

/// Runs `open` unless the same path is already being opened.
fn guarded<T>(interp: &Interp, path: &[u8], open: impl FnOnce() -> Result<T>) -> Result<std::result::Result<T, String>> {
    let state = interp.state::<State>();
    if state.opening.borrow().iter().any(|p| p == path) {
        return Ok(Err("infinite recursion prevented".to_string()));
    }
    state.opening.borrow_mut().push(path.to_vec());
    let result = open();
    state.opening.borrow_mut().pop();
    result.map(Ok)
}

/// `stream_open`: the stream, or why there is none. `options` is what the
/// method is told.
pub fn open(
    interp: &Interp,
    wrapper: &UserWrapper,
    path: &[u8],
    mode: &str,
    options: i64,
    context: &Value,
) -> Result<std::result::Result<(Stream, Option<Vec<u8>>), String>> {
    let opened = guarded(interp, path, || {
        let object = create(interp, wrapper, context)?;
        let opened_path = Value::Null.cell();
        let mut args: Vec<Passed> =
            [Value::str(path), Value::from(mode), Value::Int(options)].into_iter().map(Passed::value).collect();
        args.push(Passed { name: None, value: PassedValue::Ref(opened_path.clone()) });
        let called = call_passed(interp, &object, "stream_open", args);
        raise(interp)?;
        let class = class_name(wrapper);
        Ok(match called {
            Called::Returned(value) if truth(&value) => {
                let opened = match &*opened_path.borrow() {
                    Value::String(path) => Some(path.to_vec()),
                    _ => None,
                };
                Ok((object, opened))
            }
            Called::Missing => Err(format!("\"{class}::stream_open\" is not implemented")),
            _ => Err(format!("\"{class}::stream_open\" call failed")),
        })
    })?;
    let (object, opened_path) = match opened.and_then(|result| result) {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    let user = UserStream {
        object,
        class: wrapper.class.name.clone(),
        buffer: Vec::new(),
        no_seek: false,
        unbuffered: false,
        written: false,
    };
    let mut stream = Stream::new(Backend::User(Box::new(user)), mode, path);
    if let Value::Resource(context) = context {
        stream.context = Some(context.clone());
    }
    stream.readable = true;
    stream.writable = true;
    // Appending starts where the object says the end is.
    if mode.contains('a') {
        stream.tell_position(interp);
        raise(interp)?;
    }
    Ok(Ok((stream, opened_path)))
}

/// Remembers an open stream, which the end of the script closes.
pub fn track(interp: &Interp, resource: &Value) {
    if let Value::Resource(resource) = resource {
        let state = interp.state::<State>();
        let mut open = state.open.borrow_mut();
        open.retain(|r| r.data.try_borrow().map_or(true, |data| data.is_some()));
        open.push(resource.clone());
    }
}

/// Closes what the script left open.
pub fn close_all(interp: &Interp) -> Result<()> {
    let open = std::mem::take(&mut *interp.state::<State>().open.borrow_mut());
    super::filter::shutting_down(interp);
    // A fatal error in closing one does not keep the others open.
    let mut failed = Ok(());
    for resource in open {
        let data = resource.data.borrow_mut().take();
        if let Some(mut data) = data
            && let Some(stream) = data.downcast_mut::<Stream>()
        {
            stream.leave_filters_unattached();
            stream.close(interp);
            let raised = raise(interp);
            match raised {
                Err(Unwind::Exit) => failed = Err(Unwind::Exit),
                other => other?,
            }
        }
    }
    failed
}

impl UserStream {
    fn name(&self) -> String {
        String::from_utf8_lossy(&self.class).into_owned()
    }

    fn unimplemented(&self, interp: &Interp, method: &str) {
        report(interp, "NotImplemented", format!("{}::{method} is not implemented!", self.name()), true);
    }

    /// One `stream_read` of at most `length` bytes, then `stream_eof`: the
    /// data and whether the end was reached; `None` on failure.
    fn fetch(&mut self, interp: &Interp, length: usize) -> (Option<Vec<u8>>, bool) {
        let mut data = match call(interp, &self.object, "stream_read", [Value::Int(length as i64)]) {
            // PHP says nothing when `stream_read` is missing.
            Called::Missing | Called::Threw | Called::Returned(Value::Bool(false)) => return (None, false),
            Called::Returned(value) => match interp.to_string(&value) {
                Ok(data) => data.to_vec(),
                Err(unwind) => {
                    keep(interp, unwind);
                    return (None, false);
                }
            },
        };
        if data.len() > length {
            warn(
                interp,
                format!(
                    "{}::stream_read - read {} bytes more data than requested ({} read, {length} max) - excess data \
                     will be lost",
                    self.name(),
                    data.len() - length,
                    data.len()
                ),
            );
            data.truncate(length);
        }
        match call(interp, &self.object, "stream_eof", []) {
            Called::Missing => {
                warn(interp, format!("{}::stream_eof is not implemented! Assuming EOF", self.name()));
                (None, true)
            }
            Called::Threw => (None, true),
            Called::Returned(value) => (Some(data), truth(&value)),
        }
    }

    fn set_option(&self, interp: &Interp, option: i64, value: i64, more: Value) -> bool {
        let args = [Value::Int(option), Value::Int(value), more];
        match call(interp, &self.object, "stream_set_option", args) {
            Called::Missing => {
                self.unimplemented(interp, "stream_set_option");
                false
            }
            Called::Threw => false,
            Called::Returned(value) => truth(&value),
        }
    }
}

/// The thirteen fields of `stat` out of the array a method returned.
fn status_of(values: &Array) -> [i64; 13] {
    super::stat::FIELDS.map(|name| values.get(&Key::from(name)).map_or(0, |v| blitz_runtime::convert::to_int(&v)))
}

impl Stream {
    fn user(&mut self) -> Option<&mut UserStream> {
        match &mut self.backend {
            Backend::User(user) => Some(user),
            _ => None,
        }
    }

    /// Fills the empty buffer with one read; `false` on failure.
    fn fill(&mut self, interp: &Interp) -> bool {
        let chunk = self.chunk_size as usize;
        let Some(user) = self.user() else { return false };
        let (data, ended) = user.fetch(interp, chunk);
        self.eof |= ended;
        match data {
            Some(data) => {
                if let Some(user) = self.user() {
                    user.buffer.extend(data);
                }
                true
            }
            None => false,
        }
    }

    fn buffered(&mut self) -> usize {
        self.user().map_or(0, |user| user.buffer.len())
    }

    fn take(&mut self, length: usize, out: &mut Vec<u8>) {
        if let Some(user) = self.user() {
            let length = length.min(user.buffer.len());
            out.extend(user.buffer.drain(..length));
        }
    }

    /// `php_stream_read` on a user stream: what is buffered, then at most one
    /// read of the object. `None` when that failed and nothing was there.
    pub fn user_read(&mut self, interp: &Interp, length: usize) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        self.take(length, &mut out);
        let wanted = length - out.len();
        if wanted > 0 {
            // A chunk size of 1 also goes past the buffer.
            let direct = self.chunk_size == 1 || self.user().is_some_and(|user| user.unbuffered);
            let failed = if direct {
                let (data, ended) = self.user()?.fetch(interp, wanted);
                self.eof |= ended;
                data.is_none_or(|data| {
                    out.extend(data);
                    false
                })
            } else {
                let failed = !self.fill(interp);
                self.take(wanted, &mut out);
                failed
            };
            if failed && out.is_empty() {
                return None;
            }
        }
        self.position += out.len() as u64;
        Some(out)
    }

    /// Reads until a read gives nothing, at most `length` bytes.
    pub fn user_read_through(&mut self, interp: &Interp, length: usize) -> Vec<u8> {
        let mut out = Vec::new();
        while out.len() < length {
            match self.user_read(interp, (length - out.len()).min(CHUNK)) {
                Some(data) if !data.is_empty() => out.extend(data),
                _ => break,
            }
        }
        out
    }

    /// As `php_stream_copy_to_mem`, which first asks for the size.
    pub fn user_read_all(&mut self, interp: &Interp, length: usize) -> Vec<u8> {
        if length >= 4 * CHUNK {
            self.user_status(interp);
        }
        self.user_read_through(interp, length)
    }

    pub fn user_read_line(&mut self, interp: &Interp, limit: usize) -> Option<Vec<u8>> {
        let mut line = Vec::new();
        loop {
            if self.buffered() > 0 {
                let user = self.user()?;
                let end = user.buffer.iter().position(|&b| b == b'\n');
                let length = end.map_or(user.buffer.len(), |at| at + 1);
                let room = limit - line.len();
                self.take(length.min(room), &mut line);
                if end.is_some() && length <= room || line.len() >= limit {
                    break;
                }
            } else if self.eof || !self.fill(interp) || self.buffered() == 0 {
                break;
            }
        }
        self.position += line.len() as u64;
        (!line.is_empty()).then_some(line)
    }

    /// `stream_get_line`: up to `length` bytes or to the delimiter.
    pub fn user_record(&mut self, interp: &Interp, length: usize, delimiter: &[u8]) -> Option<Vec<u8>> {
        let end = loop {
            let user = self.user()?;
            let within = &user.buffer[..user.buffer.len().min(length)];
            let found = (!delimiter.is_empty())
                .then(|| within.windows(delimiter.len()).position(|w| w == delimiter))
                .flatten();
            if found.is_some() {
                break found;
            }
            let before = user.buffer.len();
            if before >= length || !self.fill(interp) || self.buffered() == before {
                break None;
            }
        };
        let buffered = self.buffered();
        let size = match end {
            Some(at) => at,
            None if delimiter.is_empty() && buffered >= length => length,
            None if buffered < length && !self.eof => return None,
            None if buffered == 0 => return None,
            None => buffered.min(length),
        };
        let mut record = Vec::new();
        self.take(size, &mut record);
        self.position += record.len() as u64;
        if end.is_some() {
            let mut skipped = Vec::new();
            self.take(delimiter.len(), &mut skipped);
            self.position += skipped.len() as u64;
        }
        Some(record)
    }

    /// `feof`: not while data is buffered, else the object is asked.
    pub fn user_eof(&mut self, interp: &Interp) -> bool {
        if self.buffered() > 0 {
            return false;
        }
        if !self.eof {
            let Some(user) = self.user() else { return true };
            let ended = match call(interp, &user.object, "stream_eof", []) {
                Called::Missing => {
                    warn(interp, format!("{}::stream_eof is not implemented! Assuming EOF", user.name()));
                    true
                }
                Called::Threw => true,
                Called::Returned(Value::Bool(ended)) => ended,
                Called::Returned(other) => {
                    warn(
                        interp,
                        format!("{}::stream_eof value must be of type bool, {} given", user.name(), other.type_name()),
                    );
                    true
                }
            };
            self.eof = ended;
        }
        self.eof
    }

    /// Asks the object where it is.
    fn tell_position(&mut self, interp: &Interp) {
        let position = self.position as i64;
        if let Some(found) = self.seek_object(interp, 0, SEEK_CUR)
            && found
        {
            return;
        }
        self.position = position as u64;
    }

    /// `stream_seek` and `stream_tell`; `None` when seeking is not there.
    fn seek_object(&mut self, interp: &Interp, offset: i64, whence: i64) -> Option<bool> {
        let user = self.user()?;
        let moved = match call(interp, &user.object, "stream_seek", [Value::Int(offset), Value::Int(whence)]) {
            Called::Missing => {
                user.no_seek = true;
                return None;
            }
            Called::Threw => false,
            Called::Returned(value) => truth(&value),
        };
        if !moved {
            return Some(false);
        }
        match call(interp, &user.object, "stream_tell", []) {
            Called::Returned(Value::Int(position)) => {
                self.position = position as u64;
                Some(true)
            }
            Called::Missing => {
                user.unimplemented(interp, "stream_tell");
                Some(false)
            }
            _ => Some(false),
        }
    }

    pub fn user_seek(&mut self, interp: &Interp, mut offset: i64, mut whence: i64) -> bool {
        let position = self.position as i64;
        let buffered = self.buffered() as i64;
        // Forwards within what is buffered.
        let skip = match whence {
            SEEK_CUR => Some(offset),
            SEEK_SET => Some(offset - position),
            _ => None,
        };
        if let Some(skip) = skip.filter(|&n| n > 0 && n <= buffered) {
            self.take(skip as usize, &mut Vec::new());
            self.position += skip as u64;
            self.eof = false;
            return true;
        }
        if self.user().is_some_and(|user| !user.no_seek) {
            if whence == SEEK_CUR {
                offset = position.saturating_add(offset);
                whence = SEEK_SET;
            } else if whence == SEEK_SET && offset < 0 {
                return false;
            }
            if let Some(moved) = self.seek_object(interp, offset, whence) {
                if moved {
                    self.eof = false;
                }
                if let Some(user) = self.user() {
                    user.buffer.clear();
                }
                return moved;
            }
        }
        if whence == SEEK_CUR && offset >= 0 {
            while offset > 0 {
                match self.user_read(interp, offset.min(1024) as usize) {
                    Some(data) if !data.is_empty() => offset -= data.len() as i64,
                    _ => return false,
                }
            }
            self.eof = false;
            return true;
        }
        warn(interp, "Stream does not support seeking".to_string());
        false
    }

    /// Writes in pieces of the chunk size; `None` when the first failed.
    pub fn user_write(&mut self, interp: &Interp, mut data: &[u8]) -> Option<usize> {
        let chunk = self.chunk_size as usize;
        // What was read ahead is given up, and the object set back.
        if self.buffered() > 0 && self.user().is_some_and(|user| !user.no_seek) {
            let position = self.position as i64;
            if let Some(user) = self.user() {
                user.buffer.clear();
            }
            self.seek_object(interp, position, SEEK_SET);
        }
        let mut written = 0;
        while !data.is_empty() {
            let user = self.user()?;
            let piece = &data[..data.len().min(chunk)];
            let count = match call(interp, &user.object, "stream_write", [Value::str(piece)]) {
                Called::Missing => {
                    user.unimplemented(interp, "stream_write");
                    -1
                }
                Called::Threw | Called::Returned(Value::Bool(false)) => -1,
                Called::Returned(value) => blitz_runtime::convert::to_int(&value),
            };
            if count > piece.len() as i64 {
                let more = count - piece.len() as i64;
                let message = format!(
                    "{}::stream_write wrote {more} bytes more data than requested ({count} written, {} max)",
                    user.name(),
                    piece.len()
                );
                warn(interp, message);
            }
            let count = count.min(piece.len() as i64);
            if count != 0 {
                user.written = true;
            }
            if count <= 0 {
                return (written > 0 || count == 0).then_some(written);
            }
            data = &data[count as usize..];
            written += count as usize;
            self.position += count as u64;
        }
        Some(written)
    }

    pub fn user_flush(&mut self, interp: &Interp) -> bool {
        let Some(user) = self.user() else { return false };
        user.written = false;
        matches!(call(interp, &user.object, "stream_flush", []), Called::Returned(value) if truth(&value))
    }

    /// The end of a stream: `stream_close`, after a flush if it was written.
    /// `false` when that flush failed.
    pub fn close(&mut self, interp: &Interp) -> bool {
        self.retire_watchers();
        self.close_filters(interp);
        let flushed = !self.user().is_some_and(|user| user.written) || self.user_flush(interp);
        match &self.backend {
            Backend::User(user) => {
                call(interp, &user.object, "stream_close", []);
            }
            Backend::UserDirectory(object) => {
                call(interp, object, "dir_closedir", []);
            }
            _ => {}
        }
        let mut saved = flushed;
        if let Backend::Device(device) = &mut self.backend {
            saved &= device.close(interp);
        }
        match self.ftp.take() {
            Some(control) => super::ftp::finish(interp, self, *control) && saved,
            None => saved,
        }
    }

    /// `stream_cast` for `stream_select`: the resource to wait on instead.
    pub fn user_cast(&mut self, interp: &Interp) -> Option<Value> {
        let user = self.user()?;
        // STREAM_CAST_FOR_SELECT
        match call(interp, &user.object, "stream_cast", [Value::Int(3)]) {
            Called::Missing => {
                user.unimplemented(interp, "stream_cast");
                None
            }
            Called::Returned(value @ Value::Resource(_)) => Some(value),
            Called::Returned(Value::Bool(false)) | Called::Threw => None,
            Called::Returned(_) => {
                warn(interp, format!("{}::stream_cast must return a stream resource", user.name()));
                None
            }
        }
    }

    /// The class of a user stream, for a warning about what it returned.
    pub fn user_class(&mut self) -> Option<String> {
        self.user().map(|user| user.name())
    }

    pub fn user_status(&mut self, interp: &Interp) -> Option<[i64; 13]> {
        let user = self.user()?;
        match call(interp, &user.object, "stream_stat", []) {
            Called::Missing => {
                user.unimplemented(interp, "stream_stat");
                None
            }
            Called::Returned(Value::Array(values)) => Some(status_of(&values)),
            _ => None,
        }
    }

    pub fn user_truncate(&mut self, interp: &Interp, size: i64) -> Option<bool> {
        let user = self.user()?;
        Some(match call(interp, &user.object, "stream_truncate", [Value::Int(size)]) {
            Called::Missing => return None,
            Called::Threw => false,
            Called::Returned(Value::Bool(done)) => done,
            Called::Returned(other) => {
                warn(
                    interp,
                    format!("{}::stream_truncate value must be of type bool, {} given", user.name(), other.type_name()),
                );
                false
            }
        })
    }

    /// `stream_lock`; an operation of 0 only asks whether there is locking.
    pub fn user_lock(&mut self, interp: &Interp, operation: i64) -> bool {
        let Some(user) = self.user() else { return false };
        match call(interp, &user.object, "stream_lock", [Value::Int(operation)]) {
            Called::Missing if operation == 0 => true,
            Called::Missing => {
                user.unimplemented(interp, "stream_lock");
                false
            }
            Called::Threw => false,
            Called::Returned(value) => !matches!(value, Value::Bool(false)),
        }
    }

    pub fn user_option(&mut self, interp: &Interp, option: i64, value: i64, more: Value) -> bool {
        self.user().is_some_and(|user| user.set_option(interp, option, value, more))
    }

    /// `include` reads without a buffer.
    pub fn user_unbuffered(&mut self, interp: &Interp) {
        self.user_option(interp, 2, 0, Value::Int(CHUNK as i64));
        if let Some(user) = self.user() {
            user.unbuffered = true;
        }
    }

    pub fn user_object(&mut self) -> Option<(Object, usize, bool)> {
        self.user().map(|user| (user.object.clone(), user.buffer.len(), !user.no_seek))
    }
}

/// `url_stat`. The flags are STREAM_URL_STAT_LINK to ask about a link itself
/// and STREAM_URL_STAT_QUIET to ask only whether something is there.
pub fn url_stat(
    interp: &Interp,
    wrapper: &UserWrapper,
    path: &[u8],
    flags: i64,
    context: &Value,
) -> Result<Option<[i64; 13]>> {
    let object = create(interp, wrapper, context)?;
    let called = call(interp, &object, "url_stat", [Value::str(path), Value::Int(flags)]);
    let status = match called {
        Called::Missing => {
            warn(interp, format!("{}::url_stat is not implemented!", class_name(wrapper)));
            None
        }
        Called::Returned(Value::Array(values)) => Some(status_of(&values)),
        _ => None,
    };
    drop(object);
    raise(interp)?;
    Ok(status)
}

/// As `url_stat`, remembering the last answer until the file system is
/// changed, as PHP's stat functions do.
pub fn cached_stat(
    interp: &Interp,
    wrapper: &UserWrapper,
    path: &[u8],
    link: bool,
    quiet: bool,
) -> Result<Option<[i64; 13]>> {
    let state = interp.state::<State>();
    let slot = usize::from(link);
    if let Some((of, status)) = &state.last_stat.borrow()[slot]
        && of == path
    {
        return Ok(Some(*status));
    }
    // PHP_STREAM_URL_STAT_NOCACHE goes with the stat functions.
    let flags = 4 | i64::from(link) | i64::from(quiet) << 1;
    let status = url_stat(interp, wrapper, path, flags, &Value::Null)?;
    if let Some(status) = status {
        state.last_stat.borrow_mut()[slot] = Some((path.to_vec(), status));
    }
    Ok(status)
}

pub fn forget_stat(interp: &Interp) {
    interp.state::<State>().last_stat.replace(Default::default());
}

/// One of the methods that work on a path and answer with a bool: `unlink`,
/// `rename`, `mkdir`, `rmdir` and `stream_metadata`.
pub fn operate<const N: usize>(
    interp: &Interp,
    wrapper: &UserWrapper,
    method: &str,
    args: [Value; N],
    context: &Value,
) -> Result<bool> {
    forget_stat(interp);
    let object = create(interp, wrapper, context)?;
    let done = match call(interp, &object, method, args) {
        Called::Missing => {
            warn(interp, format!("{}::{method} is not implemented!", class_name(wrapper)));
            false
        }
        Called::Returned(Value::Bool(done)) => done,
        _ => false,
    };
    drop(object);
    raise(interp)?;
    Ok(done)
}

/// `dir_opendir`: the object, or why there is none.
pub fn open_directory(
    interp: &Interp,
    wrapper: &UserWrapper,
    path: &[u8],
    context: &Value,
) -> Result<std::result::Result<Object, String>> {
    let opened = guarded(interp, path, || {
        let object = create(interp, wrapper, context)?;
        let called = call(interp, &object, "dir_opendir", [Value::str(path), Value::Int(0)]);
        raise(interp)?;
        let class = class_name(wrapper);
        Ok(match called {
            Called::Returned(value) if truth(&value) => Ok(object),
            Called::Missing => Err(format!("\"{class}::dir_opendir\" is not implemented")),
            _ => Err(format!("\"{class}::dir_opendir\" call failed")),
        })
    })?;
    Ok(opened.and_then(|result| result))
}

/// `dir_readdir`: the next name, or none left.
pub fn read_directory(interp: &Interp, object: &Object) -> Result<Option<Vec<u8>>> {
    let name = match call(interp, object, "dir_readdir", []) {
        Called::Missing => {
            let class = interp.class_of(object).name.clone();
            warn(interp, format!("{}::dir_readdir is not implemented!", String::from_utf8_lossy(&class)));
            None
        }
        Called::Returned(Value::Bool(_)) | Called::Threw => None,
        Called::Returned(value) => Some(interp.to_string(&value)?.to_vec()),
    };
    raise(interp)?;
    Ok(name)
}

pub fn rewind_directory(interp: &Interp, object: &Object) -> Result<()> {
    call(interp, object, "dir_rewinddir", []);
    raise(interp)
}

/// What `include` got from a registered wrapper.
pub enum Included {
    /// The file was included before.
    Already,
    /// The name it goes by, and the code.
    Source(Vec<u8>, Vec<u8>),
    /// Why it could not be opened.
    Failed(String),
}

/// Reads the file an `include` names when a registered wrapper has it;
/// `None` when none has.
pub fn include(interp: &Interp, word: &str, path: &[u8], along: bool, once: bool) -> Result<Option<Included>> {
    if user_wrapper(interp, path).is_none() {
        return Ok(None);
    }
    let (wrapper, name) = match locate(interp, word, path, true)? {
        Located::User(wrapper, name) => (wrapper, name),
        _ => return Ok(Some(Included::Failed("no suitable wrapper could be found".to_string()))),
    };
    // STREAM_OPEN_FOR_INCLUDE, with USE_PATH or what says the include path has
    // been searched.
    let options = if along { 0x14080 } else { 0x10081 };
    let state = interp.state::<State>();
    let was_in_include = state.in_include.get();
    state.in_include.set(was_in_include || !wrapper.is_url && !interp.ini.get_bool("allow_url_include"));
    let opened = open(interp, &wrapper, &name, "rb", options, &Value::Null);
    state.in_include.set(was_in_include);
    let (mut stream, opened_path) = match opened? {
        Ok(opened) => opened,
        Err(why) => return Ok(Some(Included::Failed(why))),
    };
    let name = opened_path.unwrap_or_else(|| path.to_vec());
    state.including.replace(Some(word.to_string()));
    stream.user_unbuffered(interp);
    state.including.replace(None);
    raise(interp)?;
    let found = if once && interp.included.borrow().contains(&name) {
        Included::Already
    } else {
        // With a size from `stream_stat`, reading stops there.
        let size = stream.user_status(interp).map_or(0, |status| status[7].max(0) as usize);
        raise(interp)?;
        let mut source = Vec::new();
        while size == 0 || source.len() < size {
            let data = stream.user_read(interp, CHUNK);
            raise(interp)?;
            match data {
                Some(data) if !data.is_empty() => source.extend(data),
                _ => break,
            }
        }
        Included::Source(name, source)
    };
    stream.close(interp);
    raise(interp)?;
    Ok(Some(found))
}
