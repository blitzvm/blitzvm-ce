//! The paths already resolved, kept for `realpath_cache_ttl` seconds as
//! `Zend/zend_virtual_cwd.c` of php-src keeps them: what `realpath()` answers
//! can be older than the file system until the entry is cleared.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::include::{os_path, real_path};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct Cache {
    entries: RefCell<IndexMap<Vec<u8>, Entry>>,
}

struct Entry {
    real: Vec<u8>,
    is_dir: bool,
    expires: i64,
}

impl Entry {
    /// What `realpath_cache_add` counts: a bucket and its strings.
    fn size(&self, path: &[u8]) -> usize {
        let second = if self.real == path { 0 } else { self.real.len() + 1 };
        48 + path.len() + 1 + second
    }
}

pub fn register(table: &mut Table) {
    table.add("realpath_cache_get", realpath_cache_get);
    table.add("realpath_cache_size", realpath_cache_size);
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

fn absolute(path: &[u8]) -> Vec<u8> {
    if path.starts_with(b"/") {
        return path.to_vec();
    }
    let Ok(current) = std::env::current_dir() else {
        return path.to_vec();
    };
    current.join(os_path(path)).into_os_string().as_bytes().to_vec()
}

fn used(entries: &IndexMap<Vec<u8>, Entry>) -> usize {
    entries.iter().map(|(path, entry)| entry.size(path)).sum()
}

/// The resolved path of an existing file.
pub fn resolve(interp: &Interp, path: &[u8]) -> Option<Vec<u8>> {
    let cache = interp.state::<Cache>();
    let path = absolute(path);
    let time = now();
    if let Some(entry) = cache.entries.borrow().get(&path)
        && entry.expires >= time
    {
        return Some(entry.real.clone());
    }
    let real = real_path(&path)?;
    let limit = usize::try_from(interp.ini.get_int("realpath_cache_size")).unwrap_or(0);
    let expires = time + interp.ini.get_int("realpath_cache_ttl");
    let mut entries = cache.entries.borrow_mut();
    let mut room = limit.saturating_sub(used(&entries));
    let mut add = |key: Vec<u8>, entry: Entry| {
        let size = entry.size(&key);
        if size <= room {
            room -= size;
            entries.insert(key, entry);
        }
    };
    // The directories on the way are resolved too.
    for above in os_path(&real).ancestors().skip(1) {
        let above = above.as_os_str().as_bytes();
        if above != b"/" {
            add(above.to_vec(), Entry { real: above.to_vec(), is_dir: true, expires });
        }
    }
    let is_dir = os_path(&real).is_dir();
    add(path, Entry { real: real.clone(), is_dir, expires });
    Some(real)
}

/// Forgets one path, or all of them.
pub fn forget(interp: &Interp, path: Option<&[u8]>) {
    let cache = interp.state::<Cache>();
    match path {
        Some(path) => {
            cache.entries.borrow_mut().shift_remove(&absolute(path));
        }
        None => cache.entries.borrow_mut().clear(),
    }
}

/// `realpath_cache_key`
fn key(path: &[u8]) -> u64 {
    path.iter().fold(2_166_136_261, |hash: u64, &byte| hash.wrapping_mul(16_777_619) ^ (byte as i8 as u64))
}

fn realpath_cache_get(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let cache = interp.state::<Cache>();
    let mut out = Array::new();
    for (path, entry) in cache.entries.borrow().iter() {
        let hash = key(path);
        let mut fields = Array::new();
        let shown = i64::try_from(hash).map_or(Value::Float(hash as f64), Value::Int);
        fields.set_str("key", shown);
        fields.set_str("is_dir", Value::Bool(entry.is_dir));
        fields.set_str("realpath", Value::str(entry.real.clone()));
        fields.set_str("expires", Value::Int(entry.expires));
        out.set(Key::Str(Rc::new(path.clone())), Value::array(fields));
    }
    Ok(Value::array(out))
}

fn realpath_cache_size(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let cache = interp.state::<Cache>();
    let size = used(&cache.entries.borrow());
    Ok(Value::Int(size as i64))
}
