//! The \`phar://\` stream wrapper.
//! Follows php-src 8.6 ext/phar/stream.c and dirstream.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::entry::{self, Found};
use super::names::{self, is_phar};
use super::registry::{self, flush, phars, readonly, Handle, Outcome};
use crate::control::Result;
use crate::ext::standard::file::{basedir, context_option, keep_thrown, Backend, Device, Stream};
use crate::interp::Interp;
use blitz_runtime::Value;
use indexmap::IndexSet;
use std::cell::RefCell;
use std::rc::Rc;

/// A `phar://` name taken apart: the archive and the name inside it, which
/// has no leading slash.
struct Url {
    host: Vec<u8>,
    path: Vec<u8>,
}

impl Url {
    /// With the archive's own path, as `__FILE__` shows it.
    fn full(fname: &[u8], name: &[u8]) -> Vec<u8> {
        let mut url = [b"phar://".as_slice(), fname].concat();
        if !name.is_empty() {
            url.push(b'/');
            url.extend_from_slice(name);
        }
        url
    }
}

fn split_url(interp: &Interp, url: &[u8], for_create: u8) -> Outcome<Url> {
    match registry::split(&phars(interp), url, 2, for_create) {
        Ok((host, mut path)) => {
            if !path.is_empty() {
                path.remove(0);
            }
            Ok(Url { host, path })
        }
        Err(true) => Err(format!(
            "phar error: no directory in \"{}\", must have at least phar://{}/ for root directory (always use full path to a new phar)",
            show(url),
            show(&url[7.min(url.len())..])
        )),
        Err(false) => Err(format!("phar error: invalid url or non-existent phar \"{}\"", show(url))),
    }
}

/// Takes a name apart and loads the archive, for reading or for writing.
fn parse(interp: &Interp, url: &[u8], mode: &[u8]) -> Result<Outcome<(Url, Handle)>> {
    if mode.first() == Some(&b'a') {
        return Ok(Err("phar error: open mode append not supported".to_string()));
    }
    let writes = mode.first() == Some(&b'w') || mode.starts_with(b"r+");
    let parts = match split_url(interp, url, if mode.first() == Some(&b'w') { 2 } else { 0 }) {
        Ok(parts) => parts,
        Err(e) => return Ok(Err(e)),
    };
    let handle = if writes {
        let is_data = phars(interp).by_path(&parts.host).is_some_and(|a| a.borrow().is_data);
        if readonly(interp) && !is_data {
            return Ok(Err("phar error: write operations disabled by the php.ini setting phar.readonly".to_string()));
        }
        registry::open_or_create(interp, &parts.host, None, false)?
    } else {
        registry::open(interp, &parts.host, None)?
    };
    Ok(handle.map(|handle| (parts, handle)))
}

/// The file a `phar://` name leads to, in an archive that can be read.
fn locate(interp: &Interp, url: &[u8]) -> Result<Outcome<(Vec<u8>, Handle)>> {
    Ok(parse(interp, url, b"rb")?.map(|(parts, handle)| (parts.path, handle)))
}

/// The thirteen fields of `stat` for an entry, or for a directory that only
/// the names of files imply.
pub fn entry_status(archive: &Archive, name: Option<&[u8]>) -> [i64; 13] {
    let entry = name.and_then(|n| Some((n, archive.manifest.get(n)?)));
    let (mut mode, size, time) = match entry {
        Some((_, e)) if !e.is_dir => (0o100_000 | (e.flags & PERMISSIONS), e.size, e.timestamp),
        Some((_, e)) => (0o040_000 | (e.flags & PERMISSIONS), 0, e.timestamp),
        None => (0o040_000 | 0o777, 0, archive.max_timestamp),
    };
    if !archive.is_writeable {
        mode &= !0o222;
    }
    let inode = entry.map_or(0, |(name, _)| {
        let hash = [&archive.fname[..], name]
            .concat()
            .iter()
            .fold(5381u64, |h, &b| h.wrapping_mul(33).wrapping_add(u64::from(b)));
        i64::from(hash as u16)
    });
    let time = i64::from(time);
    [0xc, inode, i64::from(mode), 1, 0, 0, -1, i64::from(size), time, time, time, -1, -1]
}

/// What `stat` says of a name; nothing is said about what is wrong.
pub fn status(interp: &Interp, url: &[u8]) -> Result<Option<[i64; 13]>> {
    let Ok((path, handle)) = locate(interp, url)? else { return Ok(None) };
    if path.is_empty() {
        return Ok(Some(entry_status(&handle.borrow(), None)));
    }
    for mounted in [false, true] {
        if mounted && !entry::mount_below(interp, &handle, &path)? {
            break;
        }
        let archive = handle.borrow();
        if archive.manifest.contains_key(&path) {
            return Ok(Some(entry_status(&archive, Some(&path))));
        }
        if archive.virtual_dirs.contains(&path) {
            return Ok(Some(entry_status(&archive, None)));
        }
    }
    Ok(None)
}

/// Whether the name is a link entry of its archive.
pub fn is_link(interp: &Interp, url: &[u8]) -> Result<bool> {
    let Ok((path, handle)) = locate(interp, url)? else { return Ok(false) };
    let archive = handle.borrow();
    Ok(archive.manifest.get(&path).is_some_and(|entry| entry.link.is_some()))
}

/// An open file of an archive.
struct PharStream {
    handle: Handle,
    /// The name of the entry, or none for the stub of a phar.
    name: Option<Vec<u8>>,
    data: Rc<RefCell<Vec<u8>>>,
    handles: Option<Rc<Handles>>,
    writes: bool,
}

impl PharStream {
    fn new(handle: Handle, name: Option<Vec<u8>>, data: Rc<RefCell<Vec<u8>>>, writes: bool) -> PharStream {
        let handles = name.as_deref().and_then(|n| Some(handle.borrow().manifest.get(n)?.handles.clone()));
        let stream = PharStream { handle, name, data, handles, writes };
        if let Some(count) = stream.count() {
            count.set(count.get() + 1);
        }
        stream
    }

    fn count(&self) -> Option<&std::cell::Cell<u32>> {
        let handles = self.handles.as_ref()?;
        Some(if self.writes { &handles.writers } else { &handles.readers })
    }
}

impl Drop for PharStream {
    fn drop(&mut self) {
        if let Some(count) = self.count() {
            count.set(count.get().saturating_sub(1));
        }
    }
}

impl Device for PharStream {
    fn seekable(&self) -> bool {
        true
    }

    fn read(&mut self, position: u64, buffer: &mut [u8]) -> std::result::Result<usize, String> {
        // An entry unset while it is open can no longer be read.
        if self.name.as_ref().is_some_and(|n| !self.handle.borrow().manifest.contains_key(n)) {
            return Err(String::new());
        }
        let data = self.data.borrow();
        let rest = data.get(position as usize..).unwrap_or_default();
        let length = rest.len().min(buffer.len());
        buffer[..length].copy_from_slice(&rest[..length]);
        Ok(length)
    }

    fn write(&mut self, position: u64, data: &[u8]) -> std::result::Result<usize, String> {
        let length = {
            let mut content = self.data.borrow_mut();
            let start = position as usize;
            let end = start + data.len();
            if content.len() < end {
                content.resize(end, 0);
            }
            content[start..end].copy_from_slice(data);
            content.len()
        };
        let mut archive = self.handle.borrow_mut();
        if let Some(entry) = self.name.as_ref().and_then(|n| archive.manifest.get_mut(n)) {
            entry.size = length as u32;
            entry.stored_size = length as u32;
            entry.content = Content::Open(self.data.clone());
            entry.is_modified = true;
        }
        Ok(data.len())
    }

    fn size(&self) -> u64 {
        self.data.borrow().len() as u64
    }

    fn kind(&self) -> (Option<&'static str>, &'static str) {
        (Some("phar"), "phar stream")
    }

    fn flush(&mut self, interp: &Interp) {
        self.save(interp);
    }

    /// The end of a stream flushes it, and phar_stream_close does so again,
    /// which is what fails `fclose`.
    fn close(&mut self, interp: &Interp) -> bool {
        self.save(interp);
        let saved = self.save(interp);
        if let Some(count) = self.count() {
            count.set(count.get().saturating_sub(1));
        }
        self.handles = None;
        // The archive is no longer held by this stream.
        self.handle = Rc::new(RefCell::new(Archive::new(Vec::new())));
        saved
    }

    fn status(&self, _: &Interp) -> Result<Option<Option<[i64; 13]>>> {
        Ok(Some(Some(entry_status(&self.handle.borrow(), self.name.as_deref()))))
    }
}

impl PharStream {
    /// Writes the archive if this stream changed it (`phar_stream_flush`).
    fn save(&mut self, interp: &Interp) -> bool {
        if !self.writes {
            return true;
        }
        {
            let mut archive = self.handle.borrow_mut();
            let Some(entry) = self.name.as_ref().and_then(|n| archive.manifest.get_mut(n)) else { return true };
            if !entry.is_modified {
                return true;
            }
            entry.timestamp = now();
        }
        let flushed = flush(interp, &self.handle, None, false).and_then(|outcome| match outcome {
            Ok(()) => Ok(true),
            Err(why) => {
                let function = interp.stack.borrow().last().map(|entry| show(&entry.function).into_owned());
                let before = function.map(|name| format!("{name}(): ")).unwrap_or_default();
                interp.warning(format!("{before}{why}")).map(|()| false)
            }
        });
        flushed.unwrap_or_else(|unwind| {
            keep_thrown(interp, unwind);
            false
        })
    }
}

fn stream(device: PharStream, mode: &str, uri: &[u8]) -> Stream {
    let mut stream = Stream::new(Backend::Device(Box::new(device)), mode, uri);
    // phar_stream_write takes what is written whatever the mode was.
    stream.writable = true;
    stream
}

/// `fopen` of a `phar://` name. With `include` the archive's own name opens
/// its stub. Also gives the name as `__FILE__` shows it.
pub fn open(
    interp: &Interp,
    url: &[u8],
    mode: &str,
    context: &Value,
    include: bool,
    function: &str,
) -> Result<Outcome<(Stream, Vec<u8>)>> {
    let (parts, handle) = match parse(interp, url, mode.as_bytes())? {
        Ok(found) => found,
        Err(e) => return Ok(Err(e)),
    };
    let fname = handle.borrow().fname.clone();
    let host = show(&parts.host).into_owned();
    let writes = mode.starts_with('w') || mode.starts_with("r+");
    if writes {
        let name = match entry::open_or_create(interp, &handle, &parts.path, mode.as_bytes(), false, true) {
            Ok(name) => name,
            Err(e) if e.is_empty() => {
                return Ok(Err(format!(
                    "phar error: file \"{}\" could not be created in phar \"{host}\"",
                    show(&parts.path)
                )));
            }
            Err(e) => return Ok(Err(e)),
        };
        let data = {
            let archive = handle.borrow();
            match &archive.manifest[&name].content {
                Content::Open(data) => data.clone(),
                _ => Rc::default(),
            }
        };
        let compress = context_option(context, "phar", "compress");
        let metadata = context_option(context, "phar", "metadata");
        {
            let mut archive = handle.borrow_mut();
            if let Some(entry) = archive.manifest.get_mut(&name) {
                if let Some(Value::Int(flags)) = compress
                    && entry.size == 0
                    && flags & !i64::from(COMPRESSION) == 0
                {
                    entry.flags = (entry.flags & !COMPRESSION) | flags as u32;
                }
                if let Some(value) = metadata {
                    entry.metadata = Metadata { bytes: Vec::new(), value: Some(value) };
                    archive.is_modified = true;
                }
            }
        }
        let uri = Url::full(&fname, &name);
        let device = PharStream::new(handle, Some(name), data, true);
        return Ok(Ok((stream(device, mode, url), uri)));
    }
    if parts.path.is_empty() && include {
        let plain = {
            let archive = handle.borrow();
            !archive.is_tar && !archive.is_zip
        };
        if plain && !registry::reopen(interp, &handle) {
            return Ok(Err(format!("phar error: could not reopen phar \"{host}\"")));
        }
        let archive = handle.borrow();
        if !archive.is_tar && !archive.is_zip {
            let stub = archive.file.get(..archive.halt_offset).unwrap_or_default().to_vec();
            drop(archive);
            let device = PharStream::new(handle, None, Rc::new(RefCell::new(stub)), false);
            return Ok(Ok((stream(device, mode, url), fname)));
        }
    }
    let stub = parts.path.is_empty() && include;
    let path: &[u8] = if stub { b".phar/stub.php" } else { &parts.path };
    let name = match entry::open(interp, &handle, path, b"r", 0, false) {
        Ok(Some(Found::Entry(name))) => name,
        Ok(_) => return Ok(Err(format!("phar error: \"{}\" is not a file in phar \"{host}\"", show(path)))),
        Err(e) if e.is_empty() => {
            return Ok(Err(format!("phar error: \"{}\" is not a file in phar \"{host}\"", show(path))));
        }
        Err(e) => return Ok(Err(e)),
    };
    // A link that leads nowhere, or round in a circle, cannot be opened
    // (`phar_get_entry_data`).
    if handle.borrow().link_source(&name).is_none() {
        return Ok(Err(format!("phar error: \"{}\" is not a file in phar \"{host}\"", show(path))));
    }
    // PHP says why when a mounted file may not be opened.
    if let Some(outside) = handle.borrow().mounted_outside(&name)
        && basedir::checked(interp, function, outside)?.is_none()
    {
        return Ok(Err(handle.borrow().unopened(outside)));
    }
    let content = match entry::content(interp, &handle.borrow(), &name) {
        Ok(content) => content,
        Err(e) => return Ok(Err(e)),
    };
    let uri = if stub { fname.clone() } else { Url::full(&fname, &name) };
    let device = PharStream::new(handle, Some(name), Rc::new(RefCell::new(content)), false);
    Ok(Ok((stream(device, mode, url), uri)))
}

/// The source of a file that is included, with the name it goes by. The first
/// one sets the directory relative includes start from.
pub fn include(interp: &Interp, url: &[u8], word: &str) -> Result<Outcome<(Vec<u8>, Vec<u8>)>> {
    let (mut opened, name) = match open(interp, url, "rb", &Value::Null, true, word)? {
        Ok(found) => found,
        Err(e) => return Ok(Err(e)),
    };
    let source = opened.read_through(interp, usize::MAX).unwrap_or_default();
    opened.close(interp);
    let phars = phars(interp);
    // The stub of a tar or zip based phar does not count as a file.
    if phars.cwd.borrow().is_none()
        && let Ok(parts) = split_url(interp, url, 0)
        && parts.path != b".phar/stub.php"
    {
        let directory = parts.path.iter().rposition(|&b| b == b'/').map_or(0, |at| at);
        *phars.cwd.borrow_mut() = Some(parts.path[..directory].to_vec());
    }
    Ok(Ok((source, name)))
}

/// The name a `phar://` file is included by, if there is such a file.
pub fn included_name(interp: &Interp, url: &[u8]) -> Option<Vec<u8>> {
    let (path, handle) = locate(interp, url).ok()?.ok()?;
    if path.is_empty() {
        // An archive that can no longer be read is left to `include` to report.
        return registry::reopen(interp, &handle).then(|| handle.borrow().fname.clone());
    }
    let archive = handle.borrow();
    archive.manifest.get(&path).filter(|entry| !entry.is_dir).map(|_| Url::full(&archive.fname, &path))
}

/// What is compiled instead of a file on disk that is an archive: the stub of a
/// tar or zip based phar, and a compressed phar without its compression.
///
/// An archive that may not be run is said to be none, in the name of `word`,
/// and the file is compiled as it stands.
pub fn compiled_source(interp: &Interp, path: &[u8], word: Option<&str>) -> Result<Option<Vec<u8>>> {
    let refused = |why: &str| match word {
        Some(word) if why.contains("is not a phar archive") => {
            interp.warning(format!("{word}(): Failed to open stream: {why}"))
        }
        _ => Ok(()),
    };
    let base = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
    let marked = |at: usize| base[at..].starts_with(b".phar") && matches!(base.get(at + 5), None | Some(b'.'));
    if !(0..base.len()).any(marked) {
        return Ok(None);
    }
    let handle = match registry::open(interp, path, None)? {
        Ok(handle) => handle,
        Err(why) => {
            refused(&why)?;
            return Ok(None);
        }
    };
    let packed = {
        let archive = handle.borrow();
        archive.is_tar || archive.is_zip
    };
    // The stub of a tar or zip based phar is opened by its `phar://` name,
    // which finds the archive loaded and judges it again
    // (`phar_compile_file`, `phar_open_parsed_phar`).
    if packed && let Err(why) = registry::open(interp, path, None)? {
        refused(&why)?;
        return Ok(None);
    }
    let archive = handle.borrow();
    Ok(if archive.is_tar || archive.is_zip {
        entry::content(interp, &archive, b".phar/stub.php").ok()
    } else if archive.flags & WHOLE_COMPRESSION != 0 {
        Some(archive.file.to_vec())
    } else {
        None
    })
}

/// The names in a directory.
pub fn list(interp: &Interp, url: &[u8], function: &str) -> Result<Outcome<Option<Vec<Vec<u8>>>>> {
    let (path, handle) = match locate(interp, url)? {
        Ok(found) => found,
        Err(e) => return Ok(Err(format!("{e}\nphar url \"{}\" is unknown", show(url)))),
    };
    if !path.is_empty() {
        entry::mount_below(interp, &handle, &path)?;
    }
    let archive = handle.borrow();
    if let Some(entry) = archive.manifest.get(&path) {
        if !entry.is_dir {
            return Ok(Ok(None));
        }
        if let Content::Mounted(outside) = &entry.content {
            // The directory outside is listed as any directory is, dots and all.
            let Some(full) = basedir::checked(interp, function, outside)? else {
                return Ok(Ok(None));
            };
            let names = std::fs::read_dir(crate::include::os_path(&full)).ok().map(|dir| {
                use std::os::unix::ffi::OsStringExt;
                let mut names = vec![b".".to_vec(), b"..".to_vec()];
                names.extend(dir.flatten().map(|e| e.file_name().into_vec()));
                names
            });
            return Ok(Ok(names));
        }
    }
    if names::is_magic(&path) {
        return Ok(Ok(Some(Vec::new())));
    }
    let prefix = if path.is_empty() { Vec::new() } else { [&path[..], b"/"].concat() };
    let mut names = IndexSet::new();
    for name in archive.manifest.keys() {
        if let Some(rest) = name.strip_prefix(prefix.as_slice())
            && !rest.is_empty()
            && !(path.is_empty() && names::is_magic(name))
        {
            names.insert(rest.split(|&b| b == b'/').next().unwrap_or_default().to_vec());
        }
    }
    let exists = path.is_empty()
        || !names.is_empty()
        || archive.manifest.contains_key(&path)
        || archive.virtual_dirs.contains(&path)
        || archive.manifest.keys().any(|name| name.starts_with(&path));
    let mut names: Vec<Vec<u8>> = names.into_iter().collect();
    names.sort();
    // phar_dir_read ends the directory at a name too long for a dirent.
    if let Some(long) = names.iter().position(|name| name.len() >= 4096) {
        names.truncate(long);
    }
    Ok(Ok(exists.then_some(names)))
}

/// Says what went wrong in the name of the function that asked.
fn refuse(interp: &Interp, function: &str, why: &str) -> Result<bool> {
    interp.warning(format!("{function}(): {why}"))?;
    Ok(false)
}

fn write_archive(interp: &Interp, function: &str, handle: &Handle, prefix: &str) -> Result<bool> {
    match flush(interp, handle, None, false)? {
        Ok(()) => Ok(true),
        Err(why) => refuse(interp, function, &format!("{prefix}{why}")),
    }
}

pub fn unlink(interp: &Interp, url: &[u8]) -> Result<bool> {
    let shown = show(url);
    let (parts, handle) = match parse(interp, url, b"rb")? {
        Ok(found) => found,
        Err(why) => {
            interp.warning(format!("unlink(): {why}"))?;
            return refuse(interp, "unlink", "phar error: unlink failed");
        }
    };
    if readonly(interp) && !handle.borrow().is_data {
        return refuse(interp, "unlink", "phar error: write operations disabled by the php.ini setting phar.readonly");
    }
    let name = match entry::open(interp, &handle, &parts.path, b"r", 0, true) {
        Ok(Some(Found::Entry(name))) => name,
        Err(why) if !why.is_empty() => {
            return refuse(interp, "unlink", &format!("unlink of \"{shown}\" failed: {why}"));
        }
        _ => return refuse(interp, "unlink", &format!("unlink of \"{shown}\" failed, file does not exist")),
    };
    let handles = handle.borrow().manifest[&name].handles.clone();
    if handles.readers.get() + handles.writers.get() > 0 {
        let why = format!(
            "phar error: \"{}\" in phar \"{}\", has open file pointers, cannot unlink",
            show(&name),
            show(&parts.host)
        );
        return refuse(interp, "unlink", &why);
    }
    handle.borrow_mut().manifest.shift_remove(&name);
    let buffering = handle.borrow().do_not_flush;
    if !buffering {
        write_archive(interp, "unlink", &handle, "")?;
    }
    Ok(true)
}

pub fn rename(interp: &Interp, from: &[u8], to: &[u8]) -> Result<bool> {
    let (old, new) = (show(from).into_owned(), show(to).into_owned());
    let mut found = Vec::new();
    for url in [from, to] {
        let Ok((parts, handle)) = parse(interp, url, b"wb")? else {
            let why = format!(
                "phar error: cannot rename \"{old}\" to \"{new}\": invalid or non-writable url \"{}\"",
                show(url)
            );
            return refuse(interp, "rename", &why);
        };
        found.push((parts, handle));
    }
    let (Some((target, _)), Some((source, handle))) = (found.pop(), found.pop()) else { return Ok(false) };
    if source.host != target.host {
        let why = format!("phar error: cannot rename \"{old}\" to \"{new}\", not within the same phar archive");
        return refuse(interp, "rename", &why);
    }
    let (source, target) = (source.path, target.path);
    {
        let mut archive = handle.borrow_mut();
        let archive = &mut *archive;
        let is_dir = match archive.manifest.get(&source) {
            Some(entry) => {
                if source == target {
                    return Ok(true);
                }
                let is_dir = entry.is_dir;
                if let Some(mut entry) = archive.manifest.shift_remove(&source) {
                    entry.is_modified = true;
                    archive.add_virtual_dirs(&target);
                    archive.manifest.insert(target.clone(), entry);
                }
                is_dir
            }
            None if archive.virtual_dirs.contains(&source) => true,
            None => {
                let why = format!(
                    "phar error: cannot rename \"{old}\" to \"{new}\" from extracted phar archive, source does not exist"
                );
                return refuse(interp, "rename", &why);
            }
        };
        if is_dir {
            let moved = |name: &[u8]| {
                let rest = name.strip_prefix(source.as_slice())?;
                rest.starts_with(b"/").then(|| [&target[..], rest].concat())
            };
            let names: Vec<Vec<u8>> = archive.manifest.keys().cloned().collect();
            for name in names {
                if let Some(renamed) = moved(&name)
                    && let Some(mut entry) = archive.manifest.shift_remove(&name)
                {
                    entry.is_modified = true;
                    archive.add_virtual_dirs(&renamed);
                    archive.manifest.insert(renamed, entry);
                }
            }
            for set in [&mut archive.virtual_dirs, &mut archive.mounted_dirs] {
                *set = set
                    .drain(..)
                    .map(|name| if name == source { target.clone() } else { moved(&name).unwrap_or(name) })
                    .collect();
            }
        }
        archive.is_modified = true;
    }
    let prefix = format!("phar error: cannot rename \"{old}\" to \"{new}\": ");
    write_archive(interp, "rename", &handle, &prefix)
}

/// The archive a directory is made or removed in.
fn directory_archive(interp: &Interp, function: &str, url: &[u8], missing: String) -> Result<Option<(Url, Handle)>> {
    let Ok(split) = split_url(interp, url, 2) else {
        refuse(interp, function, &missing)?;
        return Ok(None);
    };
    let is_data = phars(interp).by_path(&split.host).is_some_and(|a| a.borrow().is_data);
    if readonly(interp) && !is_data {
        let verb = if function == "mkdir" { "create" } else { "rmdir" };
        refuse(interp, function, &format!("phar error: cannot {verb} directory \"{}\", write operations disabled", show(url)))?;
        return Ok(None);
    }
    match parse(interp, url, b"w")? {
        Ok(found) => Ok(Some(found)),
        Err(why) => {
            refuse(interp, function, &why)?;
            Ok(None)
        }
    }
}

pub fn mkdir(interp: &Interp, url: &[u8]) -> Result<bool> {
    let missing = format!("phar error: cannot create directory \"{}\", no phar archive specified", show(url));
    let Some((parts, handle)) = directory_archive(interp, "mkdir", url, missing)? else { return Ok(false) };
    let prefix = format!(
        "phar error: cannot create directory \"{}\" in phar \"{}\", ",
        show(&parts.path),
        show(&parts.host)
    );
    match entry::find(interp, &handle, &parts.path, 2, true) {
        Ok(Some(_)) => return refuse(interp, "mkdir", &format!("{prefix}directory already exists")),
        Err(why) => return refuse(interp, "mkdir", &format!("{prefix}{why}")),
        Ok(None) => {}
    }
    match entry::find(interp, &handle, &parts.path, 0, true) {
        Ok(Some(_)) => return refuse(interp, "mkdir", &format!("{prefix}file already exists")),
        Err(why) => return refuse(interp, "mkdir", &format!("{prefix}{why}")),
        Ok(None) => {}
    }
    {
        let mut archive = handle.borrow_mut();
        let entry = Entry::new(true, archive.is_tar);
        archive.manifest.insert(parts.path.clone(), entry);
    }
    if !write_archive(interp, "mkdir", &handle, &prefix)? {
        handle.borrow_mut().manifest.shift_remove(&parts.path);
        return Ok(false);
    }
    handle.borrow_mut().add_virtual_dirs(&parts.path);
    Ok(true)
}

pub fn rmdir(interp: &Interp, url: &[u8]) -> Result<bool> {
    let missing = format!(
        "phar error: cannot remove directory \"{}\", no phar archive specified, or phar archive does not exist",
        show(url)
    );
    let Some((parts, handle)) = directory_archive(interp, "rmdir", url, missing)? else { return Ok(false) };
    let prefix = format!(
        "phar error: cannot remove directory \"{}\" in phar \"{}\", ",
        show(&parts.path),
        show(&parts.host)
    );
    let found = match entry::find(interp, &handle, &parts.path, 2, true) {
        Ok(Some(found)) => found,
        Ok(None) => return refuse(interp, "rmdir", &format!("{prefix}directory does not exist")),
        Err(why) => return refuse(interp, "rmdir", &format!("{prefix}{why}")),
    };
    let (Found::Entry(name) | Found::Directory(name)) = &found;
    let inside = [&name[..], b"/"].concat();
    {
        let archive = handle.borrow();
        if archive.manifest.keys().chain(archive.virtual_dirs.iter()).any(|n| n.starts_with(&inside)) {
            drop(archive);
            return refuse(interp, "rmdir", "phar error: Directory not empty");
        }
    }
    match found {
        Found::Directory(name) => {
            handle.borrow_mut().virtual_dirs.shift_remove(&name);
            Ok(true)
        }
        Found::Entry(name) => {
            handle.borrow_mut().manifest.shift_remove(&name);
            write_archive(interp, "rmdir", &handle, &prefix)
        }
    }
}

/// Where a relative name leads for code running inside an archive: to the
/// archive when it has such a file.
/// Where `opendir` of a relative name leads in code of an archive, whether
/// or not the archive has such a directory.
pub fn relative_directory(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    let file = interp.location().0;
    if !is_phar(&file) {
        return None;
    }
    let phars = phars(interp);
    let (arch, _) = registry::split(&phars, &file, 2, 0).ok()?;
    let fixed = names::fix_path(&from_cwd(&phars.cwd.borrow().as_deref().unwrap_or_default(), name));
    Some(Url::full(&arch, fixed.strip_prefix(b"/").unwrap_or(&fixed)))
}

/// A name starting with `./` starts at the archive's current directory.
fn from_cwd(cwd: &[u8], name: &[u8]) -> Vec<u8> {
    match name.strip_prefix(b"./") {
        Some(rest) if !cwd.is_empty() => [b"/", cwd, b"/", rest].concat(),
        _ => name.to_vec(),
    }
}

/// Where `include` finds a relative name in the running archive: in its
/// current directory, if the name does not itself say where to start.
pub fn include_relative(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    let cwd = phars(interp).cwd.borrow().clone().unwrap_or_default();
    if cwd.is_empty() || name.starts_with(b".") || name.starts_with(b"/") {
        return relative(interp, name, false);
    }
    relative(interp, &[b"/", &cwd[..], b"/", name].concat(), false)
}

pub fn relative(interp: &Interp, name: &[u8], directories: bool) -> Option<Vec<u8>> {
    let file = interp.location().0;
    if !is_phar(&file) {
        return None;
    }
    let phars = phars(interp);
    let (arch, _) = registry::split(&phars, &file, 2, 0).ok()?;
    let handle = phars.get(&arch, None).ok()??;
    let fixed = names::fix_path(&from_cwd(&phars.cwd.borrow().as_deref().unwrap_or_default(), name));
    let inside = fixed.strip_prefix(b"/").unwrap_or(&fixed);
    // What is below a mounted directory is in the manifest once asked for.
    entry::mount_below(interp, &handle, inside).ok()?;
    let archive = handle.borrow();
    let found = match archive.manifest.get(inside) {
        Some(entry) => directories || !entry.is_dir,
        None => directories && archive.virtual_dirs.contains(inside),
    };
    found.then(|| Url::full(&arch, inside))
}
