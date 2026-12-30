//! The archives of a request: finding them by path or alias, opening, creating
//! and writing them.
//! Follows php-src 8.6 ext/phar/phar.c and util.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::{format, names, tar, zip};
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::include::os_path;
use crate::interp::Interp;
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::rc::Rc;

pub type Handle = Rc<RefCell<Archive>>;

/// What an operation says when it cannot be done.
pub type Outcome<T> = std::result::Result<T, String>;

#[derive(Default)]
pub struct Phars {
    /// By path. An archive is in use while something else holds it too.
    archives: RefCell<IndexMap<Vec<u8>, Handle>>,
    /// The path each alias stands for.
    aliases: RefCell<IndexMap<Vec<u8>, Vec<u8>>>,
    /// The directory, inside its archive, of the first file of an archive that
    /// was run, where relative names start; `None` until there is one.
    pub cwd: RefCell<Option<Vec<u8>>>,
    /// Set by `interceptFileFuncs`: relative names are looked up in the archive
    /// the running code is in.
    pub intercept: Cell<bool>,
    /// The `$_SERVER` values `mungServer` asks `webPhar` to change.
    pub mung: Cell<i64>,
}

pub fn readonly(interp: &Interp) -> bool {
    interp.ini.get_bool("phar.readonly")
}

fn require_hash(interp: &Interp) -> bool {
    interp.ini.get_bool("phar.require_hash")
}

/// The full name of a file, every link followed (`expand_filepath`).
pub fn full_path(name: &[u8]) -> Vec<u8> {
    let full = basedir::resolve(name).unwrap_or_else(|| basedir::expand(name));
    full.into_os_string().into_vec()
}

fn overloaded(alias: &[u8], used_by: &[u8], fname: &[u8]) -> String {
    format!(
        "alias \"{}\" is already used for archive \"{}\" cannot be overloaded with \"{}\"",
        show(alias),
        show(used_by),
        show(fname)
    )
}

impl Phars {
    pub fn by_path(&self, path: &[u8]) -> Option<Handle> {
        let archives = self.archives.borrow();
        let handle = archives.get(path)?;
        // A compressed archive with an alias stays open.
        if Rc::strong_count(handle) == 1
            && let Ok(mut archive) = handle.try_borrow_mut()
            && (archive.flags & WHOLE_COMPRESSION == 0 || archive.temporary_alias)
        {
            archive.closed = true;
        }
        Some(handle.clone())
    }

    pub fn by_alias(&self, alias: &[u8]) -> Option<Handle> {
        let path = self.aliases.borrow().get(alias).cloned()?;
        self.by_path(&path)
    }

    pub fn set_alias(&self, alias: &[u8], path: &[u8]) {
        self.aliases.borrow_mut().insert(alias.to_vec(), path.to_vec());
    }

    pub fn remove_alias(&self, alias: &[u8]) {
        self.aliases.borrow_mut().shift_remove(alias);
    }

    pub fn register(&self, handle: Handle) {
        let path = handle.borrow().fname.clone();
        self.archives.borrow_mut().insert(path, handle);
    }

    pub fn forget(&self, path: &[u8]) {
        self.archives.borrow_mut().shift_remove(path);
        self.aliases.borrow_mut().retain(|_, p| p != path);
    }

    /// Whether objects or streams hold the archive.
    pub fn in_use(&self, path: &[u8]) -> bool {
        self.archives.borrow().get(path).is_some_and(|a| Rc::strong_count(a) > 1)
    }

    /// Makes an alias free by forgetting the archive that has it, which only
    /// works when nothing holds that archive.
    pub fn free_alias(&self, alias: &[u8]) -> bool {
        let Some(path) = self.aliases.borrow().get(alias).cloned() else { return true };
        if self.in_use(&path) {
            return false;
        }
        self.forget(&path);
        true
    }

    /// An archive already loaded, by path or alias.
    pub fn get(&self, fname: &[u8], alias: Option<&[u8]>) -> Outcome<Option<Handle>> {
        let alias = alias.filter(|a| !a.is_empty());
        // The list of aliases is let go of before `free_alias` changes it.
        let taken = alias.and_then(|alias| Some((alias, self.aliases.borrow().get(alias).cloned()?)));
        if let Some((alias, path)) = taken {
            if path == fname {
                return Ok(self.by_path(&path));
            }
            if self.free_alias(alias) {
                return Ok(None);
            }
            return Err(overloaded(alias, &path, fname));
        }
        if fname.is_empty() {
            return Ok(None);
        }
        if let Some(handle) = self.by_path(fname) {
            if let Some(alias) = alias {
                let mut archive = handle.borrow_mut();
                if !archive.temporary_alias && archive.alias != alias {
                    return Err(overloaded(alias, &archive.fname, fname));
                }
                self.remove_alias(&archive.alias);
                self.set_alias(alias, fname);
                archive.alias = alias.to_vec();
            }
            return Ok(Some(handle));
        }
        if let Some(handle) = self.by_alias(fname) {
            return Ok(Some(handle));
        }
        let path = full_path(fname);
        let found = self.by_path(&path);
        if found.is_some()
            && let Some(alias) = alias
        {
            self.set_alias(alias, &path);
        }
        Ok(found)
    }
}

pub fn phars(interp: &Interp) -> Rc<Phars> {
    interp.state::<Phars>()
}

/// `intercepting` for the name `opendir` got.
pub fn intercepting_directory(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    let plain = !name.starts_with(b"/") && !name.windows(3).any(|w| w == b"://");
    (plain && phars(interp).intercept.get()).then(|| super::wrapper::relative_directory(interp, name)).flatten()
}

/// Where a relative name leads instead, once `interceptFileFuncs` was called.
pub fn intercepting(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    let plain = !name.starts_with(b"/") && !name.windows(3).any(|w| w == b"://");
    (plain && phars(interp).intercept.get()).then(|| super::wrapper::relative(interp, name, true)).flatten()
}

/// Where the extension of an archive name is.
pub enum Extension {
    /// Its start and length.
    Found(usize, usize),
    /// The name starts with the alias of a loaded archive, which ends here.
    Alias(usize),
    /// The name is a URL.
    Url,
    /// Has no extension at all.
    Missing,
    /// Has one that does not do.
    Refused,
}

/// The extension an archive's name has, from its last "/" on.
fn extension_length(path: &[u8]) -> usize {
    let base = path.iter().rposition(|&b| b == b'/').map_or(0, |at| at + 1);
    let base = &path[base..];
    let dot = base.iter().skip(1).position(|&b| b == b'.').map(|at| at + 1);
    let dot = dot.or_else(|| base.starts_with(b".").then_some(0));
    dot.map_or(0, |at| base.len() - at)
}

/// Whether a file of this name can be an archive, or can become one.
fn analyze_path(phars: &Phars, filename: &[u8], for_create: u8) -> bool {
    if phars.by_path(&full_path(filename)).is_some() {
        return true;
    }
    match std::fs::metadata(os_path(filename)) {
        Ok(meta) => !meta.is_dir() && for_create != 1,
        Err(_) if for_create == 0 => false,
        Err(_) => {
            let parent = match filename.iter().rposition(|&b| b == b'/') {
                Some(at) => filename[..at].to_vec(),
                None => b".".to_vec(),
            };
            std::fs::metadata(os_path(&parent)).is_ok_and(|m| m.is_dir())
        }
    }
}

/// Finds the part of a name that ends an archive's file name: `executable` is
/// 1 for a phar, 0 for a data archive and 2 for either. `for_create` is 0 for a
/// file that must exist, 1 for one that must not and 2 for either.
pub fn detect_extension(phars: &Phars, name: &[u8], executable: u8, for_create: u8, complete: bool) -> Extension {
    if name.len() <= 1 {
        return Extension::Missing;
    }
    if let Some(slash) = name.iter().position(|&b| b == b'/')
        && slash != 0
    {
        if name[slash - 1] == b':' && name.get(slash + 1) == Some(&b'/') {
            return Extension::Url;
        }
        if phars.aliases.borrow().contains_key(&name[..slash]) {
            return Extension::Alias(slash);
        }
    }
    let loaded = phars.archives.borrow().iter().find_map(|(path, handle)| {
        let matches = if complete {
            path == name
        } else {
            name.starts_with(path) && matches!(name.get(path.len()), None | Some(b'/' | 0))
        };
        matches.then(|| (path.len(), handle.borrow().is_data))
    });
    if let Some((length, is_data)) = loaded {
        let extension = extension_length(&name[..length]);
        return match executable {
            2 => Extension::Found(length - extension, extension),
            1 if !is_data => Extension::Found(length - extension, extension),
            0 if is_data => Extension::Found(length - extension, extension),
            _ => Extension::Refused,
        };
    }
    let next_dot = |from: usize| name.get(from..)?.iter().position(|&b| b == b'.').map(|at| at + from);
    let mut dot = next_dot(1);
    let none = if dot.is_some() { Extension::Refused } else { Extension::Missing };
    while let Some(mut at) = dot {
        while name[at - 1] == b'/' || name[at - 1] == 0 {
            let Some(next) = next_dot(at + 1) else { return Extension::Missing };
            at = next;
        }
        let slash = name[at..].iter().position(|&b| b == b'/');
        let length = slash.unwrap_or(name.len() - at);
        let ok = names::extension_allowed(&name[at..], length, executable)
            && analyze_path(phars, &name[..at + length], for_create);
        if ok {
            return Extension::Found(at, length);
        }
        if slash.is_none() {
            break;
        }
        dot = next_dot(at + 1);
    }
    none
}

/// Splits a name, with or without `phar://`, into the archive and the file
/// inside, which starts with a slash. The error says whether the name has no
/// extension at all.
pub fn split(phars: &Phars, name: &[u8], executable: u8, for_create: u8) -> std::result::Result<(Vec<u8>, Vec<u8>), bool> {
    if name.contains(&0) {
        return Err(false);
    }
    let name = if names::is_phar(name) { &name[7..] } else { name };
    let end = match detect_extension(phars, name, executable, for_create, false) {
        Extension::Found(at, length) => at + length,
        Extension::Alias(at) => at,
        Extension::Url | Extension::Refused => return Err(false),
        Extension::Missing => return Err(true),
    };
    let inner = if name.len() > end { names::fix_path(&name[end..]) } else { b"/".to_vec() };
    Ok((name[..end].to_vec(), inner))
}

/// Reads an archive from the bytes of its file and remembers it.
fn load(interp: &Interp, fname: &[u8], data: Vec<u8>, alias: Option<&[u8]>) -> Outcome<Handle> {
    let shown = show(fname).into_owned();
    if data.len() < format::HALT.len() {
        return Err(format!("internal corruption of phar \"{shown}\" (truncated entry)"));
    }
    let mut data = data;
    let mut compression = 0;
    for round in 0..3 {
        if round > 0 && data.starts_with(b"\x1f\x8b\x08") {
            // Compressed again, or a file that unpacks to itself.
            return Err(format!("unable to decompress gzipped phar archive \"{shown}\""));
        }
        if data.starts_with(b"\x1f\x8b\x08") {
            data = gunzip(&data)
                .ok_or_else(|| format!("unable to decompress gzipped phar archive \"{shown}\" to temporary file"))?;
            compression = WHOLE_GZ;
        } else if data.starts_with(b"BZh") && HAS_BZ2 {
            data = bunzip(&data, u64::MAX)
                .ok_or_else(|| format!("unable to decompress bzipped phar archive \"{shown}\" to temporary file"))?;
            compression = WHOLE_BZ2;
        } else if data.starts_with(b"BZh") {
            return Err(format!(
                "unable to decompress bzipped phar archive \"{shown}\" to temporary file, enable bz2 extension in php.ini"
            ));
        }
    }
    let kind;
    let mut archive = if zip::is_zip(&data) {
        kind = "zip";
        zip::parse(interp, fname, data, require_hash(interp))?
    } else if tar::is_tar(&data, fname) {
        kind = "tar";
        tar::parse(interp, fname, data, compression, require_hash(interp))?
    } else if let Some(at) = format::find_halt(&data) {
        kind = "phar";
        format::parse(interp, fname, data, at + format::HALT.len(), alias, compression, require_hash(interp))?
    } else {
        return Err(format!("internal corruption of phar \"{shown}\" (__HALT_COMPILER(); not found)"));
    };
    let given = alias.filter(|a| !a.is_empty());
    let own = !archive.temporary_alias;
    if !own && let Some(alias) = given {
        archive.alias = alias.to_vec();
    }
    let phars = phars(interp);
    if own || given.is_some() {
        if !phars.free_alias(&archive.alias) {
            return Err(match (kind, own) {
                ("phar", _) => format!("Cannot open archive \"{shown}\", alias is already in use by existing archive"),
                ("tar", _) => format!("phar error: Unable to add tar-based phar \"{shown}\", alias is already in use"),
                (_, true) => format!(
                    "phar error: Unable to add zip-based phar \"{shown}\" with implicit alias, alias is already in use"
                ),
                (_, false) => format!(
                    "phar error: Unable to add zip-based phar \"{shown}\" with explicit alias, alias is already in use"
                ),
            });
        }
        phars.set_alias(&archive.alias, fname);
    }
    let handle = Rc::new(RefCell::new(archive));
    phars.register(handle.clone());
    Ok(handle)
}

/// The archive if it is loaded and may be used as what is asked for.
fn loaded(interp: &Interp, fname: &[u8], alias: Option<&[u8]>, is_data: bool) -> Outcome<Option<Handle>> {
    let Some(handle) = phars(interp).get(fname, alias)? else { return Ok(None) };
    {
        let archive = handle.borrow();
        if alias.is_some() && archive.fname != fname {
            return Ok(None);
        }
        if !is_data
            && archive.halt_offset == 0
            && !archive.is_brandnew
            && (archive.is_tar || archive.is_zip)
            && readonly(interp)
            && !archive.manifest.contains_key(b".phar/stub.php".as_slice())
        {
            return Err(format!(
                "'{}' is not a phar archive. Use PharData::__construct() for a standard zip or tar archive",
                show(fname)
            ));
        }
    }
    Ok(Some(handle))
}

/// The bytes of the file `name`, which `open_basedir` has judged, if it can
/// be read.
fn read(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    let mut file = basedir::open(interp, name, OpenOptions::new().read(true), false).ok()?;
    let mut data = Vec::new();
    file.read_to_end(&mut data).ok()?;
    Some(data)
}

/// Opens the file of an archive again if it was closed, as
/// phar_open_archive_fp does. False when it can no longer be read.
pub fn reopen(interp: &Interp, handle: &Handle) -> bool {
    let fname = handle.borrow().fname.clone();
    if !handle.borrow().closed {
        return true;
    }
    let there = basedir::permitted(interp, &fname)
        .is_some_and(|name| basedir::open(interp, &name, OpenOptions::new().read(true), false).is_ok());
    if there {
        handle.borrow_mut().closed = false;
    }
    there
}

/// Opens an archive that exists.
pub fn open(interp: &Interp, fname: &[u8], alias: Option<&[u8]>) -> Result<Outcome<Handle>> {
    let is_data = !fname.windows(5).any(|w| w == b".phar");
    match loaded(interp, fname, alias, is_data) {
        Ok(Some(handle)) => return Ok(Ok(handle)),
        Ok(None) => {}
        Err(e) => return Ok(Err(e)),
    }
    let unreadable = || Ok(Err(format!("unable to open phar for reading \"{}\"", show(fname))));
    let Some(name) = basedir::checked(interp, "Phar::__construct", fname)? else {
        return unreadable();
    };
    let Some(data) = read(interp, &name) else {
        return unreadable();
    };
    let path = full_path(&name);
    if let Some(handle) = phars(interp).by_path(&path) {
        return Ok(Ok(handle));
    }
    Ok(load(interp, &path, data, alias))
}

/// A change of `phar.readonly` reaches the archives already open, as
/// phar_set_writeable_bit does.
pub fn set_writeable(interp: &Interp, writeable: bool) {
    for handle in phars(interp).archives.borrow().values() {
        let mut archive = handle.borrow_mut();
        if !archive.is_data {
            archive.is_writeable = writeable;
        }
    }
}

/// Opens an archive, or makes a new one of the kind asked for.
fn create_or_parse(interp: &Interp, fname: &[u8], alias: Option<&[u8]>, is_data: bool) -> Result<Outcome<Handle>> {
    // A name that is shut out is neither read nor made
    // (`phar_create_or_parse_filename`).
    let Some(name) = basedir::checked(interp, "Phar::__construct", fname)? else {
        return Ok(Err("Phar creation or opening failed".to_string()));
    };
    if let Some(data) = read(interp, &name) {
        let path = full_path(&name);
        let found = match phars(interp).by_path(&path) {
            Some(handle) => Ok(handle),
            None => load(interp, &path, data, alias),
        };
        if let Ok(handle) = &found {
            let mut archive = handle.borrow_mut();
            if archive.is_data || !readonly(interp) {
                archive.is_writeable = true;
            }
        }
        return Ok(found);
    }
    if readonly(interp) && !is_data {
        return Ok(Err(format!("creating archive \"{}\" disabled by the php.ini setting phar.readonly", show(fname))));
    }
    let path = full_path(&name);
    let phars = phars(interp);
    let mut archive = Archive::new(path.clone());
    archive.is_writeable = true;
    archive.is_brandnew = true;
    if is_data {
        archive.is_data = true;
        archive.is_tar = true;
        // A new data archive has no alias.
        archive.alias = Vec::new();
    } else if let Some(alias) = alias.filter(|a| !a.is_empty()) {
        if !phars.free_alias(alias) {
            return Ok(Err(format!(
                "phar error: phar \"{}\" cannot set alias \"{}\", already in use by another phar archive",
                show(&path),
                show(alias)
            )));
        }
        archive.alias = alias.to_vec();
        archive.temporary_alias = false;
        phars.set_alias(alias, &path);
    }
    let handle = Rc::new(RefCell::new(archive));
    phars.register(handle.clone());
    Ok(Ok(handle))
}

/// What `new Phar` and `new PharData` do with a file name.
pub fn open_or_create(
    interp: &Interp,
    fname: &[u8],
    alias: Option<&[u8]>,
    is_data: bool,
) -> Result<Outcome<Handle>> {
    let phars_ = phars(interp);
    let executable = u8::from(!is_data);
    let extension = match detect_extension(&phars_, fname, executable, 0, true) {
        Extension::Found(at, length) => (at, length),
        _ => match detect_extension(&phars_, fname, executable, 1, true) {
            Extension::Found(at, length) => (at, length),
            Extension::Url => {
                return Ok(Err(format!(
                    "Cannot create a phar archive from a URL like \"{}\". Phar objects can only be created from local files",
                    show(fname)
                )));
            }
            _ => {
                return Ok(Err(format!(
                    "Cannot create phar '{}', file extension (or combination) not recognised or the directory does not exist",
                    show(fname)
                )));
            }
        },
    };
    match loaded(interp, fname, alias, is_data) {
        Ok(Some(handle)) => {
            let mut archive = handle.borrow_mut();
            if archive.is_data && !archive.is_tar && !archive.is_zip {
                return Ok(Err(format!(
                    "Cannot open '{}' as a PharData object. Use Phar::__construct() for executable archives",
                    show(fname)
                )));
            }
            if readonly(interp)
                && !archive.is_data
                && (archive.is_tar || archive.is_zip)
                && !archive.manifest.contains_key(b".phar/stub.php".as_slice())
            {
                return Ok(Err(format!(
                    "'{}' is not a phar archive. Use PharData::__construct() for a standard zip or tar archive",
                    show(fname)
                )));
            }
            if !readonly(interp) || archive.is_data {
                archive.is_writeable = true;
            }
            drop(archive);
            return Ok(Ok(handle));
        }
        Ok(None) => {}
        Err(e) => return Ok(Err(e)),
    }
    let (at, length) = extension;
    let suffix = &fname[at..(at + length).min(fname.len())];
    let has = |letter: u8, rest: &[u8]| {
        length > 3 && suffix.iter().position(|&b| b == letter).is_some_and(|i| suffix[i + 1..].starts_with(rest))
    };
    let (zip, tar) = (has(b'z', b"ip"), has(b't', b"ar"));
    let handle = match create_or_parse(interp, fname, alias, is_data)? {
        Ok(handle) => handle,
        Err(e) => return Ok(Err(e)),
    };
    if zip || tar {
        let mut archive = handle.borrow_mut();
        archive.is_data = is_data;
        let already = if zip { archive.is_zip } else { archive.is_tar };
        if !already {
            if !archive.is_brandnew {
                return Ok(Err(if zip {
                    format!(
                        "phar zip error: phar \"{}\" already exists as a regular phar and must be deleted from disk prior to creating as a zip-based phar",
                        show(fname)
                    )
                } else {
                    format!(
                        "phar tar error: \"{}\" already exists as a regular phar and must be deleted from disk prior to creating as a tar-based phar",
                        show(fname)
                    )
                }));
            }
            archive.is_zip = zip;
            archive.is_tar = !zip;
        }
    }
    Ok(Ok(handle))
}

/// Serializes the metadata the script set, which may run its code.
fn serialize_metadata(interp: &Interp, handle: &Handle) -> Result<()> {
    let waiting = |m: &Metadata| m.value.clone().filter(|_| m.bytes.is_empty());
    let own = waiting(&handle.borrow().metadata);
    if let Some(value) = own {
        let bytes = crate::ext::standard::serialize::serialize_value(interp, &value)?;
        handle.borrow_mut().metadata.bytes = bytes;
    }
    let entries: Vec<_> = handle
        .borrow()
        .manifest
        .iter()
        .filter_map(|(name, entry)| Some((name.clone(), waiting(&entry.metadata)?)))
        .collect();
    for (name, value) in entries {
        let bytes = crate::ext::standard::serialize::serialize_value(interp, &value)?;
        if let Some(entry) = handle.borrow_mut().manifest.get_mut(&name) {
            entry.metadata.bytes = bytes;
        }
    }
    Ok(())
}

/// Writes the archive. `stub` replaces the one it has.
pub fn flush(interp: &Interp, handle: &Handle, stub: Option<&[u8]>, is_default: bool) -> Result<Outcome<()>> {
    if handle.borrow().manifest.is_empty() && stub.is_none() {
        return Ok(Ok(()));
    }
    serialize_metadata(interp, handle)?;
    // Files that were not changed are copied from the old file
    // (`phar_flush_ex`, `phar_zip_changed_apply_int`, `phar_tar_writeheaders_int`).
    if !handle.borrow().is_brandnew && !reopen(interp, handle) {
        let archive = handle.borrow();
        if let Some(name) = archive.first_unread() {
            let (name, phar) = (show(name), show(&archive.fname));
            return Ok(Err(if archive.is_zip {
                format!(
                    "phar zip flush of \"{phar}\" failed: unable to copy contents of file \"{name}\" while creating zip-based phar \"{phar}\""
                )
            } else if archive.is_tar {
                format!("phar error: Cannot open phar archive \"{phar}\" for reading")
            } else {
                format!("unable to seek to start of file \"{name}\" while creating new phar \"{phar}\"")
            }));
        }
    }
    let mut archive = handle.borrow_mut();
    let archive = &mut *archive;
    archive.virtual_dirs.clear();
    let built = if archive.is_zip {
        zip::build(archive, stub, is_default)
    } else if archive.is_tar {
        tar::build(archive, stub, is_default)
    } else if readonly(interp) {
        return Ok(Ok(()));
    } else {
        format::build(archive, stub)
    };
    let data = match built {
        Ok(data) => data,
        Err(e) => return Ok(Err(e)),
    };
    archive.is_brandnew = false;
    if !archive.do_not_flush {
        let whole = archive.flags & WHOLE_COMPRESSION;
        let packed = match whole {
            _ if archive.is_zip || whole == 0 => None,
            WHOLE_BZ2 => Some(bzip(&data)),
            _ => Some(gzip(&data)),
        };
        // The name is judged again: it may lead elsewhere by now.
        let written = basedir::permitted(interp, &archive.fname)
            .ok_or_else(|| std::io::Error::from_raw_os_error(1))
            .and_then(|name| basedir::open(interp, &name, OpenOptions::new().write(true).create(true), true))
            .and_then(|mut file| file.write_all(packed.as_deref().unwrap_or(&data)));
        if written.is_err() {
            return Ok(Err(format!("unable to open new phar \"{}\" for writing", show(&archive.fname))));
        }
    }
    archive.file = data.into();
    archive.closed = false;
    Ok(Ok(()))
}
