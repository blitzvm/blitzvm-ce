//! The command line.

use std::path::{Path, PathBuf};
use std::time::Duration;

pub const USAGE: &str = "\
usage: blitz-phpt [options] <test.phpt | folder>...
  -p, --php <binary>            interpreter under test (default: target/debug/blitz-core)
  -j <number>                   tests run at once (default: 4)
  --timeout <seconds>           limit for each script (default: 60)
  --expected-failures <file>    default: tests/expected-failures.txt
  --results <file>              write a line for each test: its path, a tab and
                                PASSED, WARNED, FAILED,
                                XFAILED, SKIPPED or BORKED
  --show-outputs                also print the outputs of unexpected failures, and why
                                tests were skipped, in all and for each test
  --keep                        keep the work folder
";

pub struct Options {
    pub tests: Vec<PathBuf>,
    pub interpreter: PathBuf,
    pub jobs: usize,
    pub time_limit: Duration,
    pub expected_failures: PathBuf,
    pub results: Option<PathBuf>,
    pub show_outputs: bool,
    pub keep: bool,
}

/// The project folder, two above this crate.
pub fn project_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

impl Options {
    pub fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Options, String> {
        let mut options = Options {
            tests: Vec::new(),
            interpreter: project_dir().join("target/debug/blitz-core"),
            jobs: 4,
            time_limit: Duration::from_secs(60),
            expected_failures: project_dir().join("tests/expected-failures.txt"),
            results: None,
            show_outputs: false,
            keep: false,
        };
        while let Some(argument) = arguments.next() {
            let mut value = || arguments.next().ok_or(format!("{argument} needs a value"));
            match argument.as_str() {
                "-p" | "--php" => options.interpreter = value()?.into(),
                "-j" => options.jobs = number(&value()?)?,
                "--timeout" => options.time_limit = Duration::from_secs(number(&value()?)? as u64),
                "--expected-failures" => options.expected_failures = value()?.into(),
                "--results" => options.results = Some(value()?.into()),
                "--show-outputs" => options.show_outputs = true,
                "--keep" => options.keep = true,
                _ if argument.starts_with('-') => return Err(format!("unknown option {argument}")),
                _ => options.tests.push(argument.into()),
            }
        }
        if options.tests.is_empty() {
            return Err("no tests given".to_string());
        }
        Ok(options)
    }
}

fn number(text: &str) -> Result<usize, String> {
    text.parse().map_err(|_| format!("not a number: {text}"))
}
