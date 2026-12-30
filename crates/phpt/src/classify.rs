//! Sorting failures by looking at PHP's messages in both outputs.

use crate::expect::{expectf_to_regex, regex_matches};
use crate::outcome::FailureKind;

/// How PHP's messages begin, after an optional "PHP " on standard error.
const MESSAGE_STARTS: &[&str] =
    &["Warning: ", "Notice: ", "Deprecated: ", "Fatal error: ", "Parse error: "];

pub fn classify(expected: &[u8], actual: &[u8]) -> FailureKind {
    if ends_with_line(actual, "** ERROR: process timed out **") {
        return FailureKind::Timeout;
    }
    if last_line(actual).starts_with(b"Termsig=") {
        return FailureKind::Crash;
    }

    let wanted = messages(expected);
    let shown = messages(actual);
    if wanted.is_empty() && shown.is_empty() {
        FailureKind::SilentlyWrong
    } else if shown.len() < wanted.len() {
        FailureKind::MissingMessage
    } else if shown.len() > wanted.len() {
        FailureKind::UnexpectedMessage
    } else if wanted.iter().zip(&shown).all(|(w, s)| same_message(w, s)) {
        FailureKind::WrongOutput
    } else {
        FailureKind::Wording
    }
}

/// The lines of an output that are messages.
fn messages(output: &[u8]) -> Vec<&[u8]> {
    output
        .split(|&b| b == b'\n')
        .filter(|line| {
            let line = line.strip_prefix(b"PHP ").unwrap_or(line);
            MESSAGE_STARTS.iter().any(|start| line.starts_with(start.as_bytes()))
        })
        .collect()
}

/// The expected line may hold EXPECTF placeholders.
fn same_message(wanted: &[u8], shown: &[u8]) -> bool {
    wanted == shown || regex_matches(&expectf_to_regex(wanted), shown).unwrap_or(false)
}

fn last_line(output: &[u8]) -> &[u8] {
    output.trim_ascii_end().rsplit(|&b| b == b'\n').next().unwrap_or(b"")
}

fn ends_with_line(output: &[u8], line: &str) -> bool {
    last_line(output).trim_ascii() == line.as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(expected: &str, actual: &str) -> FailureKind {
        classify(expected.as_bytes(), actual.as_bytes())
    }

    #[test]
    fn kinds() {
        assert_eq!(kind("1", "2"), FailureKind::SilentlyWrong);
        assert_eq!(kind("Warning: a in %s\n1", "1"), FailureKind::MissingMessage);
        assert_eq!(kind("1", "Notice: a\n1"), FailureKind::UnexpectedMessage);
        assert_eq!(kind("Warning: a in %s", "Warning: b in x"), FailureKind::Wording);
        assert_eq!(kind("Warning: a in %s\n1", "Warning: a in x\n2"), FailureKind::WrongOutput);
        assert_eq!(kind("1", "x\nTermsig=11"), FailureKind::Crash);
    }
}
