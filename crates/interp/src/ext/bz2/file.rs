//! Bzip2 files as streams: `bzopen`, `compress.bzip2://` and the functions
//! that ask what went wrong, after php-src ext/bz2/bz2.c. A file is read and
//! written as libbzip2's `BZ2_bzread` and `BZ2_bzwrite` do it: one
//! compressed stream, whose end is the end of the file.

use super::codec;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{Backend, Codec, Stream, open_with_context, resource, stream_aliases, with_stream};
use crate::interp::Interp;
use blitz_runtime::{Array, Resource, Value};
use bzip2::{Action, Compress, Compression, Decompress, Status};
use std::fs::File;
use std::io::{self, Read, Write};
use std::rc::Rc;

enum Direction {
    Reading {
        decompress: Box<Decompress>,
        /// Compressed bytes read from the file and not yet used.
        input: Vec<u8>,
    },
    Writing(Box<Compress>),
}

struct Bzip2 {
    direction: Direction,
    file: File,
    /// The number `bzerrno()` gives; 0 while nothing has failed.
    error: i32,
    /// The compressed stream has come to its end.
    done: bool,
    /// Decompressed and given back.
    ahead: Vec<u8>,
    at_end: bool,
    /// Opened through `compress.bzip2://`.
    wrapped: bool,
    /// The stream `bzopen` was given, which closes with this one.
    under: Option<Rc<Resource>>,
}

/// How much is read from the file or written to it at a time.
const CHUNK: usize = 5000;

impl Bzip2 {
    fn new(file: File, writing: bool, wrapped: bool, under: Option<Rc<Resource>>) -> Bzip2 {
        let direction = match writing {
            true => Direction::Writing(Box::new(Compress::new(Compression::best(), 30))),
            false => Direction::Reading { decompress: Box::new(Decompress::new(false)), input: Vec::new() },
        };
        Bzip2 { direction, file, error: 0, done: false, ahead: Vec::new(), at_end: false, wrapped, under }
    }

    /// Some of the decompressed bytes; none at the end.
    fn decompressed(&mut self, buffer: &mut [u8]) -> std::result::Result<usize, i32> {
        let Direction::Reading { decompress, input } = &mut self.direction else {
            return Err(codec::SEQUENCE_ERROR);
        };
        while !self.done && !buffer.is_empty() {
            let mut ended = false;
            if input.is_empty() {
                input.resize(CHUNK, 0);
                let count = self.file.read(input).map_err(|_| codec::IO_ERROR)?;
                input.truncate(count);
                ended = count == 0;
            }
            let (taken, made) = (decompress.total_in(), decompress.total_out());
            let status = decompress.decompress(input, buffer).map_err(codec::number)?;
            input.drain(..(decompress.total_in() - taken) as usize);
            let made = (decompress.total_out() - made) as usize;
            self.done = status == Status::StreamEnd;
            if made > 0 {
                return Ok(made);
            }
            if ended && !self.done {
                return Err(codec::UNEXPECTED_EOF);
            }
        }
        Ok(0)
    }

    /// Compresses the data, or ends the stream, writing what comes out.
    fn compressed(&mut self, data: &[u8], action: Action) -> std::result::Result<(), i32> {
        let Direction::Writing(compress) = &mut self.direction else {
            return Err(codec::SEQUENCE_ERROR);
        };
        let mut used = 0;
        loop {
            let mut out = Vec::with_capacity(CHUNK);
            let before = compress.total_in();
            let status = compress.compress_vec(&data[used..], &mut out, action).map_err(codec::number)?;
            used += (compress.total_in() - before) as usize;
            self.file.write_all(&out).map_err(|_| codec::IO_ERROR)?;
            let finished = match action {
                Action::Finish => status == Status::StreamEnd,
                _ => used == data.len() && out.len() < CHUNK,
            };
            if finished {
                return Ok(());
            }
        }
    }
}

impl Drop for Bzip2 {
    fn drop(&mut self) {
        if matches!(self.direction, Direction::Writing(_)) && self.error == 0 {
            // There is nobody left to tell of a failure.
            let _ = self.compressed(&[], Action::Finish);
        }
        if let Some(under) = self.under.take() {
            let stream = under.data.borrow_mut().take();
            drop(stream);
        }
    }
}

impl Codec for Bzip2 {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !self.ahead.is_empty() {
            let count = buffer.len().min(self.ahead.len());
            buffer[..count].copy_from_slice(&self.ahead[..count]);
            self.ahead.drain(..count);
            return Ok(count);
        }
        match self.decompressed(buffer) {
            Ok(count) => {
                self.at_end = count == 0;
                Ok(count)
            }
            Err(error) => {
                // It is not safe to read on after a failure.
                (self.error, self.at_end) = (error, true);
                Err(io::Error::other(""))
            }
        }
    }

    fn unread(&mut self, data: &[u8]) {
        self.ahead.splice(0..0, data.iter().copied());
    }

    fn at_end(&mut self) -> bool {
        self.ahead.is_empty() && self.at_end
    }

    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self.compressed(data, Action::Run) {
            Ok(()) => Ok(data.len()),
            Err(error) => {
                self.error = error;
                Err(io::Error::other(""))
            }
        }
    }

    fn seek(&mut self, _: u64) -> Option<u64> {
        None
    }

    fn flush(&mut self) -> bool {
        true
    }

    fn file(&self) -> &File {
        &self.file
    }

    fn kind(&self) -> &'static str {
        "BZip2"
    }

    fn wrapper(&self) -> Option<&'static str> {
        self.wrapped.then_some("BZip2")
    }

    fn error_number(&self) -> Option<i32> {
        Some(self.error)
    }
}

fn stream(codec: Bzip2, mode: &str, uri: &[u8]) -> Stream {
    let mut stream = Stream::new(Backend::Codec(Box::new(codec)), mode, uri);
    // libbzip2 itself refuses what the mode does not allow.
    stream.readable = true;
    stream.writable = true;
    stream
}

pub fn register(table: &mut Table) {
    table.add("bzopen", bzopen);
    table.add("bzread", bzread);
    stream_aliases(table, &[("bzwrite", "fwrite"), ("bzflush", "fflush"), ("bzclose", "fclose")]);
    table.add("bzerrno", |i, a| Ok(Value::Int(i64::from(last_error(i, a)?))));
    table.add("bzerrstr", |i, a| Ok(Value::str(codec::name(last_error(i, a)?))));
    table.add("bzerror", bzerror);
}

/// A bzip2 file as a stream; `None` after a warning. `path` may begin with
/// `compress.bzip2://`.
pub fn open(interp: &Interp, function: &str, path: &[u8], mode: &[u8], context: &Value) -> Result<Option<Stream>> {
    let prefix = b"compress.bzip2://";
    let wrapped = path.len() >= prefix.len() && path[..prefix.len()].eq_ignore_ascii_case(prefix);
    open_file(interp, function, path, if wrapped { &path[prefix.len()..] } else { path }, mode, context, wrapped)
}

#[allow(clippy::too_many_arguments)]
fn open_file(
    interp: &Interp,
    function: &str,
    uri: &[u8],
    name: &[u8],
    mode: &[u8],
    context: &Value,
    wrapped: bool,
) -> Result<Option<Stream>> {
    if mode.is_empty() || (mode[0] != b'w' && mode[0] != b'r' && mode.len() > 1) {
        interp.warning(format!("{function}(): Failed to open stream: operation failed"))?;
        return Ok(None);
    }
    // Of a file it cannot open, `_php_stream_bz2open` says only that.
    if wrapped && crate::ext::standard::file::is_plain_path(name) && interp.ini.get("open_basedir").is_none_or(|v| v.is_empty()) {
        let path = crate::include::os_path(name);
        let there = match mode.first() {
            Some(&b'r') => path.exists(),
            _ => path.parent().is_some_and(|parent| parent.as_os_str().is_empty() || parent.is_dir()),
        };
        if !there {
            interp.warning(format!("{function}(): Failed to open stream: operation failed"))?;
            return Ok(None);
        }
    }
    let Some(inner) = open_with_context(interp, function, name, mode, false, context)? else {
        return Ok(None);
    };
    let file = match inner.backend {
        Backend::File(file) => file,
        _ => {
            interp.warning(format!(
                "{function}(): Cannot represent a stream of type {} as a File Descriptor",
                inner.type_name()
            ))?;
            return Ok(None);
        }
    };
    let writing = mode.contains(&b'w');
    let mode = String::from_utf8_lossy(mode).into_owned();
    Ok(Some(stream(Bzip2::new(file, writing, wrapped, None), &mode, uri)))
}

/// Whether a stream opened in `mode` can be read or written through a second
/// one: `None` for a mode that is more than a letter and `b`.
fn primary_mode(mode: &str) -> Option<u8> {
    match *mode.as_bytes() {
        [first] => Some(first),
        [b'b', second] => (second == b'b').then_some(second),
        [first, b'b'] => Some(first),
        _ => None,
    }
}

/// `bzopen` on a stream that is already open.
fn open_over(interp: &Interp, under: Rc<Resource>, writing: bool) -> Result<Value> {
    let (mode, file, kind) = with_stream(interp, "bzopen", "file", Some(under.clone()), |stream| {
        let file = match &stream.backend {
            Backend::File(file) => file.try_clone().ok(),
            _ => None,
        };
        (stream.mode.clone(), file, stream.type_name())
    })?;
    let Some(primary) = primary_mode(&mode) else {
        interp.warning(format!("bzopen(): Cannot use stream opened in mode '{mode}'"))?;
        return Ok(Value::Bool(false));
    };
    if !writing && primary != b'r' {
        interp.warning("bzopen(): Cannot read from a stream opened in write only mode")?;
        return Ok(Value::Bool(false));
    }
    if writing && !b"wax".contains(&primary) {
        interp.warning("bzopen(): cannot write to a stream opened in read only mode")?;
        return Ok(Value::Bool(false));
    }
    let Some(file) = file else {
        interp.warning(format!("bzopen(): Cannot represent a stream of type {kind} as a File Descriptor"))?;
        return Ok(Value::Bool(false));
    };
    let mode = if writing { "w" } else { "r" };
    Ok(resource(interp, stream(Bzip2::new(file, writing, false, Some(under)), mode, b"")))
}

fn bzopen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.str(1);
    if mode.as_slice() != b"r" && mode.as_slice() != b"w" {
        return Err(interp.argument_value_error(args, 1, "must be either \"r\" or \"w\""));
    }
    match args.get(0) {
        Value::String(path) => {
            if path.is_empty() {
                return Err(interp.argument_value_error(args, 0, "must not be empty"));
            }
            if path.contains(&0) {
                return Err(interp.type_error("bzopen(): Argument #1 ($file) must not contain null bytes"));
            }
            Ok(match open_file(interp, "bzopen", &path, &path, &mode, &Value::Null, false)? {
                Some(stream) => resource(interp, stream),
                None => Value::Bool(false),
            })
        }
        Value::Resource(under) => open_over(interp, under, mode.as_slice() == b"w"),
        other => Err(interp.type_error(format!(
            "bzopen(): Argument #1 ($file) must be of type string or file-resource, {} given",
            other.type_name()
        ))),
    }
}

fn bzread(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int_or(1, 1024);
    if length < 0 {
        return Err(interp.argument_value_error(args, 1, "must be greater than or equal to 0"));
    }
    let read = with_stream(interp, "bzread", "bz", args.resource(0), |stream| stream.read(interp, length as usize))?;
    Ok(read.map_or(Value::Bool(false), Value::str))
}

fn last_error(interp: &Interp, args: &mut Args) -> Result<i32> {
    let function = args.function.name.clone();
    let error = with_stream(interp, &function, "bz", args.resource(0), |stream| match &stream.backend {
        Backend::Codec(codec) => codec.error_number(),
        _ => None,
    })?;
    error.ok_or_else(|| interp.type_error(format!("{function}(): Argument #1 ($bz) must be a bz2 stream")))
}

fn bzerror(interp: &Interp, args: &mut Args) -> Result<Value> {
    let error = last_error(interp, args)?;
    let mut out = Array::new();
    out.set_str("errno", Value::Int(i64::from(error)));
    out.set_str("errstr", Value::str(codec::name(error)));
    Ok(Value::array(out))
}
