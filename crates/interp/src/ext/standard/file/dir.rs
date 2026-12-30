//! Reading directories: `opendir`, `dir`, `scandir`.
//!
//! Follows `ext/standard/dir.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::basedir::checked;
use super::close_stream;
use super::context;
use super::glob::wrapper_entries;
use super::open::{check_path, local, os_path};
use super::stream::{self, reason, with_stream, Backend, Stream};
use super::userstream;
use super::wrappers::{is_glob, user_wrapper, UserWrapper};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::phar::{intercepting_directory as phar_intercepting, names::is_phar, wrapper as phar};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Resource, Value};
use std::cell::RefCell;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::rc::Rc;

const SCANDIR_DESCENDING: i64 = 1;
const SCANDIR_NONE: i64 = 2;

/// The directory opened last, which the functions use when given none.
#[derive(Default)]
struct LastOpened(RefCell<Option<Rc<Resource>>>);

pub fn register(table: &mut Table) {
    table.add("opendir", opendir);
    table.add("dir", dir);
    table.add("readdir", readdir);
    table.add("rewinddir", rewinddir);
    table.add("closedir", closedir);
    table.add("scandir", scandir);
}

/// The names in a directory, "." and ".." included.
pub fn entries(path: &[u8]) -> io::Result<Vec<Vec<u8>>> {
    let mut names = vec![b".".to_vec(), b"..".to_vec()];
    for entry in std::fs::read_dir(os_path(path))? {
        names.push(entry?.file_name().into_vec());
    }
    Ok(names)
}

/// The names in a directory on disk or in a phar archive; `None` after a
/// warning.
fn list(interp: &Interp, function: &str, path: &[u8], context: &Value) -> Result<Option<Vec<Vec<u8>>>> {
    let why = if super::ftp::handles(path) {
        let context = context::or_default(interp, context);
        match super::ftp::list(interp, function, path, &context)? {
            Ok(names) => return Ok(Some(names)),
            Err(why) if why.is_empty() => "operation failed".to_string(),
            Err(why) => why,
        }
    } else if is_phar(path) {
        match phar::list(interp, path, function)? {
            Ok(Some(names)) => return Ok(Some(names)),
            Ok(None) => "operation failed".to_string(),
            Err(why) => why,
        }
    } else {
        match entries(local(path)) {
            Ok(names) => return Ok(Some(names)),
            Err(e) => reason(&e),
        }
    };
    interp.warning(format!("{function}(): Failed to open directory: {why}"))?;
    Ok(None)
}

/// Opens the directory the first argument names; `None` after a warning.
fn open_directory(interp: &Interp, args: &Args) -> Result<Option<Value>> {
    let function = &args.function.name;
    let path = args.str(0);
    check_path(interp, function, 1, "directory", &path)?;
    // Only `opendir` is redirected into an archive, not `dir`.
    let inside = if function == "opendir" { phar_intercepting(interp, &path) } else { None };
    let path = inside.map(Rc::new).unwrap_or(path);
    if let Some((wrapper, name)) = user_wrapper(interp, &path) {
        return Ok(match userstream::open_directory(interp, &wrapper, &name, &context::or_default(interp, &args.get(1)))? {
            Ok(object) => {
                let value = remember(interp, Stream::new(Backend::UserDirectory(object), "r", &path));
                userstream::track(interp, &value);
                Some(value)
            }
            Err(why) => {
                interp.warning(format!("{function}(): Failed to open directory: {why}"))?;
                None
            }
        });
    }
    if is_glob(&path) {
        let names = wrapper_entries(interp, &path);
        return Ok(Some(remember(interp, Stream::new(Backend::Directory(names, 0), "r", &path))));
    }
    if super::wrappers::is_compressed(&path) {
        interp.warning(format!("{function}(): Failed to open directory: not implemented"))?;
        return Ok(None);
    }
    let Some(full) = checked(interp, function, local(&path))? else {
        interp.warning(format!("{function}(): Failed to open directory: Operation not permitted"))?;
        return Ok(None);
    };
    // A directory on disk is read by the name that was judged.
    let listed = if is_phar(&path) || super::ftp::handles(&path) { &path[..] } else { &full[..] };
    let names = list(interp, function, listed, &args.get(1))?;
    Ok(names.map(|names| remember(interp, Stream::new(Backend::Directory(names, 0), "r", &path))))
}

/// A resource for an open directory, which becomes the last one opened.
fn remember(interp: &Interp, stream: Stream) -> Value {
    let value = stream::resource(interp, stream);
    if let Value::Resource(resource) = &value {
        let old = interp.state::<LastOpened>().0.replace(Some(resource.clone()));
        drop(old);
    }
    value
}

/// The names a wrapper class lists.
fn scan_wrapper(
    interp: &Interp,
    wrapper: &UserWrapper,
    path: &[u8],
    context: &Value,
) -> Result<Option<Vec<Vec<u8>>>> {
    let object = match userstream::open_directory(interp, wrapper, path, context)? {
        Ok(object) => object,
        Err(why) => {
            interp.warning(format!("scandir(): Failed to open directory: {why}"))?;
            // PHP also reports an error number, which nothing has set.
            interp.warning("scandir(): (errno 0): Success")?;
            return Ok(None);
        }
    };
    let mut names = Vec::new();
    while let Some(name) = userstream::read_directory(interp, &object)? {
        names.push(name);
    }
    close_stream(interp, Stream::new(Backend::UserDirectory(object), "r", path))?;
    Ok(Some(names))
}

fn opendir(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(open_directory(interp, args)?.unwrap_or(Value::Bool(false)))
}

fn dir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(handle) = open_directory(interp, args)? else {
        return Ok(Value::Bool(false));
    };
    let object = interp.new_internal_object(b"Directory")?;
    {
        let mut properties = object.props.borrow_mut();
        properties.set(Key::from("path"), Value::String(args.str(0)));
        properties.set(Key::from("handle"), handle);
    }
    Ok(Value::Object(object))
}

/// The directory given, or else the last one opened.
fn handle(interp: &Interp, args: &Args) -> Result<Rc<Resource>> {
    let function = &args.function.name;
    let given = match args.resource(0) {
        Some(resource) => Some(resource),
        None => {
            interp.deprecated(format!(
                "{function}(): Passing null is deprecated, instead the last opened directory stream should be provided"
            ))?;
            interp.state::<LastOpened>().0.borrow().clone()
        }
    };
    let Some(resource) = given else {
        return Err(interp.type_error("No resource supplied"));
    };
    let is_directory = with_stream(interp, function, "dir_handle", Some(resource.clone()), |s| s.is_directory())?;
    if !is_directory {
        return Err(interp.type_error(format!(
            "{function}(): Argument #1 ($dir_handle) must be a valid Directory resource"
        )));
    }
    Ok(resource)
}

fn readdir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let resource = handle(interp, args)?;
    let name = with_stream(interp, "readdir", "dir_handle", Some(resource), |s| match &mut s.backend {
        Backend::Directory(names, next) => {
            let name = names.get(*next).cloned();
            *next += 1;
            Ok(name)
        }
        Backend::UserDirectory(object) => userstream::read_directory(interp, object),
        _ => Ok(None),
    })??;
    Ok(name.map_or(Value::Bool(false), Value::str))
}

fn rewinddir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let resource = handle(interp, args)?;
    with_stream(interp, "rewinddir", "dir_handle", Some(resource), |s| match &mut s.backend {
        Backend::Directory(_, next) => {
            *next = 0;
            Ok(())
        }
        Backend::UserDirectory(object) => userstream::rewind_directory(interp, object),
        _ => Ok(()),
    })??;
    Ok(Value::Null)
}

fn closedir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let resource = handle(interp, args)?;
    let last = interp.state::<LastOpened>();
    let is_last = last.0.borrow().as_ref().is_some_and(|r| Rc::ptr_eq(r, &resource));
    if is_last {
        let old = last.0.take();
        drop(old);
    }
    let old = resource.data.borrow_mut().take();
    if let Some(mut data) = old
        && let Some(stream) = data.downcast_mut::<Stream>()
    {
        stream.close(interp);
        userstream::raise(interp)?;
    }
    Ok(Value::Null)
}

fn scandir(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    check_path(interp, "scandir", 1, "directory", &path)?;
    if path.is_empty() {
        return Err(interp.value_error("scandir(): Argument #1 ($directory) must not be empty"));
    }
    let wrapper = user_wrapper(interp, &path);
    let pattern = wrapper.is_none() && is_glob(&path);
    let full = if wrapper.is_none() && !pattern {
        let Some(full) = checked(interp, "scandir", local(&path))? else {
            interp.warning("scandir(): Failed to open directory: Operation not permitted")?;
            interp.warning("scandir(): (errno 1): Operation not permitted")?;
            return Ok(Value::Bool(false));
        };
        full
    } else {
        Vec::new()
    };
    let order = args.int_or(1, 0);
    if order != SCANDIR_NONE && order != SCANDIR_DESCENDING && order != 0 {
        return Err(interp.value_error(
            "scandir(): Argument #2 ($sorting_order) must be one of the SCANDIR_SORT_ASCENDING, SCANDIR_SORT_DESCENDING, or SCANDIR_SORT_NONE constants",
        ));
    }
    let mut names = match wrapper {
        Some((wrapper, name)) => match scan_wrapper(interp, &wrapper, &name, &args.get(2))? {
            Some(names) => names,
            None => return Ok(Value::Bool(false)),
        },
        None if pattern => wrapper_entries(interp, &path),
        None if is_phar(&path) || super::ftp::handles(&path) => match list(interp, "scandir", &path, &args.get(2))? {
            Some(names) => names,
            None => return Ok(Value::Bool(false)),
        },
        None => match entries(&full) {
            Ok(names) => names,
            Err(e) => {
                interp.warning(format!("scandir(): Failed to open directory: {}", reason(&e)))?;
                let errno = e.raw_os_error().unwrap_or(0);
                interp.warning(format!("scandir(): (errno {errno}): {}", reason(&e)))?;
                return Ok(Value::Bool(false));
            }
        },
    };
    if order == SCANDIR_DESCENDING {
        names.sort_by(|a, b| b.cmp(a));
    } else if order != SCANDIR_NONE {
        names.sort();
    }
    Ok(Value::array(Array::from_values(names.into_iter().map(Value::str))))
}
