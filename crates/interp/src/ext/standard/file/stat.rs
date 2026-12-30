//! What the file system knows about a file: `stat`, `is_dir`, `filesize`.
//!
//! Follows `ext/standard/filestat.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::basedir;
use super::open::{check_path, local, os_path};
use super::stream::{with_stream, Backend};
use super::userstream;
use super::wrappers::{locate, plain_files_disabled, user_wrapper, Located};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::phar::{self, names::is_phar, wrapper as phar_wrapper};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;

/// The thirteen fields of `stat`, from the file system or from an archive.
struct Status([i64; 13]);

pub const FIELDS: [&str; 13] =
    ["dev", "ino", "mode", "nlink", "uid", "gid", "rdev", "size", "atime", "mtime", "ctime", "blksize", "blocks"];

const INO: usize = 1;
const MODE: usize = 2;
const UID: usize = 4;
const GID: usize = 5;
const SIZE: usize = 7;
const ATIME: usize = 8;
const MTIME: usize = 9;
const CTIME: usize = 10;

/// The file types in a mode.
const DIRECTORY: i64 = 0o040_000;
const FILE: i64 = 0o100_000;
const LINK: i64 = 0o120_000;

impl Status {
    fn kind(&self) -> i64 {
        self.0[MODE] & 0o170_000
    }
}

impl From<Metadata> for Status {
    fn from(m: Metadata) -> Status {
        Status([
            m.dev() as i64,
            m.ino() as i64,
            i64::from(m.mode()),
            m.nlink() as i64,
            i64::from(m.uid()),
            i64::from(m.gid()),
            m.rdev() as i64,
            m.len() as i64,
            m.atime(),
            m.mtime(),
            m.ctime(),
            m.blksize() as i64,
            m.blocks() as i64,
        ])
    }
}

macro_rules! tests {
    ($($name:ident: $test:expr;)*) => {
        $(
            fn $name(interp: &Interp, args: &mut Args) -> Result<Value> {
                let test: fn(&Status) -> bool = $test;
                Ok(Value::Bool(metadata(interp, args)?.is_some_and(|m| test(&m))))
            }
        )*
    };
}

tests! {
    file_exists: |_| true;
    is_dir: |s| s.kind() == DIRECTORY;
    is_file: |s| s.kind() == FILE;
    is_readable: |s| allowed(s, 4);
    is_writable: |s| allowed(s, 2);
    is_executable: |s| allowed(s, 1);
}

macro_rules! fields {
    ($($name:ident: $field:expr;)*) => {
        $(
            fn $name(interp: &Interp, args: &mut Args) -> Result<Value> {
                let field: fn(&Status) -> i64 = $field;
                match metadata(interp, args)? {
                    Some(m) => Ok(Value::Int(field(&m))),
                    None => failed(interp, args, "stat"),
                }
            }
        )*
    };
}

fields! {
    filesize: |s| s.0[SIZE];
    filemtime: |s| s.0[MTIME];
    fileatime: |s| s.0[ATIME];
    filectime: |s| s.0[CTIME];
    fileinode: |s| s.0[INO];
    fileowner: |s| s.0[UID];
    filegroup: |s| s.0[GID];
    fileperms: |s| s.0[MODE];
}

pub fn register(table: &mut Table) {
    table.add("file_exists", file_exists);
    table.add("is_dir", is_dir);
    table.add("is_file", is_file);
    table.add("is_link", is_link);
    table.add("is_readable", is_readable);
    table.add("is_writable", is_writable);
    table.alias("is_writeable", "is_writable");
    table.add("is_executable", is_executable);
    table.add("filesize", filesize);
    table.add("filemtime", filemtime);
    table.add("fileatime", fileatime);
    table.add("filectime", filectime);
    table.add("fileinode", fileinode);
    table.add("fileowner", fileowner);
    table.add("filegroup", filegroup);
    table.add("fileperms", fileperms);
    table.add("filetype", filetype);
    table.add("stat", stat);
    table.add("lstat", lstat);
    table.add("fstat", fstat);
    table.add("clearstatcache", clearstatcache);
}

/// The file name in the first argument.
fn name_argument(interp: &Interp, args: &Args) -> Result<Option<Vec<u8>>> {
    let name = args.str(0);
    check_path(interp, &args.function.name, 1, "filename", &name)?;
    // PHP redirects `is_writable` into an archive, not its alias.
    let intercepted = if args.function.name == "is_writeable" { None } else { phar::intercepting(interp, &name) };
    let mut name = intercepted.as_deref().unwrap_or_else(|| local(&name)).to_vec();
    // A wrapper nothing registered leaves a plain file name, with a warning.
    if super::wrappers::protocol(&name).is_some()
        && !is_phar(&name)
        && let Located::Plain(plain) = locate(interp, &args.function.name, &name, false)?
    {
        name = plain;
    }
    let name = name.as_slice();
    if !is_phar(name) && !name.is_empty() && !basedir::allowed(interp, &args.function.name, name)? {
        return Ok(None);
    }
    Ok(Some(name.to_vec()))
}

/// What a registered wrapper says of the file; `None` when there is none for
/// the name.
fn wrapper_status(interp: &Interp, args: &Args, link: bool) -> Result<Option<Option<Status>>> {
    let path = args.str(0);
    if plain_files_disabled(interp, &path) {
        return Ok(Some(None));
    }
    if super::ftp::handles(&path) {
        return Ok(Some(super::ftp::status(interp, &args.function.name, &path)?.map(Status)));
    }
    let Some((wrapper, name)) = user_wrapper(interp, &path) else {
        return Ok(None);
    };
    check_path(interp, &args.function.name, 1, "filename", &path)?;
    // The functions that only ask whether something is there.
    let quiet = matches!(
        args.function.name.as_str(),
        "file_exists" | "is_dir" | "is_file" | "is_link" | "is_readable" | "is_writable" | "is_writeable" | "is_executable"
    );
    Ok(Some(userstream::cached_stat(interp, &wrapper, &name, link, quiet)?.map(Status)))
}

/// The status of the named file, following links.
fn metadata(interp: &Interp, args: &Args) -> Result<Option<Status>> {
    if let Some(status) = wrapper_status(interp, args, false)? {
        return Ok(status);
    }
    let Some(name) = name_argument(interp, args)? else {
        return Ok(None);
    };
    if is_phar(&name) {
        return Ok(phar_wrapper::status(interp, &name)?.map(Status));
    }
    Ok(std::fs::metadata(os_path(&name)).ok().map(Status::from))
}

fn link_metadata(interp: &Interp, args: &Args) -> Result<Option<Status>> {
    if let Some(status) = wrapper_status(interp, args, true)? {
        return Ok(status);
    }
    let Some(name) = name_argument(interp, args)? else {
        return Ok(None);
    };
    if is_phar(&name) {
        let mut status = metadata(interp, args)?;
        // A link of a tar based archive shows as one to a relative name.
        if phar::intercepting(interp, &args.str(0)).is_some()
            && phar_wrapper::is_link(interp, &name)?
            && let Some(Status(fields)) = &mut status
        {
            fields[MODE] |= LINK;
        }
        return Ok(status);
    }
    Ok(std::fs::symlink_metadata(os_path(&name)).ok().map(Status::from))
}

/// "function(): stat failed for name"
fn failed(interp: &Interp, args: &Args, what: &str) -> Result<Value> {
    let name = args.str(0);
    // A file `open_basedir` shuts out has had its warning.
    let shut_out = !basedir::permits(interp, local(&name));
    if !name.is_empty() && !shut_out {
        interp.warning(format!(
            "{}(): {what} failed for {}",
            args.function.name,
            String::from_utf8_lossy(&name)
        ))?;
    }
    Ok(Value::Bool(false))
}

/// The user and groups this process runs as, from /proc.
fn credentials() -> (u32, Vec<u32>) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let numbers = |label: &str| -> Vec<u32> {
        let line = status.lines().find_map(|l| l.strip_prefix(label)).unwrap_or_default();
        line.split_whitespace().filter_map(|n| n.parse().ok()).collect()
    };
    // "Uid:" lists real, effective, saved and file system ids.
    let user = numbers("Uid:").first().copied().unwrap_or(0);
    let mut groups = numbers("Groups:");
    groups.extend(numbers("Gid:").first());
    (user, groups)
}

/// Whether the permission bits let us read (4), write (2) or execute (1).
fn allowed(status: &Status, wanted: u32) -> bool {
    let (user, groups) = credentials();
    let mode = status.0[MODE] as u32;
    if user == 0 {
        return wanted != 1 || mode & 0o111 != 0;
    }
    let shift = if status.0[UID] == i64::from(user) {
        6
    } else if groups.iter().any(|&g| i64::from(g) == status.0[GID]) {
        3
    } else {
        0
    };
    (mode >> shift) & wanted != 0
}

fn is_link(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(link_metadata(interp, args)?.is_some_and(|s| s.kind() == LINK)))
}

fn filetype(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(metadata) = link_metadata(interp, args)? else {
        return failed(interp, args, "Lstat");
    };
    let name = match metadata.kind() {
        LINK => "link",
        DIRECTORY => "dir",
        FILE => "file",
        0o010_000 => "fifo",
        0o020_000 => "char",
        0o060_000 => "block",
        0o140_000 => "socket",
        _ => "unknown",
    };
    Ok(Value::from(name))
}

/// The thirteen fields, by number and then by name.
fn stat_array(values: [i64; 13]) -> Value {
    let mut array = Array::from_values(values.map(Value::Int));
    for (name, value) in FIELDS.iter().zip(values) {
        array.set_str(name, value);
    }
    Value::array(array)
}


fn stat(interp: &Interp, args: &mut Args) -> Result<Value> {
    match metadata(interp, args)? {
        Some(m) => Ok(stat_array(m.0)),
        None => failed(interp, args, "stat"),
    }
}

fn lstat(interp: &Interp, args: &mut Args) -> Result<Value> {
    match link_metadata(interp, args)? {
        Some(m) => Ok(stat_array(m.0)),
        None => failed(interp, args, "Lstat"),
    }
}

fn fstat(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_stream(interp, "fstat", "stream", args.resource(0), |s| -> Result<Value> {
        Ok(match &s.backend {
            Backend::File(file) => file.metadata().map_or(Value::Bool(false), |m| stat_array(Status::from(m).0)),
            // Memory has a size and little else.
            Backend::Memory(data) => {
                let mode = if s.writable { 0o100_666 } else { 0o100_444 };
                stat_array([0xc, 0, mode, 1, 0, 0, -1, data.len() as i64, 0, 0, 0, -1, -1])
            }
            Backend::Device(device) => match device.status(interp)? {
                Some(status) => status.map_or(Value::Bool(false), stat_array),
                None => stat_array([0, 0, 0, 0, 0, 0, 0, device.size() as i64, 0, 0, 0, 0, 0]),
            },
            Backend::User(_) => s.user_status(interp).map_or(Value::Bool(false), stat_array),
            Backend::Socket(_) => s
                .descriptor()
                .and_then(|fd| std::fs::File::from(fd).metadata().ok())
                .map_or(Value::Bool(false), |m| stat_array(Status::from(m).0)),
            _ => Value::Bool(false),
        })
    })?
}

/// Of `stat` only what a wrapper class last answered is kept; the resolved
/// paths are forgotten when that is asked for.
fn clearstatcache(interp: &Interp, args: &mut Args) -> Result<Value> {
    userstream::forget_stat(interp);
    if args.bool(0) {
        let name = if args.len() > 1 { args.str(1) } else { Default::default() };
        super::realpath_cache::forget(interp, Some(name.as_slice()).filter(|name| !name.is_empty()));
    }
    Ok(Value::Null)
}
