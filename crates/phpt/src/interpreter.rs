//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! The interpreter under test: how it is called and what it has loaded.

use std::collections::BTreeSet;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::process::{self, ALL_STREAMS, Limits};
use crate::test_env::shell_quote;

/// Passed to every call: no php.ini, as the settings come from the runner.
pub const PASS_OPTION: &str = "-n";

pub struct Interpreter {
    /// Absolute, because tests run in other folders.
    pub path: PathBuf,
    extension_dir: Option<PathBuf>,
    loaded_extensions: BTreeSet<String>,
    /// The program that answers a CGI request.
    cgi: Option<PathBuf>,
}

impl Interpreter {
    /// Finds the program and asks it for its extensions. An interpreter that
    /// cannot answer yet is taken to have none.
    pub fn new(path: &Path, work_dir: &Path, limits: &Limits) -> Result<Interpreter, String> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("no interpreter at {}: {e}", path.display()))?;
        let mut interpreter = Interpreter {
            path,
            extension_dir: None,
            loaded_extensions: BTreeSet::new(),
            cgi: None,
        };

        let probe = work_dir.join("probe.php");
        let code = "<?php echo ini_get('extension_dir'), chr(0), implode(',', get_loaded_extensions());";
        std::fs::write(&probe, code).map_err(|e| e.to_string())?;
        let mut command = interpreter.command();
        command.args(["-d", "display_errors=0", "-f"]).arg(&probe);
        let finished = process::run(command, b"", ALL_STREAMS, limits).map_err(|e| e.to_string())?;
        let answer = String::from_utf8_lossy(&finished.output);
        if let Some((extension_dir, names)) = answer.split_once('\0') {
            interpreter.extension_dir = Some(PathBuf::from(extension_dir));
            interpreter.loaded_extensions = names.split(',').map(extension_name).collect();
        }
        interpreter.cgi = interpreter.find_cgi(work_dir, limits)?;
        if interpreter.cgi.is_none() {
            eprintln!(
                "{}: no --cgi and no php-cgi, so tests of web requests are skipped \
                 (build blitz-core with --features blitz-cli/cgi)",
                interpreter.path.display()
            );
        }
        Ok(interpreter)
    }

    /// blitz-core built with its `cgi` feature answers a request after
    /// `--cgi`. Tests want a program named php-cgi, so a script in the work
    /// folder is one. PHP has a php-cgi beside php.
    fn find_cgi(&self, work_dir: &Path, limits: &Limits) -> Result<Option<PathBuf>, String> {
        let probe = work_dir.join("probe-cgi.php");
        std::fs::write(&probe, "<?php echo PHP_SAPI;").map_err(|e| e.to_string())?;
        let script = work_dir.join("php-cgi");
        let program = shell_quote(&self.path.to_string_lossy());
        std::fs::write(&script, format!("#!/bin/sh\nexec {program} --cgi \"$@\"\n")).map_err(|e| e.to_string())?;
        std::fs::set_permissions(&script, Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        let mut command = Command::new(&script);
        command.arg(PASS_OPTION).arg("-f").arg(&probe).env("SCRIPT_FILENAME", &probe);
        // PHP itself has no such option.
        let finished = process::run(command, b"", ALL_STREAMS, limits).map_err(|e| e.to_string())?;
        if finished.output.ends_with(b"cgi-fcgi") {
            return Ok(Some(script));
        }
        // A test must not find a php-cgi that does not work.
        std::fs::remove_file(&script).map_err(|e| e.to_string())?;
        let name = self.path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let beside = self.path.with_file_name(name.replacen("php", "php-cgi", 1));
        Ok((name.starts_with("php") && beside.is_file()).then_some(beside))
    }

    pub fn cgi_path(&self) -> Option<&Path> {
        self.cgi.as_deref()
    }

    /// A call that takes its request from the environment, if there is a way.
    pub fn cgi_command(&self) -> Option<Command> {
        let mut command = Command::new(self.cgi.as_ref()?);
        command.arg(PASS_OPTION);
        Some(command)
    }

    /// A call with the options every run gets.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.path);
        command.arg(PASS_OPTION);
        command
    }

    /// The INI line that loads a required extension, None when it is built in,
    /// or an error when it cannot be had.
    pub fn load_setting(&self, extension: &str) -> Result<Option<String>, String> {
        if self.loaded_extensions.contains(extension) {
            return Ok(None);
        }
        let missing = || format!("required extension missing: {extension}");
        let file = self.extension_dir.as_ref().ok_or_else(missing)?.join(format!("{extension}.so"));
        if !file.is_file() {
            return Err(missing());
        }
        let zend = extension == "opcache" || extension == "xdebug";
        let setting = if zend { "zend_extension" } else { "extension" };
        Ok(Some(format!("{setting}={}", file.display())))
    }
}

fn extension_name(name: &str) -> String {
    match name {
        "Zend OPcache" => "opcache".to_string(),
        _ => name.to_lowercase(),
    }
}
