//! `zip_open` and its kind, deprecated since PHP 8.0.

use super::archive::{self, Archive};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::{Resource, Value};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::os::unix::ffi::OsStrExt;
use std::rc::{Rc, Weak};

fn with_data<T: 'static, R>(resource: &Resource, take: impl FnOnce(&T) -> R) -> Option<R> {
    resource.data.borrow().as_ref()?.downcast_ref::<T>().map(take)
}

/// What a `Zip Directory` resource holds.
struct Directory {
    archive: Rc<Archive>,
    next: Cell<usize>,
}


/// What a `Zip Entry` resource holds.
struct Item {
    /// Gone once its directory is closed.
    archive: Weak<Archive>,
    index: i64,
    /// What `zip_entry_read` has yet to give.
    rest: RefCell<Option<Vec<u8>>>,
}

const METHODS: [&str; 9] =
    ["stored", "shrunk", "reduced", "reduced", "reduced", "reduced", "imploded", "tokenized", "deflated"];

pub(super) fn register(table: &mut Table) {
    table.add("zip_open", open);
    table.add("zip_close", |interp, args| {
        close(interp, args, "Zip Directory", |data| data.is::<Directory>())?;
        Ok(Value::Null)
    });
    table.add("zip_read", read);
    table.add("zip_entry_open", |interp, args| {
        Ok(Value::Bool(item(interp, args, 1).is_ok()))
    });
    table.add("zip_entry_close", |interp, args| {
        close(interp, args, "Zip Entry", |data| data.is::<Item>())?;
        Ok(Value::Bool(true))
    });
    table.add("zip_entry_read", entry_read);
    table.add("zip_entry_name", |interp, args| entry_stat(interp, args, |s| Value::str(s.name)));
    table.add("zip_entry_filesize", |interp, args| entry_stat(interp, args, |s| Value::Int(s.size as i64)));
    table.add("zip_entry_compressedsize", |interp, args| {
        entry_stat(interp, args, |s| Value::Int(s.compressed as i64))
    });
    table.add("zip_entry_compressionmethod", |interp, args| {
        entry_stat(interp, args, |s| {
            Value::str(METHODS.get(usize::from(s.method)).copied().unwrap_or("unknown"))
        })
    });
}

/// Closes the resource given first, if it is one of the kind.
fn close(interp: &Interp, args: &Args, kind: &str, is: impl FnOnce(&dyn Any) -> bool) -> Result<()> {
    if let Some(resource) = args.resource(0)
        && resource.data.borrow().as_deref().is_some_and(is)
    {
        let data = resource.data.borrow_mut().take();
        drop(data);
        return Ok(());
    }
    let function = &args.function.name;
    Err(interp.type_error(format!("{function}(): supplied resource is not a valid {kind} resource")))
}

fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.str(0).is_empty() {
        return Err(interp.value_error("zip_open(): Argument #1 ($filename) must not be empty"));
    }
    let Some(full) = basedir::expanded(interp, &args.function.name, &args.str(0))? else {
        return Ok(Value::Bool(false));
    };
    let archive = std::fs::read(std::ffi::OsStr::from_bytes(&full)).map_err(|_| 9).and_then(Archive::open);
    Ok(match archive {
        Ok(archive) => {
            let directory = Directory { archive: Rc::new(archive), next: Cell::new(0) };
            Value::Resource(interp.new_resource("Zip Directory", Box::new(directory)))
        }
        Err(error) => Value::Int(error),
    })
}

fn read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let resource = args.resource(0);
    let found = resource.as_ref().and_then(|resource| {
        with_data(resource, |directory: &Directory| {
            let index = directory.next.get();
            if index >= directory.archive.slots.len() {
                return None;
            }
            directory.next.set(index + 1);
            Some(Item { archive: Rc::downgrade(&directory.archive), index: index as i64, rest: RefCell::new(None) })
        })
    });
    match found {
        None => Err(interp.type_error("zip_read(): supplied resource is not a valid Zip Directory resource")),
        Some(None) => Ok(Value::Bool(false)),
        Some(Some(item)) => Ok(Value::Resource(interp.new_resource("Zip Entry", Box::new(item)))),
    }
}

fn item(interp: &Interp, args: &Args, at: usize) -> Result<(Option<Rc<Archive>>, i64, Rc<Resource>)> {
    let resource = args.resource(at);
    let found = resource.as_ref().and_then(|r| with_data(r, |i: &Item| (i.archive.upgrade(), i.index)));
    match (found, resource) {
        (Some((archive, index)), Some(resource)) => Ok((archive, index, resource)),
        _ => {
            let function = &args.function.name;
            Err(interp.type_error(format!("{function}(): supplied resource is not a valid Zip Entry resource")))
        }
    }
}

fn entry_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (archive, index, resource) = item(interp, args, 0)?;
    let Some(archive) = archive else {
        return Ok(Value::Bool(false));
    };
    let length = usize::try_from(args.int_or(1, 1024)).ok().filter(|&l| l > 0).unwrap_or(1024);
    let part = with_data(&resource, |entry: &Item| {
        let mut rest = entry.rest.borrow_mut();
        if rest.is_none() {
            *rest = archive.contents(index, 0, None).ok().map(|contents| contents.data);
        }
        rest.as_mut().map(|rest| rest.drain(..length.min(rest.len())).collect::<Vec<u8>>())
    });
    Ok(part.flatten().map_or(Value::Bool(false), Value::str))
}

fn entry_stat(interp: &Interp, args: &mut Args, field: impl FnOnce(archive::Stat) -> Value) -> Result<Value> {
    let (archive, index, _) = item(interp, args, 0)?;
    let stat = archive.and_then(|archive| archive.stat(index, 0).ok());
    Ok(stat.map_or(Value::Bool(false), field))
}
