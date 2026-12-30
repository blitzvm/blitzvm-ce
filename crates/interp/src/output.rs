//! What a script prints, through the stack of `ob_start()` buffers.

use std::os::unix::ffi::OsStrExt;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Str, Value};
use std::cell::{Cell as Flag, RefCell};
use std::io::Write;
use std::rc::Rc;

/// A flush because the buffer reached its chunk size.
pub const HANDLER_WRITE: i64 = 0;
pub const HANDLER_START: i64 = 1;
pub const HANDLER_CLEAN: i64 = 2;
pub const HANDLER_FLUSH: i64 = 4;
pub const HANDLER_FINAL: i64 = 8;
pub const HANDLER_CLEANABLE: i64 = 16;
pub const HANDLER_FLUSHABLE: i64 = 32;
pub const HANDLER_REMOVABLE: i64 = 64;
pub const HANDLER_STDFLAGS: i64 = HANDLER_CLEANABLE | HANDLER_FLUSHABLE | HANDLER_REMOVABLE;
pub const HANDLER_STARTED: i64 = 0x1000;
pub const HANDLER_DISABLED: i64 = 0x2000;
pub const HANDLER_PROCESSED: i64 = 0x4000;

pub struct Buffer {
    pub data: Vec<u8>,
    /// The callable given to `ob_start`, if any.
    pub handler: Option<Value>,
    /// Set for the "URL-Rewriter" handler; true for the one of sessions.
    pub rewriter: Option<bool>,
    /// A handler an extension provides.
    pub native: Option<Rc<RefCell<dyn Handler>>>,
    pub name: Vec<u8>,
    pub chunk_size: usize,
    pub flags: i64,
}

/// An output handler of an extension.
pub trait Handler {
    /// What to pass on for `data`, or `None` if the handler gives up: the
    /// data then passes as it is, from now on.
    fn handle(&mut self, interp: &Interp, data: &[u8], mode: i64) -> Result<Option<Handled>>;
}

pub struct Handled {
    pub out: Vec<u8>,
    /// From now on the buffer cannot be cleaned or removed.
    pub immutable: bool,
}

/// The program `cli.pager` names, started by the first output it gets.
pub struct Pager {
    pub command: Vec<u8>,
    pub child: Option<std::process::Child>,
}

impl Pager {
    /// Hands the bytes to the program; `false` when it cannot be started.
    fn write(&mut self, bytes: &[u8]) -> bool {
        if self.child.is_none() {
            let command = std::ffi::OsStr::from_bytes(&self.command);
            let spawned = std::process::Command::new("sh").arg("-c").arg(command).stdin(std::process::Stdio::piped()).spawn();
            self.child = spawned.ok();
        }
        let Some(pipe) = self.child.as_mut().and_then(|child| child.stdin.as_mut()) else {
            return false;
        };
        // A pager that was quit takes no more.
        let _ = pipe.write_all(bytes);
        true
    }

    /// Closes the program's input and waits for it, as `pclose` does.
    pub fn close(self) {
        if let Some(mut child) = self.child {
            drop(child.stdin.take());
            let _ = child.wait();
        }
    }
}

#[derive(Default)]
pub struct Output {
    pub buffers: RefCell<Vec<Buffer>>,
    /// The last byte written to standard output, for the interactive shell.
    pub last_byte: Flag<Option<u8>>,
    /// While the interactive shell runs code with `cli.pager` set, standard
    /// output goes there.
    pub pager: RefCell<Option<Pager>>,
    /// Set while a handler runs: it may not print or touch the buffers.
    pub in_handler: Flag<bool>,
    /// The handler printed, which is dropped and deprecated.
    handler_printed: Flag<bool>,
    /// A handler worked on the buffers: no more can be opened.
    pub deactivated: Flag<bool>,
    /// The `ob_` function at work, for what is said about its handler.
    pub function: Flag<&'static str>,
    /// What the handler threw, thrown on once its buffer's data has moved on.
    thrown: RefCell<Option<Unwind>>,
    /// Where output first went out: from then on headers count as sent.
    pub started: RefCell<Option<(Str, u32)>>,
    /// What `header_register_callback` was given, until it has been called.
    pub header_callback: RefCell<Option<Value>>,
    /// The response's header lines.
    pub headers: RefCell<Vec<Vec<u8>>>,
    /// The response code, 0 while none is set.
    pub response_code: Flag<i64>,
    /// The status line `header` was given, if any.
    pub status_line: RefCell<Option<Vec<u8>>>,
    /// No `Content-Type` has been given: the default one is added.
    pub default_type: Flag<bool>,
    /// The headers have gone out.
    pub sent: Flag<bool>,
}

impl Interp {
    /// Prints bytes: into the innermost buffer, or to standard output.
    pub fn echo(&self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.output.in_handler.get() {
            self.output.handler_printed.set(true);
            return Ok(());
        }
        let mut grown = None;
        let full = {
            let mut buffers = self.output.buffers.borrow_mut();
            match buffers.last_mut() {
                Some(buffer) => {
                    let held = buffer.data.len();
                    buffer.data.extend_from_slice(bytes);
                    // Looked at each time the buffer passes another MB.
                    grown = (held >> 20 != buffer.data.len() >> 20).then_some(buffer.data.len());
                    buffer.chunk_size > 0 && buffer.data.len() >= buffer.chunk_size
                }
                None => {
                    drop(buffers);
                    self.emit(bytes)?;
                    false
                }
            }
        };
        // Only a buffer that is itself large against `memory_limit` counts, our
        // values being larger than PHP's.
        if let Some(size) = grown
            && usize::try_from(self.ini.get_int("memory_limit")).is_ok_and(|limit| size > limit / 2)
        {
            self.check_buffered_output(size)?;
        }
        if full {
            self.ob_flush(HANDLER_WRITE)?;
        }
        Ok(())
    }

    /// Where the first output went out, for messages about headers.
    fn mark_started(&self) {
        if self.output.started.borrow().is_none() {
            let at = (self.file.borrow().clone(), self.line.get());
            *self.output.started.borrow_mut() = Some(at);
        }
    }

    /// Output that leaves the last buffer: the headers go first.
    fn emit(&self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.mark_started();
        let called = self.send_headers();
        self.send_body(bytes)?;
        called
    }

    /// The process's standard output, past every buffer.
    pub fn write_stdout(&self, bytes: &[u8]) {
        if let Some(&last) = bytes.last() {
            self.output.last_byte.set(Some(last));
        }
        if self.output.pager.borrow_mut().as_mut().is_some_and(|pager| pager.write(bytes)) {
            return;
        }
        let stdout = std::io::stdout();
        let mut handle = stdout.lock();
        // A closed pipe ends the script quietly, as in PHP.
        if handle.write_all(bytes).and_then(|()| handle.flush()).is_err() {
            self.aborted.set(true);
        }
    }

    /// The buffer `output_buffering` asks for at the start of a request.
    pub(crate) fn open_configured_buffer(&self) {
        let size = self.ini.get_int("output_buffering");
        if !self.sapi.is_web() || size == 0 {
            return;
        }
        self.output.buffers.borrow_mut().push(Buffer {
            data: Vec::new(),
            handler: None,
            rewriter: None,
            native: None,
            name: b"default output handler".to_vec(),
            chunk_size: if size > 1 { size as usize } else { 0 },
            flags: HANDLER_STDFLAGS,
        });
    }

    /// Runs the innermost buffer's handler on its contents and empties it.
    /// Returns what should be passed on.
    fn run_handler(&self, mode: i64) -> Result<Vec<u8>> {
        let (data, handler, rewriter, native, first, disabled) = {
            let mut buffers = self.output.buffers.borrow_mut();
            let Some(buffer) = buffers.last_mut() else {
                return Ok(Vec::new());
            };
            let first = buffer.flags & HANDLER_STARTED == 0;
            buffer.flags |= HANDLER_STARTED;
            let disabled = buffer.flags & HANDLER_DISABLED != 0;
            (std::mem::take(&mut buffer.data), buffer.handler.clone(), buffer.rewriter, buffer.native.clone(), first, disabled)
        };
        if let Some(session) = rewriter {
            let mode = mode | if first { HANDLER_START } else { 0 };
            return Ok(crate::ext::standard::url_rewriter::rewrite(self, session, &data, mode));
        }
        if let Some(native) = native.filter(|_| !disabled) {
            let mode = mode | if first { HANDLER_START } else { 0 };
            let handled = native.borrow_mut().handle(self, &data, mode)?;
            if let Some(buffer) = self.output.buffers.borrow_mut().last_mut() {
                match &handled {
                    None => buffer.flags |= HANDLER_DISABLED,
                    Some(handled) if handled.immutable => buffer.flags &= !(HANDLER_CLEANABLE | HANDLER_REMOVABLE),
                    Some(_) => {}
                }
            }
            return Ok(handled.map_or(data, |handled| handled.out));
        }
        let Some(handler) = handler.filter(|_| !disabled) else {
            return Ok(data);
        };
        let mode = mode | if first { HANDLER_START } else { 0 };
        self.output.in_handler.set(true);
        self.output.handler_printed.set(false);
        let result = self.call_value(&handler, vec![Value::str(data.clone()), Value::Int(mode)]);
        self.output.in_handler.set(false);
        // A handler that threw is done with, and its data passes as it is.
        let result = match result {
            Ok(result) => result,
            Err(thrown @ Unwind::Throw(_)) => {
                self.output.thrown.replace(Some(thrown));
                Value::Bool(false)
            }
            Err(ended) => return Err(ended),
        };
        if self.output.handler_printed.replace(false)
            && let Err(thrown) = self.deprecate_printing()
        {
            self.output.thrown.borrow_mut().get_or_insert(thrown);
        }
        if !matches!(result, Value::Bool(false))
            && let Some(buffer) = self.output.buffers.borrow_mut().last_mut()
        {
            buffer.flags |= HANDLER_PROCESSED;
        }
        match result {
            Value::Bool(false) => {
                if let Some(buffer) = self.output.buffers.borrow_mut().last_mut() {
                    buffer.flags |= HANDLER_DISABLED;
                }
                Ok(data)
            }
            Value::Bool(true) => Ok(data),
            value => Ok(self.to_string(&value)?.to_vec()),
        }
    }

    /// The message goes past the handler's own buffer, to the level below.
    fn deprecate_printing(&self) -> Result<()> {
        let Some(buffer) = self.output.buffers.borrow_mut().pop() else {
            return Ok(());
        };
        let name = String::from_utf8_lossy(&buffer.name).into_owned();
        let function = self.output.function.get();
        let said = self.deprecated(format!("{function}(): Producing output from user output handler {name} is deprecated"));
        self.output.buffers.borrow_mut().push(buffer);
        said
    }

    /// Passes the innermost buffer's contents to the level below.
    pub fn ob_flush(&self, mode: i64) -> Result<()> {
        self.pass_on(mode)?;
        self.rethrow()
    }

    fn rethrow(&self) -> Result<()> {
        match self.output.thrown.take() {
            Some(thrown) => Err(thrown),
            None => Ok(()),
        }
    }

    fn pass_on(&self, mode: i64) -> Result<()> {
        let out = self.run_handler(mode)?;
        let mut buffers = self.output.buffers.borrow_mut();
        match buffers.len() {
            0 | 1 => {
                drop(buffers);
                self.emit(&out)
            }
            n => {
                buffers[n - 2].data.extend_from_slice(&out);
                Ok(())
            }
        }
    }

    pub fn ob_clean(&self) -> Result<()> {
        self.run_handler(HANDLER_CLEAN)?;
        self.rethrow()
    }

    /// Removes the innermost buffer, printing or dropping its contents.
    pub fn ob_end(&self, flush: bool) -> Result<()> {
        if flush {
            self.pass_on(HANDLER_FINAL)?;
        } else {
            self.run_handler(HANDLER_CLEAN | HANDLER_FINAL)?;
        }
        let buffer = self.output.buffers.borrow_mut().pop();
        drop(buffer);
        self.rethrow()
    }

    /// Drops every buffer and what is in it, as when memory ran out on them.
    pub fn ob_discard_all(&self) {
        let buffers = std::mem::take(&mut *self.output.buffers.borrow_mut());
        drop(buffers);
    }

    /// Flushes every buffer at the end of the script.
    pub fn ob_end_all(&self) -> Result<()> {
        while !self.output.buffers.borrow().is_empty() {
            self.ob_end(true)?;
        }
        Ok(())
    }

    /// One buffer's entry of `ob_get_status()`.
    pub fn ob_status(&self, level: usize) -> Array {
        let buffers = self.output.buffers.borrow();
        let buffer = &buffers[level];
        let mut status = Array::new();
        status.set_str("name", Value::str(buffer.name.clone()));
        status.set_str("type", i64::from(buffer.handler.is_some()));
        // A handler the script gave is of the user kind.
        let kind = i64::from(buffer.handler.is_some());
        status.set_str("flags", buffer.flags | kind);
        status.set_str("level", level as i64);
        status.set_str("chunk_size", buffer.chunk_size as i64);
        let size = match buffer.chunk_size {
            0 => 16384,
            chunk => chunk.div_ceil(4096) * 4096,
        };
        status.set_str("buffer_size", size as i64);
        status.set_str("buffer_used", buffer.data.len() as i64);
        status
    }
}
