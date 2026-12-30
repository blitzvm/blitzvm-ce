//! Changing the file system: `unlink`, `rename`, `mkdir`, `touch` and so on.
//!
//! Follows `ext/standard/file.c`, `ext/standard/filestat.c`, `ext/standard/link.c` and `main/streams/plain_wrapper.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::basedir::{self, allowed};
use super::context;
use super::open::{check_path, include_path_search, local, open_with_context, os_path};
use super::stream::{reason, Stream, CHUNK};
use super::userstream;
use super::wrappers::{user_wrapper, UserWrapper};
use super::close_stream;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::phar::{names::is_phar, wrapper as phar};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::fs::{File, FileTimes, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn umask(_interp: &Interp, args: &mut Args) -> Result<Value> {
    use rustix::fs::Mode;
    let old = rustix::process::umask(Mode::from_raw_mode(0o077));
    let new = args.non_null(0).map_or(old, |mask| {
        Mode::from_raw_mode(blitz_runtime::convert::to_int(&mask) as u32)
    });
    rustix::process::umask(new);
    Ok(Value::Int(i64::from(old.as_raw_mode())))
}

/// A name without a scheme, or a `file://` one; a stream is judged by its
/// name as well.
fn stream_is_local(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = match args.get(0) {
        Value::Resource(resource) => {
            let mut data = resource.data.borrow_mut();
            data.as_mut().and_then(|d| d.downcast_mut::<Stream>()).map_or_else(Vec::new, |s| s.uri.clone())
        }
        value => interp.to_string(&value)?.to_vec(),
    };
    let scheme = name.windows(3).position(|w| w == b"://").map(|at| &name[..at]);
    Ok(Value::Bool(match scheme {
        None => !name.starts_with(b"data:"),
        Some(scheme) => scheme.eq_ignore_ascii_case(b"file") || scheme.eq_ignore_ascii_case(b"phar"),
    }))
}

fn stream_resolve_include_path(interp: &Interp, args: &mut Args) -> Result<Value> {
    let found = include_path_search(interp, &args.str(0));
    Ok(match std::fs::canonicalize(os_path(&found)) {
        Ok(full) => Value::str(full.into_os_string().into_vec()),
        Err(_) => Value::Bool(false),
    })
}

pub fn register(table: &mut Table) {
    table.add("stream_resolve_include_path", stream_resolve_include_path);
    table.add("stream_is_local", stream_is_local);
    table.add("umask", umask);
    table.add("unlink", unlink);
    table.add("rename", rename);
    table.add("copy", copy);
    table.add("mkdir", mkdir);
    table.add("rmdir", rmdir);
    table.add("touch", touch);
    table.add("chmod", chmod);
    table.add("chown", chown);
    table.add("chgrp", chgrp);
    table.add("lchown", lchown);
    table.add("lchgrp", lchgrp);
    table.add("link", link);
    table.add("symlink", symlink);
    table.add("readlink", readlink);
    table.add("linkinfo", linkinfo);
    table.add("ftok", ftok);
    table.add("tempnam", tempnam);
    table.add("sys_get_temp_dir", sys_get_temp_dir);
    table.add("realpath", realpath);
    table.add("chdir", chdir);
    table.add("chroot", chroot);
    table.add("getcwd", getcwd);
}

/// The System V key of a file and a project, put together as glibc's
/// `ftok` does from the file's device and inode.
fn ftok(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "filename")?;
    let project = args.str(1);
    if args.str(0).is_empty() {
        return Err(interp.argument_value_error(args, 0, "must not be empty"));
    }
    let [project] = project[..] else {
        return Err(interp.argument_value_error(args, 1, "must be a single character"));
    };
    let Some(full) = basedir::checked(interp, "ftok", &path)? else {
        return Ok(Value::Int(-1));
    };
    match std::fs::metadata(os_path(&full)) {
        Ok(file) => {
            let key = u32::from(project) << 24 | (file.dev() as u32 & 0xff) << 16 | (file.ino() as u32 & 0xffff);
            Ok(Value::Int(i64::from(key as i32)))
        }
        Err(e) => {
            interp.warning(format!("ftok(): ftok() failed - {}", reason(&e)))?;
            Ok(Value::Int(-1))
        }
    }
}

/// The path argument at `index`, checked for NUL bytes, without file://.
fn path_argument(interp: &Interp, args: &Args, index: usize, name: &str) -> Result<Vec<u8>> {
    let path = args.str(index);
    check_path(interp, &args.function.name, index as u32 + 1, name, &path)?;
    Ok(local(&path).to_vec())
}

/// The usual answer: true, or false after "function(): reason".
fn done(interp: &Interp, function: &str, result: io::Result<()>) -> Result<Value> {
    match result {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => {
            interp.warning(format!("{function}(): {}", reason(&e)))?;
            Ok(Value::Bool(false))
        }
    }
}

/// The registered wrapper of the path argument at `index`, and the name it is
/// given.
fn wrapped(interp: &Interp, args: &Args, index: usize) -> Option<(Rc<UserWrapper>, Vec<u8>)> {
    user_wrapper(interp, &args.str(index))
}

/// Calls a method of the wrapper, giving it the context argument at `index`.
fn operate<const N: usize>(
    interp: &Interp,
    wrapper: &UserWrapper,
    method: &str,
    arguments: [Value; N],
    context: &Value,
) -> Result<Value> {
    let context = context::or_default(interp, context);
    userstream::operate(interp, wrapper, method, arguments, &context).map(Value::Bool)
}

/// `stream_metadata`, which `touch`, `chmod`, `chown` and `chgrp` call.
fn set_metadata(interp: &Interp, wrapper: &UserWrapper, name: &[u8], option: i64, value: Value) -> Result<Value> {
    let arguments = [Value::str(name), Value::Int(option), value];
    userstream::operate(interp, wrapper, "stream_metadata", arguments, &Value::Null).map(Value::Bool)
}

fn unlink(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "filename")?;
    if super::wrappers::is_compressed(&path) {
        interp.warning("unlink(): ZLIB does not allow unlinking")?;
        return Ok(Value::Bool(false));
    }
    if super::ftp::handles(&path) {
        return super::ftp::remove(interp, "unlink", &path, &args.get(1)).map(Value::Bool);
    }
    if let Some((wrapper, name)) = wrapped(interp, args, 0) {
        return operate(interp, &wrapper, "unlink", [Value::str(name)], &args.get(1));
    }
    if is_phar(&path) {
        return phar::unlink(interp, &path).map(Value::Bool);
    }
    if !allowed(interp, "unlink", &path)? {
        return Ok(Value::Bool(false));
    }
    // As `php_clear_stat_cache` after a name is taken away.
    super::realpath_cache::forget(interp, None);
    done(interp, "unlink", std::fs::remove_file(os_path(&path)))
}

fn rename(interp: &Interp, args: &mut Args) -> Result<Value> {
    let from = path_argument(interp, args, 0, "from")?;
    let to = path_argument(interp, args, 1, "to")?;
    if super::wrappers::is_compressed(&from) {
        interp.warning("rename(): ZLIB wrapper does not support renaming")?;
        return Ok(Value::Bool(false));
    }
    if super::ftp::handles(&from) && super::ftp::handles(&to) {
        return super::ftp::rename(interp, &from, &to, &args.get(2)).map(Value::Bool);
    }
    let (source, target) = (wrapped(interp, args, 0), wrapped(interp, args, 1));
    if source.is_some() || target.is_some() {
        if let (Some((wrapper, from)), Some((other, to))) = (source, target)
            && Rc::ptr_eq(&wrapper, &other)
        {
            return operate(interp, &wrapper, "rename", [Value::str(from), Value::str(to)], &args.get(2));
        }
        interp.warning("rename(): Cannot rename a file across wrapper types")?;
        return Ok(Value::Bool(false));
    }
    if is_phar(&from) || is_phar(&to) {
        if is_phar(&from) && is_phar(&to) {
            return phar::rename(interp, &from, &to).map(Value::Bool);
        }
        interp.warning("rename(): Cannot rename a file across wrapper types")?;
        return Ok(Value::Bool(false));
    }
    // As `php_clear_stat_cache` after a change of names.
    super::realpath_cache::forget(interp, None);
    let Some(from_full) = basedir::checked(interp, "rename", &from)? else {
        return Ok(Value::Bool(false));
    };
    let Some(to_full) = basedir::checked(interp, "rename", &to)? else {
        return Ok(Value::Bool(false));
    };
    // The names themselves are renamed, links and all.
    let result = std::fs::rename(os_path(&from), os_path(&to)).or_else(|e| {
        // Across file systems a file is copied and removed.
        if e.kind() != io::ErrorKind::CrossesDevices {
            return Err(e);
        }
        std::fs::copy(os_path(&from_full), os_path(&to_full))?;
        std::fs::remove_file(os_path(&from))
    });
    done(interp, "rename", result)
}

fn copy(interp: &Interp, args: &mut Args) -> Result<Value> {
    let from = path_argument(interp, args, 0, "from")?;
    let to = path_argument(interp, args, 1, "to")?;
    let (source_wrapper, target_wrapper) = (wrapped(interp, args, 0), wrapped(interp, args, 1));
    let is_dir = |status: Option<[i64; 13]>| status.is_some_and(|s| s[2] & 0o170_000 == 0o040_000);
    let mut source_found = true;
    let from_directory = match &source_wrapper {
        Some((wrapper, name)) => {
            let context = context::or_default(interp, &args.get(2));
            let status = userstream::url_stat(interp, wrapper, name, 0, &context)?;
            source_found = status.is_some();
            is_dir(status)
        }
        None => {
            // A `data:` URL names no file for `open_basedir` to judge.
            let data = super::wrappers::protocol(&from).is_some_and(|name| name.eq_ignore_ascii_case(b"data"));
            if !data && !allowed(interp, "copy", local(&from))? {
                return Ok(Value::Bool(false));
            }
            os_path(&from).is_dir()
        }
    };
    if from_directory {
        interp.warning("copy(): The first argument to copy() function cannot be a directory")?;
        return Ok(Value::Bool(false));
    }
    let to_directory = match &target_wrapper {
        Some((wrapper, name)) if source_found => {
            let context = context::or_default(interp, &args.get(2));
            is_dir(userstream::url_stat(interp, wrapper, name, 2, &context)?)
        }
        Some(_) => false,
        None => os_path(&to).is_dir() && basedir::permits(interp, &to),
    };
    if to_directory {
        interp.warning("copy(): The second argument to copy() function cannot be a directory")?;
        return Ok(Value::Bool(false));
    }
    // Copying a file onto itself does nothing.
    let identity = |p: &[u8]| std::fs::metadata(os_path(p)).map(|m| (m.dev(), m.ino())).ok();
    let local_files = source_wrapper.is_none() && target_wrapper.is_none();
    if local_files && identity(&from).is_some() && identity(&from) == identity(&to) {
        return Ok(Value::Bool(false));
    }
    let Some(mut source) = open_with_context(interp, "copy", &from, b"rb", false, &args.get(2))? else {
        return Ok(Value::Bool(false));
    };
    // A piece at a time: the file may be larger than memory.
    let data = source.read(interp, CHUNK);
    userstream::raise(interp)?;
    let Ok(mut data) = data else {
        return Ok(Value::Bool(false));
    };
    let Some(mut target) = open_with_context(interp, "copy", &to, b"wb", false, &args.get(2))? else {
        return Ok(Value::Bool(false));
    };
    let mut copied = true;
    while copied && !data.is_empty() {
        copied = target.write(interp, &data).is_ok_and(|n| n == data.len());
        userstream::raise(interp)?;
        if copied {
            let next = source.read(interp, CHUNK);
            userstream::raise(interp)?;
            copied = next.is_ok();
            data = next.unwrap_or_default();
        }
    }
    close_stream(interp, source)?;
    let flushed = close_stream(interp, target)?;
    Ok(Value::Bool(copied && flushed))
}

fn mkdir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "directory")?;
    if super::wrappers::is_compressed(&path) {
        return Ok(Value::Bool(false));
    }
    if super::ftp::handles(&path) {
        return super::ftp::make_directory(interp, &path, args.bool(2), &args.get(3)).map(Value::Bool);
    }
    if let Some((wrapper, name)) = wrapped(interp, args, 0) {
        // STREAM_MKDIR_RECURSIVE and REPORT_ERRORS
        let options = i64::from(args.bool(2)) | 8;
        let arguments = [Value::str(name), Value::Int(args.int_or(1, 0o777)), Value::Int(options)];
        return operate(interp, &wrapper, "mkdir", arguments, &args.get(3));
    }
    if is_phar(&path) {
        return phar::mkdir(interp, &path).map(Value::Bool);
    }
    let mode = args.int_or(1, 0o777) as u32;
    let recursive = args.bool(2);
    if recursive {
        return match make_directories(interp, "mkdir", &path, mode)? {
            Some(result) => done(interp, "mkdir", result),
            None => Ok(Value::Bool(false)),
        };
    }
    if !allowed(interp, "mkdir", &path)? {
        return Ok(Value::Bool(false));
    }
    done(interp, "mkdir", std::fs::DirBuilder::new().mode(mode).create(os_path(&path)))
}

/// The recursive `mkdir` of a plain directory (`php_plain_files_mkdir`): the
/// name is expanded by its words alone, and what is judged is what is made.
/// An error if it is there already; `None` after a warning of
/// `open_basedir`.
pub(crate) fn make_directories(interp: &Interp, function: &str, path: &[u8], mode: u32) -> Result<Option<io::Result<()>>> {
    let written = match path.is_empty() {
        true => Vec::new(),
        false => basedir::expand(path).into_os_string().into_vec(),
    };
    let Some(full) = basedir::checked(interp, function, &written)? else {
        return Ok(None);
    };
    if os_path(&written).symlink_metadata().is_ok() {
        return Ok(Some(Err(io::Error::from_raw_os_error(17))));
    }
    Ok(Some(std::fs::DirBuilder::new().mode(mode).recursive(true).create(os_path(&full))))
}

fn rmdir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "directory")?;
    if super::wrappers::is_compressed(&path) {
        return Ok(Value::Bool(false));
    }
    if super::ftp::handles(&path) {
        return super::ftp::remove(interp, "rmdir", &path, &args.get(1)).map(Value::Bool);
    }
    if let Some((wrapper, name)) = wrapped(interp, args, 0) {
        return operate(interp, &wrapper, "rmdir", [Value::str(name), Value::Int(8)], &args.get(1));
    }
    if is_phar(&path) {
        return phar::rmdir(interp, &path).map(Value::Bool);
    }
    if !allowed(interp, "rmdir", &path)? {
        return Ok(Value::Bool(false));
    }
    super::realpath_cache::forget(interp, None);
    done(interp, "rmdir", std::fs::remove_dir(os_path(&path)))
}

fn time_at(seconds: i64) -> SystemTime {
    let distance = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 { UNIX_EPOCH - distance } else { UNIX_EPOCH + distance }
}

fn touch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "filename")?;
    // `PHP_FUNCTION(touch)` says nothing of an empty name.
    if path.is_empty() {
        return Ok(Value::Bool(false));
    }
    let wrapper = wrapped(interp, args, 0);
    let full = match wrapper {
        Some(_) => Vec::new(),
        None => match basedir::checked(interp, "touch", &path)? {
            Some(full) => full,
            None => return Ok(Value::Bool(false)),
        },
    };
    let modified = args.non_null(1).map(|v| blitz_runtime::convert::to_int(&v));
    let accessed = args.non_null(2).map(|v| blitz_runtime::convert::to_int(&v));
    if modified.is_none() && accessed.is_some() {
        return Err(interp.value_error("touch(): Argument #2 ($mtime) cannot be null when argument #3 ($atime) is an integer"));
    }
    if let Some((wrapper, name)) = wrapper {
        // Without a time the list is empty.
        let times = modified.map(|m| [m, accessed.unwrap_or(m)].map(Value::Int));
        let times = times.map_or_else(Array::new, Array::from_values);
        return set_metadata(interp, &wrapper, &name, 1, Value::array(times));
    }
    if !os_path(&full).exists()
        && let Err(e) = basedir::open(interp, &full, OpenOptions::new().write(true).create(true), false)
    {
        interp.warning(format!(
            "touch(): Unable to create file {} because {}",
            String::from_utf8_lossy(&path),
            reason(&e)
        ))?;
        return Ok(Value::Bool(false));
    }
    let modified = modified.map_or_else(SystemTime::now, time_at);
    let accessed = accessed.map_or(modified, time_at);
    let times = FileTimes::new().set_modified(modified).set_accessed(accessed);
    // A directory can only be opened for reading.
    let file = basedir::open(interp, &full, OpenOptions::new().write(true), false)
        .or_else(|_| basedir::open(interp, &full, OpenOptions::new().read(true), false));
    done(interp, "touch", file.and_then(|f| f.set_times(times)))
}

fn chmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "filename")?;
    if let Some((wrapper, name)) = wrapped(interp, args, 0) {
        return set_metadata(interp, &wrapper, &name, 6, Value::Int(args.int(1)));
    }
    let Some(full) = basedir::checked(interp, "chmod", &path)? else {
        return Ok(Value::Bool(false));
    };
    let permissions = std::fs::Permissions::from_mode(args.int(1) as u32);
    done(interp, "chmod", std::fs::set_permissions(os_path(&full), permissions))
}

/// The number of a user or group given by name, from /etc/passwd or
/// /etc/group.
fn id_of(database: &str, name: &[u8]) -> Option<u32> {
    let text = std::fs::read(database).ok()?;
    text.split(|&b| b == b'\n').find_map(|line| {
        let mut fields = line.split(|&b| b == b':');
        if fields.next()? != name {
            return None;
        }
        std::str::from_utf8(fields.nth(1)?).ok()?.parse().ok()
    })
}

fn change_owner(interp: &Interp, args: &mut Args, database: &str, word: &str) -> Result<Value> {
    let function = args.function.name.clone();
    let path = path_argument(interp, args, 0, "filename")?;
    if let Some((wrapper, name)) = wrapped(interp, args, 0) {
        // STREAM_META_OWNER and _GROUP, and before each the one by name.
        let value = args.get(1);
        let by_name = matches!(value, Value::String(_));
        let option = if word == "uid" { 3 } else { 5 } - i64::from(by_name);
        return set_metadata(interp, &wrapper, &name, option, value);
    }
    let Some(full) = basedir::checked(interp, &function, &path)? else {
        return Ok(Value::Bool(false));
    };
    // `lchown` and `lchgrp` change the link itself.
    let path = if function.starts_with('l') { path } else { full };
    let id = match args.get(1) {
        Value::String(name) => {
            let Some(id) = id_of(database, &name) else {
                interp.warning(format!("{function}(): Unable to find {word} for {}", String::from_utf8_lossy(&name)))?;
                return Ok(Value::Bool(false));
            };
            id
        }
        other => blitz_runtime::convert::to_int(&other) as u32,
    };
    let (user, group) = if word == "uid" { (Some(id), None) } else { (None, Some(id)) };
    let change = if function.starts_with('l') { std::os::unix::fs::lchown } else { std::os::unix::fs::chown };
    done(interp, &function, change(os_path(&path), user, group))
}

fn chown(interp: &Interp, args: &mut Args) -> Result<Value> {
    change_owner(interp, args, "/etc/passwd", "uid")
}

fn chgrp(interp: &Interp, args: &mut Args) -> Result<Value> {
    change_owner(interp, args, "/etc/group", "gid")
}

fn lchown(interp: &Interp, args: &mut Args) -> Result<Value> {
    change_owner(interp, args, "/etc/passwd", "uid")
}

fn lchgrp(interp: &Interp, args: &mut Args) -> Result<Value> {
    change_owner(interp, args, "/etc/group", "gid")
}

/// The full name of a new link, after `open_basedir` has judged it and what
/// it leads to (`PHP_FUNCTION(symlink)` and `(link)` of ext/standard/link.c).
/// The target of a symbolic link counts from where the link is. `None` after
/// a warning.
fn link_name(interp: &Interp, function: &str, target: &[u8], name: &[u8], symbolic: bool) -> Result<Option<Vec<u8>>> {
    let bytes = |path: std::path::PathBuf| path.into_os_string().into_vec();
    let full_name = basedir::resolve(name).map(bytes);
    let full_target = full_name.as_ref().and_then(|full_name| {
        if symbolic && !target.is_empty() && !target.starts_with(b"/") {
            let beside = [super::path::dir_name(full_name).as_slice(), b"/", target].concat();
            basedir::resolve(&beside).map(bytes)
        } else {
            basedir::resolve(target).map(bytes)
        }
    });
    let (Some(full_name), Some(full_target)) = (full_name, full_target) else {
        interp.warning(format!("{function}(): No such file or directory"))?;
        return Ok(None);
    };
    let allowed = allowed(interp, function, &full_target)? && allowed(interp, function, &full_name)?;
    Ok(allowed.then_some(full_name))
}

fn link(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = path_argument(interp, args, 0, "target")?;
    let name = path_argument(interp, args, 1, "link")?;
    if link_name(interp, "link", &target, &name, false)?.is_none() {
        return Ok(Value::Bool(false));
    }
    // `link(2)` follows no link at the end, so the names are given as written.
    done(interp, "link", std::fs::hard_link(os_path(&target), os_path(&name)))
}

fn symlink(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = path_argument(interp, args, 0, "target")?;
    let name = path_argument(interp, args, 1, "link")?;
    let Some(full_name) = link_name(interp, "symlink", &target, &name, true)? else {
        return Ok(Value::Bool(false));
    };
    // The link is made by its full name; its contents stay as written.
    done(interp, "symlink", std::os::unix::fs::symlink(os_path(&target), os_path(&full_name)))
}

fn readlink(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "path")?;
    if !allowed(interp, "readlink", &path)? {
        return Ok(Value::Bool(false));
    }
    match std::fs::read_link(os_path(&path)) {
        Ok(target) => Ok(Value::str(target.into_os_string().into_vec())),
        Err(e) => done(interp, "readlink", Err(e)),
    }
}

/// The device of a link itself, or -1.
fn linkinfo(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "path")?;
    if path.is_empty() {
        return Err(interp.value_error("linkinfo(): Argument #1 ($path) must not be empty"));
    }
    // The directory the link is in is what counts.
    if !allowed(interp, "linkinfo", &super::path::dir_name(&path))? {
        return Ok(Value::Bool(false));
    }
    Ok(match std::fs::symlink_metadata(os_path(&path)) {
        Ok(metadata) => Value::Int(metadata.dev() as i64),
        Err(e) => {
            interp.warning(format!("linkinfo(): {}", reason(&e)))?;
            Value::Int(-1)
        }
    })
}

pub fn temporary_directory() -> Vec<u8> {
    let mut directory = std::env::var_os("TMPDIR").map_or_else(|| b"/tmp".to_vec(), OsStringExt::into_vec);
    if directory.len() > 1 && directory.ends_with(b"/") {
        directory.pop();
    }
    directory
}

/// A new file with a name nobody has: the prefix and 19 random characters.
pub fn create_temporary(directory: &[u8], prefix: &[u8]) -> io::Result<(File, Vec<u8>)> {
    use std::hash::{BuildHasher, Hasher};
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    for _ in 0..100 {
        // RandomState is seeded anew each time.
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        let mut path = [directory, b"/", prefix].concat();
        for i in 0..19 {
            hasher.write_u32(i);
            path.push(LETTERS[(hasher.finish() % 62) as usize]);
        }
        match OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(os_path(&path)) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from_raw_os_error(17))
}

fn tempnam(interp: &Interp, args: &mut Args) -> Result<Value> {
    let directory = path_argument(interp, args, 0, "directory")?;
    let prefix = args.str(1);
    check_path(interp, "tempnam", 2, "prefix", &prefix)?;
    // Only the last part of the prefix, at most 63 bytes.
    let mut prefix = super::path::base_name(&prefix, b"");
    prefix.truncate(63);
    let judged = match directory.is_empty() {
        true => None,
        false => match basedir::checked(interp, "tempnam", &directory)? {
            Some(judged) => Some(judged),
            None => return Ok(Value::Bool(false)),
        },
    };
    let wanted = judged.and_then(|judged| std::fs::canonicalize(os_path(&judged)).ok());
    if let Some(wanted) = wanted
        && let Ok((_, path)) = create_temporary(&wanted.into_os_string().into_vec(), &prefix)
    {
        return Ok(Value::str(path));
    }
    // As `php_open_temporary_fd_ex` does: it says so before it looks whether
    // the temporary directory may be used. With no directory named that one
    // was asked for.
    if !directory.is_empty() {
        interp.notice("tempnam(): file created in the system's temporary directory")?;
    }
    let fallback = temporary_directory();
    let Some(fallback) = basedir::checked(interp, "tempnam", &fallback)? else {
        return Ok(Value::Bool(false));
    };
    Ok(match create_temporary(&fallback, &prefix) {
        Ok((_, path)) => Value::str(path),
        Err(_) => Value::Bool(false),
    })
}

fn sys_get_temp_dir(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let set = interp.ini.get("sys_temp_dir").unwrap_or_default();
    Ok(match set.strip_suffix(b"/").unwrap_or(&set) {
        [] => Value::str(temporary_directory()),
        directory => Value::str(directory),
    })
}

fn realpath(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "path")?;
    // The empty path is the current directory.
    let empty = path.is_empty();
    let path = if empty { b".".to_vec() } else { path };
    // Where there is no current directory to start from, "." stays as written.
    if !empty && matches!(path.as_slice(), b"." | b"./") && std::env::current_dir().is_err() {
        return Ok(Value::str("."));
    }
    // What is found is judged, so a name that leads nowhere warns of nothing.
    let Some(full) = super::realpath_cache::resolve(interp, &path) else {
        return Ok(Value::Bool(false));
    };
    if !allowed(interp, "realpath", &full)? {
        return Ok(Value::Bool(false));
    }
    Ok(Value::str(full))
}

fn chdir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path_argument(interp, args, 0, "directory")?;
    let Some(full) = basedir::checked(interp, "chdir", &path)? else {
        return Ok(Value::Bool(false));
    };
    if let Err(e) = std::env::set_current_dir(os_path(&full)) {
        interp.warning(format!("chdir(): {} (errno {})", reason(&e), e.raw_os_error().unwrap_or(0)))?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

/// Follows `PHP_FUNCTION(chroot)` in php-src `ext/standard/dir.c`.
fn chroot(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    check_path(interp, "chroot", 1, "directory", &path)?;
    let changed = std::os::unix::fs::chroot(os_path(&path)).and_then(|()| {
        userstream::forget_stat(interp);
        std::env::set_current_dir("/")
    });
    if let Err(e) = changed {
        interp.warning(format!("chroot(): {} (errno {})", reason(&e), e.raw_os_error().unwrap_or(0)))?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn getcwd(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(match std::env::current_dir() {
        Ok(directory) => Value::str(directory.into_os_string().into_vec()),
        Err(_) => Value::Bool(false),
    })
}

