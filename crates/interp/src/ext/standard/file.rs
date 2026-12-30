//! Files, directories, streams and processes.
//!
//! Follows php-src 8.6 ext/standard/file.c, filestat.c and main/streams.

pub(crate) mod basedir;
mod contents;
mod convert;
pub(crate) use contents::read_file;
pub(crate) use process::{environment_value, escaped_command};
mod context;
mod errors;
mod crypto;
mod csv;
mod dir;
mod filter;
mod fs;
mod ftp;
mod glob;
mod handle;
pub(crate) mod http;
mod meta_tags;
mod open;
mod path;
mod proc;
pub(crate) mod realpath_cache;
pub(crate) mod process;
mod select;
mod socket;
mod stat;
pub(crate) mod stream;
pub(crate) mod tls;
pub(crate) mod tls_session;
pub(crate) mod transport;
pub(crate) mod uri_parser;
mod userstream;
mod wrappers;

use crate::builtin::Table;
pub(crate) use fs::temporary_directory;
#[cfg(feature = "zip")]
pub(crate) use fs::make_directories;
#[cfg(feature = "zlib")]
pub(crate) use fs::create_temporary;
pub(crate) use stream::reason;
pub use open::{check_path, open_with_context};
#[cfg(feature = "dba")]
pub(crate) use handle::lock_file;
#[cfg(feature = "dba")]
pub(crate) use open::local;
#[cfg(any(feature = "gd", feature = "ftp"))]
pub(crate) use open::os_path;
#[cfg(any(feature = "zlib", feature = "bz2"))]
pub(crate) use handle::stream_aliases;
pub(crate) use filter::{Seekable, Transform, write_seek_mode};
#[cfg(feature = "soap")]
pub(crate) use transport::client_stream;
pub(crate) use context::option as context_option;
#[cfg(feature = "soap")]
pub(crate) use context::{or_default as context_or_default, set as set_context_option};
#[cfg(feature = "zlib")]
pub(crate) use open::include_path_search;
#[cfg(any(feature = "zlib", feature = "bz2", feature = "zip", feature = "sockets"))]
pub(crate) use stream::resource;
pub use stream::{read_resource, with_stream, write_resource, Backend, Codec, Device, Stream};
pub use userstream::{close_all as close_streams, include, keep as keep_thrown, Included};
pub use wrappers::user_wrapper;
#[cfg(feature = "zip")]
pub use glob::paths as glob_paths;

#[cfg(feature = "sockets")]
pub(crate) use transport::{exported_socket, set_socket_blocking};
#[cfg(feature = "snmp")]
pub(crate) use socket::resolve;

/// Closes the stream of a resource, if it is still open.
#[cfg(any(feature = "sockets", feature = "pdo_pgsql"))]
pub(crate) fn close_resource(interp: &Interp, resource: &blitz_runtime::Resource) -> Result<()> {
    let old = resource.data.borrow_mut().take();
    if let Some(data) = old
        && let Ok(stream) = data.downcast::<Stream>()
    {
        close_stream(interp, *stream)?;
    }
    Ok(())
}

/// A stream over a socket opened elsewhere, for waiting on.
#[cfg(feature = "pgsql")]
pub(crate) fn descriptor_stream(interp: &Interp, descriptor: std::os::fd::OwnedFd) -> blitz_runtime::Value {
    let socket = socket::Socket::new(descriptor, socket::Kind::Generic, blitz_runtime::Value::Null);
    stream::resource(interp, Stream::new(Backend::Socket(Box::new(socket)), "r", b""))
}

/// The descriptor behind a stream, to wait on.
#[cfg(feature = "pgsql")]
pub(crate) fn stream_descriptor(
    interp: &Interp,
    function: &str,
    resource: Option<std::rc::Rc<blitz_runtime::Resource>>,
) -> Result<Option<std::os::fd::OwnedFd>> {
    stream::borrowed(interp, function, "socket", resource, |s| match s.backend {
        Backend::Socket(_) => s.descriptor(),
        _ => None,
    })
}

/// Whether a registered wrapper class has this name.
pub fn has_wrapper(interp: &Interp, path: &[u8]) -> bool {
    wrappers::protocol(path).is_some() && wrappers::user_wrapper(interp, path).is_some()
}

/// Whether the wrapper of `path` says it is there.
pub fn is_wrapped_file(interp: &Interp, path: &[u8]) -> bool {
    let Some((wrapper, name)) = wrappers::user_wrapper(interp, path) else {
        return false;
    };
    let status = userstream::url_stat(interp, &wrapper, &name, 2, &Value::Null);
    status.is_ok_and(|s| s.is_some())
}

/// Whether no wrapper's name is on the front of `path`.
pub(crate) fn is_plain_path(path: &[u8]) -> bool {
    wrappers::protocol(path).is_none()
}

/// Reads a stream opened for one call, which then ends. A class as a filter
/// is shown the stream it is on, so under one it is a resource meanwhile.
pub(crate) fn use_and_close<T>(
    interp: &Interp,
    mut stream: Stream,
    action: impl FnOnce(&mut Stream) -> Result<T>,
) -> Result<T> {
    if !stream.has_class_filter() {
        let done = action(&mut stream)?;
        close_stream(interp, stream)?;
        return Ok(done);
    }
    let Value::Resource(resource) = stream::resource(interp, stream) else { unreachable!("a stream is a resource") };
    let done = stream::borrowed(interp, "fclose", "stream", Some(resource.clone()), action);
    let data = resource.data.borrow_mut().take();
    if let Some(mut data) = data
        && let Some(stream) = data.downcast_mut::<Stream>()
    {
        stream.close(interp);
    }
    userstream::raise(interp)?;
    done?
}

/// What `include` compiles of a `php://` or `data:` URL: `Ok(None)` after the
/// warning that it cannot be opened, `Err(None)` for a path that is no such URL.
pub(crate) fn url_source(interp: &Interp, word: &str, path: &[u8]) -> Result<std::result::Result<Option<Vec<u8>>, ()>> {
    let stream_wrapper = wrappers::protocol(path)
        .is_some_and(|name| name.eq_ignore_ascii_case(b"php") || name.eq_ignore_ascii_case(b"data"));
    if !stream_wrapper || has_wrapper(interp, path) {
        return Ok(Err(()));
    }
    let opened = open::open_for(interp, word, path, b"rb", false, &Value::Null, true)?;
    userstream::raise(interp)?;
    let Some(stream) = opened else {
        return Ok(Ok(None));
    };
    let source = use_and_close(interp, stream, |stream| {
        // What is for writing to has nothing that can be run.
        let written_to = matches!(stream.backend, Backend::Output | Backend::Stdout | Backend::Stderr);
        let source = (!written_to).then(|| stream.read_through(interp, usize::MAX).ok()).flatten();
        userstream::raise(interp)?;
        Ok(source)
    })?;
    Ok(Ok(source))
}

/// All of a stream that was opened for one call, which then ends.
pub fn read_whole(interp: &Interp, mut stream: Stream) -> Result<Vec<u8>> {
    let data = stream.read_through(interp, usize::MAX).unwrap_or_default();
    userstream::raise(interp)?;
    close_stream(interp, stream)?;
    Ok(data)
}

/// All of a stream for `md5_file` and `sha1_file`, which give nothing for one
/// that failed a read or, being a wrapper class, stopped before its end
/// (`PHP_FUNCTION(sha1_file)` in `ext/standard/sha1.c`).
pub fn read_to_end(interp: &Interp, function: &str, mut stream: Stream) -> Result<Option<Vec<u8>>> {
    let mut data = Vec::new();
    let failed = loop {
        let piece = stream.read(interp, 8192);
        userstream::raise(interp)?;
        match piece {
            Ok(piece) if piece.is_empty() => break stream.is_user() && !stream.eof,
            Ok(piece) => data.extend(piece),
            Err(e) => {
                // An error without words has been told already.
                if !e.to_string().is_empty() {
                    interp.notice(format!("{function}(): {}", stream::io_failure("Read", 8192, &e)))?;
                }
                break true;
            }
        }
    };
    close_stream(interp, stream)?;
    Ok((!failed).then_some(data))
}

/// As `read_whole`, piece by piece as a library reads, which asks no stream
/// its size.
pub fn read_in_pieces(interp: &Interp, mut stream: Stream) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let piece = stream.read(interp, 8192).unwrap_or_default();
        userstream::raise(interp)?;
        if piece.is_empty() {
            break;
        }
        data.extend(piece);
    }
    close_stream(interp, stream)?;
    Ok(data)
}

pub fn close_stream(interp: &Interp, mut stream: Stream) -> Result<bool> {
    let flushed = stream.close(interp);
    userstream::raise(interp)?;
    Ok(flushed)
}

use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

/// A read-only `php://temp` stream holding `data`.
pub fn memory_stream(interp: &Interp, data: Vec<u8>) -> Value {
    stream::resource(interp, Stream::new(Backend::Memory(data), "rb", b"php://temp"))
}

/// A stream over what an extension provides.
pub fn device_stream(interp: &Interp, device: Box<dyn Device>, mode: &str) -> Value {
    let mut stream = Stream::new(Backend::Device(device), mode, b"");
    // The device itself refuses writing, with its own words.
    stream.writable = true;
    stream::resource(interp, stream)
}

pub const PRELUDE: &str = include_str!("file/directory.php");
pub const FILTER_PRELUDE: &str = include_str!("file/filter.php");

pub fn register(table: &mut Table) {
    context::register(table);
    errors::register(table);
    wrappers::register(table);
    filter::register(table);
    handle::register(table);
    contents::register(table);
    meta_tags::register(table);
    csv::register(table);
    fs::register(table);
    stat::register(table);
    realpath_cache::register(table);
    path::register(table);
    dir::register(table);
    glob::register(table);
    process::register(table);
    proc::register(table);
    select::register(table);
    transport::register(table);
    http::register(table);
}
