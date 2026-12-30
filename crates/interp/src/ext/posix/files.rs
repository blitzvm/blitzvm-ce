//! Terminals and descriptors, access checks, special files and the working
//! folder.

use super::{done, failed, value_error};
use crate::builtin::{parse_type, Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{basedir, stream};
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_syntax::ast::CastKind;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

/// `EBADF`, `EPERM` and `EIO`.
const BAD_DESCRIPTOR: i32 = 9;
const NOT_PERMITTED: i32 = 1;
const FAILED_IO: i32 = 5;

pub fn register(table: &mut Table) {
    table.add("posix_ttyname", ttyname);
    table.add("posix_isatty", isatty);
    table.add("posix_fpathconf", fpathconf);
    table.add("posix_pathconf", pathconf);
    table.add("posix_access", |i, a| access(i, a, false));
    table.add("posix_eaccess", |i, a| access(i, a, true));
    table.add("posix_mkfifo", mkfifo);
    table.add("posix_mknod", mknod);
    table.add("posix_ctermid", |_, _| Ok(Value::from("/dev/tty")));
    table.add("posix_getcwd", getcwd);
}

/// A descriptor given as a number or as a stream.
enum Descriptor {
    Number(i64),
    /// A copy of the stream's descriptor, closed when the call is over.
    Stream(OwnedFd),
    /// The argument is neither.
    Other(String),
}

/// `None` after a warning, for a stream without a descriptor.
fn descriptor(interp: &Interp, args: &Args) -> Result<Option<Descriptor>> {
    let value = args.get(0);
    if let Value::Resource(resource) = &value {
        let function = args.function.name.clone();
        let resource = Some(resource.clone());
        let is_stream = resource.as_ref().is_some_and(|r| r.data.borrow().as_ref().is_some_and(|d| d.is::<stream::Stream>()));
        if !is_stream {
            return Err(interp.type_error(format!("{function}(): supplied resource is not a valid stream resource")));
        }
        let found = stream::with_stream(interp, &function, "file_descriptor", resource, |s| {
            match s.user_class() {
                Some(_) => Err("user-space".into()),
                None => s.descriptor().ok_or_else(|| s.type_name()),
            }
        })?;
        return match found {
            Ok(owned) => Ok(Some(Descriptor::Stream(owned))),
            Err(kind) => {
                interp.warning(format!("{function}(): Could not use stream of type '{kind}'"))?;
                Ok(None)
            }
        };
    }
    // `zend_parse_arg_long`, deprecations included.
    let number = match &value {
        Value::Null | Value::Uninit => {
            interp.deprecated(format!(
                "{}(): Passing null to parameter #1 ($file_descriptor) of type int is deprecated",
                args.function.name
            ))?;
            Some(0)
        }
        Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::String(_) => {
            let int = parse_type("int").expect("a type");
            interp.coerce_to_type(value.clone(), &int, None, None, false)?.ok().map(|v| blitz_runtime::convert::to_int(&v))
        }
        _ => None,
    };
    Ok(Some(number.map_or_else(|| Descriptor::Other(value_name(&value)), Descriptor::Number)))
}

/// `zend_zval_value_name`.
fn value_name(value: &Value) -> String {
    match value {
        Value::Null | Value::Uninit => "null".into(),
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        Value::Int(_) => "int".into(),
        Value::Float(_) => "float".into(),
        Value::String(_) => "string".into(),
        Value::Array(_) => "array".into(),
        Value::Object(object) => String::from_utf8_lossy(&object.class_name()).into_owned(),
        Value::Resource(_) => "resource".into(),
    }
}

/// The number of a descriptor, when the system can have it.
fn in_range(interp: &Interp, args: &Args, number: i64) -> Result<Option<i32>> {
    if (0..=i64::from(i32::MAX)).contains(&number) {
        return Ok(Some(number as i32));
    }
    interp.warning(format!(
        "{}(): Argument #1 ($file_descriptor) must be between 0 and {}",
        args.function.name,
        i32::MAX
    ))?;
    failed(interp, BAD_DESCRIPTOR)?;
    Ok(None)
}

fn ttyname(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = |number: i32| match blitz_posix::ttyname(number) {
        Ok(name) => Ok(Value::str(name)),
        Err(error) => failed(interp, error),
    };
    let number = match descriptor(interp, args)? {
        None => return Ok(Value::Bool(false)),
        Some(Descriptor::Stream(owned)) => return name(owned.as_raw_fd()),
        Some(Descriptor::Number(number)) => number,
        Some(Descriptor::Other(kind)) => {
            interp.warning(format!(
                "posix_ttyname(): Argument #1 ($file_descriptor) must be of type int|resource, {kind} given"
            ))?;
            // `zval_get_long`, which warns of an object.
            blitz_runtime::convert::to_int(&interp.cast(CastKind::Int, args.get(0))?)
        }
    };
    match in_range(interp, args, number)? {
        Some(number) => name(number),
        None => Ok(Value::Bool(false)),
    }
}

fn isatty(interp: &Interp, args: &mut Args) -> Result<Value> {
    match descriptor(interp, args)? {
        None => Ok(Value::Bool(false)),
        Some(Descriptor::Stream(owned)) => done(interp, blitz_posix::isatty(owned.as_raw_fd())),
        Some(Descriptor::Number(number)) => match in_range(interp, args, number)? {
            Some(number) => done(interp, blitz_posix::isatty(number)),
            None => Ok(Value::Bool(false)),
        },
        Some(Descriptor::Other(kind)) => {
            interp.warning(format!(
                "posix_isatty(): Argument #1 ($file_descriptor) must be of type int|resource, {kind} given"
            ))?;
            Ok(Value::Bool(false))
        }
    }
}

fn limit(interp: &Interp, found: blitz_posix::Result<i64>) -> Result<Value> {
    match found {
        Ok(value) => Ok(Value::Int(value)),
        Err(error) => failed(interp, error),
    }
}

fn fpathconf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.int(1) as i32;
    match descriptor(interp, args)? {
        None => Ok(Value::Bool(false)),
        Some(Descriptor::Stream(owned)) => limit(interp, blitz_posix::fpathconf(owned.as_raw_fd(), name)),
        Some(Descriptor::Number(number)) => match in_range(interp, args, number)? {
            Some(number) => limit(interp, blitz_posix::fpathconf(number, name)),
            None => Ok(Value::Bool(false)),
        },
        Some(Descriptor::Other(kind)) => Err(interp.type_error(format!(
            "posix_fpathconf(): Argument #1 ($file_descriptor) must be of type int|resource, {kind} given"
        ))),
    }
}

/// The first argument as a path, which holds no NUL.
fn path(interp: &Interp, args: &Args) -> Result<Vec<u8>> {
    let path = args.str(0).to_vec();
    if path.contains(&0) {
        return Err(value_error(interp, args, 0, "must not contain any null bytes"));
    }
    Ok(path)
}

fn pathconf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path(interp, args)?;
    if path.is_empty() {
        return Err(value_error(interp, args, 0, "must not be empty"));
    }
    let Some(full) = basedir::checked(interp, "posix_pathconf", &path)? else {
        interp.warning(format!("posix_pathconf(): Invalid path supplied: {}", String::from_utf8_lossy(&path)))?;
        return Ok(Value::Bool(false));
    };
    limit(interp, blitz_posix::pathconf(&full, args.int(1) as i32))
}

fn access(interp: &Interp, args: &mut Args, effective: bool) -> Result<Value> {
    let path = path(interp, args)?;
    if path.is_empty() {
        return Err(value_error(interp, args, 0, "must not be empty"));
    }
    let Ok(full) = std::path::absolute(std::ffi::OsStr::from_bytes(&path)) else {
        return failed(interp, FAILED_IO);
    };
    let full = full.into_os_string().into_vec();
    // PHP cannot expand a path longer than the system takes.
    if full.len() >= 4096 {
        return match effective {
            true => Err(value_error(interp, args, 0, "must not be empty")),
            false => failed(interp, FAILED_IO),
        };
    }
    // These three keep quiet about `open_basedir`.
    let Some(full) = basedir::permitted(interp, &full) else {
        return failed(interp, NOT_PERMITTED);
    };
    done(interp, blitz_posix::access(&full, args.int(1) as i32, effective))
}

fn mkfifo(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path(interp, args)?;
    let Some(full) = basedir::permitted(interp, &path) else {
        return Ok(Value::Bool(false));
    };
    done(interp, blitz_posix::mkfifo(&full, args.int(1) as u32))
}

fn mknod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = path(interp, args)?;
    let (mode, major, minor) = (args.int(1) as u32, args.int(2) as u32, args.int(3) as u32);
    let Some(full) = basedir::permitted(interp, &path) else {
        return Ok(Value::Bool(false));
    };
    // A character (`S_IFCHR`) or block (`S_IFBLK`) device has a major number.
    if mode & (0o020000 | 0o060000) != 0 && major == 0 {
        return Err(value_error(interp, args, 2, "cannot be 0 for the POSIX_S_IFCHR and POSIX_S_IFBLK modes"));
    }
    done(interp, blitz_posix::mknod(&full, mode, major, minor))
}

fn getcwd(interp: &Interp, _: &mut Args) -> Result<Value> {
    match std::env::current_dir() {
        Ok(folder) => Ok(Value::str(folder.into_os_string().into_vec())),
        Err(error) => failed(interp, error.raw_os_error().unwrap_or(FAILED_IO)),
    }
}
