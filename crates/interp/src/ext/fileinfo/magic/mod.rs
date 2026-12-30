//! A magic database given by a program: its rules in place of the built-in
//! ones.

mod identify;
mod parse;
mod pattern;
mod print;
mod soft;

pub use identify::identify;
pub use parse::Database;

/// The first bytes of a database compiled by `file -C`, which is not read.
const COMPILED: &[u8] = b"\x1c\x04\x1e\xf1";

/// The database at `path`, a source file or a folder of them, and the warnings
/// of reading it. No database and no warnings: it was compiled.
pub fn open(path: &std::path::Path) -> (Result<Option<Database>, ()>, Vec<String>) {
    let mut names = Vec::new();
    if path.is_dir() {
        let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
        names.extend(entries.map(|entry| entry.path()).filter(|name| name.is_file()));
        names.sort();
    } else {
        names.push(path.to_path_buf());
    }
    let mut files = Vec::new();
    for name in names {
        match std::fs::read(name) {
            Ok(file) if file.starts_with(COMPILED) => return (Ok(None), Vec::new()),
            Ok(file) => files.push(file),
            Err(_) => return (Err(()), Vec::new()),
        }
    }
    let (database, warnings) = Database::load(&files);
    (database.map(Some).ok_or(()), warnings)
}
