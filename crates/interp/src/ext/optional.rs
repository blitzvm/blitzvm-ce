//! The extensions a cargo feature leaves in or out: what each adds.

use crate::builtin::{Builtin, Table};
use crate::control::Result;
use crate::interp::Interp;
use indexmap::IndexMap;
use std::rc::Rc;

pub struct Extension {
    /// As `extension_loaded` names it.
    pub name: &'static str,
    /// Whether `extension_loaded` and the list of extensions name it.
    pub listed: bool,
    pub functions: fn(&mut Table),
    pub methods: fn(&mut IndexMap<String, Rc<Builtin>>),
    /// The classes, in PHP.
    pub prelude: &'static str,
    /// Lines as in `stubs/constants.tsv`.
    pub constants: &'static str,
    /// The settings and their values without a php.ini.
    pub ini: &'static [(&'static str, &'static str)],
    /// Whether a function of this name is one of the extension's.
    pub owns: fn(&str) -> bool,
    /// What it does as a script starts.
    pub start: fn(&Interp) -> Result<()>,
    /// Asked before `ini_set` changes a setting: `false` refuses it.
    pub alter: fn(&Interp, &str, &[u8]) -> Result<bool>,
}

/// False for an extension whose library is loaded at run time and is not on
/// this machine.
pub fn present(name: &str) -> bool {
    match name {
        #[cfg(feature = "pdo_firebird")]
        "pdo_firebird" => found(blitz_firebird::available),
        #[cfg(feature = "pdo_dblib")]
        "pdo_dblib" => found(blitz_dblib::available),
        #[cfg(any(feature = "odbc", feature = "pdo_odbc"))]
        "odbc" | "PDO_ODBC" | "pdo_odbc" => found(blitz_odbc::available),
        #[cfg(feature = "snmp")]
        "snmp" => found(super::snmp::available),
        #[cfg(feature = "enchant")]
        "enchant" => found(blitz_enchant::available),
        #[cfg(feature = "tidy")]
        "tidy" => found(blitz_tidy::available),
        #[cfg(feature = "ldap")]
        "ldap" => found(blitz_ldap::available),
        _ => true,
    }
}

/// Whether the library of an extension that loads one is on this machine.
#[cfg(any(feature = "pdo_firebird", feature = "pdo_dblib", feature = "odbc", feature = "pdo_odbc", feature = "snmp", feature = "enchant", feature = "tidy", feature = "ldap"))]
fn found(library: fn() -> bool) -> bool {
    // The test below declares the classes as if every library were there, and
    // as if none were.
    #[cfg(test)]
    if let Some(assumed) = tests::ASSUMED.get() {
        return assumed;
    }
    library()
}

/// The extensions the program has: those built in whose library, if loaded as
/// the program runs, was found. One without it has no functions, classes,
/// constants or settings.
pub fn loaded() -> impl Iterator<Item = &'static Extension> {
    EXTENSIONS.iter().filter(|extension| present(extension.name))
}

/// The classes of an extension, in PHP, as the libraries here give them.
pub fn prelude(extension: &'static Extension) -> &'static str {
    match extension.name {
        #[cfg(feature = "pdo_pgsql")]
        "pdo_pgsql" => super::pdo_pgsql::prelude(),
        _ => extension.prelude,
    }
}

pub fn start_request(interp: &Interp) -> Result<()> {
    for extension in loaded() {
        (extension.start)(interp)?;
    }
    crate::ext::mbstring::start_output_handler(interp);
    Ok(())
}

/// Whether every extension lets the setting be changed.
pub fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    for extension in loaded() {
        if !(extension.alter)(interp, name, value)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub const EXTENSIONS: &[Extension] = &[
    super::opcache::EXTENSION,
    #[cfg(feature = "ffi")]
    super::ffi::EXTENSION,
    #[cfg(feature = "tidy")]
    super::tidy::EXTENSION,
    #[cfg(feature = "bcmath")]
    super::bcmath::EXTENSION,
    #[cfg(feature = "calendar")]
    super::calendar::EXTENSION,
    #[cfg(feature = "gmp")]
    super::gmp::EXTENSION,
    #[cfg(feature = "uri")]
    super::uri::EXTENSION,
    #[cfg(feature = "curl")]
    super::curl::EXTENSION,
    #[cfg(feature = "xsl")]
    super::xsl::EXTENSION,
    #[cfg(feature = "pdo_firebird")]
    super::pdo_firebird::EXTENSION,
    #[cfg(feature = "pdo_dblib")]
    super::pdo_dblib::EXTENSION,
    #[cfg(feature = "pdo_pgsql")]
    super::pdo_pgsql::EXTENSION,
    #[cfg(feature = "pgsql")]
    super::pgsql::EXTENSION,
    #[cfg(feature = "zip")]
    super::zip::EXTENSION,
    #[cfg(feature = "gd")]
    super::gd::EXTENSION,
    #[cfg(feature = "intl")]
    super::intl::EXTENSION,
    #[cfg(feature = "fileinfo")]
    super::fileinfo::EXTENSION,
    #[cfg(feature = "exif")]
    super::exif::EXTENSION,
    #[cfg(feature = "pcntl")]
    super::pcntl::EXTENSION,
    #[cfg(feature = "posix")]
    super::posix::EXTENSION,
    #[cfg(feature = "sockets")]
    super::sockets::EXTENSION,
    #[cfg(feature = "sodium")]
    super::sodium::EXTENSION,
    #[cfg(feature = "sqlite3")]
    super::sqlite3::EXTENSION,
    #[cfg(feature = "xmlreader")]
    super::xmlreader::EXTENSION,
    #[cfg(feature = "zlib")]
    super::zlib::EXTENSION,
    #[cfg(feature = "gettext")]
    super::gettext::EXTENSION,
    #[cfg(feature = "readline")]
    super::readline::EXTENSION,
    #[cfg(feature = "ldap")]
    super::ldap::EXTENSION,
    #[cfg(feature = "bz2")]
    super::bz2::EXTENSION,
    #[cfg(feature = "shmop")]
    super::shmop::EXTENSION,
    #[cfg(feature = "ftp")]
    super::ftp::EXTENSION,
    #[cfg(feature = "soap")]
    super::soap::EXTENSION,
    #[cfg(feature = "sysvmsg")]
    super::sysvmsg::EXTENSION,
    #[cfg(feature = "sysvsem")]
    super::sysvsem::EXTENSION,
    #[cfg(feature = "sysvshm")]
    super::sysvshm::EXTENSION,
    #[cfg(feature = "zend_test")]
    super::zend_test::EXTENSION,
    #[cfg(feature = "dba")]
    super::dba::EXTENSION,
    #[cfg(feature = "odbc")]
    super::odbc::EXTENSION,
    #[cfg(feature = "pdo_odbc")]
    super::pdo_odbc::EXTENSION,
    #[cfg(feature = "snmp")]
    super::snmp::EXTENSION,
    #[cfg(feature = "enchant")]
    super::enchant::EXTENSION,
];

#[cfg(test)]
mod tests {
    use crate::interp::{Interp, Options};
    use crate::web::Sapi;
    use std::cell::Cell;

    thread_local! {
        pub static ASSUMED: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// A prelude that does not compile or declare ends every script, but only
    /// where the library of its extension is installed.
    #[test]
    fn every_prelude_loads_with_and_without_the_libraries() {
        for libraries in [true, false] {
            ASSUMED.set(Some(libraries));
            let interp = Interp::new(Options { ini: Vec::new(), args: Vec::new(), sapi: Sapi::Cli });
            assert!(interp.load_prelude().is_ok(), "the preludes, libraries taken as present: {libraries}");
        }
        ASSUMED.set(None);
    }
}
