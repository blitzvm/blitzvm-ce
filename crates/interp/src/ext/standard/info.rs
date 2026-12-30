//! `phpinfo()` and what each extension says about itself,
//! as php-src ext/standard/info.c and the extensions' `PHP_MINFO_FUNCTION`s
//! print them: as text on the command line, as a page for a web server.
//
// A close port of `ext/standard/info.c` in php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Rasmus Lerdorf, Zeev Suraski and Colin Viebrock.

use super::credits;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::core::{extensions, ini_owner};
use crate::interp::Interp;
use blitz_runtime::{Key, Value};

const GENERAL: i64 = 1;
const CREDITS: i64 = 2;
const CONFIGURATION: i64 = 4;
const MODULES: i64 = 8;
const ENVIRONMENT: i64 = 16;
const VARIABLES: i64 = 32;
const LICENSE: i64 = 64;

const LICENSE_TEXT: &str = "License\n\nPHP is free software. You may redistribute it and/or modify it under the\nterms of the Modified BSD License (SPDX-License-Identifier: BSD-3-Clause).\n\nCopyright © The PHP Group and Contributors.\nCopyright © Zend Technologies Ltd., a subsidiary company of\n    Perforce Software, Inc.\n\nRedistribution and use in source and binary forms, with or without\nmodification, are permitted provided that the following conditions are met:\n\n1. Redistributions of source code must retain the above copyright notice, this\n   list of conditions and the following disclaimer.\n\n2. Redistributions in binary form must reproduce the above copyright notice,\n   this list of conditions and the following disclaimer in the documentation\n   and/or other materials provided with the distribution.\n\n3. Neither the name of the copyright holder nor the names of its\n   contributors may be used to endorse or promote products derived from\n   this software without specific prior written permission.\n\nTHIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS \"AS IS\"\nAND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE\nIMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE\nDISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE\nFOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL\nDAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR\nSERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER\nCAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,\nOR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE\nOF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.\n";

const SPL_INTERFACES: &str = "OuterIterator, RecursiveIterator, SeekableIterator, SplObserver, SplSubject";
const SPL_CLASSES: &str = "AppendIterator, ArrayIterator, ArrayObject, BadFunctionCallException, BadMethodCallException, CachingIterator, CallbackFilterIterator, DirectoryIterator, DomainException, EmptyIterator, FilesystemIterator, FilterIterator, GlobIterator, InfiniteIterator, InvalidArgumentException, IteratorIterator, LengthException, LimitIterator, LogicException, MultipleIterator, NoRewindIterator, OutOfBoundsException, OutOfRangeException, OverflowException, ParentIterator, RangeException, RecursiveArrayIterator, RecursiveCachingIterator, RecursiveCallbackFilterIterator, RecursiveDirectoryIterator, RecursiveFilterIterator, RecursiveIteratorIterator, RecursiveRegexIterator, RecursiveTreeIterator, RegexIterator, RuntimeException, SplDoublyLinkedList, SplFileInfo, SplFileObject, SplFixedArray, SplHeap, SplMinHeap, SplMaxHeap, SplObjectStorage, SplPriorityQueue, SplQueue, SplStack, SplTempFileObject, UnderflowException, UnexpectedValueException";

pub fn register(table: &mut Table) {
    table.add("phpinfo", phpinfo);
}

/// The settings shown as `On` or `Off`.
/// The settings ext/odbc words itself (`PHP_INI_DISP` of php_odbc.c).
fn odbc_setting(name: &str, value: &[u8]) -> Option<Vec<u8>> {
    let number = || crate::ini::parse_quantity(value);
    let written = || String::from_utf8_lossy(value);
    let worded = match name {
        "odbc.max_persistent" | "odbc.max_links" if number() == -1 => "Unlimited".to_string(),
        "odbc.defaultlrl" if number() <= 0 => "Passthru".to_string(),
        "odbc.defaultlrl" => format!("return up to {} bytes", written()),
        "odbc.defaultbinmode" => match number() {
            0 => "passthru".to_string(),
            1 => "return as is".to_string(),
            2 => "return as char".to_string(),
            _ => String::new(),
        },
        // SQL_CURSOR_FORWARD_ONLY and the three after it.
        "odbc.default_cursortype" => match number() {
            0 => "Forward Only cursor".to_string(),
            1 => "Keyset driven cursor".to_string(),
            2 => "Dynamic cursor".to_string(),
            3 => "Static cursor".to_string(),
            _ => format!("Unknown cursor model {}", written()),
        },
        _ => return None,
    };
    Some(worded.into_bytes())
}

fn is_switch(name: &str) -> bool {
    matches!(
        name,
        "display_errors" | "display_startup_errors" | "enable_dl" | "error_include_args" | "expose_php" | "html_errors"
            | "xmlrpc_errors" | "ignore_user_abort" | "implicit_flush" | "log_errors" | "ignore_repeated_errors"
            | "ignore_repeated_source" | "report_memleaks" | "report_zend_debug" | "register_argc_argv"
            | "auto_globals_jit" | "short_open_tag" | "file_uploads" | "mail.add_x_header" | "mail.mixed_lf_and_crlf"
            | "allow_url_fopen" | "allow_url_include" | "enable_post_data_reading" | "assert.active" | "assert.bail"
            | "assert.warning" | "assert.exception" | "fatal_error_backtraces" | "zend.multibyte"
            | "zend.detect_unicode" | "zend.signal_check" | "zend.exception_ignore_args" | "zend.enable_gc"
            | "auto_detect_line_endings" | "pcre.jit" | "phar.readonly" | "phar.require_hash" | "mysqli.allow_persistent"
            | "mysqli.rollback_on_cached_plink" | "mysqli.allow_local_infile" | "mbstring.encoding_translation"
            | "mbstring.strict_detection" | "odbc.allow_persistent" | "odbc.check_persistent" | "session.auto_start" | "session.cookie_secure" | "session.cookie_partitioned"
            | "session.cookie_httponly" | "session.use_cookies" | "session.use_only_cookies" | "session.use_strict_mode"
            | "session.use_trans_sid" | "session.lazy_write"
    )
}

/// What is being printed.
struct Page<'a> {
    interp: &'a Interp,
    html: bool,
    out: Vec<u8>,
}

impl<'a> Page<'a> {
    fn new(interp: &'a Interp) -> Page<'a> {
        Page { interp, html: interp.sapi.is_web(), out: Vec::new() }
    }

    fn put(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    fn escaped(&mut self, text: &[u8]) {
        if self.html {
            self.out.extend_from_slice(&crate::errors::escape_html(text));
        } else {
            self.out.extend_from_slice(text);
        }
    }

    fn head(&mut self, title: &str) {
        self.put(
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"DTD/xhtml1-transitional.dtd\">\n\
             <html xmlns=\"http://www.w3.org/1999/xhtml\"><head>\n",
        );
        self.put(&format!("<title>PHP 8.6.1 - {title}</title>"));
        self.put("<meta name=\"ROBOTS\" content=\"NOINDEX,NOFOLLOW,NOARCHIVE\" /></head>\n<body><div class=\"center\">\n");
    }

    fn table_start(&mut self) {
        self.put(if self.html { "<table>\n" } else { "\n" });
    }

    fn table_end(&mut self) {
        if self.html {
            self.put("</table>\n");
        }
    }

    fn header(&mut self, cells: &[&str]) {
        if self.html {
            self.put("<tr class=\"h\">");
            for cell in cells {
                self.put(&format!("<th>{cell}</th>"));
            }
            self.put("</tr>\n");
        } else {
            self.put(&cells.join(" => "));
            self.put("\n");
        }
    }

    fn row<T: AsRef<[u8]>>(&mut self, cells: &[T]) {
        if self.html {
            self.put("<tr>");
        }
        for (at, cell) in cells.iter().enumerate() {
            let cell = cell.as_ref();
            if self.html {
                self.put(if at == 0 { "<td class=\"e\">" } else { "<td class=\"v\">" });
            }
            if cell.is_empty() {
                self.put(if self.html { "<i>no value</i>" } else { " " });
            } else {
                self.escaped(cell);
                if !self.html && at + 1 < cells.len() {
                    self.put(" => ");
                }
            }
            if self.html {
                self.put(" </td>");
            }
        }
        self.put(if self.html { "</tr>\n" } else { "\n" });
    }

    fn hr(&mut self) {
        self.put(if self.html { "<hr />\n" } else { "\n\n _______________________________________________________________________\n\n" });
    }

    fn section(&mut self, name: &str) {
        if self.html {
            self.put(&format!("<h2>{name}</h2>\n"));
        } else {
            self.table_start();
            self.header(&[name]);
            self.table_end();
        }
    }

    fn constant(&self, name: &str) -> Vec<u8> {
        match self.interp.find_constant(name.as_bytes()) {
            Some(Value::String(text)) => text.to_vec(),
            Some(Value::Int(number)) => number.to_string().into_bytes(),
            _ => Vec::new(),
        }
    }

    /// What a function without arguments returns, as a string.
    fn called(&self, function: &str) -> Result<Vec<u8>> {
        let value = self.interp.call_value(&Value::from(function), Vec::new())?;
        Ok(self.interp.to_string(&value)?.to_vec())
    }

    /// The strings a function without arguments lists.
    fn listed(&self, function: &str, separator: &str) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        if let Value::Array(list) = self.interp.call_value(&Value::from(function), Vec::new())? {
            for value in list.values() {
                if !out.is_empty() {
                    out.extend_from_slice(separator.as_bytes());
                }
                out.extend_from_slice(&self.interp.to_string(&value)?);
            }
        }
        Ok(out)
    }

    /// The settings of one extension (`display_ini_entries`). `phpinfo()`
    /// has sorted them by name; `ReflectionExtension::info()` has them as
    /// they were registered.
    fn settings(&mut self, extension: &str) {
        let extension = extension.to_ascii_lowercase();
        let mut all = self.interp.ini.all();
        all.retain(|(name, _)| ini_owner(name) == extension);
        if extension == "date" {
            const ORDER: [&str; 5] = [
                "date.timezone", "date.default_latitude", "date.default_longitude", "date.sunset_zenith",
                "date.sunrise_zenith",
            ];
            all.sort_by_key(|(name, _)| ORDER.iter().position(|known| known == name));
        }
        if all.is_empty() {
            return;
        }
        self.table_start();
        self.header(&["Directive", "Local Value", "Master Value"]);
        for (name, local) in all {
            let master = self.interp.ini.initial(&name).unwrap_or_default();
            let shown = |value: Vec<u8>| {
                if name == "display_errors" && value.eq_ignore_ascii_case(b"stderr") {
                    b"STDERR".to_vec()
                } else if let Some(worded) = odbc_setting(&name, &value) {
                    worded
                } else if is_switch(&name) {
                    if crate::ini::parse_bool(&value) { b"On".to_vec() } else { b"Off".to_vec() }
                } else if value.is_empty() {
                    b"no value".to_vec()
                } else {
                    value
                }
            };
            let cells = [name.clone().into_bytes(), shown(local), shown(master)];
            self.row(&cells);
        }
        self.table_end();
    }

    /// What one extension says about itself (its `PHP_MINFO_FUNCTION`).
    fn info(&mut self, name: &str) -> Result<()> {
        let fixed = |rows: &[(&str, &str)]| {
            rows.iter().map(|&(label, value)| (label.to_string(), value.as_bytes().to_vec())).collect::<Vec<_>>()
        };
        let mut rows = match name {
            "Core" => fixed(&[("PHP Version", "8.6.1")]),
            "bz2" => fixed(&[("BZip2 Support", "Enabled")]),
            "calendar" => fixed(&[("Calendar support", "enabled")]),
            "ctype" => fixed(&[("ctype functions", "enabled")]),
            "curl" => fixed(&[("cURL support", "enabled")]),
            "date" => fixed(&[("date/time support", "enabled")]),
            "dom" => fixed(&[("DOM/XML", "enabled"), ("DOM/XML API Version", "20031129")]),
            "exif" => fixed(&[("EXIF Support", "enabled")]),
            "filter" => fixed(&[("Input Validation and Filtering", "enabled")]),
            "gd" => fixed(&[("GD Support", "enabled")]),
            "gettext" => fixed(&[("GetText Support", "enabled")]),
            "gmp" => fixed(&[("gmp support", "enabled")]),
            "iconv" => fixed(&[("iconv support", "enabled")]),
            "intl" => fixed(&[("Internationalization support", "enabled")]),
            "libxml" => fixed(&[("libXML support", "active")]),
            "mbstring" => fixed(&[("Multibyte Support", "enabled")]),
            "mysqli" => fixed(&[("MysqlI Support", "enabled"), ("Client API library version", "mysqlnd 8.6.1")]),
            "mysqlnd" => fixed(&[("mysqlnd", "enabled"), ("Version", "mysqlnd 8.6.1")]),
            "openssl" => fixed(&[("OpenSSL support", "enabled")]),
            "pcre" => fixed(&[("PCRE (Perl Compatible Regular Expressions) Support", "enabled")]),
            "PDO" => fixed(&[("PDO support", "enabled")]),
            "pdo_dblib" => fixed(&[("PDO Driver for FreeTDS/Sybase DB-lib", "enabled"), ("Flavour", "freetds")]),
            "pdo_mysql" => fixed(&[("PDO Driver for MySQL", "enabled"), ("Client API version", "mysqlnd 8.6.1")]),
            "pdo_pgsql" => fixed(&[("PDO Driver for PostgreSQL", "enabled")]),
            "pdo_sqlite" => fixed(&[("PDO Driver for SQLite 3.x", "enabled")]),
            "pgsql" => fixed(&[("PostgreSQL Support", "enabled")]),
            "Phar" => fixed(&[("Phar: PHP Archive support", "enabled"), ("Phar API version", "1.1.1")]),
            "Reflection" => fixed(&[("Reflection", "enabled")]),
            "session" => fixed(&[
                ("Session Support", "enabled"),
                ("Registered save handlers", "files user"),
                ("Registered serializer handlers", "php_serialize php php_binary"),
            ]),
            "SimpleXML" => fixed(&[("SimpleXML support", "enabled"), ("Schema support", "enabled")]),
            "SPL" => fixed(&[("SPL support", "enabled"), ("Interfaces", SPL_INTERFACES), ("Classes", SPL_CLASSES)]),
            "standard" => fixed(&[("Dynamic Library Support", "enabled")]),
            "tokenizer" => fixed(&[("Tokenizer Support", "enabled")]),
            "xml" => fixed(&[("XML Support", "active"), ("XML Namespace Support", "active")]),
            "xmlreader" => fixed(&[("XMLReader", "enabled")]),
            "xmlwriter" => fixed(&[("XMLWriter", "enabled")]),
            "xsl" => fixed(&[("XSL", "enabled")]),
            "zip" => fixed(&[("Zip", "enabled")]),
            "zlib" => fixed(&[("ZLib Support", "enabled"), ("Stream Wrapper", "compress.zlib://")]),
            _ => vec![(format!("{name} support"), b"enabled".to_vec())],
        };
        // What the libraries tell.
        let versions: &[(&str, &str)] = match name {
            "dom" => &[("libxml Version", "LIBXML_DOTTED_VERSION")],
            "gmp" => &[("GMP version", "GMP_VERSION")],
            "iconv" => &[("iconv implementation", "ICONV_IMPL"), ("iconv library version", "ICONV_VERSION")],
            "intl" => &[("ICU version", "INTL_ICU_VERSION")],
            "libxml" => &[("libXML Compiled Version", "LIBXML_DOTTED_VERSION"), ("libXML Loaded Version", "LIBXML_LOADED_VERSION")],
            "mbstring" => &[("Multibyte regex (oniguruma) version", "MB_ONIGURUMA_VERSION")],
            "openssl" => &[("OpenSSL Library Version", "OPENSSL_VERSION_TEXT")],
            "pcre" => &[("PCRE Library Version", "PCRE_VERSION")],
            "sodium" => &[("libsodium library version", "SODIUM_LIBRARY_VERSION")],
            "standard" => &[],
            "xml" => &[("libxml2 Version", "LIBXML_DOTTED_VERSION")],
            "xsl" => &[
                ("libxslt Version", "LIBXSLT_DOTTED_VERSION"),
                ("libxslt compiled against libxml Version", "LIBXML_DOTTED_VERSION"),
            ],
            "zlib" => &[("Compiled Version", "ZLIB_VERSION")],
            _ => &[],
        };
        for &(label, constant) in versions {
            rows.push((label.to_string(), self.constant(constant)));
        }
        match name {
            // PHP_MINFO_FUNCTION(date).
            "date" => {
                let version = self.called("timezone_version_get")?;
                let zone = self.called("date_default_timezone_get")?;
                rows.push(("timelib version".into(), b"2026.03".to_vec()));
                rows.push(("\"Olson\" Timezone Database Version".into(), version));
                rows.push(("Timezone Database".into(), b"internal".to_vec()));
                rows.push(("Default timezone".into(), zone));
            }
            "hash" => rows.push(("Hashing Engines".into(), self.listed("hash_algos", " ")?)),
            "PDO" => rows.push(("PDO drivers".into(), self.listed("pdo_drivers", ", ")?)),
            "pcre" => rows.push(("PCRE JIT Support".into(), b"enabled".to_vec())),
            #[cfg(feature = "curl")]
            "curl" => rows.extend(crate::ext::curl::feature_rows().into_iter().map(|(label, value)| (label, value.as_bytes().to_vec()))),
            "standard" => rows.push(("Path to sendmail".into(), self.interp.ini.get("sendmail_path").unwrap_or_default())),
            _ => {}
        }
        self.table_start();
        for (label, value) in rows {
            self.row(&[label.into_bytes(), value]);
        }
        self.table_end();
        self.settings(name);
        Ok(())
    }

    /// An extension's heading and section (`php_info_print_module`).
    fn module(&mut self, name: &str) -> Result<()> {
        if self.html {
            let anchor = name.to_ascii_lowercase();
            self.put(&format!("<h2><a name=\"module_{anchor}\" href=\"#module_{anchor}\">{name}</a></h2>\n"));
        } else {
            self.table_start();
            self.header(&[name]);
            self.table_end();
        }
        self.info(name)
    }

    fn general(&mut self) -> Result<()> {
        let kernel = |name: &str| {
            std::fs::read_to_string(format!("/proc/sys/kernel/{name}")).unwrap_or_default().trim().to_string()
        };
        let system = [kernel("ostype"), kernel("hostname"), kernel("osrelease"), kernel("version"), std::env::consts::ARCH.into()]
            .join(" ");
        if self.html {
            self.put("<h1 class=\"p\">PHP Version 8.6.1</h1>\n");
        } else {
            self.row(&["PHP Version", "8.6.1"]);
        }
        let server = match self.interp.sapi {
            crate::web::Sapi::Cli => "Command Line Interface",
            crate::web::Sapi::Cgi => "CGI/FastCGI",
            _ => "Built-in HTTP server",
        };
        self.table_start();
        for row in [
            ["System", system.as_str()],
            ["Build Date", "unknown"],
            ["Configure Command", "cargo build"],
            ["Server API", server],
            ["Virtual Directory Support", "disabled"],
            ["Configuration File (php.ini) Path", "(none)"],
            ["Loaded Configuration File", "(none)"],
            ["Scan this dir for additional .ini files", "(none)"],
            ["Additional .ini files parsed", "(none)"],
            ["PHP API", "20261112"],
            ["PHP Extension", "20261112"],
            ["Zend Extension", "420261112"],
            ["Zend Extension Build", "API420261112,NTS"],
            ["PHP Extension Build", "API20261112,NTS"],
            ["PHP Integer Size", "64 bits"],
            ["Debug Build", "no"],
            ["Thread Safety", "disabled"],
            ["Zend Signal Handling", "disabled"],
            ["Zend Memory Manager", "disabled"],
            ["Zend Multibyte Support", "disabled"],
            ["Zend Max Execution Timers", "disabled"],
            ["IPv6 Support", "enabled"],
            ["DTrace Support", "disabled"],
        ] {
            self.row(&row);
        }
        for (title, function) in [
            ("PHP Streams", "stream_get_wrappers"),
            ("Stream Socket Transports", "stream_get_transports"),
            ("Stream Filters", "stream_get_filters"),
        ] {
            let list = self.listed(function, ", ")?;
            if self.html {
                self.row(&[format!("Registered {title}").into_bytes(), list]);
            } else {
                self.put(&format!("\nRegistered {title} => "));
                self.out.extend_from_slice(&list);
            }
        }
        self.table_end();
        self.table_start();
        if !self.html {
            self.put("\n");
        }
        self.put("This program makes use of the Zend Scripting Language Engine:");
        self.put(if self.html { "<br />" } else { "\n" });
        self.put("Zend Engine v4.6.1, Copyright © Zend Technologies\n");
        self.table_end();
        Ok(())
    }

    fn environment(&mut self) {
        self.section("Environment");
        self.table_start();
        self.header(&["Variable", "Value"]);
        for (name, value) in std::env::vars_os() {
            self.row(&[name.as_encoded_bytes(), value.as_encoded_bytes()]);
        }
        self.table_end();
    }

    fn variables(&mut self) -> Result<()> {
        self.section("PHP Variables");
        self.table_start();
        self.header(&["Variable", "Value"]);
        let interp = self.interp;
        let global = |name: &str| {
            let cell = interp.globals.borrow().get(name.as_bytes()).cloned();
            cell.map(|cell| cell.borrow().clone())
        };
        for name in ["PHP_SELF", "PHP_AUTH_TYPE", "PHP_AUTH_USER", "PHP_AUTH_PW"] {
            if let Some(Value::String(value)) = global(name) {
                self.row(&[name.as_bytes(), value.as_slice()]);
            }
        }
        for name in ["_REQUEST", "_GET", "_POST", "_FILES", "_COOKIE", "_SERVER", "_ENV"] {
            let Some(Value::Array(entries)) = global(name) else {
                continue;
            };
            for (key, value) in entries.pairs() {
                let label = match &key {
                    Key::Int(number) => format!("${name}['{number}']").into_bytes(),
                    Key::Str(key) => [format!("${name}['").as_bytes(), key.as_slice(), b"']"].concat(),
                };
                let mut shown = Vec::new();
                match &value {
                    Value::Array(_) => self.interp.append_readable(&mut shown, &value)?,
                    other => shown = self.interp.to_string(other)?.to_vec(),
                }
                if shown.is_empty() {
                    shown = b"no value".to_vec();
                }
                self.row(&[label, shown]);
            }
        }
        self.table_end();
        Ok(())
    }

    fn license(&mut self) {
        if self.html {
            self.section("License");
            self.table_start();
            self.put("<tr class=\"v\"><td>\n<pre>");
            self.escaped(LICENSE_TEXT.trim_start_matches("License\n\n").as_bytes());
            self.put("</pre></td></tr>\n");
            self.table_end();
        } else {
            self.put("\n");
            self.put(LICENSE_TEXT);
        }
    }

    fn all(&mut self, flags: i64) -> Result<()> {
        if self.html {
            self.head("phpinfo()");
        } else {
            self.put("phpinfo()\n");
        }
        if flags & GENERAL != 0 {
            self.general()?;
        }
        if flags & CONFIGURATION != 0 {
            self.hr();
            if self.html {
                self.put("<h1>Configuration</h1>\n");
            } else {
                self.section("Configuration");
            }
            if flags & MODULES == 0 {
                self.section("PHP Core");
                self.settings("Core");
            }
        }
        if flags & MODULES != 0 {
            for name in module_names() {
                self.module(name)?;
            }
            self.section("Additional Modules");
            self.table_start();
            self.header(&["Module Name"]);
            self.table_end();
        }
        if flags & ENVIRONMENT != 0 {
            self.environment();
        }
        if flags & VARIABLES != 0 {
            self.variables()?;
        }
        if flags & CREDITS != 0 {
            self.hr();
            let credits = credits::credits(credits::ALL & !credits::FULLPAGE, self.html);
            self.put(&credits);
        }
        if flags & LICENSE != 0 {
            self.license();
        }
        if self.html {
            self.put("</div></body></html>");
        }
        Ok(())
    }

    fn print(self) -> Result<()> {
        self.interp.echo(&self.out)
    }
}


fn phpinfo(interp: &Interp, args: &mut Args) -> Result<Value> {
    let flags = args.int_or(0, -1);
    let mut page = Page::new(interp);
    page.all(flags)?;
    page.print()?;
    Ok(Value::Bool(true))
}

/// The section of one extension, as `ReflectionExtension::info()` shows it.
pub(crate) fn extension_section(interp: &Interp, name: &str) -> Result<Vec<u8>> {
    let mut page = Page::new(interp);
    if let Some(name) = extensions().find(|known| known.eq_ignore_ascii_case(name)) {
        page.module(name)?;
    }
    Ok(page.out)
}

/// What `--ri` prints. `None` for an extension there is not.
pub(crate) fn module_info(interp: &Interp, name: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(found) = extensions().find(|known| known.as_bytes().eq_ignore_ascii_case(name)) else {
        return Ok(None);
    };
    extension_section(interp, found).map(Some)
}

/// The names of the extensions, as `phpinfo()` and `-m` order them.
pub(crate) fn module_names() -> Vec<&'static str> {
    let mut names: Vec<&str> = extensions().collect();
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names
}
