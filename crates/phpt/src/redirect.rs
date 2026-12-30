//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! REDIRECTTEST: a test that names a folder of tests and the environment to
//! run them in, as each PDO driver does with the tests common to all. Its
//! place in the results is taken by those of the folder.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::interpreter::Interpreter;
use crate::phpt_file::PhptFile;
use crate::process::{self, ALL_STREAMS, Limits};
use crate::work_dir::{self, FoundTest};

/// What the tests of one redirection share.
pub struct Redirect {
    pub env: Vec<(String, String)>,
    /// The redirecting test's EXTENSIONS.
    pub extensions: Vec<String>,
    /// `REDIR_TEST_DIR`: the copy of the folder, ending in a slash.
    pub dir: String,
    /// These tests share a database, so run-tests.php runs them one by one.
    pub key: String,
}

/// Replaces each redirecting test by the tests it names. One that cannot be
/// followed stays, to be reported as skipped.
pub fn expand(
    tests: Vec<FoundTest>,
    interpreter: &Interpreter,
    work_dir: &Path,
    limits: &Limits,
) -> Result<Vec<FoundTest>, String> {
    let mut all = Vec::new();
    for (number, test) in tests.into_iter().enumerate() {
        match follow(&test, interpreter, &work_dir.join(format!("redirect{number}")), limits)? {
            Some(named) => all.extend(named),
            None => all.push(test),
        }
    }
    Ok(all)
}

fn follow(
    test: &FoundTest,
    interpreter: &Interpreter,
    tree: &Path,
    limits: &Limits,
) -> Result<Option<Vec<FoundTest>>, String> {
    // A file that cannot be read is reported when it is run.
    let Ok(phpt) = PhptFile::load(&test.copy) else {
        return Ok(None);
    };
    if !phpt.has("REDIRECTTEST") {
        return Ok(None);
    }
    let extensions: Vec<String> = phpt.text("EXTENSIONS").split_whitespace().map(str::to_string).collect();

    // The section is PHP code that returns the folder and the environment,
    // with `__DIR__` the root of the source tree.
    let query = test.copied_root.join("redirect-query.php");
    let code = [
        b"<?php\n$config = (static function () {\n".as_slice(),
        phpt.bytes("REDIRECTTEST"),
        b"\n})();\necho $config['TESTS'] ?? '', \"\\0\";\n\
          foreach ($config['ENV'] ?? [] as $name => $value) echo $name, '=', $value, \"\\0\";\n",
    ]
    .concat();
    fs::write(&query, code).map_err(|e| e.to_string())?;
    let mut command = interpreter.command();
    for extension in &extensions {
        match interpreter.load_setting(extension) {
            Ok(Some(setting)) => {
                command.arg("-d").arg(setting);
            }
            Ok(None) => {}
            Err(_) => return Ok(None),
        }
    }
    command.args(["-d", "display_errors=0", "-f"]).arg(&query).current_dir(&test.copied_root);
    let finished = process::run(command, b"", ALL_STREAMS, limits).map_err(|e| e.to_string())?;
    let answer = String::from_utf8_lossy(&finished.output);
    let mut parts = answer.split_terminator('\0');

    let Some(named) = parts.next().filter(|named| !named.is_empty()) else {
        return Ok(None);
    };
    let named = Path::new(named);
    let relative = named.strip_prefix(&test.copied_root).unwrap_or(named);
    let source = test.root.join(relative);
    if relative.is_absolute() || !source.is_dir() {
        return Ok(None);
    }
    let env = parts
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();

    let found = work_dir::prepare_tree(&source, &test.root, tree)?;
    let redirect = Arc::new(Redirect {
        env,
        extensions,
        dir: format!("{}/", tree.join(relative).display()),
        key: format!("redirect:{}", test.name),
    });
    Ok(Some(
        found
            .into_iter()
            .map(|found| FoundTest {
                name: format!("{}:{}", test.name, found.name),
                redirect: Some(redirect.clone()),
                ..found
            })
            .collect(),
    ))
}
