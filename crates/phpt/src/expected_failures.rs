//! The list of tests known to fail: one name per line, "#" starts a comment.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

/// A missing file is an empty list.
pub fn load(path: &Path) -> Result<BTreeSet<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(parse(&text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn parse(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let names = parse("# why\n\n a/b.phpt \n");
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["a/b.phpt"]);
    }
}
