//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! Reading a .phpt file into its sections.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const KNOWN_SECTIONS: &[&str] = &[
    "TEST", "EXPECT", "EXPECTF", "EXPECTREGEX", "EXPECT_EXTERNAL", "EXPECTF_EXTERNAL",
    "EXPECTREGEX_EXTERNAL", "EXPECTHEADERS", "POST", "POST_RAW", "GZIP_POST", "DEFLATE_POST",
    "PUT", "GET", "COOKIE", "ARGS", "FILE", "FILEEOF", "FILE_EXTERNAL", "REDIRECTTEST",
    "CAPTURE_STDIO", "STDIN", "CGI", "PHPDBG", "INI", "ENV", "EXTENSIONS", "SKIPIF", "XFAIL",
    "XLEAK", "CLEAN", "CREDITS", "DESCRIPTION", "CONFLICTS", "WHITESPACE_SENSITIVE", "FLAKY",
];

/// The sections of one test. Contents are bytes: tests need not be UTF-8.
pub struct PhptFile {
    sections: BTreeMap<String, Vec<u8>>,
}

impl PhptFile {
    /// Reads and checks a test file. An error means the test is "borked".
    pub fn load(path: &Path) -> Result<PhptFile, String> {
        let contents = fs::read(path).map_err(|e| format!("cannot read test: {e}"))?;
        let mut test = PhptFile::parse(&contents)?;
        test.load_external_sections(path.parent().unwrap_or(Path::new(".")))?;
        test.check()?;
        Ok(test)
    }

    pub fn has(&self, name: &str) -> bool {
        self.sections.contains_key(name)
    }

    /// The section's bytes, or nothing when the test has no such section.
    pub fn bytes(&self, name: &str) -> &[u8] {
        self.sections.get(name).map_or(&[], Vec::as_slice)
    }

    /// The section as text, for the sections that hold settings.
    pub fn text(&self, name: &str) -> String {
        String::from_utf8_lossy(self.bytes(name)).into_owned()
    }

    pub fn has_content(&self, name: &str) -> bool {
        !self.bytes(name).is_empty()
    }

    fn parse(contents: &[u8]) -> Result<PhptFile, String> {
        if !contents.starts_with(b"--TEST--") {
            return Err("tests must start with --TEST--".to_string());
        }
        let mut sections: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut current = String::new();
        // After ===DONE=== the rest of a FILE section is ignored.
        let mut done = false;

        for line in contents.split_inclusive(|&byte| byte == b'\n') {
            if let Some(name) = section_name(line) {
                if sections.get(name).is_some_and(|text| !text.is_empty()) {
                    return Err(format!("duplicated {name} section"));
                }
                if !KNOWN_SECTIONS.contains(&name) {
                    return Err(format!("unknown section \"{name}\""));
                }
                current = name.to_string();
                sections.insert(current.clone(), Vec::new());
                done = false;
                continue;
            }
            if !done {
                sections.entry(current.clone()).or_default().extend_from_slice(line);
            }
            let is_file_section = matches!(current.as_str(), "FILE" | "FILEEOF" | "FILE_EXTERNAL");
            if is_file_section && line.trim_ascii_end() == b"===DONE===" {
                done = true;
            }
        }
        Ok(PhptFile { sections })
    }

    /// X_EXTERNAL names a file, in the test's folder, holding section X.
    fn load_external_sections(&mut self, test_dir: &Path) -> Result<(), String> {
        for name in ["FILE", "EXPECT", "EXPECTF", "EXPECTREGEX"] {
            let external = format!("{name}_EXTERNAL");
            if !self.has(&external) {
                continue;
            }
            // Like run-tests.php, ".." is removed so the file stays below the folder.
            let file_name = self.text(&external).replace("..", "");
            let path = test_dir.join(file_name.trim());
            let contents = fs::read(&path)
                .map_err(|_| format!("could not load --{external}-- {}", path.display()))?;
            self.sections.insert(name.to_string(), contents);
        }
        Ok(())
    }

    fn check(&mut self) -> Result<(), String> {
        if self.has("REDIRECTTEST") {
            return Ok(());
        }
        // FILEEOF is FILE without the final newline.
        if let Some(mut code) = self.sections.remove("FILEEOF") {
            while code.ends_with(b"\n") || code.ends_with(b"\r") {
                code.pop();
            }
            self.sections.insert("FILE".to_string(), code);
        }
        if !self.has("FILE") && !self.has("PHPDBG") {
            return Err("missing section --FILE--".to_string());
        }
        let expectations = ["EXPECT", "EXPECTF", "EXPECTREGEX"];
        if expectations.iter().filter(|name| self.has(name)).count() != 1 {
            return Err("missing section --EXPECT--, --EXPECTF-- or --EXPECTREGEX--".to_string());
        }
        Ok(())
    }
}

/// "--NAME--" at the start of a line opens a section.
fn section_name(line: &[u8]) -> Option<&str> {
    let rest = line.strip_prefix(b"--")?;
    let length = rest.iter().take_while(|&&b| b.is_ascii_uppercase() || b == b'_').count();
    if length == 0 || !rest[length..].starts_with(b"--") {
        return None;
    }
    std::str::from_utf8(&rest[..length]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_sections_and_stops_at_done() {
        let source = b"--TEST--\nname\n--FILE--\ncode\n===DONE===\nignored\n--EXPECT--\nout\n";
        let test = PhptFile::parse(source).unwrap();
        assert_eq!(test.text("TEST"), "name\n");
        assert_eq!(test.text("FILE"), "code\n===DONE===\n");
        assert_eq!(test.text("EXPECT"), "out\n");
    }

    #[test]
    fn rejects_unknown_sections_and_missing_start() {
        assert!(PhptFile::parse(b"--TEST--\nx\n--NOPE--\n").is_err());
        assert!(PhptFile::parse(b"--FILE--\n").is_err());
    }

    #[test]
    fn fileeof_drops_the_last_newline() {
        let mut test = PhptFile::parse(b"--TEST--\nx\n--FILEEOF--\nabc\n--EXPECT--\n").unwrap();
        // EXPECT is empty but present.
        test.sections.entry("EXPECT".to_string()).or_default();
        test.check().unwrap();
        assert_eq!(test.text("FILE"), "abc");
    }
}
