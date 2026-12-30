//! The methods of `PharFileInfo`.
//! Follows php-src 8.6 ext/phar/phar_object.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::classes::{metadata_value, new_metadata, save, this, throw};
use super::entry::{self, Found};
use super::registry::{self, phars, readonly, Handle};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::rc::Rc;

/// What a `PharFileInfo` object holds.
struct Info {
    handle: Handle,
    name: Vec<u8>,
    /// A directory only the names of files imply.
    implied: bool,
}

fn info(interp: &Interp, args: &Args) -> Result<Rc<Info>> {
    this(interp, args)?.internal::<Info>().ok_or_else(|| {
        throw(interp, "BadMethodCallException", "Cannot call method on an uninitialized PharFileInfo object")
    })
}

/// Reads of the entry; an implied directory reads as an empty one.
fn read<T>(info: &Info, read: impl FnOnce(&Entry) -> T) -> T {
    match info.handle.borrow().manifest.get(&info.name) {
        Some(entry) if !info.implied => read(entry),
        _ => {
            let mut entry = Entry::new(true, false);
            entry.is_modified = false;
            read(&entry)
        }
    }
}

/// Runs a change on the entry and writes the archive.
fn change(interp: &Interp, info: &Info, change: impl FnOnce(&mut Entry)) -> Result<()> {
    {
        let mut archive = info.handle.borrow_mut();
        if let Some(entry) = archive.manifest.get_mut(&info.name) {
            change(entry);
            entry.is_modified = true;
            archive.is_modified = true;
        }
    }
    save(interp, &info.handle, "PharException")
}

fn may_change(interp: &Interp, info: &Info) -> bool {
    !readonly(interp) || info.handle.borrow().is_data
}

/// Checks the URL a new object is for and gives the name it goes by.
pub fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let url = args.str(0).to_vec();
    let object = this(interp, args)?;
    if object.internal::<Info>().is_some() {
        return Err(throw(interp, "BadMethodCallException", "Cannot call constructor twice"));
    }
    let shown = show(&url);
    let fail = |why: String| throw(interp, "RuntimeException", why);
    let invalid = || fail(format!("'{shown}' is not a valid phar archive URL (must have at least phar://filename.phar)"));
    if url.len() < 7 || !url.starts_with(b"phar://") {
        return Err(invalid());
    }
    let (arch, inside) = registry::split(&phars(interp), &url, 2, 0).map_err(|_| invalid())?;
    let handle = registry::open(interp, &arch, None)?
        .map_err(|why| fail(format!("Cannot open phar file '{shown}': {why}")))?;
    let inside = inside.strip_prefix(b"/").unwrap_or(&inside);
    let access = |why: String| {
        fail(format!(
            "Cannot access phar file entry '{}' in archive '{}'{why}",
            show(inside),
            show(&arch)
        ))
    };
    let (name, implied) = match entry::find(interp, &handle, inside, 1, true) {
        Ok(Some(Found::Entry(name))) => (name, false),
        Ok(Some(Found::Directory(name))) => (name, true),
        Ok(None) => return Err(access(String::new())),
        Err(why) => return Err(access(format!(", {why}"))),
    };
    object.set_internal(Rc::new(Info { handle, name, implied }));
    Ok(Value::str(url))
}

pub fn get_compressed_size(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    Ok(Value::Int(read(&info, |e| i64::from(e.stored_size))))
}

pub fn is_compressed(interp: &Interp, args: &mut Args) -> Result<Value> {
    let method = args.int_or(0, 9021976);
    let info = info(interp, args)?;
    let mask = match method {
        9021976 => COMPRESSION,
        0x1000 => COMPRESSED_GZ,
        0x2000 => COMPRESSED_BZ2,
        _ => return Err(throw(interp, "BadMethodCallException", "Unknown compression type specified")),
    };
    Ok(Value::Bool(read(&info, |e| e.flags & mask != 0)))
}

pub fn get_crc32(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    let (is_dir, checked, crc) = read(&info, |e| (e.is_dir, e.is_crc_checked, e.crc32));
    if is_dir {
        let why = "Phar entry is a directory, does not have a CRC";
        return Err(throw(interp, "BadMethodCallException", why));
    }
    if !checked {
        return Err(throw(interp, "BadMethodCallException", "Phar entry was not CRC checked"));
    }
    Ok(Value::Int(i64::from(crc)))
}

pub fn is_crc_checked(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    Ok(Value::Bool(read(&info, |e| e.is_crc_checked)))
}

pub fn get_phar_flags(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    Ok(Value::Int(read(&info, |e| i64::from(e.flags & !(PERMISSIONS | COMPRESSION)))))
}

pub fn chmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let permissions = args.int(0) as u32 & PERMISSIONS;
    let info = info(interp, args)?;
    if info.implied {
        let why = format!(
            "Phar entry \"{}\" is a temporary directory (not an actual entry in the archive), cannot chmod",
            show(&info.name)
        );
        return Err(throw(interp, "BadMethodCallException", why));
    }
    if !may_change(interp, &info) {
        let why = format!(
            "Cannot modify permissions for file \"{}\" in phar \"{}\", write operations are prohibited",
            show(&info.name),
            show(&info.handle.borrow().fname)
        );
        return Err(throw(interp, "PharException", why));
    }
    change(interp, &info, |e| e.flags = (e.flags & !PERMISSIONS) | permissions)?;
    Ok(Value::Null)
}

pub fn has_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    Ok(Value::Bool(read(&info, |e| e.metadata.is_set())))
}

pub fn get_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.non_null(0);
    let info = info(interp, args)?;
    let metadata = read(&info, |e| e.metadata.clone());
    metadata_value(interp, metadata, options, "PharFileInfo::getMetadata")
}

/// Throws unless the entry can have its metadata changed.
fn metadata_writable(interp: &Interp, info: &Info, verb: &str) -> Result<()> {
    if !may_change(interp, info) {
        let why = "Write operations disabled by the php.ini setting phar.readonly";
        return Err(throw(interp, "BadMethodCallException", why));
    }
    if info.implied {
        let why =
            format!("Phar entry is a temporary directory (not an actual entry in the archive), cannot {verb} metadata");
        return Err(throw(interp, "BadMethodCallException", why));
    }
    Ok(())
}

pub fn set_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let info = info(interp, args)?;
    metadata_writable(interp, &info, "set")?;
    let metadata = new_metadata(interp, value)?;
    let mut old = Metadata::default();
    change(interp, &info, |e| old = std::mem::replace(&mut e.metadata, metadata))?;
    Ok(Value::Null)
}

pub fn del_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    metadata_writable(interp, &info, "delete")?;
    if read(&info, |e| e.metadata.is_set()) {
        let mut old = Metadata::default();
        change(interp, &info, |e| old = std::mem::take(&mut e.metadata))?;
    }
    Ok(Value::Bool(true))
}

pub fn get_content(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    let phar = show(&info.handle.borrow().fname).into_owned();
    let name = show(&info.name);
    if read(&info, |e| e.is_dir) {
        let why = format!("phar error: Cannot retrieve contents, \"{name}\" in phar \"{phar}\" is a directory");
        return Err(throw(interp, "BadMethodCallException", why));
    }
    // A mounted file that is shut out has a message of its own.
    if let Some(outside) = info.handle.borrow().mounted_outside(&info.name)
        && basedir::checked(interp, "PharFileInfo::getContent", outside)?.is_none()
    {
        let why = format!("phar error: Cannot retrieve contents of \"{name}\" in phar \"{phar}\"");
        return Err(throw(interp, "BadMethodCallException", why));
    }
    entry::check_content(interp, &info.handle, &info.name)
        .and_then(|()| entry::content(interp, &info.handle.borrow(), &info.name))
        .map(Value::str)
        .map_err(|why| {
            let why = format!("phar error: Cannot retrieve contents, \"{name}\" in phar \"{phar}\": {why}");
            throw(interp, "BadMethodCallException", why)
        })
}

pub fn compress(interp: &Interp, args: &mut Args) -> Result<Value> {
    let method = args.int(0);
    let info = info(interp, args)?;
    let fail = |why: &str| throw(interp, "BadMethodCallException", why);
    if info.handle.borrow().is_tar {
        return Err(fail("Cannot compress with Gzip compression, not possible with tar-based phar archives"));
    }
    if read(&info, |e| e.is_dir) {
        return Err(fail("Phar entry is a directory, cannot set compression"));
    }
    if !may_change(interp, &info) {
        return Err(fail("Phar is readonly, cannot change compression"));
    }
    let current = read(&info, |e| e.compression());
    match method {
        0x1000 if current == COMPRESSED_GZ => return Ok(Value::Bool(true)),
        0x1000 if current == COMPRESSED_BZ2 && !HAS_BZ2 => {
            return Err(fail(
                "Cannot compress with gzip compression, file is already compressed with bzip2 compression and bz2 extension is not enabled, cannot decompress",
            ));
        }
        0x1000 => {}
        0x2000 if current == COMPRESSED_BZ2 => return Ok(Value::Bool(true)),
        0x2000 if HAS_BZ2 => {}
        0x2000 => return Err(fail("Cannot compress with bzip2 compression, bz2 extension is not enabled")),
        _ => return Err(fail("Unknown compression type specified")),
    }
    let flags = if method == 0x2000 { COMPRESSED_BZ2 } else { COMPRESSED_GZ };
    change(interp, &info, |e| e.flags = (e.flags & !COMPRESSION) | flags)?;
    Ok(Value::Bool(true))
}

pub fn decompress(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = info(interp, args)?;
    let fail = |why: &str| throw(interp, "BadMethodCallException", why);
    if read(&info, |e| e.is_dir) {
        return Err(fail("Phar entry is a directory, cannot set compression"));
    }
    let current = read(&info, |e| e.compression());
    if current == 0 {
        return Ok(Value::Bool(true));
    }
    if !may_change(interp, &info) {
        return Err(fail("Phar is readonly, cannot decompress"));
    }
    if current == COMPRESSED_BZ2 && !HAS_BZ2 {
        return Err(fail("Cannot decompress Bzip2-compressed file, bz2 extension is not enabled"));
    }
    change(interp, &info, |e| e.flags &= !COMPRESSION)?;
    Ok(Value::Bool(true))
}
