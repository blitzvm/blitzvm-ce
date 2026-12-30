//! Gzip files: `gzopen`, `gzfile`, `readgzfile` and `compress.zlib://`,
//! after php-src ext/zlib/zlib_fopen_wrapper.c. The other `gz` functions on a
//! stream are those of the stream functions under another name.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{
    check_path, close_stream, context_option, create_temporary, open_with_context, resource, stream_aliases,
    temporary_directory, Backend, Codec, Stream,
};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Value};
use blitz_zlib::GzFile;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Seek, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;

struct Gzip {
    gz: GzFile,
    /// What `gz` works on a duplicate of.
    file: File,
    /// Read and not yet asked for.
    ahead: Vec<u8>,
    /// Opened through `compress.zlib://`.
    wrapped: bool,
}

impl Codec for Gzip {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !self.ahead.is_empty() {
            let count = buffer.len().min(self.ahead.len());
            buffer[..count].copy_from_slice(&self.ahead[..count]);
            self.ahead.drain(..count);
            return Ok(count);
        }
        self.gz.read(buffer).ok_or_else(io::Error::last_os_error)
    }

    fn unread(&mut self, data: &[u8]) {
        self.ahead.splice(0..0, data.iter().copied());
    }

    fn at_end(&mut self) -> bool {
        self.ahead.is_empty() && self.gz.eof()
    }

    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self.gz.write(data) {
            0 => match self.gz.error() {
                blitz_zlib::OK => Ok(0),
                blitz_zlib::ERRNO => Err(io::Error::last_os_error()),
                // A failure that is no system error is not told.
                _ => Err(io::Error::other("")),
            },
            count => Ok(count),
        }
    }

    fn seek(&mut self, position: u64) -> Option<u64> {
        self.ahead.clear();
        self.gz.seek(i64::try_from(position).ok()?, 0)
    }

    fn flush(&mut self) -> bool {
        self.gz.flush()
    }

    fn file(&self) -> &File {
        &self.file
    }

    fn kind(&self) -> &'static str {
        "ZLIB"
    }

    fn wrapper(&self) -> Option<&'static str> {
        self.wrapped.then_some("ZLIB")
    }
}

pub fn register(table: &mut Table) {
    table.add("gzopen", gzopen);
    table.add("gzfile", gzfile);
    table.add("readgzfile", readgzfile);
    stream_aliases(
        table,
        &[
            ("gzclose", "fclose"),
            ("gzeof", "feof"),
            ("gzgetc", "fgetc"),
            ("gzgets", "fgets"),
            ("gzpassthru", "fpassthru"),
            ("gzread", "fread"),
            ("gzrewind", "rewind"),
            ("gzseek", "fseek"),
            ("gztell", "ftell"),
            ("gzwrite", "fwrite"),
            ("gzputs", "fwrite"),
        ],
    );
}

/// A gzip file as a stream; `None` after a warning. `path` may begin with
/// `compress.zlib://` or `zlib:`.
pub fn open(interp: &Interp, function: &str, path: &[u8], mode: &[u8], context: &Value) -> Result<Option<Stream>> {
    open_file(interp, function, path, mode, context, true)
}

fn open_file(
    interp: &Interp,
    function: &str,
    path: &[u8],
    mode: &[u8],
    context: &Value,
    wrapped: bool,
) -> Result<Option<Stream>> {
    let mode_text = String::from_utf8_lossy(mode).into_owned();
    if mode.contains(&b'+') {
        interp.warning(format!("{function}(): Cannot open a zlib stream for reading and writing at the same time!"))?;
        return Ok(None);
    }
    let mut name = path;
    for prefix in [b"compress.zlib://".as_slice(), b"zlib:"] {
        if name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix) {
            name = &name[prefix.len()..];
            break;
        }
    }
    let Some(mut inner) = open_with_context(interp, function, name, mode, false, context)? else {
        return Ok(None);
    };
    // `STREAM_MUST_SEEK`: what comes over a connection is copied into a file.
    if matches!(inner.backend, Backend::Socket(_)) && mode_text.starts_with('r') {
        let Some(copy) = seekable_copy(interp, &mut inner) else {
            interp.warning(format!("{function}(): could not make seekable - {}", String::from_utf8_lossy(name)))?;
            close_stream(interp, inner)?;
            return Ok(None);
        };
        close_stream(interp, std::mem::replace(&mut inner, Stream::new(Backend::File(copy), &mode_text, path)))?;
    }
    let file = match inner.backend {
        Backend::File(file) => file,
        Backend::Output => {
            interp.warning(format!("{function}(): could not make seekable - {}", String::from_utf8_lossy(name)))?;
            return Ok(None);
        }
        _ => {
            interp.warning(format!(
                "{function}(): Cannot represent a stream of type {} as a File Descriptor",
                inner.type_name()
            ))?;
            return Ok(None);
        }
    };
    let Some(mut gz) = file.try_clone().ok().and_then(|copy| GzFile::open(OwnedFd::from(copy), &mode_text)) else {
        interp.warning(format!("{function}(): gzopen failed"))?;
        return Ok(None);
    };
    if let Some(level) = context_option(context, "zlib", "level") {
        let numeric = match &level {
            Value::String(text) => blitz_runtime::numeric::parse(text).is_some(),
            Value::Array(_) | Value::Object(_) => false,
            _ => true,
        };
        if !numeric {
            interp.warning(format!(
                "{function}(): zlib \"level\" context option must be of type int, {} given",
                level.type_name()
            ))?;
        } else if !gz.set_level(convert::to_int(&level) as i32) {
            interp.warning(format!("{function}(): failed setting compression level"))?;
        }
    }
    let mut stream = Stream::new(Backend::Codec(Box::new(Gzip { gz, file, ahead: Vec::new(), wrapped })), &mode_text, path);
    // zlib itself refuses what the mode does not allow.
    stream.readable = true;
    stream.writable = true;
    Ok(Some(stream))
}

/// Everything left in the stream, in a file that has no name any more.
fn seekable_copy(interp: &Interp, stream: &mut Stream) -> Option<File> {
    let data = stream.read(interp, usize::MAX).ok()?;
    let (mut file, name) = create_temporary(&temporary_directory(), b"php").ok()?;
    let _ = std::fs::remove_file(OsStr::from_bytes(&name));
    file.write_all(&data).ok()?;
    file.rewind().ok()?;
    Some(file)
}

/// The stream of one of the three functions that take a file name.
fn open_named(interp: &Interp, args: &Args, mode: &[u8], use_include_path: bool) -> Result<Option<Stream>> {
    let function = args.function.name.clone();
    let path = args.str(0);
    check_path(interp, &function, 1, "filename", &path)?;
    let path = match use_include_path {
        true => crate::ext::standard::file::include_path_search(interp, &path),
        false => path.to_vec(),
    };
    open_file(interp, &function, &path, mode, &Value::Null, false)
}

fn gzopen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.str(1);
    Ok(match open_named(interp, args, &mode, args.bool(2))? {
        Some(stream) => resource(interp, stream),
        None => Value::Bool(false),
    })
}

fn gzfile(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(mut stream) = open_named(interp, args, b"rb", args.bool(1))? else {
        return Ok(Value::Bool(false));
    };
    let mut lines = Array::new();
    while let Ok(Some(line)) = stream.read_line(interp, 8190) {
        interp.check_allocation(line.len())?;
        lines.push(Value::str(line));
    }
    close_stream(interp, stream)?;
    Ok(Value::array(lines))
}

fn readgzfile(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(mut stream) = open_named(interp, args, b"rb", args.bool(1))? else {
        return Ok(Value::Bool(false));
    };
    let mut length = 0;
    loop {
        let data = stream.read(interp, 8192).unwrap_or_default();
        if data.is_empty() {
            break;
        }
        length += data.len() as i64;
        interp.echo(&data)?;
    }
    close_stream(interp, stream)?;
    Ok(Value::Int(length))
}
