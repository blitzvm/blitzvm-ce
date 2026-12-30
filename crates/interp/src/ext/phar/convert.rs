//! Making a new archive of another format or compression from one.
//! Follows php-src 8.6 ext/phar/phar_object.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::classes::{archive, throw, writable};
use super::names;
use super::registry::{detect_extension, flush, phars, readonly, Extension, Handle};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Phar,
    Tar,
    Zip,
}

fn format_of(archive: &Archive) -> Format {
    if archive.is_tar {
        Format::Tar
    } else if archive.is_zip {
        Format::Zip
    } else {
        Format::Phar
    }
}

/// The extensions a new name replaces.
const EXTENSIONS: [&[u8]; 12] = [
    b".phar.tar.bz2",
    b".phar.tar.gz",
    b".phar.php",
    b".phar.bz2",
    b".phar.zip",
    b".phar.tar",
    b".phar.gz",
    b".tar.bz2",
    b".tar.gz",
    b".phar",
    b".tar",
    b".zip",
];

/// The path of the new archive: the old one with another extension.
fn new_path(old: &[u8], extension: &[u8]) -> Vec<u8> {
    let at = old.iter().rposition(|&b| b == b'/').map_or(0, |at| at + 1);
    let (directory, name) = old.split_at(at);
    let known = EXTENSIONS.iter().find(|e| name.len() > e.len() && name.ends_with(e));
    let stem = match known {
        Some(extension) => &name[..name.len() - extension.len()],
        None => &name[..name.iter().rposition(|&b| b == b'.').unwrap_or(name.len())],
    };
    let extension = extension.strip_prefix(b".").unwrap_or(extension);
    [directory, stem, b".", extension].concat()
}

/// A copy of the archive in the other format, not yet named.
fn copy_of(interp: &Interp, source: &Handle, format: Format, flags: u32, is_data: bool) -> Result<Archive> {
    let source = source.borrow();
    let mut archive = Archive::new(source.fname.clone());
    archive.flags = flags;
    archive.is_data = is_data && format != Format::Phar;
    archive.is_tar = format == Format::Tar;
    archive.is_zip = format == Format::Zip;
    archive.temporary_alias = source.temporary_alias;
    archive.alias = source.alias.clone();
    archive.metadata = source.metadata.clone();
    archive.is_writeable = true;
    archive.is_modified = true;
    for (name, entry) in &source.manifest {
        let mut copy = entry.clone();
        if copy.link.is_none() && !copy.is_mounted() && !copy.is_dir {
            let content = source.content(name).map_err(|why| {
                let why = format!(
                    "Cannot convert phar archive \"{}\", unable to open entry \"{}\" contents: {why}",
                    show(&source.fname),
                    show(name)
                );
                throw(interp, "UnexpectedValueException", why)
            })?;
            copy.crc32 = crc32(&content);
            copy.set_data(content);
        }
        copy.is_modified = true;
        copy.tar_type = match (archive.is_tar, copy.is_dir) {
            (false, _) => 0,
            (true, false) => TAR_FILE,
            (true, true) => TAR_DIR,
        };
        archive.add_virtual_dirs(name);
        archive.manifest.insert(name.clone(), copy);
    }
    Ok(archive)
}

/// Names the copy, writes it and makes the object for it.
fn finish(interp: &Interp, mut archive: Archive, extension: Option<Vec<u8>>) -> Result<Value> {
    let fail = |why: String| throw(interp, "BadMethodCallException", why);
    let old = archive.fname.clone();
    let extension = match extension {
        Some(extension) => {
            if names::check_path(&extension).is_err() {
                let kind = if archive.is_data { "data phar" } else { "phar" };
                return Err(fail(format!(
                    "{kind} converted from \"{}\" has invalid extension {}",
                    show(&old),
                    show(&extension)
                )));
            }
            extension
        }
        None => {
            let prefix = if archive.is_data { "" } else { "phar." };
            let whole = match archive.flags & WHOLE_COMPRESSION {
                WHOLE_GZ => ".gz",
                WHOLE_BZ2 => ".bz2",
                _ => "",
            };
            match format_of(&archive) {
                Format::Zip => format!("{prefix}zip"),
                Format::Tar => format!("{prefix}tar{whole}"),
                Format::Phar => format!("phar{whole}"),
            }
            .into_bytes()
        }
    };
    let path = new_path(&old, &extension);
    let phars = phars(interp);
    let taken = || {
        fail(format!(
            "Unable to add newly converted phar \"{}\" to the list of phars, a phar with that name already exists",
            show(&path)
        ))
    };
    let existing = phars.by_path(&path);
    if existing.is_some() && !(path == old && archive.manifest.is_empty()) {
        return Err(taken());
    }
    if std::fs::metadata(crate::include::os_path(&path)).is_ok() {
        return Err(fail(format!("phar \"{}\" exists and must be unlinked prior to conversion", show(&path))));
    }
    let executable = u8::from(!archive.is_data);
    if !matches!(detect_extension(&phars, &path, executable, 1, true), Extension::Found(..)) {
        let kind = if archive.is_data { "data phar" } else { "phar" };
        return Err(fail(format!(
            "{kind} \"{}\" has invalid extension {}",
            show(&path),
            show(extension.strip_prefix(b".").unwrap_or(&extension))
        )));
    }
    archive.fname = path.clone();
    // The new archive is known by its own path until it is given a name.
    // Only an archive that was given an alias has one afterwards, its path;
    // a data archive never does.
    let is_data = archive.is_data;
    let named = !is_data && !archive.temporary_alias && !archive.alias.is_empty();
    archive.alias = if named { path.clone() } else { Default::default() };
    archive.temporary_alias = true;
    let handle = Rc::new(RefCell::new(archive));
    phars.register(handle.clone());
    if named {
        phars.set_alias(&path, &path);
    }
    if let Err(why) = flush(interp, &handle, None, true)? {
        phars.forget(&path);
        return Err(fail(why));
    }
    drop(handle);
    let class = if is_data { "PharData" } else { "Phar" };
    let class = interp.autoload_class(class.as_bytes())?;
    let Some(class) = class else { return Ok(Value::Null) };
    interp.construct(&class, vec![Value::str(path)]).map(Value::Object)
}

fn convert(interp: &Interp, source: &Handle, format: Format, flags: u32, is_data: bool, extension: Option<Vec<u8>>) -> Result<Value> {
    let copy = copy_of(interp, source, format, flags, is_data)?;
    finish(interp, copy, extension)
}

/// The compression a `Phar::` constant asks for.
fn compression(interp: &Interp, method: i64, format: Format) -> Result<u32> {
    let fail = |why: &str| Err(throw(interp, "BadMethodCallException", why));
    match method {
        0 => Ok(0),
        0x1000 if format == Format::Zip => {
            fail("Cannot compress entire archive with gzip, zip archives do not support whole-archive compression")
        }
        0x1000 => Ok(WHOLE_GZ),
        0x2000 if format == Format::Zip => {
            fail("Cannot compress entire archive with bz2, zip archives do not support whole-archive compression")
        }
        0x2000 if HAS_BZ2 => Ok(WHOLE_BZ2),
        0x2000 => fail("Cannot compress entire archive with bz2, enable ext/bz2 in php.ini"),
        _ => fail("Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2"),
    }
}

fn text(interp: &Interp, value: Option<Value>) -> Result<Option<Vec<u8>>> {
    value.map(|v| Ok(interp.to_string(&v)?.to_vec())).transpose()
}

/// `convertToExecutable` and `convertToData`.
fn convert_to(interp: &Interp, args: &mut Args, to_data: bool) -> Result<Value> {
    let format = args.non_null(0).map(|v| blitz_runtime::convert::to_int(&v));
    let method = args.non_null(1).map(|v| blitz_runtime::convert::to_int(&v));
    let extension = text(interp, args.non_null(2))?;
    let source = archive(interp, args)?;
    if !to_data && readonly(interp) {
        let why = "Cannot write out executable phar archive, phar is read-only";
        return Err(throw(interp, "UnexpectedValueException", why));
    }
    let current = format_of(&source.borrow());
    let no_data = || throw(interp, "UnexpectedValueException", "Cannot write out data phar archive, use Phar::TAR or Phar::ZIP");
    let format = match format {
        None | Some(9021976 | 0) => {
            if to_data && current == Format::Phar {
                return Err(no_data());
            }
            current
        }
        Some(1) if to_data => return Err(no_data()),
        Some(1) => Format::Phar,
        Some(2) => Format::Tar,
        Some(3) => Format::Zip,
        Some(_) => {
            let choices = if to_data { "Phar::TAR or Phar::ZIP" } else { "Phar::PHAR, Phar::TAR or Phar::ZIP" };
            let why = format!("Unknown file format specified, please pass one of {choices}");
            return Err(throw(interp, "BadMethodCallException", why));
        }
    };
    let flags = match method {
        None | Some(9021976) => source.borrow().flags & WHOLE_COMPRESSION,
        Some(method) => compression(interp, method, format)?,
    };
    convert(interp, &source, format, flags, to_data, extension)
}

pub fn convert_to_executable(interp: &Interp, args: &mut Args) -> Result<Value> {
    convert_to(interp, args, false)
}

pub fn convert_to_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    convert_to(interp, args, true)
}

/// `compress` and `decompress` of a whole archive.
fn whole(interp: &Interp, args: &mut Args, method: Option<i64>, extension: Option<Value>) -> Result<Value> {
    let verb = if method.is_some() { "compress" } else { "decompress" };
    let extension = text(interp, extension)?;
    let source = archive(interp, args)?;
    writable(interp, &source, "UnexpectedValueException", &format!("Cannot {verb} phar archive, phar is read-only"))?;
    let format = format_of(&source.borrow());
    if format == Format::Zip {
        let why = format!("Cannot {verb} zip-based archives with whole-archive compression");
        return Err(throw(interp, "UnexpectedValueException", why));
    }
    let flags = match method {
        Some(method) => compression(interp, method, format)?,
        None => 0,
    };
    let is_data = source.borrow().is_data;
    convert(interp, &source, format, flags, is_data, extension)
}

pub fn compress(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (method, extension) = (args.int(0), args.non_null(1));
    whole(interp, args, Some(method), extension)
}

pub fn decompress(interp: &Interp, args: &mut Args) -> Result<Value> {
    let extension = args.non_null(0);
    whole(interp, args, None, extension)
}
