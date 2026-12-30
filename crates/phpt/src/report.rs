//! Printing the results.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::outcome::{FailureKind, Outcome};

#[derive(Default)]
struct Count {
    passed: usize,
    skipped: usize,
    total: usize,
}

impl Count {
    fn add(&mut self, outcome: &Outcome) {
        self.total += 1;
        self.passed += usize::from(*outcome == Outcome::Passed);
        self.skipped += usize::from(matches!(outcome, Outcome::Skipped(_)));
    }

    fn line(&self, label: &str) -> String {
        format!("{:>6} / {:<6} passed ({} skipped)  {label}", self.passed, self.total, self.skipped)
    }
}

/// One line for each test, in the words of run-tests.php.
pub fn lines(results: &[(String, Outcome)]) -> String {
    results
        .iter()
        .map(|(name, outcome)| {
            let word = match outcome {
                Outcome::Passed => "PASSED",
                Outcome::Warned(_) => "WARNED",
                Outcome::Skipped(_) => "SKIPPED",
                Outcome::Failed(_) => "FAILED",
                Outcome::ExpectedByTest(_) => "XFAILED",
                Outcome::Borked(_) => "BORKED",
            };
            format!("{name}\t{word}\n")
        })
        .collect()
}

/// Prints everything and says whether the run went as expected.
pub fn print(
    results: &[(String, Outcome)],
    expected_failures: &BTreeSet<String>,
    show_outputs: bool,
) -> bool {
    let mut folders: BTreeMap<String, Count> = BTreeMap::new();
    let mut total = Count::default();
    let mut kinds: BTreeMap<FailureKind, usize> = BTreeMap::new();
    let mut skip_reasons: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut unexpected_failures, mut unexpected_passes, mut xfailed, mut borked) = (0, 0, 0, 0);
    let mut warned = 0;

    for (name, outcome) in results {
        let folder = Path::new(name).parent().unwrap_or(Path::new(""));
        folders.entry(folder.display().to_string()).or_default().add(outcome);
        total.add(outcome);
        let listed = expected_failures.contains(name);

        match outcome {
            Outcome::Passed if listed => {
                println!("UNEXPECTED PASS  {name}");
                unexpected_passes += 1;
            }
            Outcome::Passed => {}
            Outcome::Warned(reason) => {
                warned += 1;
                if listed {
                    println!("UNEXPECTED PASS  {name}");
                    unexpected_passes += 1;
                } else if show_outputs {
                    println!("WARN  {name}: {reason}");
                }
            }
            Outcome::Skipped(reason) => {
                *skip_reasons.entry(reason).or_default() += 1;
                if show_outputs {
                    println!("SKIP  {name}: {}", reason.lines().next().unwrap_or(""));
                }
            }
            Outcome::ExpectedByTest(_) => xfailed += 1,
            Outcome::Borked(problem) => {
                borked += 1;
                if !listed {
                    println!("BORK  {name}: {problem}");
                    unexpected_failures += 1;
                }
            }
            Outcome::Failed(failure) => {
                *kinds.entry(failure.kind).or_default() += 1;
                if !listed {
                    println!("FAIL  {name}  [{}]", failure.kind.label());
                    unexpected_failures += 1;
                    if show_outputs {
                        println!("--- expected\n{}", String::from_utf8_lossy(&failure.expected));
                        println!("--- actual\n{}\n---", String::from_utf8_lossy(&failure.actual));
                    }
                }
            }
        }
    }

    if show_outputs {
        println!("\nSkipped, by reason:");
        for (reason, count) in &skip_reasons {
            println!("{count:>6}  {reason}");
        }
    }
    println!("\nBy folder:");
    for (folder, count) in &folders {
        println!("{}", count.line(folder));
    }
    println!("\nFailures by kind:");
    for (kind, count) in &kinds {
        println!("{count:>6}  {}", kind.label());
    }
    println!("{warned:>6}  warned");
    println!("{xfailed:>6}  failed as the test expects (XFAIL)");
    println!("{borked:>6}  broken tests");
    println!("\nUnexpected failures: {unexpected_failures}, unexpected passes: {unexpected_passes}");
    println!("{}", total.line("TOTAL"));
    unexpected_failures == 0 && unexpected_passes == 0
}
