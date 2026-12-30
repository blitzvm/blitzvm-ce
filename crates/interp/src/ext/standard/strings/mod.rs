//! The string functions of the "standard" extension, split by topic.

pub(crate) mod basic;
pub(crate) use basic::locale::utf8_ctype;
#[cfg(feature = "soap")]
pub(crate) use encoding::decode_base64;
mod common;
pub(crate) mod csv;
pub(crate) mod encoding;
mod format;
pub(crate) mod hashing;
pub(crate) mod html;
mod pack;
mod replace;
mod search;
mod similarity;
pub(crate) mod split_join;
pub(crate) mod sscanf;
mod trim_pad;
mod version;

use crate::builtin::Table;

/// The classes of these functions that are written in PHP.
pub fn preludes() -> Vec<&'static str> {
    vec![hashing::PRELUDE]
}

pub fn register(table: &mut Table) {
    basic::register(table);
    csv::register(table);
    encoding::register(table);
    format::register(table);
    hashing::register(table);
    html::register(table);
    pack::register(table);
    replace::register(table);
    search::register(table);
    similarity::register(table);
    split_join::register(table);
    sscanf::register(table);
    trim_pad::register(table);
    version::register(table);
}
