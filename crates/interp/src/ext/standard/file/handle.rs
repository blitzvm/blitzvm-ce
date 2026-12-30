//! The functions that work on an open stream: `fopen` to `fclose`.
//!
//! Follows `ext/standard/file.c` and `ext/standard/streamsfuncs.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::open::{check_path, open_with_context};
use super::stream::{self, io_failure, read_resource, read_resource_through, with_stream, write_resource, Backend, Stream, CHUNK};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::strings::sscanf::scan_into;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::io::Write;
use std::time::Duration;

/// The functions that `gzclose` and the rest of zlib's are other names of.
/// Adds each name, described by its own stub, as the stream function `of`.
#[cfg(any(feature = "zlib", feature = "bz2"))]
pub(crate) fn stream_aliases(table: &mut Table, aliases: &[(&str, &str)]) {
    for &(name, of) in aliases {
        let handler: crate::builtin::Handler = match of {
            "fclose" => fclose,
            "feof" => feof,
            "fflush" => fflush,
            "fgetc" => fgetc,
            "fgets" => fgets,
            "fpassthru" => fpassthru,
            "fread" => fread,
            "rewind" => rewind,
            "fseek" => fseek,
            "ftell" => ftell,
            _ => fwrite,
        };
        table.add(name, handler);
    }
}

pub fn register(table: &mut Table) {
    table.add("fopen", fopen);
    table.add("tmpfile", tmpfile);
    table.add("fclose", fclose);
    table.add_helper("__spl_keep_stream", "stream:mixed:", super::stream::keep_open);
    table.add("fread", fread);
    table.add("fwrite", fwrite);
    table.alias("fputs", "fwrite");
    table.add("fgets", fgets);
    table.add("fgetc", fgetc);
    table.add("fscanf", fscanf);
    table.add("fpassthru", fpassthru);
    table.add("fseek", fseek);
    table.add("ftell", ftell);
    table.add("rewind", rewind);
    table.add("feof", feof);
    table.add("fflush", fflush);
    table.add("fsync", fsync);
    table.add("fdatasync", fdatasync);
    table.add("ftruncate", ftruncate);
    table.add("flock", flock);
    table.add("stream_supports_lock", stream_supports_lock);
    table.add("stream_set_chunk_size", stream_set_chunk_size);
    table.add("stream_set_read_buffer", stream_set_read_buffer);
    table.add("stream_set_write_buffer", stream_set_write_buffer);
    table.alias("set_file_buffer", "stream_set_write_buffer");
    table.add("stream_set_timeout", stream_set_timeout);
    table.add("socket_set_timeout", stream_set_timeout);
    table.add("stream_get_contents", stream_get_contents);
    table.add("stream_get_line", stream_get_line);
    table.add("stream_copy_to_stream", stream_copy_to_stream);
    table.add("stream_get_meta_data", stream_get_meta_data);
    table.alias("socket_get_status", "stream_get_meta_data");
    table.add("stream_isatty", stream_isatty);
}

fn fopen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    check_path(interp, "fopen", 1, "filename", &path)?;
    Ok(match open_with_context(interp, "fopen", &path, &args.str(1), args.bool(2), &args.get(3))? {
        Some(mut stream) => {
            if let Value::Resource(context) = args.get(3) {
                stream.context = Some(context);
            }
            let tracked = stream.is_user();
            let resource = stream::resource(interp, stream);
            if tracked {
                super::userstream::track(interp, &resource);
            }
            resource
        }
        None => Value::Bool(false),
    })
}

/// A file that is gone once closed: created, opened and unlinked at once.
fn tmpfile(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(match super::fs::create_temporary(&super::fs::temporary_directory(), b"php") {
        Ok((file, path)) => {
            let mut opened = Stream::new(Backend::File(file), "r+b", &path);
            opened.temporary = Some(stream::Temporary(super::open::os_path(&path).into()));
            stream::resource(interp, opened)
        }
        Err(_) => Value::Bool(false),
    })
}

pub(crate) fn fclose(interp: &Interp, args: &mut Args) -> Result<Value> {
    let resource = args.resource(0);
    if resource.is_none() {
        let given = args.get(0).type_name();
        let function = &args.function.name;
        return Err(interp.type_error(format!("{function}(): Argument #1 ($stream) must be of type resource, {given} given")));
    }
    if super::stream::refuses_close(interp, &args.function.name, &resource)? {
        return Ok(Value::Bool(false));
    }
    with_stream(interp, &args.function.name, "stream", resource.clone(), |_| ())?;
    if let Some(resource) = resource {
        let old = resource.data.borrow_mut().take();
        if let Some(mut data) = old
            && let Some(stream) = data.downcast_mut::<Stream>()
        {
            let flushed = stream.close(interp);
            super::userstream::raise(interp)?;
            return Ok(Value::Bool(flushed));
        }
    }
    Ok(Value::Bool(true))
}

fn check_length(interp: &Interp, function: &str, length: i64) -> Result<usize> {
    if length <= 0 {
        return Err(interp.value_error(format!("{function}(): Argument #2 ($length) must be greater than 0")));
    }
    Ok(length as usize)
}

fn text_or_false(data: Option<Vec<u8>>) -> Value {
    data.map_or(Value::Bool(false), Value::str)
}

pub(crate) fn fread(interp: &Interp, args: &mut Args) -> Result<Value> {
    let chunk = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| s.chunk_size)?;
    let length = check_length(interp, &args.function.name, args.int(1))?;
    // PHP has the whole length allocated before it reads, and a read buffer
    // of the stream's chunk size (_php_stream_fill_read_buffer).
    interp.check_allocation(length)?;
    interp.check_allocation(usize::try_from(chunk).unwrap_or(0))?;
    Ok(text_or_false(read_resource(interp, &args.function.name, args.resource(0), length)?))
}

pub(crate) fn fwrite(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut data = args.str(1).to_vec();
    if let Some(length) = args.non_null(2) {
        let length = blitz_runtime::convert::to_int(&length);
        data.truncate(usize::try_from(length).unwrap_or(0));
    }
    if data.is_empty() {
        with_stream(interp, &args.function.name, "stream", args.resource(0), |_| ())?;
        return Ok(Value::Int(0));
    }
    let written = write_resource(interp, &args.function.name, args.resource(0), &data)?;
    Ok(written.map_or(Value::Bool(false), |n| Value::Int(n as i64)))
}

fn read_line(interp: &Interp, function: &str, args: &mut Args, limit: usize) -> Result<Value> {
    let line = with_stream(interp, function, "stream", args.resource(0), |s| {
        s.read_line(interp, limit).map_err(|e| io_failure("Read", CHUNK, &e))
    })?;
    Ok(match line {
        Ok(line) => text_or_false(line),
        Err(notice) => {
            interp.notice(format!("{function}(): {notice}"))?;
            Value::Bool(false)
        }
    })
}

pub(crate) fn fgets(interp: &Interp, args: &mut Args) -> Result<Value> {
    let limit = match args.non_null(1) {
        None => usize::MAX,
        // $length includes the room for C's terminating NUL.
        Some(length) => {
            let length = blitz_runtime::convert::to_int(&length);
            check_length(interp, &args.function.name, length)? - 1
        }
    };
    if limit == 0 {
        with_stream(interp, &args.function.name, "stream", args.resource(0), |_| ())?;
        return Ok(Value::Bool(false));
    }
    read_line(interp, &args.function.name.clone(), args, limit)
}

fn fscanf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let format = args.str(1);
    if with_stream(interp, "fscanf", "stream", args.resource(0), |_| ()).is_err() {
        return Err(interp.type_error("fscanf(): supplied resource is not a valid File-Handle resource"));
    }
    let line = read_line(interp, "fscanf", args, usize::MAX)?;
    let Value::String(line) = line else {
        return Ok(Value::Bool(false));
    };
    scan_into(interp, &line, &format, args, 2)
}

pub(crate) fn fgetc(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = read_resource(interp, &args.function.name, args.resource(0), 1)?;
    Ok(text_or_false(data.filter(|d| !d.is_empty())))
}

pub(crate) fn fpassthru(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = super::contents::pass_through(interp, || {
        Ok(read_resource(interp, &args.function.name, args.resource(0), CHUNK)?.unwrap_or_default())
    })?;
    Ok(Value::Int(length as i64))
}

pub(crate) fn fseek(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (offset, whence) = (args.int(1), args.int_or(2, 0));
    let (moved, seekable) = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| {
        let seekable = match &s.backend {
            Backend::Device(device) => device.seekable(),
            // A directory can be wound back.
            Backend::Directory(..) => true,
            _ => matches!(s.backend, Backend::File(_) | Backend::Memory(_) | Backend::Codec(_) | Backend::User(_)),
        };
        (s.seek(interp, offset, whence), seekable)
    })?;
    if whence == 2 && with_stream(interp, &args.function.name, "stream", args.resource(0), |s| matches!(s.backend, Backend::Codec(_)))? {
        interp.warning(format!("{}(): SEEK_END is not supported", args.function.name))?;
    }
    if !seekable {
        interp.warning(format!("{}(): Stream does not support seeking", args.function.name))?;
    }
    Ok(Value::Int(if moved { 0 } else { -1 }))
}

pub(crate) fn ftell(interp: &Interp, args: &mut Args) -> Result<Value> {
    let position = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| {
        (!s.position_lost).then_some(s.position)
    })?;
    Ok(position.map_or(Value::Bool(false), |position| Value::Int(position as i64)))
}

pub(crate) fn rewind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let moved = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| s.seek(interp, 0, 0))?;
    Ok(Value::Bool(moved))
}

pub(crate) fn feof(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.resource(0).is_some_and(|resource| resource.data.try_borrow_mut().is_err())
        && let Some(ended) = super::filter::ended_under_filter(interp)
    {
        return Ok(Value::Bool(ended));
    }
    let eof = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| match &s.backend {
        _ if s.is_user() => s.user_eof(interp),
        // A socket is asked whether the other end has gone.
        Backend::Socket(socket) => {
            if !socket.buffer.is_empty() {
                return false;
            }
            s.eof = s.eof || !socket.alive();
            s.eof
        }
        _ => s.eof,
    })?;
    Ok(Value::Bool(eof))
}

/// Writes are not held back, so only a wrapper class has something to do.
fn fflush(interp: &Interp, args: &mut Args) -> Result<Value> {
    let flushed = with_stream(interp, "fflush", "stream", args.resource(0), |s| {
        if matches!(s.backend, Backend::Stdout) {
            // A failure shows at the next write.
            let _ = std::io::stdout().flush();
        }
        s.flush_filters(interp, false);
        if let Backend::Codec(codec) = &mut s.backend {
            return codec.flush();
        }
        if let Backend::Device(device) = &mut s.backend {
            device.flush(interp);
        }
        !s.is_user() || s.user_flush(interp)
    })?;
    Ok(Value::Bool(flushed))
}

fn sync(interp: &Interp, function: &str, args: &mut Args, data_only: bool) -> Result<Value> {
    let synced = with_stream(interp, function, "stream", args.resource(0), |s| match &s.backend {
        Backend::File(file) => Some(if data_only { file.sync_data() } else { file.sync_all() }.is_ok()),
        // A terminal or a pipe has nothing to sync.
        Backend::Stdin | Backend::Stdout | Backend::Stderr => Some(false),
        _ => None,
    })?;
    match synced {
        Some(ok) => Ok(Value::Bool(ok)),
        None => {
            interp.warning(format!("{function}(): Can't fsync this stream!"))?;
            Ok(Value::Bool(false))
        }
    }
}

fn fsync(interp: &Interp, args: &mut Args) -> Result<Value> {
    sync(interp, "fsync", args, false)
}

fn fdatasync(interp: &Interp, args: &mut Args) -> Result<Value> {
    sync(interp, "fdatasync", args, true)
}

fn ftruncate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let size = args.int(1);
    with_stream(interp, "ftruncate", "stream", args.resource(0), |_| ())?;
    if size < 0 {
        return Err(interp.value_error("ftruncate(): Argument #2 ($size) must be greater than or equal to 0"));
    }
    // A stream in memory holds all of its size.
    if with_stream(interp, "ftruncate", "stream", args.resource(0), |s| matches!(s.backend, Backend::Memory(_)))? {
        interp.check_allocation(size as usize)?;
    }
    let done = with_stream(interp, "ftruncate", "stream", args.resource(0), |s| match &mut s.backend {
        Backend::User(_) => s.user_truncate(interp, size),
        Backend::File(file) => Some(s.writable && file.set_len(size as u64).is_ok()),
        Backend::Memory(data) => {
            if s.writable {
                data.resize(size as usize, 0);
                // The position does not stay past the end of memory.
                s.position = s.position.min(size as u64);
            }
            Some(s.writable)
        }
        _ => None,
    })?;
    match done {
        Some(ok) => Ok(Value::Bool(ok)),
        None => {
            interp.warning("ftruncate(): Can't truncate this stream!")?;
            Ok(Value::Bool(false))
        }
    }
}

/// LOCK_SH 1, LOCK_EX 2, LOCK_UN 3, and LOCK_NB 4 added to them.
pub fn lock_file(file: &std::fs::File, operation: i64) -> std::result::Result<(), bool> {
    let wait = operation & 4 == 0;
    let result = match operation & 3 {
        1 if wait => file.lock_shared(),
        2 if wait => file.lock(),
        1 => file.try_lock_shared().map_err(Into::into),
        2 => file.try_lock().map_err(Into::into),
        _ => file.unlock(),
    };
    result.map_err(|e| e.kind() == std::io::ErrorKind::WouldBlock)
}

fn stream_supports_lock(interp: &Interp, args: &mut Args) -> Result<Value> {
    let lockable = with_stream(interp, "stream_supports_lock", "stream", args.resource(0), |s| match s.backend {
        // An operation of 0 asks whether there is locking.
        Backend::User(_) => s.user_lock(interp, 0),
        _ => matches!(
            s.backend,
            Backend::File(_) | Backend::Codec(_) | Backend::Stdin | Backend::Stdout | Backend::Stderr | Backend::Process(_)
        ),
    })?;
    Ok(Value::Bool(lockable))
}

fn stream_set_chunk_size(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "stream_set_chunk_size";
    let size = args.int(1);
    if size <= 0 {
        return Err(interp.value_error(format!("{function}(): Argument #2 ($size) must be greater than 0")));
    }
    if size > i64::from(i32::MAX) {
        return Err(interp.value_error(format!("{function}(): Argument #2 ($size) is too large")));
    }
    if args.resource(0).is_some_and(|resource| resource.data.try_borrow_mut().is_err())
        && let Some(old) = super::filter::chunk_size_under_filter(interp, size)
    {
        return Ok(Value::Int(old));
    }
    let old = with_stream(interp, function, "stream", args.resource(0), |s| {
        std::mem::replace(&mut s.chunk_size, size)
    })?;
    Ok(Value::Int(old))
}

/// 0 for done and -1 for not, as C's `setvbuf` answers. `option` is the
/// STREAM_OPTION constant a wrapper class is told.
fn set_buffer(interp: &Interp, args: &Args, option: i64) -> Result<Value> {
    let size = args.int(1);
    let done = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| {
        if !s.is_user() {
            if option == 2 && matches!(s.backend, Backend::Socket(_)) {
                s.unbuffered = size == 0;
            }
            // Only the read buffer is the stream's own, so setting it always
            // succeeds; PHP can set the write buffer of `popen` alone.
            return option == 2 || matches!(s.backend, Backend::Process(_));
        }
        // STREAM_BUFFER_NONE and STREAM_BUFFER_FULL
        let mode = if size == 0 { 0 } else { 2 };
        s.user_option(interp, option, mode, Value::Int(size))
    })?;
    Ok(Value::Int(if done { 0 } else { -1 }))
}

fn stream_set_read_buffer(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_buffer(interp, args, 2)
}

fn stream_set_write_buffer(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_buffer(interp, args, 3)
}

fn stream_set_timeout(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (seconds, microseconds) = (args.int(1), args.int_or(2, 0));
    let done = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| {
        if let Backend::Socket(socket) = &mut s.backend {
            // Negative seconds wait without limit.
            let whole = u64::try_from(seconds.saturating_add(microseconds / 1_000_000)).ok();
            let part = Duration::from_micros(u64::try_from(microseconds % 1_000_000).unwrap_or(0));
            socket.timeout = whole.map(|whole| Duration::from_secs(whole) + part);
            socket.timed_out = false;
            return true;
        }
        // STREAM_OPTION_READ_TIMEOUT
        s.user_option(interp, 4, seconds, Value::Int(microseconds))
    })?;
    Ok(Value::Bool(done))
}

fn flock(interp: &Interp, args: &mut Args) -> Result<Value> {
    let operation = args.int(1);
    with_stream(interp, "flock", "stream", args.resource(0), |_| ())?;
    if operation & 3 == 0 {
        return Err(interp.value_error(
            "flock(): Argument #2 ($operation) must be one of LOCK_SH, LOCK_EX, or LOCK_UN",
        ));
    }
    let result = with_stream(interp, "flock", "stream", args.resource(0), |s| match &s.backend {
        Backend::User(_) => s.user_lock(interp, operation).then_some(()).ok_or(false),
        Backend::File(file) => lock_file(file, operation),
        Backend::Codec(codec) => lock_file(codec.file(), operation),
        _ => Err(false),
    })?;
    if args.len() > 2 {
        let old = args.cell(2).replace(Value::Int(i64::from(result == Err(true))));
        drop(old);
    }
    Ok(Value::Bool(result.is_ok()))
}

fn stream_get_contents(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "stream_get_contents";
    let resource = args.resource(0);
    with_stream(interp, function, "stream", resource.clone(), |_| ())?;
    let length = args.non_null(1).map_or(-1, |v| blitz_runtime::convert::to_int(&v));
    if length < -1 {
        return Err(interp.value_error(format!("{function}(): Argument #2 ($length) must be greater than or equal to -1")));
    }
    let offset = args.int_or(2, -1);
    if offset >= 0 {
        let moved = with_stream(interp, function, "stream", resource.clone(), |s| {
            offset as u64 == s.position || s.seek(interp, offset, 0)
        })?;
        if !moved {
            interp.warning(format!("{function}(): Failed to seek to position {offset} in the stream"))?;
            return Ok(Value::Bool(false));
        }
    }
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    let through = with_stream(interp, function, "stream", resource.clone(), |s| {
        s.is_user().then(|| s.user_read_all(interp, length))
    })?;
    let data = match through {
        Some(data) => data,
        None => read_resource_through(interp, function, resource, length)?.unwrap_or_default(),
    };
    Ok(Value::str(data))
}

/// One record: up to $length bytes or to the delimiter, which is left out.
fn stream_get_line(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int(1);
    let delimiter = args.str(2);
    if length < 0 {
        return Err(interp.value_error("stream_get_line(): Argument #2 ($length) must be greater than or equal to 0"));
    }
    let length = if length == 0 { CHUNK } else { length as usize };
    let chunk = with_stream(interp, "stream_get_line", "stream", args.resource(0), |s| s.chunk_size)?;
    interp.check_allocation(usize::try_from(chunk).unwrap_or(0))?;
    let record = with_stream(interp, "stream_get_line", "stream", args.resource(0), |s| {
        if s.is_user() {
            return s.user_record(interp, length, &delimiter);
        }
        if let Backend::Socket(socket) = &mut s.backend
            && s.filters.read.is_empty()
        {
            let record = socket.read_record(length, &delimiter, s.chunk_size as usize, &mut s.eof);
            let taken = record.as_ref().map_or(0, |record| record.len() as u64);
            s.position += taken;
            return record;
        }
        let mut record = Vec::new();
        while record.len() < length {
            match s.read(interp, 1) {
                Ok(byte) if !byte.is_empty() => record.extend(byte),
                _ => break,
            }
            if !delimiter.is_empty() && record.ends_with(&delimiter) {
                record.truncate(record.len() - delimiter.len());
                return Some(record);
            }
        }
        (!record.is_empty() && !s.filters.failed).then_some(record)
    })?;
    Ok(text_or_false(record))
}

fn stream_copy_to_stream(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "stream_copy_to_stream";
    let length = args.non_null(2).map_or(usize::MAX, |v| {
        usize::try_from(blitz_runtime::convert::to_int(&v)).unwrap_or(usize::MAX)
    });
    let offset = args.int_or(3, 0);
    if offset > 0 && !with_stream(interp, function, "from", args.resource(0), |s| s.seek(interp, offset, 0))? {
        interp.warning(format!("{function}(): Failed to seek to position {offset} in the stream"))?;
        return Ok(Value::Bool(false));
    }
    // A piece at a time: the whole may be larger than memory.
    let (mut left, mut copied) = (length, 0);
    loop {
        let Some(data) = read_resource_through(interp, function, args.resource(0), left.min(CHUNK))? else {
            return Ok(Value::Bool(false));
        };
        let Some(count) = write_resource(interp, function, args.resource(1), &data)? else {
            return Ok(Value::Bool(false));
        };
        copied += count;
        left -= data.len().min(left);
        if data.is_empty() || left == 0 || count < data.len() {
            return Ok(Value::Int(copied as i64));
        }
    }
}

fn stream_get_meta_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let meta = with_stream(interp, &args.function.name, "stream", args.resource(0), |s| {
        // `php_stream_eof`: a wrapper class is asked.
        let eof = if s.is_user() { s.user_eof(interp) } else { s.eof };
        let (wrapper, kind) = match &s.backend {
            Backend::File(_) => (Some("plainfile"), "STDIO"),
            Backend::Memory(_) if s.data_url.is_some() => (Some("RFC2397"), "RFC2397"),
            Backend::Memory(_) if s.uri == b"php://memory" => (Some("PHP"), "MEMORY"),
            Backend::Memory(_) => (Some("PHP"), "TEMP"),
            Backend::Directory(..) => (Some("plainfile"), "dir"),
            Backend::Output => (Some("PHP"), "Output"),
            Backend::Process(_) | Backend::PipeIn(_) | Backend::PipeOut(_) => (None, "STDIO"),
            Backend::Device(device) => device.kind(),
            Backend::Codec(codec) => (codec.wrapper(), codec.kind()),
            Backend::Stdin | Backend::Stdout | Backend::Stderr => (Some("PHP"), "STDIO"),
            Backend::User(_) => (Some("user-space"), "user-space"),
            Backend::UserDirectory(_) => (Some("user-space"), "user-space-dir"),
            Backend::Socket(socket) => (None, socket.kind.label()),
        };
        let user = s.user_object();
        // A data: URL lists what it says instead of the state.
        let meta = match &s.data_url {
            Some(said) => said.clone(),
            None => {
                let mut state = Array::new();
                let (mut timed_out, mut blocked) = (false, true);
                if let Backend::Socket(socket) = &s.backend {
                    if let Some(crypto) = socket.crypto_meta_data() {
                        state.set_str("crypto", Value::array(crypto));
                    }
                    (timed_out, blocked) = (socket.timed_out, socket.blocking);
                }
                if let Backend::PipeIn(pipe) = &s.backend {
                    blocked = rustix::fs::fcntl_getfl(pipe).map_or(true, |f| !f.contains(rustix::fs::OFlags::NONBLOCK));
                }
                state.set_str("timed_out", timed_out);
                state.set_str("blocked", blocked);
                state.set_str("eof", eof);
                state
            }
        };
        let mut meta = meta;
        let wrapper = match &s.web {
            Some(web) => {
                meta.set_str("wrapper_data", Value::array(web.headers.clone()));
                Some("http")
            }
            None => wrapper,
        };
        if let Some((object, ..)) = &user {
            meta.set_str("wrapper_data", Value::Object(object.clone()));
        }
        // The object of a directory is kept the same way (user_wrapper_opendir).
        if let Backend::UserDirectory(object) = &s.backend {
            meta.set_str("wrapper_data", Value::Object(object.clone()));
        }
        if let Some(wrapper) = wrapper {
            meta.set_str("wrapper_type", Value::from(wrapper));
        }
        meta.set_str("stream_type", Value::from(kind));
        meta.set_str("mode", Value::from(s.mode.as_str()));
        let unread = match &s.backend {
            Backend::Socket(socket) => socket.buffer.len(),
            Backend::File(_) => s.held_of_file(),
            _ => user.as_ref().map_or(0, |(_, unread, _)| *unread),
        };
        meta.set_str("unread_bytes", unread as i64);
        let seekable = match &s.backend {
            Backend::Device(device) => device.seekable(),
            _ => matches!(
                s.backend,
                Backend::File(_)
                    | Backend::Memory(_)
                    | Backend::Codec(_)
                    | Backend::Directory(..)
                    | Backend::UserDirectory(_)
            ),
        };
        let seekable = seekable || user.is_some_and(|(_, _, seekable)| seekable);
        meta.set_str("seekable", seekable);
        // Pipes and sockets that were not opened by name have none.
        let directory = matches!(s.backend, Backend::Directory(..) | Backend::UserDirectory(_));
        if !directory && !s.uri.is_empty() && !matches!(&s.backend, Backend::Codec(codec) if codec.wrapper().is_none()) {
            meta.set_str("uri", Value::str(s.uri.clone()));
        }
        meta
    })?;
    super::userstream::raise(interp)?;
    Ok(Value::array(meta))
}

fn stream_isatty(interp: &Interp, args: &mut Args) -> Result<Value> {
    use std::io::IsTerminal;
    let terminal = with_stream(interp, "stream_isatty", "stream", args.resource(0), |s| match &s.backend {
        Backend::File(file) => file.is_terminal(),
        Backend::Stdin => std::io::stdin().is_terminal(),
        Backend::Stdout => std::io::stdout().is_terminal(),
        Backend::Stderr => std::io::stderr().is_terminal(),
        _ => false,
    })?;
    Ok(Value::Bool(terminal))
}
