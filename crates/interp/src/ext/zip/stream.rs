//! The streams that read an entry: `zip://archive#entry` and
//! `ZipArchive::getStream`. Follows php-src ext/zip/zip_stream.c
//! (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::{self, er, Archive, Contents};
use super::methods::{self, State};
use crate::control::Result;
use crate::ext::standard::file::{basedir, keep_thrown, Device, Stream};
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cell::Cell;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::rc::Rc;

struct EntryStream {
    /// The entry's bytes, or what reading them finds wrong.
    data: Contents,
    /// The object's state, which lasts as long as the stream is open.
    owner: Option<State>,
    /// Set when the archive object the stream was taken from is closed.
    closed: Rc<Cell<bool>>,
    /// Stored as it is, so that any part of it can be read.
    seekable: bool,
    /// The archive and entry of a `zip://` stream, which can be asked about.
    url: Option<Address>,
}

/// What a `zip://` URL names.
pub struct Address {
    /// The archive as the URL has it.
    written: Vec<u8>,
    entry: Vec<u8>,
}

impl Device for EntryStream {
    fn read(&mut self, position: u64, buffer: &mut [u8]) -> std::result::Result<usize, String> {
        let failed = |error: &str| Err(format!("Zip stream error: {error}"));
        if self.closed.get() {
            return failed(archive::message(er::ZIPCLOSED));
        }
        let rest = self.data.data.get(position as usize..).unwrap_or_default();
        if rest.is_empty()
            && let Some(damage) = self.data.damage
        {
            return failed(damage);
        }
        let length = rest.len().min(buffer.len());
        buffer[..length].copy_from_slice(&rest[..length]);
        Ok(length)
    }

    fn warns(&self) -> bool {
        true
    }

    fn close(&mut self, interp: &Interp) -> bool {
        if let Some(state) = self.owner.take()
            && let Err(unwind) = methods::let_go(interp, state)
        {
            keep_thrown(interp, unwind);
        }
        true
    }

    fn write(&mut self, _: u64, data: &[u8]) -> std::result::Result<usize, String> {
        Ok(data.len())
    }

    fn size(&self) -> u64 {
        self.data.data.len() as u64
    }

    fn kind(&self) -> (Option<&'static str>, &'static str) {
        (self.url.is_some().then_some("zip wrapper"), "zip")
    }

    fn seekable(&self) -> bool {
        self.seekable
    }

    fn status(&self, interp: &Interp) -> Result<Option<Option<[i64; 13]>>> {
        let Some(Address { written, entry: name }) = &self.url else {
            return Ok(Some(None));
        };
        // The archive is opened again, under the restriction as it now is
        // (`php_zip_ops_stat`).
        let Some(full) = basedir::checked(interp, "fstat", written)? else {
            return Ok(Some(None));
        };
        let found = || {
            let mut data = Vec::new();
            let mut file = basedir::open(interp, &full, std::fs::OpenOptions::new().read(true), false).ok()?;
            file.read_to_end(&mut data).ok()?;
            let archive = Archive::open(data).ok()?;
            let index = archive.locate(name, archive::FL_NOCASE).ok()?;
            let stat = archive.stat(index as i64, 0).ok()?;
            let (mode, size) = if name.ends_with(b"/") { (0o040_000, 0) } else { (0o100_000, stat.size as i64) };
            let time = stat.mtime;
            Some([0, -1, mode, 1, 0, 0, -1, size, time, time, time, -1, -1])
        };
        Ok(Some(found()))
    }
}

/// A stream over an entry that can be opened. `None` when it cannot.
pub fn entry(
    archive: &Archive,
    index: i64,
    flags: i64,
    closed: Rc<Cell<bool>>,
    owner: Option<State>,
    url: Option<Address>,
    uri: &[u8],
) -> std::result::Result<Stream, i64> {
    let seekable = archive.is_seekable(index, flags)?;
    let data = archive.contents(index, flags, None)?;
    let entry = EntryStream { data, owner, closed, seekable, url };
    let mut stream = Stream::new(crate::ext::standard::file::Backend::Device(Box::new(entry)), "rb", uri);
    stream.writable = false;
    Ok(stream)
}

/// `fopen()` of a `zip://` URL.
pub fn open(interp: &Interp, function: &str, url: &[u8], mode: &[u8], context: &Value) -> Result<Option<Stream>> {
    let failed = || {
        interp.warning(format!("{function}(): Failed to open stream: operation failed"))?;
        Ok(None)
    };
    let rest = &url[b"zip://".len()..];
    let Some(at) = rest.iter().position(|&b| b == b'#') else {
        return failed();
    };
    let (path, name) = (&rest[..at], &rest[at + 1..]);
    let written = path.to_vec();
    if mode.first() != Some(&b'r') || name.is_empty() {
        return failed();
    }
    let Some(full) = basedir::expanded(interp, function, path)? else {
        return failed();
    };
    let path = PathBuf::from(std::ffi::OsString::from_vec(full));
    let Some(mut archive) = std::fs::read(&path).ok().and_then(|data| Archive::open(data).ok()) else {
        return failed();
    };
    if let Some(password) = crate::ext::standard::file::context_option(context, "zip", "password") {
        match password {
            Value::String(password) => archive.password = password.to_vec(),
            _ => interp.warning(format!("{function}(): Can't set zip password"))?,
        }
    }
    let Ok(index) = archive.locate(name, 0) else {
        return failed();
    };
    let source = Some(Address { written, entry: name.to_vec() });
    match entry(&archive, index as i64, 0, Rc::default(), None, source, url) {
        Ok(stream) => Ok(Some(stream)),
        Err(_) => failed(),
    }
}
