//! The zip extension: `ZipArchive`, the `zip://` streams and the old
//! `zip_open` functions.
//!
//! PHP uses libzip; here the format is read and written by `format.rs`, and
//! the pending changes of an archive are kept by `archive.rs`. The behaviour
//! of the class follows php-src ext/zip (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md). Entries are stored or deflated;
//! libzip's other compression methods are not there.

mod aes;
mod archive;
mod format;
mod legacy;
mod methods;
mod names;
mod stream;

use crate::builtin::{declared, Builtin};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::Object;
use indexmap::IndexMap;
use std::rc::Rc;

pub use stream::open as open_url;

/// What `ZipArchive` shows of its archive, which scripts cannot set.
pub const READ_ONLY: [&[u8]; 6] = [b"lastId", b"status", b"statusSys", b"numFiles", b"filename", b"comment"];

/// The object is going: what it has open is written.
pub fn release(interp: &Interp, object: &Object) -> Result<()> {
    methods::release(interp, object)
}

pub const EXTENSION: Extension = Extension {
    name: "zip",
    listed: true,
    functions: legacy::register,
    methods: register_methods,
    prelude: include_str!("zip.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("zip_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

fn register_methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    for (method, handler) in methods::METHODS {
        let name = format!("ZipArchive::{method}");
        table.insert(name.clone(), Rc::new(declared(&name, *handler)));
    }
}
