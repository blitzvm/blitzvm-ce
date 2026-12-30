//! The methods of `Phar` and `PharData`.
//! Follows php-src 8.6 ext/phar/phar_object.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::entry;
use super::names::{self, is_phar};
use crate::ext::standard::file::{check_path, Stream};
use super::registry::{self, detect_extension, flush, phars, readonly, Extension, Handle};
use super::signature;
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Value};
use std::rc::Rc;

/// What a `Phar` object holds.
pub struct Opened(pub Handle);

pub fn throw(interp: &Interp, class: &str, message: impl AsRef<str>) -> crate::control::Unwind {
    interp.throw_new(class, message.as_ref())
}

pub fn this(interp: &Interp, args: &Args) -> Result<Object> {
    args.this.clone().ok_or_else(|| interp.error("Using $this when not in object context"))
}

/// The archive behind `$this`.
pub fn archive(interp: &Interp, args: &Args) -> Result<Handle> {
    this(interp, args)?.internal::<Opened>().map(|o| o.0.clone()).ok_or_else(|| {
        throw(interp, "BadMethodCallException", "Cannot call method on an uninitialized Phar object")
    })
}

/// Throws unless the archive may be changed.
pub fn writable(interp: &Interp, handle: &Handle, class: &str, message: &str) -> Result<()> {
    if readonly(interp) && !handle.borrow().is_data {
        return Err(throw(interp, class, message));
    }
    Ok(())
}

/// Writes the archive and throws what stands in the way.
pub fn save(interp: &Interp, handle: &Handle, class: &str) -> Result<()> {
    flush(interp, handle, None, false)?.map_err(|why| throw(interp, class, why))
}

/// Opens the archive a new object is for and gives the URL the directory
/// iterator is to walk.
pub fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    if object.internal::<Opened>().is_some() {
        return Err(throw(interp, "BadMethodCallException", "Cannot call constructor twice"));
    }
    let name = args.str(0).to_vec();
    let alias = args.non_null(1).map(|v| interp.to_string(&v)).transpose()?;
    let format = args.int_or(2, 0);
    let is_data = interp.instance_of_name(object.class_id(), b"PharData");
    let (fname, inside) = match registry::split(&phars(interp), &name, u8::from(!is_data), 2) {
        Ok((fname, inside)) => (fname, Some(inside)),
        Err(_) => (name, None),
    };
    // Too long for the file system, and PHP has no reason to give.
    if fname.len() >= 4096 {
        return Err(throw(interp, "UnexpectedValueException", "Phar creation or opening failed"));
    }
    let handle = registry::open_or_create(interp, &fname, alias.as_deref().map(Vec::as_slice), is_data)?
        .map_err(|why| throw(interp, "UnexpectedValueException", why))?;
    let mut archive = handle.borrow_mut();
    if is_data && archive.is_tar && archive.is_brandnew && format == 3 {
        archive.is_zip = true;
        archive.is_tar = false;
    }
    if is_data != archive.is_data {
        let message = if is_data {
            "PharData class can only be used for non-executable tar and zip archives"
        } else {
            "Phar class can only be used for executable tar and zip archives"
        };
        return Err(throw(interp, "UnexpectedValueException", message));
    }
    let mut url = [b"phar://".as_slice(), &archive.fname].concat();
    url.extend(inside.unwrap_or_default());
    drop(archive);
    object.set_internal(Rc::new(Opened(handle)));
    Ok(Value::str(url))
}

pub fn count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let count = handle.borrow().manifest.len();
    Ok(Value::Int(count as i64))
}

pub fn get_alias(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let alias = handle.borrow().alias.clone();
    Ok(if alias.is_empty() { Value::Null } else { Value::str(alias) })
}

pub fn get_path(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let fname = handle.borrow().fname.clone();
    Ok(Value::str(fname))
}

pub fn get_version(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let version = handle.borrow().version.clone();
    Ok(Value::str(version.into_bytes()))
}

pub fn get_stub(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let archive = handle.borrow();
    let stub = if archive.is_tar || archive.is_zip {
        if archive.manifest.contains_key(b".phar/stub.php".as_slice()) {
            super::entry::content(interp, &archive, b".phar/stub.php").map_err(|why| throw(interp, "RuntimeException", why))?
        } else {
            Vec::new()
        }
    } else {
        archive
            .file
            .get(..archive.halt_offset)
            .ok_or_else(|| throw(interp, "RuntimeException", "Unable to read stub"))?
            .to_vec()
    };
    Ok(Value::str(stub))
}

pub fn is_file_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let archive = handle.borrow();
    Ok(Value::Bool(match args.int(0) {
        2 => archive.is_tar,
        3 => archive.is_zip,
        1 => !archive.is_tar && !archive.is_zip,
        _ => return Err(throw(interp, "PharException", "Unknown file format specified")),
    }))
}

pub fn is_compressed(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let flags = handle.borrow().flags;
    Ok(if flags & WHOLE_GZ != 0 {
        Value::Int(i64::from(COMPRESSED_GZ))
    } else if flags & WHOLE_BZ2 != 0 {
        Value::Int(i64::from(COMPRESSED_BZ2))
    } else {
        Value::Bool(false)
    })
}

pub fn is_writable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let archive = handle.borrow();
    Ok(Value::Bool(archive.is_writeable
        && match std::fs::metadata(crate::include::os_path(&archive.fname)) {
            Ok(meta) => !meta.permissions().readonly(),
            Err(_) => archive.is_brandnew,
        }))
}

pub fn delete(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    let handle = archive(interp, args)?;
    writable(interp, &handle, "UnexpectedValueException", "Cannot write out phar archive, phar is read-only")?;
    {
        let mut archive = handle.borrow_mut();
        if archive.manifest.shift_remove(&name).is_none() {
            let why = format!("Entry {} does not exist and cannot be deleted", show(&name));
            return Err(throw(interp, "BadMethodCallException", why));
        }
        archive.is_modified = true;
    }
    save(interp, &handle, "PharException")?;
    Ok(Value::Bool(true))
}

pub fn set_alias(interp: &Interp, args: &mut Args) -> Result<Value> {
    let alias = args.str(0).to_vec();
    let handle = archive(interp, args)?;
    writable(interp, &handle, "UnexpectedValueException", "Cannot write out phar archive, phar is read-only")?;
    let (fname, old, temporary) = {
        let archive = handle.borrow();
        if archive.is_data {
            let kind = if archive.is_tar { "tar" } else { "zip" };
            let why = format!("A Phar alias cannot be set in a plain {kind} archive");
            return Err(throw(interp, "UnexpectedValueException", why));
        }
        if archive.alias == alias {
            return Ok(Value::Bool(true));
        }
        (archive.fname.clone(), archive.alias.clone(), archive.temporary_alias)
    };
    let phars = phars(interp);
    if let Some(other) = phars.by_alias(&alias) {
        let used_by = other.borrow().fname.clone();
        drop(other);
        if !phars.free_alias(&alias) {
            let why = format!(
                "alias \"{}\" is already used for archive \"{}\" and cannot be used for other archives",
                show(&alias),
                show(&used_by)
            );
            return Err(throw(interp, "PharException", why));
        }
    } else if !names::is_valid_alias(&alias) {
        let why = format!("Invalid alias \"{}\" specified for phar \"{}\"", show(&alias), show(&fname));
        return Err(throw(interp, "UnexpectedValueException", why));
    }
    {
        let mut archive = handle.borrow_mut();
        archive.alias = alias.clone();
        archive.temporary_alias = false;
    }
    if let Err(why) = flush(interp, &handle, None, false)? {
        let mut archive = handle.borrow_mut();
        archive.alias = old;
        archive.temporary_alias = temporary;
        return Err(throw(interp, "PharException", why));
    }
    phars.remove_alias(&old);
    phars.set_alias(&alias, &fname);
    Ok(Value::Bool(true))
}

pub fn start_buffering(interp: &Interp, args: &mut Args) -> Result<Value> {
    archive(interp, args)?.borrow_mut().do_not_flush = true;
    Ok(Value::Null)
}

pub fn is_buffering(interp: &Interp, args: &mut Args) -> Result<Value> {
    let buffering = archive(interp, args)?.borrow().do_not_flush;
    Ok(Value::Bool(buffering))
}

pub fn stop_buffering(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    writable(interp, &handle, "UnexpectedValueException", "Cannot write out phar archive, phar is read-only")?;
    handle.borrow_mut().do_not_flush = false;
    save(interp, &handle, "PharException")?;
    Ok(Value::Null)
}

fn plain_stub(interp: &Interp, handle: &Handle) -> Result<()> {
    let archive = handle.borrow();
    if archive.is_data {
        let kind = if archive.is_tar { "tar" } else { "zip" };
        let why = format!("A Phar stub cannot be set in a plain {kind} archive");
        return Err(throw(interp, "UnexpectedValueException", why));
    }
    Ok(())
}

pub fn set_stub(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    writable(interp, &handle, "UnexpectedValueException", "Cannot change stub, phar is read-only")?;
    plain_stub(interp, &handle)?;
    let stub = match args.get(0) {
        Value::Resource(_) => {
            let function = args.function.name.clone();
            interp.deprecated(format!("Calling {function}(resource $stub, int $length) is deprecated"))?;
            let length = args.int_or(1, -1);
            let length = if length > 0 { length as usize } else { usize::MAX };
            read_resource(interp, args, 0, length)?
        }
        value @ Value::Array(_) => {
            let why = format!("Phar::setStub(): Argument #1 ($stub) must be of type string, {} given", value.type_name());
            return Err(throw(interp, "TypeError", why));
        }
        value => interp.to_string(&value)?.to_vec(),
    };
    flush(interp, &handle, Some(&stub), false)?.map_err(|why| throw(interp, "PharException", why))?;
    Ok(Value::Bool(true))
}

/// What is left of the stream passed as an argument.
fn read_resource(interp: &Interp, args: &mut Args, index: usize, length: usize) -> Result<Vec<u8>> {
    let function = args.function.name.clone();
    let resource = args.resource(index);
    let data = crate::ext::standard::file::with_stream(interp, &function, "stub", resource, |stream| {
        stream.read_through(interp, length)
    })?;
    Ok(data.unwrap_or_default())
}

pub fn set_default_stub(interp: &Interp, args: &mut Args) -> Result<Value> {
    let index = args.non_null(0).map(|v| interp.to_string(&v)).transpose()?;
    let web = args.non_null(1).map(|v| interp.to_string(&v)).transpose()?;
    let handle = archive(interp, args)?;
    plain_stub(interp, &handle)?;
    let zipped = {
        let archive = handle.borrow();
        archive.is_tar || archive.is_zip
    };
    if zipped && (index.is_some() || web.is_some()) {
        let (number, name) = if index.is_some() { (1, "index") } else { (2, "webIndex") };
        let function = args.function.name.clone();
        let why = format!(
            "{function}(): Argument #{number} (${name}) must be null for a tar- or zip-based phar stub, string given"
        );
        return Err(throw(interp, "ValueError", why));
    }
    if readonly(interp) {
        return Err(throw(interp, "UnexpectedValueException", "Cannot change stub: phar.readonly=1"));
    }
    let stub = if zipped {
        None
    } else {
        Some(
            super::format::default_stub(index.as_deref().map(Vec::as_slice), web.as_deref().map(Vec::as_slice))
                .map_err(|why| throw(interp, "UnexpectedValueException", why))?,
        )
    };
    flush(interp, &handle, stub.as_deref(), true)?.map_err(|why| throw(interp, "PharException", why))?;
    Ok(Value::Bool(true))
}

pub fn set_signature_algorithm(interp: &Interp, args: &mut Args) -> Result<Value> {
    let kind = args.int(0);
    let key = args.non_null(1).map(|v| interp.to_string(&v)).transpose()?;
    let handle = archive(interp, args)?;
    writable(interp, &handle, "UnexpectedValueException", "Cannot set signature algorithm, phar is read-only")?;
    let kind = u32::try_from(kind).ok().filter(|&kind| signature::name(kind).is_some());
    let Some(kind) = kind else {
        return Err(throw(interp, "UnexpectedValueException", "Unknown signature algorithm specified"));
    };
    {
        let mut archive = handle.borrow_mut();
        archive.sig_flags = kind;
        archive.is_modified = true;
        archive.private_key = key.map(|k| k.to_vec()).unwrap_or_default();
    }
    save(interp, &handle, "PharException")?;
    Ok(Value::Null)
}

pub fn get_signature(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    let archive = handle.borrow();
    let Some(hash) = &archive.signature else { return Ok(Value::Bool(false)) };
    let kind = signature::name(archive.sig_flags)
        .map_or_else(|| format!("Unknown ({})", archive.sig_flags), str::to_string);
    let mut out = Array::new();
    out.set_str("hash", Value::str(hash.clone().into_bytes()));
    out.set_str("hash_type", Value::str(kind.into_bytes()));
    Ok(Value::array(out))
}

pub fn get_modified(interp: &Interp, args: &mut Args) -> Result<Value> {
    let modified = archive(interp, args)?.borrow().is_modified;
    Ok(Value::Bool(modified))
}

pub fn compress_files(interp: &Interp, args: &mut Args) -> Result<Value> {
    let method = args.int(0);
    let handle = archive(interp, args)?;
    writable(interp, &handle, "BadMethodCallException", "Phar is readonly, cannot change compression")?;
    let flags = match method {
        0x1000 => COMPRESSED_GZ,
        0x2000 if HAS_BZ2 => COMPRESSED_BZ2,
        0x2000 => {
            let why = "Cannot compress files within archive with bz2, enable ext/bz2 in php.ini";
            return Err(throw(interp, "BadMethodCallException", why));
        }
        _ => {
            let why = "Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2";
            return Err(throw(interp, "BadMethodCallException", why));
        }
    };
    if handle.borrow().is_tar {
        let why = "Cannot compress with Gzip compression, tar archives cannot compress individual files, use compress() to compress the whole archive";
        return Err(throw(interp, "BadMethodCallException", why));
    }
    let bzip2 = match flags {
        COMPRESSED_GZ => "Cannot compress all files as Gzip, some are compressed as bzip2 and cannot be decompressed",
        _ => "Cannot compress all files as Bzip2, some are compressed as gzip and cannot be decompressed",
    };
    recompress(interp, &handle, flags, bzip2)?;
    Ok(Value::Null)
}

pub fn decompress_files(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    writable(interp, &handle, "BadMethodCallException", "Phar is readonly, cannot change compression")?;
    let bzip2 = "Cannot decompress all files, some are compressed as bzip2 or gzip and cannot be decompressed";
    if !HAS_BZ2 && handle.borrow().manifest.values().any(|e| e.compression() == COMPRESSED_BZ2) {
        return Err(throw(interp, "BadMethodCallException", bzip2));
    }
    if !handle.borrow().is_tar {
        recompress(interp, &handle, 0, bzip2)?;
    }
    Ok(Value::Bool(true))
}

/// Gives every file the same compression and writes the archive.
fn recompress(interp: &Interp, handle: &Handle, flags: u32, bzip2: &str) -> Result<()> {
    if !HAS_BZ2 && handle.borrow().manifest.values().any(|e| e.compression() == COMPRESSED_BZ2) {
        return Err(throw(interp, "BadMethodCallException", bzip2));
    }
    {
        let mut archive = handle.borrow_mut();
        for entry in archive.manifest.values_mut() {
            if entry.compression() != flags {
                entry.flags = (entry.flags & !COMPRESSION) | flags;
                entry.is_modified = true;
            }
        }
        archive.is_modified = true;
    }
    save(interp, handle, "BadMethodCallException")
}

pub fn copy(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (from, to) = (args.str(0).to_vec(), args.str(1).to_vec());
    let handle = archive(interp, args)?;
    let (old, new) = (show(&from), show(&to));
    let fname = show(&handle.borrow().fname).into_owned();
    let fail = |why: String| throw(interp, "UnexpectedValueException", why);
    if readonly(interp) && !handle.borrow().is_data {
        return Err(fail(format!("Cannot copy \"{old}\" to \"{new}\", phar is read-only")));
    }
    let refused = |why: &str| fail(format!("file \"{old}\" cannot be copied to file \"{new}\", {why} {fname}"));
    if names::is_magic(&from) {
        return Err(refused("cannot copy Phar meta-file in"));
    }
    if names::is_magic(&to) {
        return Err(refused("cannot copy to Phar meta-file in"));
    }
    {
        let mut archive = handle.borrow_mut();
        let Some(entry) = archive.manifest.get(&from) else { return Err(refused("file does not exist in")) };
        if archive.manifest.contains_key(&to) {
            return Err(refused("file must not already exist in phar"));
        }
        let mut entry = entry.clone();
        let target = names::check_path(&to).map_err(|why| {
            fail(format!(
                "file \"{new}\" contains invalid characters {why}, cannot be copied from \"{old}\" in phar {fname}"
            ))
        })?;
        entry.is_modified = true;
        archive.add_virtual_dirs(target);
        archive.manifest.insert(target.to_vec(), entry);
        archive.is_modified = true;
    }
    save(interp, &handle, "PharException")?;
    Ok(Value::Bool(true))
}

/// `offsetExists`; `directories` says whether implied directories count.
pub fn exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    let directories = args.bool(1);
    let handle = archive(interp, args)?;
    let archive = handle.borrow();
    Ok(Value::Bool(if archive.manifest.contains_key(&name) {
        !names::is_magic(&name)
    } else {
        directories && archive.virtual_dirs.contains(&name)
    }))
}

/// The URL `offsetGet` makes its object for.
pub fn url_of(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    let handle = archive(interp, args)?;
    let fname = handle.borrow().fname.clone();
    let shown = show(&name);
    let fail = |why: String| throw(interp, "BadMethodCallException", why);
    match entry::find(interp, &handle, &name, 1, false) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(fail(format!("Entry {shown} does not exist"))),
        Err(why) => return Err(fail(format!("Entry {shown} does not exist, {why}"))),
    }
    if name == b".phar/stub.php" {
        return Err(fail(format!("Cannot get stub \".phar/stub.php\" directly in phar \"{}\", use getStub", show(&fname))));
    }
    if name == b".phar/alias.txt" {
        return Err(fail(format!(
            "Cannot get alias \".phar/alias.txt\" directly in phar \"{}\", use getAlias",
            show(&fname)
        )));
    }
    if names::is_magic(&name) {
        return Err(fail("Cannot directly get any files or directories in magic \".phar\" directory".to_string()));
    }
    Ok(Value::str([b"phar://".as_slice(), &fname, b"/", &name].concat()))
}

/// Creates or replaces a file. `mode` is the permissions of the file it was
/// read from.
pub fn put(interp: &Interp, handle: &Handle, name: &[u8], data: Vec<u8>, mode: Option<u32>) -> Result<()> {
    let shown = show(name);
    let missing = format!("Entry {shown} does not exist and cannot be created");
    let path = entry::open_or_create(interp, handle, name, b"w+b", false, true).map_err(|why| {
        let why = if why.is_empty() { missing } else { format!("{missing}: {why}") };
        throw(interp, "BadMethodCallException", why)
    })?;
    let mut archive = handle.borrow_mut();
    if let Some(entry) = archive.manifest.get_mut(&path) {
        if !entry.is_dir {
            entry.set_data(data);
        }
        match mode {
            Some(mode) => entry.flags = (entry.flags & !PERMISSIONS) | (mode & PERMISSIONS),
            None => entry.flags &= !umask(),
        }
    }
    Ok(())
}

fn umask() -> u32 {
    use rustix::fs::Mode;
    let old = rustix::process::umask(Mode::from_raw_mode(0o077));
    rustix::process::umask(old);
    old.as_raw_mode() & PERMISSIONS
}

fn add_file_contents(interp: &Interp, handle: &Handle, name: &[u8], data: Vec<u8>, mode: Option<u32>) -> Result<()> {
    if names::is_magic(name) {
        let why = "Cannot create any files in magic \".phar\" directory";
        return Err(throw(interp, "BadMethodCallException", why));
    }
    put(interp, handle, name, data, mode)?;
    save(interp, handle, "PharException")
}

/// A name may not hold a null byte.
fn no_nulls(interp: &Interp, args: &Args, parameter: &str) -> Result<()> {
    if let value @ Value::Array(_) = args.get(0) {
        let function = &args.function.name;
        let why = format!("{function}(): Argument #1 (${parameter}) must be of type string, {} given", value.type_name());
        return Err(throw(interp, "TypeError", why));
    }
    check_path(interp, &args.function.name, 1, parameter, &args.str(0))
}

pub fn offset_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    no_nulls(interp, args, "localName")?;
    let name = args.str(0).to_vec();
    let handle = archive(interp, args)?;
    let data = match args.get(1) {
        Value::Resource(_) => read_resource(interp, args, 1, usize::MAX)?,
        value => interp.to_string(&value)?.to_vec(),
    };
    writable(interp, &handle, "BadMethodCallException", "Write operations disabled by the php.ini setting phar.readonly")?;
    let fname = show(&handle.borrow().fname).into_owned();
    let magic = if name == b".phar/stub.php" {
        Some(format!("Cannot set stub \".phar/stub.php\" directly in phar \"{fname}\", use setStub"))
    } else if name == b".phar/alias.txt" {
        Some(format!("Cannot set alias \".phar/alias.txt\" directly in phar \"{fname}\", use setAlias"))
    } else {
        names::is_magic(&name).then(|| "Cannot set any files or directories in magic \".phar\" directory".to_string())
    };
    if let Some(why) = magic {
        return Err(throw(interp, "BadMethodCallException", why));
    }
    add_file_contents(interp, &handle, &name, data, None)?;
    Ok(Value::Null)
}

pub fn offset_unset(interp: &Interp, args: &mut Args) -> Result<Value> {
    no_nulls(interp, args, "localName")?;
    let name = args.str(0).to_vec();
    let handle = archive(interp, args)?;
    writable(interp, &handle, "BadMethodCallException", "Write operations disabled by the php.ini setting phar.readonly")?;
    let removed = handle.borrow_mut().manifest.shift_remove(&name).is_some();
    if removed {
        save(interp, &handle, "PharException")?;
    }
    Ok(Value::Null)
}

pub fn add_from_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    no_nulls(interp, args, "localName")?;
    let (name, data) = (args.str(0).to_vec(), args.str(1).to_vec());
    let handle = archive(interp, args)?;
    add_file_contents(interp, &handle, &name, data.to_vec(), None)?;
    Ok(Value::Null)
}

/// Reads a file from outside, through whatever wrapper its name asks for.
pub fn read_file(interp: &Interp, name: &[u8]) -> Result<Option<(Vec<u8>, Option<u32>)>> {
    Ok(open_file(interp, name)?.map(|(data, mode, mut source)| {
        source.close(interp);
        (data, mode)
    }))
}

/// The same, with the stream still open: an entry being read cannot be
/// written over.
fn open_file(interp: &Interp, name: &[u8]) -> Result<Option<(Vec<u8>, Option<u32>, Stream)>> {
    let opened = interp.silenced(|| {
        crate::ext::standard::file::open_with_context(interp, "fopen", name, b"rb", false, &Value::Null)
    })?;
    let Some(mut stream) = opened else { return Ok(None) };
    let data = stream.read_through(interp, usize::MAX).unwrap_or_default();
    let mode = if is_phar(name) {
        super::wrapper::status(interp, name)?.map(|status| status[2] as u32)
    } else {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(crate::include::os_path(name)).ok().map(|m| m.permissions().mode())
    };
    Ok(Some((data, mode, stream)))
}

pub fn add_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    no_nulls(interp, args, "filename")?;
    let file = args.str(0).to_vec();
    let name = args.non_null(1).map(|v| interp.to_string(&v)).transpose()?;
    let handle = archive(interp, args)?;
    let failed = format!("phar error: unable to open file \"{}\" to add to phar archive", show(&file));
    if !file.windows(3).any(|w| w == b"://")
        && !crate::ext::standard::file::basedir::allowed(interp, "Phar::addFile", &file)?
    {
        return Err(throw(interp, "RuntimeException", format!("{failed}, open_basedir restrictions prevent this")));
    }
    let Some((data, mode, mut source)) = open_file(interp, &file)? else {
        return Err(throw(interp, "RuntimeException", failed));
    };
    let name = name.map_or_else(|| file.to_vec(), |n| n.to_vec());
    let added = add_file_contents(interp, &handle, &name, data, mode);
    source.close(interp);
    added?;
    Ok(Value::Null)
}

/// Makes a directory entry.
pub fn add_empty_dir(interp: &Interp, args: &mut Args) -> Result<Value> {
    no_nulls(interp, args, "directory")?;
    let name = args.str(0).to_vec();
    let handle = archive(interp, args)?;
    if names::is_magic(&name) {
        let why = "Cannot create a directory in magic \".phar\" directory";
        return Err(throw(interp, "BadMethodCallException", why));
    }
    let failed = format!("Directory {} does not exist and cannot be created", show(&name));
    entry::open_or_create(interp, &handle, &name, b"w+b", true, true).map_err(|why| {
        let why = if why.is_empty() { failed } else { format!("{failed}: {why}") };
        throw(interp, "BadMethodCallException", why)
    })?;
    save(interp, &handle, "PharException")?;
    Ok(Value::Null)
}

/// What is shared by the metadata methods of archives and files.
pub fn metadata_value(interp: &Interp, metadata: Metadata, options: Option<Value>, method: &str) -> Result<Value> {
    if !metadata.is_set() {
        return Ok(Value::Null);
    }
    let options = match options {
        Some(Value::Array(options)) => (*options).clone(),
        _ => Array::new(),
    };
    if options.is_empty()
        && let Some(value) = metadata.value
    {
        return Ok(value);
    }
    let bytes = match &metadata.value {
        Some(value) if metadata.bytes.is_empty() => crate::ext::standard::serialize::serialize_value(interp, value)?,
        _ => metadata.bytes,
    };
    crate::ext::standard::serialize::unserialize_as(interp, &format!("{method}()"), &bytes, &options)
}

/// Serializes now, so that a value that cannot be stored throws here.
pub fn new_metadata(interp: &Interp, value: Value) -> Result<Metadata> {
    let bytes = crate::ext::standard::serialize::serialize_value(interp, &value)?;
    Ok(Metadata { bytes, value: Some(value) })
}

pub fn has_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let set = archive(interp, args)?.borrow().metadata.is_set();
    Ok(Value::Bool(set))
}

pub fn get_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.non_null(0);
    let metadata = archive(interp, args)?.borrow().metadata.clone();
    metadata_value(interp, metadata, options, "Phar::getMetadata")
}

pub fn set_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let handle = archive(interp, args)?;
    writable(interp, &handle, "BadMethodCallException", "Write operations disabled by the php.ini setting phar.readonly")?;
    let metadata = new_metadata(interp, value)?;
    let old = std::mem::replace(&mut handle.borrow_mut().metadata, metadata);
    drop(old);
    handle.borrow_mut().is_modified = true;
    save(interp, &handle, "PharException")?;
    Ok(Value::Null)
}

pub fn del_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let handle = archive(interp, args)?;
    writable(interp, &handle, "BadMethodCallException", "Write operations disabled by the php.ini setting phar.readonly")?;
    if handle.borrow().metadata.is_set() {
        let old = std::mem::take(&mut handle.borrow_mut().metadata);
        drop(old);
        handle.borrow_mut().is_modified = true;
        save(interp, &handle, "PharException")?;
    }
    Ok(Value::Bool(true))
}

/// The name of the running file.
fn running_file(interp: &Interp) -> Vec<u8> {
    interp.location().0.to_vec()
}

/// The archive the running file is inside.
fn running_archive(interp: &Interp) -> Option<Vec<u8>> {
    let file = running_file(interp);
    if !is_phar(&file) {
        return None;
    }
    registry::split(&phars(interp), &file, 2, 0).ok().map(|(arch, _)| arch)
}

pub fn running(interp: &Interp, args: &mut Args) -> Result<Value> {
    let url = args.non_null(0).is_none_or(|v| blitz_runtime::convert::to_bool(&v));
    Ok(Value::str(match running_archive(interp) {
        Some(arch) if url => [b"phar://".as_slice(), &arch].concat(),
        Some(arch) => arch,
        None => Vec::new(),
    }))
}

/// Loads the running file as an archive.
pub fn open_executed(interp: &Interp, alias: Option<&[u8]>) -> Result<()> {
    let fail = |why: String| throw(interp, "PharException", why);
    let file = running_file(interp);
    let phars = phars(interp);
    if phars.get(&file, alias).map_err(fail)?.is_some() {
        return Ok(());
    }
    let has_halt = std::fs::read(crate::include::os_path(&file)).is_ok_and(|data| super::format::find_halt(&data).is_some());
    if !has_halt {
        return Err(fail("__HALT_COMPILER(); must be declared in a phar".to_string()));
    }
    registry::open(interp, &file, alias)?.map_err(fail)?;
    Ok(())
}

pub fn map_phar(interp: &Interp, args: &mut Args) -> Result<Value> {
    let alias = args.non_null(0).map(|v| interp.to_string(&v)).transpose()?;
    open_executed(interp, alias.as_deref().map(Vec::as_slice))?;
    Ok(Value::Bool(true))
}

pub fn load_phar(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    let alias = args.non_null(1).map(|v| interp.to_string(&v)).transpose()?;
    registry::open(interp, &name, alias.as_deref().map(Vec::as_slice))?.map_err(|why| throw(interp, "PharException", why))?;
    Ok(Value::Bool(true))
}

pub fn mount(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (mut path, actual) = (args.str(0).to_vec(), args.str(1).to_vec());
    let file = running_file(interp);
    let phars = phars(interp);
    let fail = |why: String| throw(interp, "PharException", why);
    let arch = if let Some(arch) = running_archive(interp) {
        if is_phar(&path) {
            return Err(fail(format!(
                "Can only mount internal paths within a phar archive, use a relative path instead of \"{}\"",
                show(&path)
            )));
        }
        arch
    } else if phars.by_path(&file).is_some() {
        file
    } else if let Ok((arch, inside)) = registry::split(&phars, &path, 2, 0) {
        path = inside;
        arch
    } else {
        return Err(fail(format!("Mounting of {} to {} failed", show(&path), show(&actual))));
    };
    let Some(handle) = phars.by_path(&arch) else {
        return Err(fail(format!("{} is not a phar archive, cannot mount", show(&arch))));
    };
    if !entry::mount(interp, &handle, &actual, &path)? {
        return Err(fail(format!(
            "Mounting of {} to {} within phar {} failed",
            show(&path),
            show(&actual),
            show(&arch)
        )));
    }
    Ok(Value::Null)
}

pub fn unlink_archive(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    let fail = |why: String| throw(interp, "PharException", why);
    let shown = show(&name);
    if name.is_empty() {
        return Err(fail("Unknown phar archive \"\"".to_string()));
    }
    let handle = registry::open(interp, &name, None)?
        .map_err(|why| fail(format!("Unknown phar archive \"{shown}\": {why}")))?;
    if running_archive(interp).is_some_and(|arch| arch == *name) {
        return Err(fail(format!("phar archive \"{shown}\" cannot be unlinked from within itself")));
    }
    let fname = handle.borrow().fname.clone();
    drop(handle);
    let phars = phars(interp);
    if phars.in_use(&fname) {
        return Err(fail(format!(
            "phar archive \"{shown}\" has open file handles or objects.  fclose() all file handles, and unset() all objects prior to calling unlinkArchive()"
        )));
    }
    phars.forget(&fname);
    // As in PHP, nothing is said when the file cannot be removed.
    let _ = std::fs::remove_file(crate::include::os_path(&fname));
    Ok(Value::Bool(true))
}

pub fn create_default_stub(interp: &Interp, args: &mut Args) -> Result<Value> {
    let index = args.non_null(0).map(|v| interp.to_string(&v)).transpose()?;
    let web = args.non_null(1).map(|v| interp.to_string(&v)).transpose()?;
    let stub = super::format::default_stub(index.as_deref().map(Vec::as_slice), web.as_deref().map(Vec::as_slice))
        .map_err(|why| throw(interp, "PharException", why))?;
    Ok(Value::str(stub))
}

pub fn api_version(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::str(API_VERSION))
}

pub fn can_compress(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(HAS_BZ2 || args.int_or(0, 0) != i64::from(COMPRESSED_BZ2)))
}

pub fn can_write(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(!readonly(interp)))
}

fn names_list(names: &[&str]) -> Value {
    Value::array(Array::from_values(names.iter().map(|name| Value::str(name.as_bytes().to_vec()))))
}

pub fn supported_signatures(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(names_list(&["MD5", "SHA-1", "SHA-256", "SHA-512", "OpenSSL", "OpenSSL_SHA256", "OpenSSL_SHA512"]))
}

pub fn supported_compression(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(names_list(if HAS_BZ2 { &["GZ", "BZIP2"] } else { &["GZ"] }))
}

pub fn is_valid_phar_filename(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    let executable = args.len() < 2 || args.bool(1);
    let found = detect_extension(&phars(interp), &name, u8::from(executable), 2, true);
    Ok(Value::Bool(matches!(found, Extension::Found(..))))
}


pub fn intercept_file_funcs(interp: &Interp, _args: &mut Args) -> Result<Value> {
    phars(interp).intercept.set(true);
    Ok(Value::Null)
}

pub fn mung_server(interp: &Interp, args: &mut Args) -> Result<Value> {
    const EXPECTED: &str = "expecting an array of any of these strings: PHP_SELF, REQUEST_URI, SCRIPT_FILENAME, SCRIPT_NAME";
    let fail = |why: &str| throw(interp, "PharException", format!("{why}, {EXPECTED}"));
    let Value::Array(values) = args.get(0) else { return Ok(Value::Null) };
    if values.is_empty() {
        return Err(fail("No values passed to Phar::mungServer()"));
    }
    if values.len() > 4 {
        return Err(fail("Too many values passed to Phar::mungServer()"));
    }
    let phars = phars(interp);
    for value in values.values() {
        let Value::String(value) = value else { return Err(fail("Non-string value passed to Phar::mungServer()")) };
        let bit = match &value.to_vec()[..] {
            b"PHP_SELF" => 1,
            b"REQUEST_URI" => 2,
            b"SCRIPT_NAME" => 4,
            b"SCRIPT_FILENAME" => 8,
            _ => return Err(fail("Invalid value passed to Phar::mungServer()")),
        };
        phars.mung.set(phars.mung.get() | bit);
    }
    Ok(Value::Null)
}
