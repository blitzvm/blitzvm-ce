//! What a stream resource holds, and reading, writing and seeking on it.

use super::errors;
use super::filter::Filters;
use super::socket::Socket;
use super::tls_session;
use super::userstream::{raise, UserStream};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Resource, Value};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::process::Child;
use std::rc::Rc;

/// How much PHP asks the system for at a time; messages show it.
pub const CHUNK: usize = 8192;

pub enum Backend {
    File(File),
    /// php://memory, php://temp and data: URLs.
    Memory(Vec<u8>),
    Stdin,
    Stdout,
    Stderr,
    /// php://output: what is written goes through the output buffers.
    Output,
    /// An open directory: the names, and which comes next.
    Directory(Vec<Vec<u8>>, usize),
    /// `popen`: the child, whose pipe is read or written.
    Process(Child),
    /// Our ends of the pipes of `proc_open`.
    PipeIn(File),
    PipeOut(std::io::PipeWriter),
    /// A stream an extension provides.
    Device(Box<dyn Device>),
    /// A file whose bytes are changed on the way, as a gzip file's are.
    Codec(Box<dyn Codec>),
    /// An object of a registered wrapper class: a file, or a directory.
    User(Box<UserStream>),
    UserDirectory(Object),
    Socket(Box<Socket>),
}

/// Bytes an extension reads and writes at positions. An error says what to
/// warn about, or is empty.
pub trait Device {
    fn read(&mut self, position: u64, buffer: &mut [u8]) -> std::result::Result<usize, String>;
    fn write(&mut self, position: u64, data: &[u8]) -> std::result::Result<usize, String>;
    fn size(&self) -> u64;

    /// `wrapper_type` and `stream_type` in the stream's meta data.
    fn kind(&self) -> (Option<&'static str>, &'static str) {
        (None, "PDOSQLite")
    }

    fn seekable(&self) -> bool {
        true
    }

    /// Whether a failed read is a warning in the device's own words, which
    /// also ends the stream.
    fn warns(&self) -> bool {
        false
    }

    /// The stream is closed by the script. False when what was written could
    /// not be saved.
    fn close(&mut self, _: &Interp) -> bool {
        true
    }

    /// `fflush`.
    fn flush(&mut self, _: &Interp) {}

    /// What `fstat()` says, if not just the size.
    fn status(&self, _: &Interp) -> Result<Option<Option<[i64; 13]>>> {
        Ok(None)
    }
}

/// Reading and writing in order, with positions counted in the changed bytes.
pub trait Codec {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
    /// Whether the last read came to the end.
    fn at_end(&mut self) -> bool;
    fn write(&mut self, data: &[u8]) -> io::Result<usize>;
    /// Goes to a position from the start; the new one.
    fn seek(&mut self, position: u64) -> Option<u64>;
    fn flush(&mut self) -> bool;
    /// Gives back what was read beyond what was wanted.
    fn unread(&mut self, data: &[u8]);
    /// The file underneath, which is what is locked.
    fn file(&self) -> &File;
    /// `stream_type` in the stream's meta data.
    fn kind(&self) -> &'static str;
    /// `wrapper_type`, for a stream opened by a URL of the wrapper.
    fn wrapper(&self) -> Option<&'static str>;
    /// The last failure of a stream that `bzerrno` can ask.
    fn error_number(&self) -> Option<i32> {
        None
    }
}

/// An answer of the `http` wrapper.
pub struct Web {
    /// The header lines, which are the stream's `wrapper_data`.
    pub headers: Array,
    pub context: Value,
    /// The bytes of the socket that progress has been told of.
    pub received: u64,
    /// Whether the body goes through the dechunk filter.
    pub chunked: bool,
    /// Whether the end has been told of.
    pub completed: bool,
}

pub struct Stream {
    pub backend: Backend,
    pub position: u64,
    /// A seek before the start of a memory stream failed: `ftell` then has
    /// no position to say until a seek succeeds.
    pub position_lost: bool,
    /// Set once a read found nothing more; a seek clears it.
    pub eof: bool,
    pub readable: bool,
    pub writable: bool,
    pub append: bool,
    /// For `stream_get_meta_data`.
    pub mode: String,
    pub uri: Vec<u8>,
    /// What a data: URL says about its content.
    pub data_url: Option<Array>,
    /// What `stream_set_chunk_size` set, which a wrapper class is read and
    /// written by.
    pub chunk_size: i64,
    /// A socket with `PHP_STREAM_FLAG_NO_BUFFER`: one receive takes no more
    /// than was asked for.
    pub unbuffered: bool,
    pub filters: Filters,
    /// PHP would hold more of a file than the script has taken.
    pub read_ahead: bool,
    /// Where the piece PHP holds of a plain file ends.
    ahead_end: u64,
    /// What ends a line, once `auto_detect_line_endings` has seen one.
    eol: Option<u8>,
    /// What the `http` wrapper keeps about the answer a socket carries.
    /// The control connection of an `ftp://` file.
    pub ftp: Option<Box<super::socket::Socket>>,
    pub web: Option<Web>,
    /// The context of a stream that is no socket, once it has one.
    pub context: Option<Rc<Resource>>,
    /// The `Io\Poll` watchers that closing takes out.
    watchers: Vec<std::rc::Weak<crate::ext::standard::poll::Watch>>,
    /// The stream of an object that only its owner may close
    /// (`PHP_STREAM_FLAG_NO_FCLOSE`).
    pub no_fclose: bool,
    /// The file of `tmpfile()`, which goes when the stream does.
    pub temporary: Option<Temporary>,
}

/// A file to remove once nothing holds it (`temp_name` of
/// main/streams/plain_wrapper.c).
pub struct Temporary(pub std::path::PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        // A file the script has already taken away is no failure.
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Stream {
    pub fn new(backend: Backend, mode: &str, uri: &[u8]) -> Stream {
        let update = mode.contains('+');
        Stream {
            backend,
            position: 0,
            position_lost: false,
            eof: false,
            readable: update || mode.starts_with('r'),
            writable: update || !mode.starts_with('r'),
            append: mode.starts_with('a'),
            mode: mode.to_string(),
            uri: uri.to_vec(),
            data_url: None,
            chunk_size: CHUNK as i64,
            unbuffered: false,
            filters: Filters::default(),
            read_ahead: false,
            ahead_end: 0,
            eol: None,
            ftp: None,
            web: None,
            context: None,
            watchers: Vec::new(),
            no_fclose: false,
            temporary: None,
        }
    }

    /// STDIN, STDOUT and STDERR.
    pub fn standard(which: u8) -> Stream {
        match which {
            0 => Stream::new(Backend::Stdin, "r", b"php://stdin"),
            1 => Stream::new(Backend::Stdout, "w", b"php://stdout"),
            _ => Stream::new(Backend::Stderr, "w", b"php://stderr"),
        }
    }

    pub fn is_directory(&self) -> bool {
        matches!(self.backend, Backend::Directory(..) | Backend::UserDirectory(_))
    }

    pub fn is_user(&self) -> bool {
        matches!(self.backend, Backend::User(_))
    }

    /// Tells a context what an `http` stream has received since the last
    /// time.
    fn tell_progress(&mut self, interp: &Interp) {
        let (Some(web), Backend::Socket(socket)) = (&mut self.web, &self.backend) else { return };
        let more = socket.received - web.received;
        // PHP says nothing of the end of a stream it reads through a filter.
        let ended = self.eof && !web.completed && !web.chunked;
        web.received = socket.received;
        web.completed |= self.eof;
        let context = web.context.clone();
        let mut told = Ok(());
        if more > 0 {
            told = super::context::add_progress(interp, &context, more);
        }
        if ended {
            told = told.and_then(|()| super::context::completed(interp, &context));
        }
        if let Err(unwind) = told {
            super::userstream::keep(interp, unwind);
        }
    }

    /// One read from the system: what is there now, at most `buffer`.
    pub fn read_once(&mut self, interp: &Interp, buffer: &mut [u8]) -> io::Result<usize> {
        if self.reads_filtered() {
            self.fill_filtered(interp, buffer.len())?;
            return Ok(self.take_filtered(buffer));
        }
        self.hold_ahead(buffer.len());
        match self.read_system(buffer) {
            Err(e) if matches!(&self.backend, Backend::Device(device) if device.warns()) => {
                self.eof = true;
                super::userstream::warn(interp, e.to_string());
                Err(io::Error::other(""))
            }
            read => {
                self.read_ahead = matches!(self.backend, Backend::File(_) | Backend::Memory(_));
                self.tell_progress(interp);
                read
            }
        }
    }

    /// `_php_stream_fill_read_buffer`: PHP takes a chunk of a plain file when
    /// less than a chunk is asked for and it holds nothing.
    fn hold_ahead(&mut self, wanted: usize) {
        let Backend::File(file) = &self.backend else { return };
        let held = if self.read_ahead { self.ahead_end.saturating_sub(self.position) } else { 0 };
        let Some(rest) = (wanted as u64).checked_sub(held).filter(|&rest| rest > 0) else { return };
        let length = file.metadata().map_or(0, |m| m.len());
        self.ahead_end = match rest < CHUNK as u64 {
            true => length.min(self.position + held + CHUNK as u64),
            false => 0,
        };
    }

    /// The bytes of a plain file that `stream_get_meta_data` calls unread.
    pub fn held_of_file(&self) -> usize {
        let held = self.read_ahead && self.filters.read.is_empty() && matches!(self.backend, Backend::File(_));
        match held {
            true => self.ahead_end.saturating_sub(self.position) as usize,
            false => 0,
        }
    }

    /// What is under the filters, at most `length` bytes of one read.
    pub fn read_unfiltered(&mut self, interp: &Interp, length: usize) -> io::Result<Vec<u8>> {
        // The position counts what the script gets, after filtering.
        let position = self.position;
        self.position = self.filters.under.unwrap_or(position);
        let data = if self.is_user() {
            self.user_read(interp, length).ok_or_else(|| io::Error::other(""))
        } else {
            let mut data = vec![0; length];
            self.read_system(&mut data).map(|count| {
                data.truncate(count);
                data
            })
        };
        self.filters.under = Some(self.position);
        self.position = position;
        self.tell_progress(interp);
        data
    }

    fn read_system(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !self.readable {
            return Err(io::Error::from_raw_os_error(9));
        }
        let count = match &mut self.backend {
            Backend::File(file) => file.read(buffer)?,
            Backend::Memory(data) => {
                let start = data.len().min(self.position as usize);
                let count = buffer.len().min(data.len() - start);
                buffer[..count].copy_from_slice(&data[start..start + count]);
                // php://temp notes the end as soon as it gives less than asked.
                if count < buffer.len() && self.uri.starts_with(b"php://temp") {
                    self.eof = true;
                }
                count
            }
            Backend::Stdin => io::stdin().read(buffer)?,
            Backend::Process(child) => match &mut child.stdout {
                Some(pipe) => pipe.read(buffer)?,
                None => return Err(io::Error::from_raw_os_error(9)),
            },
            // Nothing having arrived yet is not the end.
            Backend::PipeIn(pipe) => match pipe.read(buffer) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(0),
                other => other.unwrap_or(0),
            },
            // A socket says itself when it is at its end.
            Backend::Socket(socket) => {
                let chunk = if self.unbuffered { buffer.len() } else { self.chunk_size as usize };
                let count = socket.read(buffer, chunk, &mut self.eof)?;
                self.position += count as u64;
                return Ok(count);
            }
            Backend::PipeOut(_) | Backend::Directory(..) | Backend::Stdout | Backend::Stderr | Backend::Output => {
                return Err(io::Error::from_raw_os_error(9));
            }
            Backend::User(_) | Backend::UserDirectory(_) => {
                return Err(io::Error::from_raw_os_error(9));
            }
            Backend::Device(device) => device.read(self.position, buffer).map_err(io::Error::other)?,
            Backend::Codec(codec) => {
                let count = codec.read(buffer)?;
                self.eof |= codec.at_end();
                count
            }
        };
        if count == 0 && !buffer.is_empty() {
            self.eof = true;
        }
        self.position += count as u64;
        Ok(count)
    }

    /// Files and memory give all that is asked for; pipes what has arrived.
    fn is_complete_reader(&self) -> bool {
        matches!(self.backend, Backend::File(_) | Backend::Memory(_) | Backend::Device(_) | Backend::Codec(_))
    }

    pub fn watched_by(&mut self, watch: &Rc<crate::ext::standard::poll::Watch>) {
        self.watchers.retain(|watch| watch.strong_count() > 0);
        self.watchers.push(Rc::downgrade(watch));
    }

    /// Before the descriptor is closed.
    pub fn retire_watchers(&mut self) {
        for watch in self.watchers.drain(..).filter_map(|watch| watch.upgrade()) {
            watch.retire();
        }
    }

    /// A descriptor to wait on, for `stream_select`.
    pub fn descriptor(&self) -> Option<OwnedFd> {
        let owned = |fd: std::os::fd::BorrowedFd| fd.try_clone_to_owned().ok();
        match &self.backend {
            Backend::File(file) | Backend::PipeIn(file) => owned(file.as_fd()),
            Backend::PipeOut(pipe) => owned(pipe.as_fd()),
            Backend::Stdin => owned(io::stdin().as_fd()),
            Backend::Stdout => owned(io::stdout().as_fd()),
            Backend::Stderr => owned(io::stderr().as_fd()),
            Backend::Process(child) => match (&child.stdout, &child.stdin) {
                (Some(pipe), _) => owned(pipe.as_fd()),
                (None, Some(pipe)) => owned(pipe.as_fd()),
                _ => None,
            },
            Backend::Socket(socket) => owned(socket.fd.as_fd()),
            // PHP puts php://temp into a file to wait on it, which is always
            // ready.
            Backend::Memory(_) if self.data_url.is_none() && self.uri.starts_with(b"php://temp") => {
                std::fs::File::open("/dev/null").ok().map(OwnedFd::from)
            }
            _ => None,
        }
    }

    /// What a warning calls a stream that cannot be waited on.
    pub fn type_name(&self) -> &'static str {
        match &self.backend {
            Backend::Memory(_) if self.data_url.is_some() => "RFC2397",
            Backend::Memory(_) if self.uri == b"php://memory" => "MEMORY",
            Backend::Memory(_) => "TEMP",
            Backend::Output => "Output",
            _ => "STDIO",
        }
    }

    /// Whether the stream's own buffer, not the TLS library's, has something
    /// to give (`writepos - readpos`).
    pub fn has_unread(&self) -> bool {
        !self.filters.pending.is_empty() || matches!(&self.backend, Backend::Socket(s) if !s.buffer.is_empty())
    }

    /// Whether something can be read without asking the system.
    pub fn has_buffered(&self) -> bool {
        !self.filters.pending.is_empty()
            || matches!(&self.backend, Backend::Socket(s) if !s.buffer.is_empty() || s.pending() > 0)
    }

    /// Up to `length` bytes, as `fread` reads them.
    pub fn read(&mut self, interp: &Interp, length: usize) -> io::Result<Vec<u8>> {
        if self.is_user() && !self.reads_filtered() {
            return match length {
                usize::MAX => Ok(self.user_read_through(interp, length)),
                _ => self.user_read(interp, length).ok_or_else(|| io::Error::other("")),
            };
        }
        let mut out = Vec::new();
        while out.len() < length {
            let start = out.len();
            out.resize(start + CHUNK.min(length - start), 0);
            match self.read_once(interp, &mut out[start..]) {
                Ok(count) => {
                    out.truncate(start + count);
                    // Of a device that warns (a zip entry), `fread` of a chunk
                    // or more takes one chunk, and a short one is the end: it
                    // does not ask past it.
                    let single = length != usize::MAX
                        && length >= CHUNK
                        && matches!(&self.backend, Backend::Device(device) if device.warns());
                    if single {
                        self.eof |= count < CHUNK;
                        break;
                    }
                    // "All there is" goes on to the end of a pipe too.
                    let to_the_end = length == usize::MAX
                        && matches!(self.backend, Backend::PipeIn(_) | Backend::Process(_) | Backend::Socket(_) | Backend::Stdin);
                    if count == 0 || !(self.is_complete_reader() || to_the_end || self.reads_filtered()) {
                        break;
                    }
                }
                Err(e) if start == 0 => return Err(e),
                Err(_) => {
                    out.truncate(start);
                    break;
                }
            }
        }
        Ok(out)
    }

    /// As `read`, but a wrapper class, a socket or a pipe is read until it
    /// gives nothing more.
    pub fn read_through(&mut self, interp: &Interp, length: usize) -> io::Result<Vec<u8>> {
        if self.is_user() && !self.reads_filtered() {
            return Ok(self.user_read_all(interp, length));
        }
        let mut data = self.read(interp, length)?;
        let piped = matches!(self.backend, Backend::Socket(_) | Backend::PipeIn(_) | Backend::Process(_) | Backend::Stdin);
        if piped && length != usize::MAX {
            while !data.is_empty() && data.len() < length {
                match self.read(interp, length - data.len()) {
                    Ok(more) if !more.is_empty() => data.extend(more),
                    _ => break,
                }
            }
        }
        Ok(data)
    }

    /// The next line with its newline, at most `limit` bytes; `None` at the
    /// end.
    pub fn read_line(&mut self, interp: &Interp, limit: usize) -> io::Result<Option<Vec<u8>>> {
        if self.is_user() && !self.reads_filtered() {
            return Ok(self.user_read_line(interp, limit));
        }
        if let Backend::Socket(socket) = &mut self.backend
            && self.filters.read.is_empty()
        {
            let line = socket.read_line(limit, self.chunk_size as usize, &mut self.eof);
            self.position += line.as_ref().map_or(0, |line| line.len() as u64);
            self.tell_progress(interp);
            return Ok(line);
        }
        let mut line = Vec::new();
        // A file is read in pieces and set back behind the newline; a pipe
        // cannot go back, so it is read byte by byte.
        let filtered = self.reads_filtered();
        let piece = match &mut self.backend {
            _ if filtered => self.chunk_size as usize,
            Backend::File(file) => {
                if file.stream_position().is_ok() { 512 } else { 1 }
            }
            Backend::Memory(_) => 512,
            Backend::Codec(_) => CHUNK,
            _ => 1,
        };
        let detect = self.eol.is_none() && interp.ini.get_bool("auto_detect_line_endings");
        while line.len() < limit {
            let mut buffer = vec![0; piece.min(limit - line.len())];
            let count = match self.read_once(interp, &mut buffer) {
                Ok(count) => count,
                // Of a failed filter's line nothing is given, not even what
                // had come already.
                Err(_) if self.filters.failed => return Ok(None),
                Err(e) if line.is_empty() => return Err(e),
                Err(_) => break,
            };
            if count == 0 {
                break;
            }
            buffer.truncate(count);
            if detect && self.eol.is_none() {
                self.detect_eol(interp, &mut buffer);
            }
            let eol = self.eol.unwrap_or(b'\n');
            if let Some(newline) = buffer.iter().position(|&b| b == eol) {
                let extra = buffer.len() - newline - 1;
                line.extend_from_slice(&buffer[..=newline]);
                if extra > 0 {
                    self.position -= extra as u64;
                    self.eof = false;
                    if filtered || !matches!(self.backend, Backend::Codec(_) | Backend::File(_) | Backend::Memory(_)) {
                        let rest = buffer[newline + 1..].to_vec();
                        self.filters.pending.splice(0..0, rest);
                    } else if let Backend::Codec(codec) = &mut self.backend {
                        codec.unread(&buffer[newline + 1..]);
                    } else if let Backend::File(file) = &mut self.backend {
                        file.seek(SeekFrom::Current(-(extra as i64)))?;
                    }
                }
                break;
            }
            line.extend_from_slice(&buffer);
        }
        Ok((!line.is_empty()).then_some(line))
    }

    /// `_php_stream_locate_eol` with `PHP_STREAM_FLAG_DETECT_EOL`: a carriage
    /// return that no line feed follows, before any other line feed, makes it
    /// what ends this stream's lines.
    fn detect_eol(&mut self, interp: &Interp, buffer: &mut Vec<u8>) {
        let mut feed = buffer.iter().position(|&b| b == b'\n');
        let cr = buffer.iter().position(|&b| b == b'\r');
        // What follows a carriage return at the end is yet to be read.
        if cr.is_some_and(|cr| cr + 1 == buffer.len()) {
            let mut next = [0];
            if self.read_once(interp, &mut next).is_ok_and(|count| count == 1) {
                feed = (next[0] == b'\n').then_some(buffer.len()).or(feed);
                buffer.push(next[0]);
            }
        }
        self.eol = match (cr, feed) {
            (Some(cr), feed) if feed.is_none_or(|feed| feed > cr + 1) => Some(b'\r'),
            (_, Some(_)) => Some(b'\n'),
            _ => None,
        };
    }

    /// Writes everything. php://output is handled by `write_resource`.
    pub fn write(&mut self, interp: &Interp, data: &[u8]) -> io::Result<usize> {
        // A phar directory refuses without a word.
        if matches!(self.backend, Backend::Directory(..)) && self.uri.starts_with(b"phar://") {
            return Err(io::Error::other(""));
        }
        // A `data:` URL has no way to write at all.
        if self.data_url.is_some() {
            return Err(io::Error::other(NOT_WRITABLE));
        }
        if !self.writable {
            return Err(io::Error::from_raw_os_error(9));
        }
        self.read_ahead = false;
        if !self.filters.write.is_empty() {
            return self.write_filtered(interp, data);
        }
        if self.is_user() {
            return self.user_write(interp, data).ok_or_else(|| io::Error::other(""));
        }
        match &mut self.backend {
            Backend::File(file) => file.write_all(data)?,
            Backend::Memory(memory) => {
                if self.append {
                    self.position = memory.len() as u64;
                }
                let start = self.position as usize;
                if memory.len() < start + data.len() {
                    memory.resize(start + data.len(), 0);
                }
                memory[start..start + data.len()].copy_from_slice(data);
            }
            // Past the output buffers, like the constants in PHP.
            Backend::Stdout => interp.write_stdout(data),
            Backend::Stderr => io::stderr().write_all(data)?,
            Backend::Process(child) => match &mut child.stdin {
                Some(pipe) => pipe.write_all(data)?,
                None => return Err(io::Error::from_raw_os_error(9)),
            },
            Backend::PipeOut(pipe) => pipe.write_all(data)?,
            Backend::Socket(socket) => {
                let sent = socket.write(data)?;
                self.position += sent as u64;
                return Ok(sent);
            }
            // Reached only through write filters.
            Backend::Output => interp.echo(data).map_err(|_| io::Error::other(""))?,
            Backend::Codec(codec) => {
                let count = codec.write(data)?;
                self.position += count as u64;
                return Ok(count);
            }
            Backend::Device(device) => {
                device.write(self.position, data).map_err(io::Error::other)?;
            }
            Backend::PipeIn(_) | Backend::Stdin | Backend::Directory(..) => {
                return Err(io::Error::from_raw_os_error(9));
            }
            Backend::User(_) | Backend::UserDirectory(_) => {
                return Err(io::Error::from_raw_os_error(9));
            }
        }
        self.position += data.len() as u64;
        Ok(data.len())
    }

    /// `fseek`; `false` when the stream cannot go there.
    pub fn seek(&mut self, interp: &Interp, offset: i64, whence: i64) -> bool {
        if !self.seek_filters(interp, offset, whence) {
            return false;
        }
        self.read_ahead = false;
        if self.is_user() {
            return self.user_seek(interp, offset, whence);
        }
        if let Backend::Codec(codec) = &mut self.backend {
            let target = match whence {
                0 => Some(offset),
                1 => (self.position as i64).checked_add(offset),
                _ => None,
            };
            let moved = target.and_then(|t| u64::try_from(t).ok()).and_then(|t| codec.seek(t));
            if let Some(position) = moved {
                self.position = position;
                self.eof = false;
            }
            return moved.is_some();
        }
        // Of a plain directory every seek winds it back.
        if let Backend::Directory(_, next) = &mut self.backend
            && !self.uri.starts_with(b"phar://")
        {
            *next = 0;
            self.position = 0;
            return true;
        }
        // A directory of a phar can be positioned, as phar_dir_seek does.
        if let Backend::Directory(names, next) = &mut self.backend
            && self.uri.starts_with(b"phar://")
        {
            let target = match whence {
                0 => offset,
                1 => (self.position as i64).saturating_add(offset),
                _ => (names.len() as i64).saturating_add(offset),
            };
            if target < 0 {
                return false;
            }
            *next = (target as u64).min(names.len() as u64) as usize;
            self.position = *next as u64;
            return true;
        }
        if matches!(&self.backend, Backend::Device(device) if !device.seekable()) {
            return false;
        }
        let base = match whence {
            0 => 0,
            1 => self.position as i64,
            2 => match &self.backend {
                Backend::File(file) => file.metadata().map_or(0, |m| m.len() as i64),
                Backend::Memory(data) => data.len() as i64,
                Backend::Device(device) => device.size() as i64,
                _ => return false,
            },
            _ => return false,
        };
        let Some(target) = base.checked_add(offset).filter(|t| *t >= 0) else {
            // `php_stream_memory_seek` goes back to the start and gives -1.
            // `_php_stream_seek` refuses a negative SEEK_SET before that, and
            // so does the memory stream inside a temporary or `data:` one.
            let reached = whence == 2 || whence == 1 && self.uri.eq_ignore_ascii_case(b"php://memory");
            if matches!(self.backend, Backend::Memory(_)) && reached {
                self.position = 0;
                self.position_lost = true;
            }
            return false;
        };
        let moved = match &mut self.backend {
            Backend::File(file) => file.seek(SeekFrom::Start(target as u64)).is_ok(),
            Backend::Memory(_) => true,
            // A device cannot be positioned past its end.
            Backend::Device(device) => target as u64 <= device.size(),
            _ => false,
        };
        if moved {
            self.position = target as u64;
            self.position_lost = false;
            self.eof = false;
        }
        moved
    }
}

/// The stream of a resource; a closed one, or another kind of resource, is a
/// TypeError.
pub fn with_stream<T>(
    interp: &Interp,
    function: &str,
    parameter: &str,
    resource: Option<Rc<Resource>>,
    action: impl FnOnce(&mut Stream) -> T,
) -> Result<T> {
    // What the action reports is dealt with when the stream is free again.
    errors::begin(interp)?;
    let used = resource.clone();
    let done = borrowed(interp, function, parameter, resource, |stream| (action(stream), stream.context.clone()));
    let (result, context) = match done {
        Ok(done) => done,
        Err(unwind) => {
            errors::end(interp, &Value::Null)?;
            return Err(unwind);
        }
    };
    errors::end(interp, &context.map_or(Value::Null, Value::Resource))?;
    if let Some(used) = used {
        tls_session::deliver_pending(interp, &used)?;
    }
    Ok(result)
}

/// [`with_stream`] as a part of an operation already at work.
pub fn borrowed<T>(
    interp: &Interp,
    function: &str,
    parameter: &str,
    resource: Option<Rc<Resource>>,
    action: impl FnOnce(&mut Stream) -> T,
) -> Result<T> {
    if let Some(resource) = resource
        && let Ok(mut data) = resource.data.try_borrow_mut()
        && let Some(stream) = data.as_mut().and_then(|d| d.downcast_mut::<Stream>())
    {
        let result = action(stream);
        raise(interp)?;
        return Ok(result);
    }
    Err(interp.type_error(format!("{function}(): Argument #1 (${parameter}) must be an open stream resource")))
}

/// Whether the stream is one the script may not close, or is at work, running
/// a filter or wrapper method that now wants to close it: PHP warns and leaves
/// it open.
pub fn refuses_close(interp: &Interp, function: &str, resource: &Option<Rc<Resource>>) -> Result<bool> {
    let busy = resource.as_ref().is_some_and(|resource| match resource.data.try_borrow_mut() {
        // `()` stands for a stream whose handshake is calling into the script.
        Ok(data) => data.as_ref().is_some_and(|d| d.is::<()>() || d.downcast_ref::<Stream>().is_some_and(|s| s.no_fclose)),
        Err(_) => true,
    });
    if busy {
        interp.warning(format!(
            "{function}(): cannot close the provided stream, as it must not be manually closed"
        ))?;
    }
    Ok(busy)
}

/// `__spl_keep_stream`: `fclose` is refused for the stream of a file object.
pub(super) fn keep_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_stream(interp, "fclose", "stream", args.resource(0), |stream| stream.no_fclose = true)?;
    Ok(Value::Null)
}

/// A new stream resource.
pub fn resource(interp: &Interp, stream: Stream) -> Value {
    // Filters put on while opening learn their stream only now.
    let filters: Vec<_> = stream.filters.read.iter().chain(&stream.filters.write).cloned().collect();
    let resource = interp.new_resource("stream", Box::new(stream));
    for filter in filters {
        filter.set_stream(&resource);
    }
    Value::Resource(resource)
}

const NOT_WRITABLE: &str = "Stream is not writable";

/// "Read of 8192 bytes failed with errno=9 Bad file descriptor"
pub fn io_failure(what: &str, length: usize, error: &io::Error) -> String {
    if reason(error) == NOT_WRITABLE {
        return NOT_WRITABLE.to_string();
    }
    let errno = error.raw_os_error().unwrap_or(0);
    format!("{what} of {length} bytes failed with errno={errno} {}", reason(error))
}

/// The system's words for an error, without Rust's "(os error N)".
pub fn reason(error: &io::Error) -> String {
    let text = error.to_string();
    text.split(" (os error").next().unwrap_or(&text).to_string()
}

/// Writes to a stream as `fwrite` does: `None` after a notice.
pub fn write_resource(
    interp: &Interp,
    function: &str,
    resource: Option<Rc<Resource>>,
    data: &[u8],
) -> Result<Option<usize>> {
    let is_output = with_stream(interp, function, "stream", resource.clone(), |s| {
        let direct = matches!(s.backend, Backend::Output) && s.filters.write.is_empty();
        // `ftell` counts what was written (_php_stream_write_buffer).
        if direct && s.writable {
            s.position += data.len() as u64;
        }
        direct
    })?;
    if is_output {
        // Printed with the stream not borrowed: output handlers run PHP code.
        interp.echo(data)?;
        return Ok(Some(data.len()));
    }
    let written = with_stream(interp, function, "stream", resource, |s| {
        // A wrapper class has said itself what went wrong.
        let silent = matches!(s.backend, Backend::Memory(_) | Backend::User(_));
        let device = matches!(s.backend, Backend::Device(_));
        let socket = matches!(s.backend, Backend::Socket(_));
        s.write(interp, data).map_err(|e| match device {
            true => Some(Refusal::Warning(e.to_string())),
            // "Send of 1 bytes failed", and as a warning.
            false if socket => Some(Refusal::Warning(io_failure("Send", data.len(), &e))),
            // An error without words has been told already.
            false => (!silent && !e.to_string().is_empty()).then(|| Refusal::Notice(io_failure("Write", data.len(), &e))),
        })
    })?;
    match written {
        Ok(count) => Ok(Some(count)),
        Err(refusal) => {
            match refusal {
                Some(Refusal::Notice(notice)) => interp.notice(format!("{function}(): {notice}"))?,
                Some(Refusal::Warning(warning)) if !warning.is_empty() => {
                    interp.warning(format!("{function}(): {warning}"))?
                }
                _ => {}
            }
            Ok(None)
        }
    }
}

/// How a failed write is told.
enum Refusal {
    Notice(String),
    Warning(String),
}

/// Up to `length` bytes of a stream; `None` after a notice.
pub fn read_resource(
    interp: &Interp,
    function: &str,
    resource: Option<Rc<Resource>>,
    length: usize,
) -> Result<Option<Vec<u8>>> {
    read_with(interp, function, resource, |s| s.read(interp, length))
}

/// As `read_resource`, reading a socket until it gives nothing more.
pub fn read_resource_through(
    interp: &Interp,
    function: &str,
    resource: Option<Rc<Resource>>,
    length: usize,
) -> Result<Option<Vec<u8>>> {
    read_with(interp, function, resource, |s| match s.is_user() {
        true => s.read(interp, length),
        false => s.read_through(interp, length),
    })
}

fn read_with(
    interp: &Interp,
    function: &str,
    resource: Option<Rc<Resource>>,
    action: impl FnOnce(&mut Stream) -> io::Result<Vec<u8>>,
) -> Result<Option<Vec<u8>>> {
    let read = with_stream(interp, function, "stream", resource, |s| {
        let silent = s.is_directory() || s.is_user() || matches!(s.backend, Backend::Socket(_) | Backend::Codec(_));
        // An error without words has been told already.
        action(s).map_err(|e| (!silent && !e.to_string().is_empty()).then(|| io_failure("Read", CHUNK, &e)))
    })?;
    match read {
        Ok(data) => Ok(Some(data)),
        Err(notice) => {
            if let Some(notice) = notice {
                interp.notice(format!("{function}(): {notice}"))?;
            }
            Ok(None)
        }
    }
}
