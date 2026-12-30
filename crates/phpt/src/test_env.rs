//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! The environment variables a test sees, and the placeholders that read them.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

use crate::run_test::Context;

/// Changes to the runner's own environment.
pub struct TestEnv {
    variables: BTreeMap<String, OsString>,
}

impl TestEnv {
    pub fn new(context: &Context, env_section: &str, test_dir: &Path) -> TestEnv {
        let mut env = TestEnv { variables: BTreeMap::new() };
        let php = context.interpreter.path.to_string_lossy();
        env.set("TEST_PHP_EXECUTABLE", &php);
        env.set("TEST_PHP_EXECUTABLE_ESCAPED", &shell_quote(&php));
        env.set("TEST_PHP_SRCDIR", &context.source_root.to_string_lossy());
        env.set("TEST_PHP_WORKER", &context.worker.to_string());
        env.set("TEST_PHP_SHARED_CACHE_DIR", &context.shared_cache.to_string_lossy());
        // There is no phpdbg.
        let cgi = context.interpreter.cgi_path().map(|path| path.to_string_lossy());
        for (name, program) in [("TEST_PHP_CGI_EXECUTABLE", cgi), ("TEST_PHPDBG_EXECUTABLE", None)] {
            let escaped = program.as_deref().map_or_else(|| "''".to_string(), shell_quote);
            env.set(name, program.as_deref().unwrap_or_default());
            env.set(&format!("{name}_ESCAPED"), &escaped);
        }
        // Online tests are left out unless the runner's caller says otherwise.
        if std::env::var_os("SKIP_ONLINE_TESTS").is_none() {
            env.set("SKIP_ONLINE_TESTS", "1");
        }
        env.set("SKIP_IO_CAPTURE_TESTS", "1");
        env.set("REDIRECT_STATUS", "1");
        env.set("REQUEST_METHOD", "GET");
        for name in ["QUERY_STRING", "CONTENT_TYPE", "CONTENT_LENGTH", "HTTP_COOKIE", "TZ"] {
            env.set(name, "");
        }
        for name in ["SSH_CLIENT", "SSH_AUTH_SOCK", "SSH_TTY", "SSH_CONNECTION"] {
            env.set(name, "deleted");
        }
        env.set("TEMP", &std::env::temp_dir().to_string_lossy());
        // Xdebug, if the interpreter has it, would change messages.
        env.set("XDEBUG_MODE", "off");

        for (name, value) in context.redirected.iter().flat_map(|redirect| &redirect.env) {
            env.set(name, value);
        }

        let text = env_section.replace("{PWD}", &test_dir.to_string_lossy());
        for line in text.lines() {
            if let Some((name, value)) = line.trim().split_once('=')
                && !name.is_empty()
            {
                env.set(name, value);
            }
        }
        env
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.set_bytes(name, value.as_bytes());
    }

    /// As `set`, for a request's parts, which need not be UTF-8.
    pub fn set_bytes(&mut self, name: &str, value: &[u8]) {
        self.variables.insert(name.to_string(), OsStr::from_bytes(value).to_os_string());
    }

    /// The value a test will see, from these changes or the runner's own.
    pub fn get(&self, name: &str) -> Option<String> {
        match self.variables.get(name) {
            Some(value) => value.to_str().map(str::to_string),
            None => std::env::var(name).ok(),
        }
    }

    /// Sets a variable that the test has not given a value.
    pub fn set_if_empty(&mut self, name: &str, value: &[u8]) {
        if self.variables.get(name).is_none_or(|held| held.is_empty()) {
            self.set_bytes(name, value);
        }
    }

    pub fn apply(&self, command: &mut Command) {
        for (name, value) in &self.variables {
            // PHP's proc_open() does not pass variables with an empty value.
            if value.is_empty() {
                command.env_remove(name);
            } else {
                command.env(name, value);
            }
        }
    }
}

/// PHP's escapeshellarg().
pub fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Replaces each {ENV:NAME} in an INI line.
pub fn fill_environment(line: &str) -> Result<String, String> {
    let mut result = line.to_string();
    while let Some(start) = result.find("{ENV:") {
        let Some(length) = result[start..].find('}') else {
            break;
        };
        let name = &result[start + 5..start + length];
        let value = std::env::var(name)
            .map_err(|_| format!("environment variable {name} is not set"))?;
        result.replace_range(start..=start + length, &value);
    }
    Ok(result)
}

/// {MAIL:path} stands for a mail command that writes the message to a file.
pub fn fill_mail(line: &str) -> String {
    match line.split_once("{MAIL:") {
        Some((before, after)) => match after.split_once('}') {
            Some((path, rest)) => format!("{before}tee {path} >/dev/null{rest}"),
            None => line.to_string(),
        },
        None => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_quoting() {
        assert_eq!(shell_quote("a'b"), r"'a'\''b'");
        assert_eq!(fill_mail("x={MAIL:/t/m}"), "x=tee /t/m >/dev/null");
        assert!(fill_environment("{ENV:BLITZ_PHPT_NOT_SET}").is_err());
    }
}
