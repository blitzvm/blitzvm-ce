//! The settings files of the command line: `-c`, and the directories of
//! `PHP_INI_SCAN_DIR` (`php_init_config` of php-src `main/php_ini.c`). No
//! file is looked for anywhere else.

use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct IniFiles {
    pub loaded: Option<Vec<u8>>,
    pub scanned: Vec<Vec<u8>>,
    /// The lines that set something, in the order they were read.
    pub settings: Vec<Vec<u8>>,
}

/// `ignored` is `-n`, which a file named with `-c` outlives.
pub fn read(given: Option<&[u8]>, ignored: bool) -> IniFiles {
    let mut files = IniFiles::default();
    // A directory is searched for the file of this program, then the common one.
    // A file is read; anything else is a list of folders to look in.
    let main = given.and_then(|given| {
        let path = Path::new(OsStr::from_bytes(given));
        if path.exists() && !path.is_dir() {
            return reachable(path).then(|| path.to_path_buf());
        }
        let folders = given.split(|&byte| byte == b':').filter(|part| !part.is_empty());
        let folders = folders.map(|folder| Path::new(OsStr::from_bytes(folder)));
        ["php-cli.ini", "php.ini"]
            .into_iter()
            .flat_map(|name| folders.clone().map(move |folder| folder.join(name)))
            .find(|file| reachable(file) && file.is_file())
    });
    if let Some(path) = main {
        files.loaded = files.take(&path);
    }
    if ignored {
        return files;
    }
    let directories = std::env::var_os("PHP_INI_SCAN_DIR").unwrap_or_default();
    for directory in directories.as_bytes().split(|&byte| byte == b':').filter(|part| !part.is_empty()) {
        let Ok(entries) = std::fs::read_dir(OsStr::from_bytes(directory)) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "ini") && path.is_file())
            .collect();
        found.sort();
        for path in found {
            if let Some(name) = files.take(&path) {
                files.scanned.push(name);
            }
        }
    }
    files
}

/// Whether the whole name of a file is one PHP can hold (`expand_filepath`
/// fails past `MAXPATHLEN`, however short the relative name).
fn reachable(path: &Path) -> bool {
    const MAXPATHLEN: usize = 4096;
    let full = std::env::current_dir().map(|folder| folder.join(path));
    full.is_ok_and(|full| full.as_os_str().len() < MAXPATHLEN)
}

impl IniFiles {
    /// Adds the settings of one file and returns its resolved name.
    fn take(&mut self, path: &Path) -> Option<Vec<u8>> {
        let text = std::fs::read(path).ok()?;
        // A `[PATH=…]` or `[HOST=…]` section is for the requests of a web
        // server, not for the command line.
        let mut for_requests = false;
        for line in text.split(|&byte| byte == b'\n') {
            let line = line.trim_ascii();
            if line.starts_with(b"[") {
                for_requests = line.starts_with(b"[PATH=") || line.starts_with(b"[HOST=");
            } else if !for_requests && !line.starts_with(b";") && line.contains(&b'=') {
                self.settings.push(line.to_vec());
            }
        }
        let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        Some(full.into_os_string().into_vec())
    }
}
