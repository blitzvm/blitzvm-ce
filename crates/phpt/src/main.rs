//! Runner for php's .phpt test files.

mod cgi;
mod classify;
mod expect;
mod expected_failures;
mod ini;
mod interpreter;
mod options;
mod outcome;
mod phpt_file;
mod process;
mod redirect;
mod report;
mod run_test;
mod scheduler;
mod test_env;
mod work_dir;

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use interpreter::Interpreter;
use options::{Options, USAGE, project_dir};
use process::Limits;
use run_test::Context;

/// Exit status: 0 as expected, 1 unexpected results, 2 could not run.
fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(problem) => {
            eprintln!("{problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let work_dir = project_dir().join(format!("target/phpt-work/run-{}", std::process::id()));
    let result = fs::create_dir_all(&work_dir)
        .map_err(|e| format!("cannot create {}: {e}", work_dir.display()))
        .and_then(|()| work_dir.canonicalize().map_err(|e| e.to_string()))
        .and_then(|work_dir| run(&options, &work_dir));

    if options.keep {
        println!("work folder: {}", work_dir.display());
    } else if let Err(problem) = fs::remove_dir_all(&work_dir) {
        eprintln!("could not remove {}: {problem}", work_dir.display());
    }
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::from(2)
        }
    }
}

fn run(options: &Options, work_dir: &Path) -> Result<bool, String> {
    let expected_failures = expected_failures::load(&options.expected_failures)?;
    let found = work_dir::prepare(&options.tests, work_dir)?;
    let probe_output = work_dir.join("probe.out");
    let limits = Limits { time: options.time_limit, capture_file: &probe_output };
    let interpreter = Interpreter::new(&options.interpreter, work_dir, &limits)?;
    let tests = redirect::expand(found, &interpreter, work_dir, &limits)?;

    let shared_cache = work_dir.join("shared-cache");
    fs::create_dir(&shared_cache).map_err(|e| e.to_string())?;

    let redirected = std::env::var_os("REDIR_TEST_DIR")
        .and_then(|dir| work_dir::redirect_copy(Path::new(&dir), &tests));
    // run-tests.php runs the tests of a redirected folder one after another.
    let conflicts: Vec<_> = tests
        .iter()
        .map(|t| {
            let mut keys = scheduler::conflicts_of(&t.copy);
            if redirected.as_ref().is_some_and(|dir| t.copy.starts_with(dir)) {
                keys.push("redirected".to_string());
            }
            keys.extend(t.redirect.as_ref().map(|redirect| redirect.key.clone()));
            keys
        })
        .collect();
    let redirect = redirected.map(|dir| format!("{}/", dir.display()));
    let outcomes = scheduler::run_all(&conflicts, options.jobs, |worker, index| {
        let context = Context {
            interpreter: &interpreter,
            source_root: &tests[index].copied_root,
            shared_cache: &shared_cache,
            capture_file: &work_dir.join(format!("worker{worker}.out")),
            time_limit: options.time_limit,
            worker,
            redirect: redirect.as_deref(),
            redirected: tests[index].redirect.as_deref(),
        };
        run_test::run_test(&context, &tests[index].copy)
    });

    let results: Vec<_> = tests.into_iter().map(|t| t.name).zip(outcomes).collect();
    if let Some(path) = &options.results {
        fs::write(path, report::lines(&results)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(report::print(&results, &expected_failures, options.show_outputs))
}
