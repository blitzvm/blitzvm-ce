//! Configuration settings (`ini_get`, `-d`).

use crate::web::Sapi;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

pub struct Ini {
    values: RefCell<BTreeMap<String, Vec<u8>>>,
    /// The values at startup, for `ini_restore`.
    defaults: RefCell<BTreeMap<String, Vec<u8>>>,
    /// The settings named on the command line.
    given: BTreeSet<String>,
    /// `name[key]=value` settings of the command line, in the order given:
    /// the name, the key (empty for `name[]`) and the value.
    entries: Vec<(String, String, Vec<u8>)>,
    /// The `memory_limit` asked for and the ceiling it was lowered to.
    pub lowered_limit: Option<(i64, i64)>,
}

/// The settings a script can see, with the values of php-cli without a
/// php.ini file.
const DEFAULTS: &[(&str, &str)] = &[
    ("allow_url_fopen", "1"),
    ("allow_url_include", "0"),
    ("arg_separator.input", "&"),
    ("phar.cache_list", ""),
    ("phar.readonly", "1"),
    ("phar.require_hash", "1"),
    ("arg_separator.output", "&"),
    ("url_rewriter.hosts", ""),
    ("url_rewriter.tags", "form="),
    ("assert.active", "1"),
    ("assert.bail", "0"),
    ("assert.callback", ""),
    ("assert.exception", "1"),
    ("assert.warning", "1"),
    ("date.default_latitude", "31.7667"),
    ("date.default_longitude", "35.2333"),
    ("date.sunrise_zenith", "90.833333"),
    ("date.sunset_zenith", "90.833333"),
    ("date.timezone", "UTC"),
    ("default_charset", "UTF-8"),
    ("default_mimetype", "text/html"),
    ("default_socket_timeout", "60"),
    ("auto_append_file", ""),
    ("auto_prepend_file", ""),
    ("disable_functions", ""),
    ("enable_post_data_reading", "1"),
    ("expose_php", "1"),
    ("max_file_uploads", "20"),
    ("max_input_nesting_level", "64"),
    ("max_multipart_body_parts", "-1"),
    ("register_argc_argv", "0"),
    ("request_order", ""),
    ("upload_tmp_dir", ""),
    ("variables_order", "EGPCS"),
    ("display_errors", "1"),
    ("display_startup_errors", "1"),
    ("error_append_string", ""),
    ("error_log", ""),
    ("error_prepend_string", ""),
    ("error_reporting", ""),
    ("fatal_error_backtraces", "1"),
    ("file_uploads", "1"),
    ("highlight.comment", "#FF8000"),
    ("highlight.default", "#0000BB"),
    ("highlight.html", "#000000"),
    ("highlight.keyword", "#007700"),
    ("highlight.string", "#DD0000"),
    ("html_errors", "0"),
    ("ignore_repeated_errors", "0"),
    ("ignore_user_abort", "0"),
    ("implicit_flush", "1"),
    ("include_path", ".:/usr/share/php"),
    ("log_errors", "0"),
    ("mail.add_x_header", "0"),
    ("mail.cr_lf_mode", "crlf"),
    ("mail.force_extra_parameters", ""),
    ("mail.log", ""),
    ("mail.mixed_lf_and_crlf", "0"),
    ("max_execution_time", "0"),
    ("mysqli.allow_local_infile", "0"),
    ("mysqli.allow_persistent", "1"),
    ("mysqli.default_host", ""),
    ("mysqli.default_port", "3306"),
    ("mysqli.default_pw", ""),
    ("mysqli.default_socket", ""),
    ("mysqli.default_user", ""),
    ("mysqli.local_infile_directory", ""),
    ("mysqlnd.net_read_timeout", "86400"),
    ("mysqli.max_links", "-1"),
    ("mysqli.max_persistent", "-1"),
    ("mysqli.rollback_on_cached_plink", "0"),
    ("sendmail_path", "/usr/sbin/sendmail -t -i"),
    ("max_input_time", "-1"),
    ("max_input_vars", "1000"),
    ("iconv.input_encoding", ""),
    ("iconv.internal_encoding", ""),
    ("iconv.output_encoding", ""),
    ("mbstring.detect_order", ""),
    ("mbstring.encoding_translation", "0"),
    ("mbstring.http_input", ""),
    ("mbstring.http_output", ""),
    ("mbstring.internal_encoding", ""),
    ("mbstring.language", "neutral"),
    ("mbstring.regex_retry_limit", "1000000"),
    ("mbstring.regex_stack_limit", "100000"),
    ("mbstring.strict_detection", "0"),
    ("mbstring.substitute_character", ""),
    ("fiber.stack_size", ""),
    ("memory_limit", "128M"),
    ("internal_encoding", ""),
    ("output_encoding", ""),
    ("input_encoding", ""),
    ("zend.max_allowed_stack_size", "0"),
    ("open_basedir", ""),
    ("openssl.cafile", ""),
    ("openssl.capath", ""),
    ("output_buffering", "0"),
    ("output_handler", ""),
    ("pcre.backtrack_limit", "1000000"),
    ("pcre.jit", "1"),
    ("pcre.recursion_limit", "100000"),
    ("post_max_size", "8M"),
    ("precision", "14"),
    ("serialize_precision", "-1"),
    ("short_open_tag", "1"),
    ("unserialize_callback_func", ""),
    ("unserialize_max_depth", "4096"),
    ("upload_max_filesize", "2M"),
    ("user_agent", ""),
    ("from", ""),
    ("zend.assertions", "1"),
    ("zend.enable_gc", "1"),
    ("zend.exception_ignore_args", "0"),
    ("zend.exception_string_param_max_len", "15"),
    ("auto_detect_line_endings", "0"),
    ("auto_globals_jit", "1"),
    ("browscap", ""),
    ("doc_root", ""),
    ("docref_ext", ""),
    ("docref_root", ""),
    ("enable_dl", "1"),
    ("error_include_args", "0"),
    ("error_log_mode", "0644"),
    ("user_ini.cache_ttl", "300"),
    ("user_ini.filename", ".user.ini"),
    ("hard_timeout", "2"),
    ("ignore_repeated_source", "0"),
    ("max_memory_limit", "-1"),
    ("memory_hard_limit_percent", ""),
    ("realpath_cache_size", "4096K"),
    ("realpath_cache_ttl", "120"),
    ("report_memleaks", "1"),
    ("report_zend_debug", "0"),
    ("sendmail_from", ""),
    ("SMTP", "localhost"),
    ("smtp_port", "25"),
    ("sys_temp_dir", ""),
    ("syslog.facility", "LOG_USER"),
    ("syslog.filter", "no-ctrl"),
    ("syslog.ident", "php"),
    ("user_dir", ""),
    ("xmlrpc_error_number", "0"),
    ("xmlrpc_errors", "0"),
    ("zend.detect_unicode", "1"),
    ("zend.multibyte", "0"),
    ("zend.reserved_stack_size", "0"),
    ("zend.script_encoding", ""),
    ("zend.signal_check", "0"),
];

/// The settings PHP has no value for at all until one is given.
pub const NO_DEFAULT: &[&str] = &[
    "auto_append_file", "auto_prepend_file", "browscap", "doc_root", "error_append_string", "error_log",
    "error_prepend_string", "error_reporting", "from", "input_encoding", "internal_encoding",
    "mail.force_extra_parameters", "mail.log", "memory_hard_limit_percent", "open_basedir", "opcache.file_cache", "output_encoding",
    "output_handler", "request_order", "sendmail_from", "session.save_path", "sys_temp_dir",
    "unserialize_callback_func", "upload_tmp_dir", "user_agent", "user_dir", "zend.script_encoding",
];

impl Ini {
    pub fn new(sapi: Sapi, overrides: &[(String, Vec<u8>)]) -> Ini {
        let mut values: BTreeMap<String, Vec<u8>> = DEFAULTS
            .iter()
            .chain(crate::ext::session::defaults())
            .chain(crate::ext::optional::loaded().flat_map(|extension| extension.ini))
            .map(|&(k, v)| (k.to_string(), v.as_bytes().to_vec()))
            .collect();
        // What php-cli sets for itself, a web server leaves as PHP has it.
        if sapi.is_web() {
            for (name, value) in [("html_errors", "1"), ("implicit_flush", "0"), ("max_execution_time", "30")] {
                values.insert(name.to_string(), value.as_bytes().to_vec());
            }
        }
        for (name, value) in overrides {
            if !refused(name, value) {
                values.insert(name.clone(), meant(value));
            }
        }
        // `max_memory_limit` is the ceiling of `memory_limit`.
        let quantity = |name: &str| values.get(name).map_or(-1, |value| crate::quantity::parse_quantity(value));
        let (limit, ceiling) = (quantity("memory_limit"), quantity("max_memory_limit"));
        let lowered_limit = (ceiling != -1 && limit > ceiling).then_some((limit, ceiling));
        if ceiling != -1 && (limit == -1 || limit > ceiling) {
            let ceiling = values.get("max_memory_limit").cloned().unwrap_or_default();
            values.insert("memory_limit".to_string(), ceiling);
        }
        let given = overrides.iter().map(|(name, _)| name.clone()).collect();
        let entries = overrides
            .iter()
            .filter_map(|(name, value)| {
                let (array, key) = name.strip_suffix(']')?.split_once('[')?;
                Some((array.to_string(), key.to_string(), meant(value)))
            })
            .collect();
        Ini { defaults: RefCell::new(values.clone()), values: RefCell::new(values), given, entries, lowered_limit }
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        self.values.borrow().get(name).cloned()
    }

    /// Returns the previous value, or `None` for an unknown setting or a
    /// value it does not take.
    pub fn set(&self, name: &str, value: Vec<u8>) -> Option<Vec<u8>> {
        if refused(name, &value) {
            return None;
        }
        let mut values = self.values.borrow_mut();
        let slot = values.get_mut(name)?;
        Some(std::mem::replace(slot, value))
    }

    pub fn restore(&self, name: &str) {
        if let Some(value) = self.defaults.borrow().get(name) {
            self.set(name, value.clone());
        }
    }

    /// What the command line or the defaults of php-cli set, not what an
    /// extension has built in.
    pub fn configured(&self, name: &str) -> Option<Vec<u8>> {
        const FROM_CLI: [&str; 6] =
            ["display_errors", "html_errors", "implicit_flush", "max_execution_time", "max_input_time", "output_buffering"];
        if FROM_CLI.contains(&name) || self.given.contains(name) {
            self.initial(name)
        } else {
            None
        }
    }

    /// The keys and values of a setting given as `name[key]=value`.
    pub fn configured_entries<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (&'a str, &'a [u8])> {
        self.entries.iter().filter(move |entry| entry.0 == name).map(|entry| (entry.1.as_str(), entry.2.as_slice()))
    }

    /// The value the setting had at startup.
    pub fn initial(&self, name: &str) -> Option<Vec<u8>> {
        self.defaults.borrow().get(name).cloned()
    }

    /// The value php-cli has without any setting.
    pub fn builtin(name: &str) -> Option<&'static str> {
        let optional = crate::ext::optional::loaded().flat_map(|extension| extension.ini);
        let mut all = DEFAULTS.iter().chain(crate::ext::session::defaults()).chain(optional);
        all.find(|(known, _)| *known == name).map(|&(_, value)| value)
    }

    pub fn all(&self) -> Vec<(String, Vec<u8>)> {
        self.values.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    pub fn get_int(&self, name: &str) -> i64 {
        let value = self.get(name).unwrap_or_default();
        parse_quantity(&value)
    }

    pub fn get_bool(&self, name: &str) -> bool {
        parse_bool(&self.get(name).unwrap_or_default())
    }
}

/// What would end the `Content-Type` header and begin something else
/// (`OnUpdateDefaultCharset` and its mimetype twin in main/main.c).
fn refused(name: &str, value: &[u8]) -> bool {
    matches!(name, "default_charset" | "default_mimetype") && value.iter().any(|&b| matches!(b, 0 | b'\r' | b'\n'))
}

/// A value given to `-d` is read as a line of php.ini is: the words for true
/// and false become "1" and the empty string.
fn meant(value: &[u8]) -> Vec<u8> {
    match value.to_ascii_lowercase().as_slice() {
        b"on" | b"yes" | b"true" => b"1".to_vec(),
        b"off" | b"no" | b"false" | b"none" | b"null" => Vec::new(),
        _ => value.to_vec(),
    }
}

pub fn parse_bool(value: &[u8]) -> bool {
    let lower = value.to_ascii_lowercase();
    matches!(lower.as_slice(), b"on" | b"yes" | b"true") || parse_quantity(value) != 0
}

pub use crate::quantity::parse_quantity;
