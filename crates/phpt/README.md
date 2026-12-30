# blitz-phpt

Runs PHP's `.phpt` tests against an interpreter, so that anyone can check how
compatible it is. The tests are not part of this repository: they are read from
a checkout of [php-src](https://github.com/php/php-src) (branch for PHP 8.6).

## Running

Build the interpreter and the runner, then name test files or folders:

    cargo build --features blitz-cli/cgi
    cargo run -p blitz-phpt -- path/to/php-src/Zend/tests path/to/php-src/tests

One folder or one file works the same way:

    cargo run -p blitz-phpt -- path/to/php-src/tests/basic

The interpreter under test is `target/debug/blitz-core`. Another binary that
takes php-cli's arguments can be given with `-p`, for example PHP itself to
compare:

    cargo run -p blitz-phpt -- -p "$(command -v php)" path/to/php-src/tests/basic

Run `cargo run -p blitz-phpt` without arguments for all options. The
checkout is never written to: tests run from a copy under `target/`.

The tests execute PHP code with your user's rights. The runner limits the time
of each script, not its memory.

## Reading the figures

Each folder gets a line `passed / all passed (skipped)`, and `TOTAL` sums
them. A skipped test counts in "all" but not in "passed". A test is skipped
when it asks to be (`SKIPIF`, a missing extension) or when the runner cannot
run it yet (phpdbg).

A test with a `--REDIRECTTEST--` section, such as `ext/pdo_sqlite/tests/common.phpt`,
stands for the tests of the folder it names; they are listed as
`ext/pdo_sqlite/tests/common.phpt:ext/pdo/tests/pdo_001.phpt`.

Tests that are a web request (`--GET--`, `--POST--`, `--COOKIE--`, `--CGI--`
and the like) are run through `blitz-core --cgi`, by a script named `php-cgi`
in the work folder, or through `php-cgi` beside the interpreter given with
`-p`; without one they are skipped, and the runner says so. `--cgi` is in
blitz-core only when it is built with the feature `cgi`, as above. Tests find
the program in `TEST_PHP_CGI_EXECUTABLE`.

As with run-tests.php, a test is counted as warned, not passed, when it has an
`--XFAIL--` section and passes, or passes only on the second try that tests of
timing and of passing trouble get.

Failures are also counted by kind, for example wrong output with no message, a
missing message, different wording, a crash or a timeout.

## Expected failures

`tests/expected-failures.txt` names the tests known to fail, one per line. A
run reports only what differs from that list: unexpected failures and
unexpected passes. Take a test off the list once it passes.

## Own tests

`tests/own/` holds this project's tests, with expected output taken from PHP:

    cargo run -p blitz-phpt -- tests/own
