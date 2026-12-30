//! PHP's "standard" extension.

mod arrays;
mod browscap;
pub(crate) mod assert;
#[cfg(feature = "intl")]
pub(crate) use arrays::zend_sort;
#[cfg(feature = "soap")]
pub(crate) use strings::decode_base64;
pub mod file;
mod debug_dump;
mod dns;
pub(crate) mod head;
mod highlight;
mod ini_file;
pub(crate) mod image;
#[cfg(feature = "gd")]
pub(crate) use image::is_avif;
pub(crate) mod mail;
mod math;
mod net;
mod options;
pub(crate) mod output;
pub(crate) mod crypt;
mod password;
pub(crate) mod poll;
mod script;
pub mod serialize;
pub(crate) mod url_rewriter;
pub(crate) mod strings;
mod credits;
pub(crate) mod info;
pub(crate) mod system;
pub(crate) mod ticks;
mod types;
mod var;

use crate::builtin::Table;

pub fn functions(table: &mut Table) {
    file::register(table);
    arrays::register(table);
    assert::register(table);
    math::register(table);
    head::register(table);
    debug_dump::register(table);
    highlight::register(table);
    system::register(table);
    credits::register(table);
    info::register(table);
    browscap::register(table);
    ticks::register(table);
    ini_file::register(table);
    image::register(table);
    mail::register(table);
    url_rewriter::register(table);
    net::register(table);
    dns::register(table);
    options::register(table);
    output::register(table);
    crypt::register(table);
    password::register(table);
    poll::register(table);
    script::register(table);
    types::register(table);
    var::register(table);
    serialize::register(table);
    strings::register(table);
}

/// The parts of the extension written in PHP.
pub fn preludes() -> Vec<&'static str> {
    let mut sources = vec![
        math::prelude(),
        serialize::PRELUDE,
        include_str!("arrays/sort_direction.php"),
        poll::PRELUDE,
        include_str!("file/errors.php"),
    ];
    sources.extend(strings::preludes());
    sources
}
