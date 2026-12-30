//! The bz2 extension: `bzcompress`/`bzdecompress`, bzip2 files as streams
//! (`bzopen` and `compress.bzip2://`) and the `bzip2.*` stream filters. The
//! compression is the `bzip2` crate's (libbzip2's algorithm in Rust).
//!
//! Behaviour follows php-src ext/bz2 (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod codec;
mod file;
mod filter;

use crate::builtin::Table;
use crate::ext::optional::Extension;

pub use file::open;
pub use filter::filter;

pub const EXTENSION: Extension = Extension {
    name: "bz2",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: "",
    constants: "",
    ini: &[],
    owns: |name| name.starts_with("bz"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

fn register(table: &mut Table) {
    codec::register(table);
    file::register(table);
}
