//! The temporary files of uploads. PHP removes them when a request ends,
//! however it ends; so they go when the request's list does, and before the
//! process is left by any way that runs code first.

use std::collections::{BTreeSet, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The files of all requests in the process.
static MADE: Mutex<BTreeSet<Vec<u8>>> = Mutex::new(BTreeSet::new());

fn made() -> MutexGuard<'static, BTreeSet<Vec<u8>>> {
    MADE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn delete(path: &[u8]) {
    let _ = std::fs::remove_file(std::ffi::OsStr::from_bytes(path));
}

/// Removes every upload that is left. For the last moment of a process, which
/// does not drop what its threads hold.
pub fn remove_all_uploads() {
    for path in std::mem::take(&mut *made()) {
        delete(&path);
    }
}

/// The uploads of one request.
#[derive(Default)]
pub struct Uploads(HashSet<Vec<u8>>);

impl Uploads {
    pub(crate) fn insert(&mut self, path: Vec<u8>) {
        made().insert(path.clone());
        self.0.insert(path);
    }

    pub(crate) fn contains(&self, path: &[u8]) -> bool {
        self.0.contains(path)
    }

    /// A file the script moved away is no longer ours to delete.
    pub(crate) fn forget(&mut self, path: &[u8]) {
        made().remove(path);
        self.0.remove(path);
    }

    pub(crate) fn clear(&mut self) {
        for path in self.0.drain() {
            // Gone already if the process is ending.
            if made().remove(&path) {
                delete(&path);
            }
        }
    }
}

impl Drop for Uploads {
    fn drop(&mut self) {
        self.clear();
    }
}
