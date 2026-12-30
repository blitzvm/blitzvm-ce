//! Compares `blitz_syntax::parse` with `php8.6 -n -l` over every .php file and
//! every .phpt `--FILE--` section under a directory.
//!
//!     sweep <php-src dir> <work dir> [--verbose]
//!
//! The work dir receives the extracted sources and PHP's cached answers.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(PartialEq, Debug)]
enum Verdict {
    Accepts,
    /// "Parse" or "Fatal", message, line.
    Rejects(String, String, u32),
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(&args[1]);
    let work = PathBuf::from(&args[2]);
    let verbose = args.iter().any(|a| a == "--verbose");
    fs::create_dir_all(&work).expect("work dir");

    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();

    let cache_path = work.join("php-answers.tsv");
    let mut cache = read_cache(&cache_path);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut report = String::new();
    let mut mismatches = 0;
    for path in &files {
        let Some(source) = source_of(path) else {
            continue;
        };
        let name = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string();
        let php = cache
            .entry(name.clone())
            .or_insert_with(|| ask_php(&work, &source));
        let ours = match blitz_syntax::parse(&source) {
            Ok(_) => Verdict::Accepts,
            Err(error) => Verdict::Rejects(
                match error.kind {
                    blitz_syntax::ErrorKind::Parse => "Parse",
                    blitz_syntax::ErrorKind::Compile => "Fatal",
                }
                .to_string(),
                String::from_utf8_lossy(&error.message).into_owned(),
                error.line,
            ),
        };
        let php = verdict_of(php);
        let class = match (&php, &ours) {
            (Verdict::Accepts, Verdict::Accepts) => "same: accepted",
            (a, b) if a == b => "same: rejected",
            (Verdict::Accepts, _) => "MISMATCH we reject valid code",
            (Verdict::Rejects(kind, ..), Verdict::Accepts) if kind == "Parse" => {
                "MISMATCH we accept a parse error"
            }
            (_, Verdict::Accepts) => "compile-time error we leave to later",
            (Verdict::Rejects(_, a, x), Verdict::Rejects(_, b, y)) if a == b && x != y => {
                "MISMATCH line"
            }
            _ => "MISMATCH message",
        };
        *counts.entry(class).or_default() += 1;
        if class.starts_with("MISMATCH") {
            mismatches += 1;
            fs::write(work.join(format!("mismatch-{mismatches}.php")), &source).expect("copy");
        }
        if class.starts_with("MISMATCH") || (verbose && class.starts_with("compile")) {
            report += &format!("{class}\t{name}\n  php:  {php:?}\n  ours: {ours:?}\n");
        }
    }
    write_cache(&cache_path, &cache);
    fs::write(work.join("report.txt"), report).expect("report");
    for (class, count) in counts {
        println!("{count:6}  {class}");
    }
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect(&path, files);
        } else if path
            .extension()
            .is_some_and(|e| e == "php" || e == "phpt" || e == "inc")
        {
            files.push(path);
        }
    }
}

/// The PHP source to check: the file itself, or the `--FILE--` section of a test.
fn source_of(path: &Path) -> Option<Vec<u8>> {
    let bytes = fs::read(path).ok()?;
    if path.extension()? != "phpt" {
        return Some(bytes);
    }
    let mut section = Vec::new();
    let mut inside = false;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        let header = line.trim_ascii_end();
        let is_header = header.len() > 4
            && header.starts_with(b"--")
            && header.ends_with(b"--")
            && header[2..header.len() - 2]
                .iter()
                .all(|&b| b.is_ascii_uppercase() || b == b'_');
        if is_header {
            if inside {
                break;
            }
            inside = header == b"--FILE--" || header == b"--FILEEOF--";
        } else if inside {
            section.extend_from_slice(line);
        }
    }
    (!section.is_empty()).then_some(section)
}

/// PHP's error line, or an empty string if it accepts the source.
fn ask_php(work: &Path, source: &[u8]) -> String {
    let file = work.join("candidate.php");
    fs::write(&file, source).expect("candidate");
    let output = Command::new("php8.6")
        .args(["-n", "-d", "display_errors=1", "-l"])
        .arg(&file)
        .output()
        .expect("php8.6 runs");
    if output.status.success() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let marker = format!(" in {} on line ", file.display());
    let found = text.lines().find_map(|line| {
        let (kind, rest) = line.split_once(" error: ")?;
        let (message, number) = rest.rsplit_once(&marker)?;
        let kind = kind.trim_start_matches("PHP ");
        Some(format!("{kind}\u{1}{}\u{1}{number}", message.trim_start()))
    });
    found.unwrap_or_else(|| format!("Unknown\u{1}{}\u{1}0", text.replace(['\n', '\t'], " ")))
}

fn verdict_of(answer: &str) -> Verdict {
    let mut parts = answer.split('\u{1}');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(kind), Some(message), Some(line)) => Verdict::Rejects(
            kind.to_string(),
            message.to_string(),
            line.parse().unwrap_or(0),
        ),
        _ => Verdict::Accepts,
    }
}

fn read_cache(path: &Path) -> BTreeMap<String, String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(name, answer)| (name.to_string(), answer.to_string()))
        .collect()
}

fn write_cache(path: &Path, cache: &BTreeMap<String, String>) {
    let text: String = cache.iter().map(|(n, a)| format!("{n}\t{a}\n")).collect();
    fs::write(path, text).expect("cache");
}
