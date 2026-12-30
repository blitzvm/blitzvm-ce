//! The built-in functions, classes and methods, one folder per extension.

pub mod core;
pub mod ctype;
pub mod dom;
pub mod json;
pub mod libxml;
pub mod mbstring;
pub mod mysqli;
pub mod mysqlnd;
pub mod opcache;
pub mod openssl;
pub mod pcre;
pub mod pdo;
#[cfg(feature = "pdo_dblib")]
pub mod pdo_dblib;
pub mod pdo_mysql;
#[cfg(feature = "pdo_firebird")]
pub mod pdo_firebird;
#[cfg(feature = "odbc")]
pub mod odbc;
#[cfg(feature = "pdo_odbc")]
pub mod pdo_odbc;
#[cfg(feature = "pdo_pgsql")]
pub mod pdo_pgsql;
#[cfg(feature = "pgsql")]
pub mod pgsql;
pub mod pdo_sqlite;
pub mod phar;
pub mod random;
#[cfg(feature = "bcmath")]
pub mod bcmath;
#[cfg(feature = "calendar")]
pub mod calendar;
#[cfg(feature = "gmp")]
pub mod gmp;
pub mod date;
pub mod filter;
pub mod iconv;
pub mod spl;
pub mod reflection;
pub mod session;
pub mod simplexml;
pub mod standard;
pub mod tokenizer;
#[cfg(feature = "uri")]
pub mod uri;
pub mod weak;
pub mod xml;
pub mod xmlwriter;
pub mod optional;
#[cfg(feature = "curl")]
pub mod curl;
#[cfg(feature = "ffi")]
pub mod ffi;
#[cfg(feature = "fileinfo")]
pub mod fileinfo;
#[cfg(feature = "intl")]
pub mod intl;
#[cfg(feature = "gd")]
pub mod gd;
#[cfg(feature = "sodium")]
pub mod sodium;
#[cfg(feature = "sqlite3")]
pub mod sqlite3;
#[cfg(feature = "zip")]
pub mod zip;
#[cfg(feature = "exif")]
pub mod exif;
#[cfg(feature = "pcntl")]
pub mod pcntl;
#[cfg(feature = "posix")]
pub mod posix;
#[cfg(feature = "sockets")]
pub mod sockets;
#[cfg(feature = "xmlreader")]
pub mod xmlreader;
#[cfg(feature = "zlib")]
pub mod zlib;
#[cfg(feature = "gettext")]
pub mod gettext;
#[cfg(feature = "readline")]
pub mod readline;
#[cfg(feature = "ldap")]
pub mod ldap;
#[cfg(feature = "bz2")]
pub mod bz2;
#[cfg(feature = "shmop")]
pub mod shmop;
#[cfg(feature = "ftp")]
pub mod ftp;
#[cfg(feature = "snmp")]
pub mod snmp;
#[cfg(feature = "xsl")]
pub mod xsl;
#[cfg(feature = "tidy")]
pub mod tidy;
#[cfg(feature = "soap")]
pub mod soap;
#[cfg(feature = "sysvmsg")]
pub mod sysvmsg;
#[cfg(feature = "sysvsem")]
pub mod sysvsem;
#[cfg(feature = "sysvshm")]
pub mod sysvshm;
#[cfg(feature = "zend_test")]
pub mod zend_test;
#[cfg(feature = "dba")]
pub mod dba;
#[cfg(feature = "enchant")]
pub mod enchant;

use crate::builtin::{Builtin, Table};
use indexmap::IndexMap;
use std::rc::Rc;

pub fn functions() -> IndexMap<Vec<u8>, Rc<Builtin>> {
    let mut table = Table::new();
    core::functions(&mut table);
    ctype::register(&mut table);
    json::register(&mut table);
    pcre::register(&mut table);
    filter::register(&mut table);
    tokenizer::register(&mut table);
    openssl::register(&mut table);
    random::register(&mut table);
    standard::functions(&mut table);
    spl::functions(&mut table);
    date::functions(&mut table);
    // After standard: `mb_parse_str` is another name of `parse_str`.
    mbstring::register(&mut table);
    iconv::register(&mut table);
    reflection::functions(&mut table);
    libxml::register(&mut table);
    dom::register(&mut table);
    xmlwriter::register(&mut table);
    xml::register(&mut table);
    simplexml::register(&mut table);
    pdo::register(&mut table);
    session::register(&mut table);
    mysqli::register(&mut table);
    crate::web::functions::register(&mut table);
    for extension in optional::loaded() {
        (extension.functions)(&mut table);
    }
    table.functions
}

/// Methods of built-in classes that are written in Rust.
pub fn methods() -> IndexMap<String, Rc<Builtin>> {
    let mut methods = IndexMap::new();
    core::classes::methods(&mut methods);
    core::fibers::methods(&mut methods);
    reflection::lazy::methods(&mut methods);
    weak::methods(&mut methods);
    date::methods(&mut methods);
    phar::methods(&mut methods);
    dom::methods(&mut methods);
    xmlwriter::methods(&mut methods);
    simplexml::methods(&mut methods);
    pdo::methods(&mut methods);
    pdo_sqlite::methods(&mut methods);
    random::methods(&mut methods);
    openssl::session::methods(&mut methods);
    pdo_mysql::methods(&mut methods);
    session::methods(&mut methods);
    mysqli::methods(&mut methods);
    for extension in optional::loaded() {
        (extension.methods)(&mut methods);
    }
    methods
}

/// The parts of the extensions written in PHP, loaded before every script.
pub fn preludes() -> Vec<&'static str> {
    let mut sources = vec![include_str!("core/core.php"), weak::PRELUDE, json::PRELUDE, standard::file::PRELUDE, standard::file::FILTER_PRELUDE];
    sources.extend(standard::preludes());
    sources.extend(spl::preludes());
    sources.push(phar::PRELUDE);
    sources.push(openssl::PRELUDE);
    sources.push(filter::PRELUDE);
    sources.push(tokenizer::PRELUDE);
    sources.extend(date::preludes());
    sources.extend(reflection::preludes());
    sources.push(libxml::PRELUDE);
    sources.push(dom::PRELUDE);
    sources.push(dom::modern::PRELUDE);
    sources.push(xmlwriter::PRELUDE);
    sources.push(xml::PRELUDE);
    sources.push(simplexml::PRELUDE);
    sources.push(pdo::PRELUDE);
    sources.push(pdo_sqlite::PRELUDE);
    sources.push(random::PRELUDE);
    sources.push(pdo_mysql::PRELUDE);
    sources.push(session::PRELUDE);
    sources.push(mysqli::PRELUDE);
    sources.push(crate::web::functions::PRELUDE);
    sources.extend(optional::loaded().map(optional::prelude));
    sources
}
