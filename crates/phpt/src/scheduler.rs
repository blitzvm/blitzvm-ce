//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! Running several tests at once. Tests that name the same key in their
//! CONFLICTS section (or their folder's CONFLICTS file) never run together,
//! and a test conflicting with "all" runs alone.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::{Condvar, Mutex};
use std::thread;

use crate::phpt_file::PhptFile;

const ALL: &str = "all";

/// The keys a test conflicts on.
pub fn conflicts_of(phpt: &Path) -> Vec<String> {
    let section = PhptFile::load(phpt).ok().filter(|test| test.has("CONFLICTS"));
    let text = match section {
        Some(test) => test.text("CONFLICTS"),
        None => phpt
            .parent()
            .and_then(|dir| fs::read_to_string(dir.join("CONFLICTS")).ok())
            .unwrap_or_default(),
    };
    // "#" starts a comment.
    text.lines()
        .map(|line| line.split('#').next().unwrap_or("").trim().to_string())
        .filter(|key| !key.is_empty())
        .collect()
}

struct Queue {
    /// Indexes of tests not started yet, in the order they should start.
    waiting: Vec<usize>,
    /// Keys of the tests running now.
    held: BTreeSet<String>,
    running: usize,
}

/// Calls `run(worker, test)` for every test on `workers` threads. The result
/// at position i belongs to test i, whose conflicts are `conflicts[i]`.
pub fn run_all<T: Send>(
    conflicts: &[Vec<String>],
    workers: usize,
    run: impl Fn(usize, usize) -> T + Sync,
) -> Vec<T> {
    let alone = |test: usize| conflicts[test].iter().any(|key| key == ALL);
    let mut waiting: Vec<usize> = (0..conflicts.len()).collect();
    // Tests that run alone go last, so they do not hold up the others.
    waiting.sort_by_key(|&test| alone(test));

    let queue = Mutex::new(Queue { waiting, held: BTreeSet::new(), running: 0 });
    let changed = Condvar::new();
    let results = Mutex::new(Vec::new());

    thread::scope(|scope| {
        for worker in 1..=workers.max(1) {
            let (queue, changed, results, run) = (&queue, &changed, &results, &run);
            scope.spawn(move || {
                let mut state = queue.lock().expect("a worker panicked");
                while !state.waiting.is_empty() {
                    let next = state.waiting.iter().position(|&test| {
                        !state.held.contains(ALL)
                            && !(alone(test) && state.running > 0)
                            && conflicts[test].iter().all(|key| !state.held.contains(key))
                    });
                    let Some(position) = next else {
                        state = changed.wait(state).expect("a worker panicked");
                        continue;
                    };
                    let test = state.waiting.remove(position);
                    state.held.extend(conflicts[test].iter().cloned());
                    state.running += 1;
                    drop(state);

                    let result = run(worker, test);
                    results.lock().expect("a worker panicked").push((test, result));

                    state = queue.lock().expect("a worker panicked");
                    for key in &conflicts[test] {
                        state.held.remove(key);
                    }
                    state.running -= 1;
                    changed.notify_all();
                }
                changed.notify_all();
            });
        }
    });

    let mut results = results.into_inner().expect("a worker panicked");
    results.sort_by_key(|(test, _)| *test);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn same_key_never_runs_together_and_results_keep_their_order() {
        let conflicts: Vec<Vec<String>> = vec![vec!["db".to_string()]; 8];
        let running = AtomicUsize::new(0);
        let results = run_all(&conflicts, 4, |_, test| {
            assert_eq!(running.fetch_add(1, Ordering::SeqCst), 0);
            thread::sleep(Duration::from_millis(2));
            running.fetch_sub(1, Ordering::SeqCst);
            test
        });
        assert_eq!(results, (0..8).collect::<Vec<_>>());
    }
}
