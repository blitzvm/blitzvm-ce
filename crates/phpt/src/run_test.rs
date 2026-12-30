//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! One test from start to end, in the order of run-tests.php's run_test():
//! settings, SKIPIF, the test itself, CLEAN, comparison.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::cgi;
use crate::classify::classify;
use crate::expect;
use crate::ini::IniSettings;
use crate::interpreter::{Interpreter, PASS_OPTION};
use crate::outcome::{Failure, Outcome};
use crate::phpt_file::PhptFile;
use crate::process::{self, ALL_STREAMS, Finished, Limits, Streams};
use crate::redirect::Redirect;
use crate::test_env::{self, TestEnv};

/// What is the same for every test of a worker.
pub struct Context<'a> {
    pub interpreter: &'a Interpreter,
    /// The copy of the source tree; tests start with it as current folder.
    pub source_root: &'a Path,
    /// Where tests may remember the results of slow checks (run-tests.php's
    /// shared probe cache).
    pub shared_cache: &'a Path,
    pub capture_file: &'a Path,
    pub time_limit: Duration,
    pub worker: usize,
    /// `REDIR_TEST_DIR` as tests see it, when it names a copied folder.
    pub redirect: Option<&'a str>,
    /// Set when a REDIRECTTEST section named the test.
    pub redirected: Option<&'a Redirect>,
}

/// Runs the test whose copy is at `phpt`.
pub fn run_test(context: &Context, phpt: &Path) -> Outcome {
    match try_run_test(context, phpt) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::Borked(problem),
    }
}

/// The test, ready to run.
struct Prepared<'a> {
    context: &'a Context<'a>,
    test: PhptFile,
    env: TestEnv,
    /// Settings for SKIPIF and CLEAN, which ignore the test's INI section.
    helper_ini: IniSettings,
    test_ini: IniSettings,
}

fn try_run_test(context: &Context, phpt: &Path) -> Result<Outcome, String> {
    let test = PhptFile::load(phpt)?;
    if test.has("PHPDBG") {
        return Ok(Outcome::Skipped("needs phpdbg".to_string()));
    }
    if cgi::is_request(&test) && context.interpreter.cgi_command().is_none() {
        return Ok(Outcome::Skipped("CGI not available (blitz-core needs its cgi feature)".to_string()));
    }
    let dir = phpt.parent().ok_or("test has no folder")?;

    let mut helper_ini = IniSettings::default();
    let redirected = context.redirected.map_or(&[][..], |redirect| &redirect.extensions);
    let own = test.text("EXTENSIONS");
    for extension in redirected.iter().map(String::as_str).chain(own.split_whitespace()) {
        match context.interpreter.load_setting(extension) {
            Ok(Some(setting)) => helper_ini.add_line(&setting),
            Ok(None) => {}
            Err(reason) => return Ok(Outcome::Skipped(reason)),
        }
    }
    // One that could be followed was replaced by the tests it names.
    if test.has("REDIRECTTEST") {
        return Ok(Outcome::Skipped("the redirection could not be followed".to_string()));
    }
    for (name, value) in IniSettings::defaults().pairs() {
        helper_ini.add_line(&format!("{name}={value}"));
    }

    let mut test_ini = helper_ini.clone();
    if let Err(reason) = add_test_ini(&mut test_ini, &test.text("INI"), dir) {
        return Ok(Outcome::Skipped(reason));
    }

    let mut env = TestEnv::new(context, &test.text("ENV"), dir);
    let extra_args = format!("'{PASS_OPTION}' {}", test_ini.shell_parameters());
    env.set("TEST_PHP_EXTRA_ARGS", &extra_args);
    let directory = context.redirected.map(|redirect| redirect.dir.as_str()).or(context.redirect);
    if let Some(directory) = directory {
        env.set_if_empty("REDIR_TEST_DIR", directory.as_bytes());
    }

    let prepared = Prepared { context, test, env, helper_ini, test_ini };
    prepared.run(phpt)
}

/// Adds the INI section, with its {...} placeholders filled in.
fn add_test_ini(ini: &mut IniSettings, section: &str, dir: &Path) -> Result<(), String> {
    let tmp = std::env::temp_dir();
    let text = section
        .replace("{PWD}", &dir.to_string_lossy())
        .replace("{TMP}", &tmp.to_string_lossy());
    for line in text.lines() {
        let line = test_env::fill_environment(line)?;
        ini.add_line(&test_env::fill_mail(&line));
    }
    Ok(())
}

impl Prepared<'_> {
    fn run(mut self, phpt: &Path) -> Result<Outcome, String> {
        let mut xfail = self.test.has("XFAIL").then(|| self.test.text("XFAIL"));
        let mut flaky = is_flaky(&self.test);
        // Why SKIPIF asked for the result to be a warning.
        let mut warning = None;

        if self.test.has_content("SKIPIF") {
            let said = self.run_helper(phpt, "skip.php", "SKIPIF", true)?;
            let said = String::from_utf8_lossy(said.trim_ascii()).into_owned();
            // SKIPIF speaks by the first word it prints; "nocache" is for
            // run-tests.php's cache alone.
            let said = if said.starts_with("nocache") { String::new() } else { said };
            let word = said.to_ascii_lowercase();
            let rest = |length: usize| said.get(length..).unwrap_or("").trim().to_string();
            if word.starts_with("skip") {
                return Ok(Outcome::Skipped(rest(4)));
            } else if word.starts_with("info") && !rest(4).is_empty() {
                // Only shown beside the result.
            } else if word.starts_with("warn") && said[4..].starts_with(char::is_whitespace) {
                // A PHP "Warning: ..." is not this word.
                warning = Some(rest(4));
            } else if word.starts_with("xfail") {
                xfail = Some(rest(5));
            } else if word.starts_with("flaky") {
                flaky = true;
            } else if !said.is_empty() && !word.starts_with("xleak") {
                return Err(format!("invalid output from SKIPIF: {said}"));
            }
        }

        // A failure that may be chance is tried once more, CLEAN included.
        let mut retried = false;
        let (result, clean_output) = loop {
            let result = self.run_main(phpt)?;
            let clean_output = if self.test.has_content("CLEAN") {
                self.run_helper(phpt, "clean.php", "CLEAN", false)?
            } else {
                Vec::new()
            };
            let again = match &result {
                Some(failure) if !retried => flaky || is_flaky_output(&failure.actual)?,
                _ => false,
            };
            if !again {
                break (result, clean_output);
            }
            retried = true;
        };

        Ok(match (result, xfail) {
            // What PHP takes for true.
            (None, _) if !matches!(clean_output.as_slice(), b"" | b"0") => {
                Outcome::Borked("invalid output from CLEAN".to_string())
            }
            (None, Some(_)) => Outcome::Warned("XFAIL section but test passes".to_string()),
            (None, None) if retried => Outcome::Warned("test passed on retry attempt".to_string()),
            (None, None) => Outcome::Passed,
            (Some(_), _) if warning.is_some() => Outcome::Warned(warning.unwrap_or_default()),
            (Some(_), Some(reason)) => Outcome::ExpectedByTest(reason.trim().to_string()),
            (Some(failure), None) => Outcome::Failed(failure),
        })
    }

    /// Runs the FILE section and compares; None means it passed.
    fn run_main(&mut self, phpt: &Path) -> Result<Option<Failure>, String> {
        let file = phpt.with_extension("php");
        fs::write(&file, self.test.bytes("FILE")).map_err(|e| e.to_string())?;
        let name = file.to_string_lossy();
        self.env.set_if_empty("SCRIPT_FILENAME", name.as_bytes());
        self.env.set_if_empty("PATH_TRANSLATED", name.as_bytes());

        let is_request = cgi::is_request(&self.test);
        let (mut command, body) = match self.context.interpreter.cgi_command() {
            Some(command) if is_request => (command, cgi::describe(&self.test, &mut self.env)?),
            _ => (self.context.interpreter.command(), None),
        };
        if is_request {
            // php-cgi would change to the script's folder.
            command.arg("-C");
        }
        command.args(self.test_ini.arguments()).arg("-f").arg(&file);
        if self.test.has("ARGS") {
            command = through_shell(&command, self.test.text("ARGS").trim_end());
        }
        self.env.apply(&mut command);
        let input = body.as_deref().unwrap_or_else(|| self.test.bytes("STDIN"));
        let finished = self.execute(command, input, self.streams())?;

        let (headers, output) = match is_request {
            true => cgi::split(&finished.output),
            false => (Vec::new(), finished.output.as_slice()),
        };
        let mut actual = expect::normalise(output);
        let wrong_headers = cgi::header_mismatch(&self.test, &headers);
        // Output that ends in the time-out note is compared like any other.
        let matched = (!finished.stopped_by_runner || finished.timed_out)
            && expect::output_matches(&self.test, &actual)?;
        if matched && wrong_headers.is_none() {
            return Ok(None);
        }
        let mut expected = expect::expected_text(&self.test);
        if let Some((wanted, got)) = wrong_headers {
            expected = [wanted.as_bytes(), b"\n", &expected].concat();
            actual = [got.as_bytes(), b"\n", &actual].concat();
        }
        let kind = classify(&expected, &actual);
        Ok(Some(Failure { kind, expected, actual }))
    }

    /// Runs the SKIPIF or CLEAN script and returns what it printed.
    fn run_helper(
        &self,
        phpt: &Path,
        suffix: &str,
        section: &str,
        is_skip_check: bool,
    ) -> Result<Vec<u8>, String> {
        let file = phpt.with_extension(suffix);
        let code = self.test.bytes(section);
        let code = if is_skip_check { code } else { code.trim_ascii() };
        fs::write(&file, code).map_err(|e| e.to_string())?;

        let mut command = self.context.interpreter.command();
        command.args(self.helper_ini.arguments());
        command.args(["-d", "opcache.file_cache=", "-d", "opcache.file_cache_only=0"]);
        if is_skip_check {
            command.args(["-d", "display_errors=1", "-d", "display_startup_errors=0"]);
        }
        command.arg("-f").arg(&file);
        self.env.apply(&mut command);
        // These four describe the test script, not the helper.
        for name in ["REQUEST_METHOD", "QUERY_STRING", "PATH_TRANSLATED", "SCRIPT_FILENAME"] {
            command.env_remove(name);
        }
        if is_skip_check {
            command.env("TEST_PHP_EVALUATING_SKIPIF", "1");
        }
        Ok(self.execute(command, b"", ALL_STREAMS)?.output)
    }

    fn execute(&self, mut command: Command, input: &[u8], streams: Streams) -> Result<Finished, String> {
        command.current_dir(self.context.source_root);
        let seconds = self.env.get("TEST_TIMEOUT").and_then(|text| text.parse().ok());
        let limits = Limits {
            time: seconds.map_or(self.context.time_limit, Duration::from_secs),
            capture_file: self.context.capture_file,
        };
        process::run(command, input, streams, &limits)
            .map_err(|e| format!("cannot run the interpreter: {e}"))
    }

    fn streams(&self) -> Streams {
        if !self.test.has("CAPTURE_STDIO") {
            return ALL_STREAMS;
        }
        let wanted = self.test.text("CAPTURE_STDIO").to_ascii_uppercase();
        Streams {
            stdin: wanted.contains("STDIN"),
            stdout: wanted.contains("STDOUT"),
            stderr: wanted.contains("STDERR"),
        }
    }
}

/// ARGS is written in shell syntax, so the whole call goes through a shell.
fn through_shell(command: &Command, arguments: &str) -> Command {
    let mut line = String::from("exec");
    for word in std::iter::once(command.get_program()).chain(command.get_args()) {
        line.push(' ');
        line.push_str(&test_env::shell_quote(&word.to_string_lossy()));
    }
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(format!("{line} -- {arguments}"));
    shell
}

/// `is_flaky`: the test says so, or it measures time.
fn is_flaky(test: &PhptFile) -> bool {
    let timing = br"(?i)\b(disk_free_space|hrtime|microtime|sleep|usleep)\(";
    test.has("FLAKY")
        || test.text("SKIPIF").contains("SKIP_PERF_SENSITIVE")
        || expect::contains_match(timing, test.bytes("FILE")).unwrap_or(false)
}

/// `is_flaky_output`: the output tells of trouble that may pass.
fn is_flaky_output(output: &[u8]) -> Result<bool, String> {
    let trouble = br"(?i)\b(404: page not found|address already in use|connection refused|deadlock|mailbox already exists|timed out)\b";
    expect::contains_match(trouble, output)
}
