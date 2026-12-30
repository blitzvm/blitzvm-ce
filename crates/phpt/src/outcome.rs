//! What became of one test.

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Passed,
    /// run-tests.php's WARNED, which is not counted as passed: why.
    Warned(String),
    Skipped(String),
    Failed(Failure),
    /// Failed, as the test itself says it will (XFAIL).
    ExpectedByTest(String),
    /// The test itself is broken.
    Borked(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub kind: FailureKind,
    pub expected: Vec<u8>,
    pub actual: Vec<u8>,
}

/// A rough idea of what is wrong, to choose what to work on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FailureKind {
    Timeout,
    Crash,
    /// An expected warning, notice or error did not appear.
    MissingMessage,
    /// A warning, notice or error appeared that was not expected.
    UnexpectedMessage,
    /// The right messages, worded differently or for another line.
    Wording,
    /// Messages agree; the program's own output is wrong.
    WrongOutput,
    /// Wrong output and no message to explain it, expected or shown.
    SilentlyWrong,
}

impl FailureKind {
    pub fn label(self) -> &'static str {
        match self {
            FailureKind::Timeout => "timeout",
            FailureKind::Crash => "crash",
            FailureKind::MissingMessage => "missing message",
            FailureKind::UnexpectedMessage => "unexpected message",
            FailureKind::Wording => "wording",
            FailureKind::WrongOutput => "wrong output",
            FailureKind::SilentlyWrong => "wrong output, no message",
        }
    }
}
