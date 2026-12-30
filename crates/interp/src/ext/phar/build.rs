//! `Phar::buildFromIterator`, which `buildFromDirectory` goes through too.
//! Follows php-src 8.6 ext/phar/phar_object.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::classes::{archive, put, read_file, save, throw, writable};
use super::names;
use super::registry::Handle;
use crate::builtin::Args;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Object, Value};

/// What one element of the iterator asks to be added.
struct Item {
    name: Vec<u8>,
    data: Vec<u8>,
    mode: Option<u32>,
    modified: u32,
    /// The path read, for the array that is returned.
    opened: Vec<u8>,
}

struct Build<'a> {
    interp: &'a Interp,
    /// The class of the iterator, which messages name.
    class: String,
    base: Vec<u8>,
}

impl Build<'_> {
    fn fail(&self, what: impl AsRef<str>) -> crate::control::Unwind {
        throw(self.interp, "UnexpectedValueException", format!("Iterator {} returned {}", self.class, what.as_ref()))
    }

    fn call(&self, object: &Object, method: &str) -> Result<Value> {
        self.interp.call_named_method(object, method, Vec::new())
    }

    fn key(&self, iterator: &Object) -> Result<Vec<u8>> {
        match self.call(iterator, "key")? {
            Value::String(key) => Ok(key.to_vec()),
            _ => Err(self.fail("an invalid key (must return a string)")),
        }
    }

    /// The name in the archive of a file below the base directory.
    fn below_base(&self, path: &[u8]) -> Result<Option<Vec<u8>>> {
        let base = super::registry::full_path(&self.base);
        let rest = path
            .strip_prefix(base.as_slice())
            .filter(|rest| rest.is_empty() || rest.starts_with(b"/") || base.ends_with(b"/"));
        let Some(rest) = rest else {
            return Err(self.fail(format!(
                "a path \"{}\" that is not in the base directory \"{}\"",
                show(path),
                show(&base)
            )));
        };
        let rest = rest.strip_prefix(b"/").unwrap_or(rest);
        Ok((!rest.is_empty()).then(|| rest.to_vec()))
    }

    fn open(&self, path: &[u8]) -> Result<(Vec<u8>, Option<u32>)> {
        let failed = || self.fail(format!("a file that could not be opened \"{}\"", show(path)));
        if !crate::ext::standard::file::basedir::allowed(self.interp, "Phar::buildFromIterator", path)? {
            return Err(self.fail(format!("a path \"{}\" that open_basedir prevents opening", show(path))));
        }
        read_file(self.interp, path)?.ok_or_else(failed)
    }

    fn item(&self, iterator: &Object) -> Result<Option<Item>> {
        let interp = self.interp;
        let value = self.call(iterator, "current")?;
        let current = value.clone();
        let invalid = || self.fail("an invalid value (must return a string, a stream, or an SplFileInfo object)");
        let (name, path) = match value {
            Value::Resource(resource) => {
                let name = self.key(iterator)?;
                let data = crate::ext::standard::file::with_stream(
                    interp,
                    "Phar::buildFromIterator",
                    "iterator",
                    Some(resource),
                    |stream| stream.read_through(interp, usize::MAX),
                )?;
                let data = data.unwrap_or_default();
                let opened = b"[stream]".to_vec();
                return Ok(Some(Item { name, data, mode: None, modified: now(), opened }));
            }
            Value::String(path) => {
                let path = path.to_vec();
                if self.base.is_empty() {
                    (self.key(iterator)?, path)
                } else {
                    match self.below_base(&path)? {
                        Some(name) => (name, path),
                        None => return Ok(None),
                    }
                }
            }
            Value::Object(ref file) if interp.instance_of_name(file.class_id(), b"SplFileInfo") => {
                if self.base.is_empty() {
                    let why = format!(
                        "Iterator {} returns an SplFileInfo object, so base directory must be specified",
                        self.class
                    );
                    return Err(throw(interp, "BadMethodCallException", why));
                }
                // What the method throws is kept as the previous exception.
                let (returned, thrown) = match self.call(file, "getPathname") {
                    Ok(value) => (value, None),
                    Err(Unwind::Throw(thrown)) => (Value::Null, Some(thrown)),
                    Err(unwind) => return Err(unwind),
                };
                let Value::String(path) = returned else {
                    let failure = throw(interp, "UnexpectedValueException", "getPathname() must return a string");
                    if let (Unwind::Throw(new), Some(previous)) = (&failure, thrown) {
                        interp.chain_previous(new, previous);
                    }
                    return Err(failure);
                };
                let path = path.to_vec();
                if std::fs::metadata(crate::include::os_path(&path)).is_ok_and(|m| m.is_dir()) {
                    return Ok(None);
                }
                let path = super::registry::full_path(&path);
                match self.below_base(&path)? {
                    Some(name) => (name, path),
                    None => return Ok(None),
                }
            }
            _ => return Err(invalid()),
        };
        let (data, mode) = self.open(&path)?;
        let modified = match &value_time(self, &current, &name)? {
            Some(time) => *time,
            None => now(),
        };
        let opened = super::registry::full_path(&path);
        Ok(Some(Item { name, data, mode, modified, opened }))
    }
}

/// A class of the program's own says when its file was changed.
fn value_time(build: &Build, current: &Value, name: &[u8]) -> Result<Option<u32>> {
    let Value::Object(file) = current else { return Ok(None) };
    let interp = build.interp;
    if !interp.instance_of_name(file.class_id(), b"SplFileInfo") {
        return Ok(None);
    }
    // As for getPathname, what the method throws becomes the previous.
    let (returned, thrown) = match build.call(file, "getMTime") {
        Ok(value) => (value, None),
        Err(Unwind::Throw(thrown)) => (Value::Null, Some(thrown)),
        Err(unwind) => return Err(unwind),
    };
    let Value::Int(time) = returned else {
        let why = format!("Entry {} cannot be created: getMTime() must return an int", show(name));
        let failure = throw(interp, "BadMethodCallException", why);
        if let (Unwind::Throw(new), Some(previous)) = (&failure, thrown) {
            interp.chain_previous(new, previous);
        }
        return Err(failure);
    };
    let time = u32::try_from(time).map_err(|_| {
        let why = format!("Entry {} cannot be created: timestamp is limited to 32-bit", show(name));
        throw(interp, "BadMethodCallException", why)
    })?;
    Ok(Some(time))
}

fn add(build: &Build, handle: &Handle, item: Item, added: &mut Array) -> Result<()> {
    let interp = build.interp;
    if names::is_magic(&item.name) {
        return Ok(());
    }
    put(interp, handle, &item.name, item.data, item.mode)?;
    if let Some(entry) = handle.borrow_mut().manifest.get_mut(&item.name) {
        entry.timestamp = item.modified;
    }
    let key = interp.array_key(&Value::str(item.name))?;
    added.set(key, Value::str(item.opened));
    Ok(())
}

pub fn build_from_iterator(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Value::Object(mut iterator) = args.get(0) else { return Ok(Value::Null) };
    let base = args.non_null(1).map(|v| interp.to_string(&v)).transpose()?;
    let base = base.map(|b| b.to_vec()).unwrap_or_default();
    let handle = archive(interp, args)?;
    writable(interp, &handle, "UnexpectedValueException", "Cannot write out phar archive, phar is read-only")?;
    let build = Build { interp, class: String::from_utf8_lossy(&iterator.class_name()).into_owned(), base };
    while interp.instance_of_name(iterator.class_id(), b"IteratorAggregate") {
        match build.call(&iterator, "getIterator")? {
            Value::Object(inner) => iterator = inner,
            _ => break,
        }
    }
    let mut added = Array::new();
    build.call(&iterator, "rewind")?;
    while convert::to_bool(&build.call(&iterator, "valid")?) {
        if let Some(item) = build.item(&iterator)? {
            add(&build, &handle, item, &mut added)?;
        }
        build.call(&iterator, "next")?;
    }
    save(interp, &handle, "PharException")?;
    Ok(Value::array(added))
}
