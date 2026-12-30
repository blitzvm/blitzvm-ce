//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! INI settings: the defaults run-tests.php passes, and a test's own.

/// run-tests.php's $ini_overwrites. 30719 is E_ALL.
const DEFAULTS: &[&str] = &[
    "output_handler=",
    "open_basedir=",
    "disable_functions=",
    "output_buffering=Off",
    "error_reporting=30719",
    "fatal_error_backtraces=Off",
    "display_errors=1",
    "display_startup_errors=1",
    "error_include_args=0",
    "log_errors=0",
    "html_errors=0",
    "track_errors=0",
    "report_zend_debug=0",
    "docref_root=",
    "docref_ext=.html",
    "error_prepend_string=",
    "error_append_string=",
    "auto_prepend_file=",
    "auto_append_file=",
    "ignore_repeated_errors=0",
    "precision=14",
    "serialize_precision=-1",
    "memory_limit=128M",
    "opcache.fast_shutdown=0",
    "opcache.file_update_protection=0",
    "opcache.revalidate_freq=0",
    "opcache.jit_hot_loop=1",
    "opcache.jit_hot_func=1",
    "opcache.jit_hot_return=1",
    "opcache.jit_hot_side_exit=1",
    "opcache.jit_max_root_traces=100000",
    "opcache.jit_max_side_traces=100000",
    "opcache.jit_max_exit_counters=100000",
    "opcache.protect_memory=1",
    "zend.assertions=1",
    "zend.exception_ignore_args=0",
    "zend.exception_string_param_max_len=15",
    "short_open_tag=0",
    "date.timezone=UTC",
];

/// Settings in the order they were first set.
#[derive(Clone, Default)]
pub struct IniSettings {
    settings: Vec<(String, String)>,
}

impl IniSettings {
    pub fn defaults() -> IniSettings {
        let mut ini = IniSettings::default();
        for line in DEFAULTS {
            ini.add_line(line);
        }
        ini
    }

    /// Adds one "name=value" line; lines without "=" are ignored. A later value
    /// replaces an earlier one, except for extensions, which accumulate.
    pub fn add_line(&mut self, line: &str) {
        let Some((name, value)) = line.split_once('=') else {
            return;
        };
        let (name, value) = (name.trim().to_string(), value.trim().to_string());
        let repeatable = name == "extension" || name == "zend_extension";
        match self.settings.iter_mut().find(|(existing, _)| *existing == name) {
            Some(setting) if !repeatable => setting.1 = value,
            _ => self.settings.push((name, value)),
        }
    }

    pub fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.settings.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// The command line form: -d name=value for each setting.
    pub fn arguments(&self) -> Vec<String> {
        self.settings
            .iter()
            .flat_map(|(name, value)| ["-d".to_string(), format!("{name}={value}")])
            .collect()
    }

    /// The form tests find in TEST_PHP_EXTRA_ARGS, to be read by a shell.
    pub fn shell_parameters(&self) -> String {
        self.settings
            .iter()
            .map(|(name, value)| format!(" -d \"{name}={}\"", add_slashes(value)))
            .collect()
    }
}

/// PHP's addslashes().
fn add_slashes(value: &str) -> String {
    value.replace('\\', r"\\").replace('\'', r"\'").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_values_replace_but_extensions_accumulate() {
        let mut ini = IniSettings::default();
        for line in ["a=1", "extension=x", "a = 2", "extension=y", "nothing"] {
            ini.add_line(line);
        }
        assert_eq!(ini.arguments().join(" "), "-d a=2 -d extension=x -d extension=y");
    }
}
