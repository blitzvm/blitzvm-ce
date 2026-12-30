//! The `files` save handler: one file a session, locked while it is open.
//
// A close port of `ext/session/mod_files.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Sascha Schumann.

use super::{random_id, warn, Session};
use crate::control::Result;
use crate::ext::standard::file::{basedir, temporary_directory};
use crate::include::os_path;
use crate::interp::Interp;
use blitz_runtime::Str;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::time::SystemTime;

const PREFIX: &[u8] = b"sess_";

/// An opened save path.
pub(super) struct Files {
    directory: Vec<u8>,
    /// How many levels of one-letter folders the files are spread over.
    depth: usize,
    mode: u32,
    /// The locked file and the identifier it is for.
    file: Option<(Str, File)>,
}

impl Files {
    fn path(&self, id: &[u8]) -> Option<Vec<u8>> {
        if id.len() <= self.depth || !valid_id(id) {
            return None;
        }
        let mut path = self.directory.clone();
        path.push(b'/');
        for &letter in &id[..self.depth] {
            path.extend_from_slice(&[letter, b'/']);
        }
        path.extend_from_slice(PREFIX);
        path.extend_from_slice(id);
        (path.len() < 4096).then_some(path)
    }

    /// Opens and locks the file of `id`, unless it is open already. The error
    /// is the warning to give.
    fn file_for(&mut self, id: &Str) -> std::result::Result<&mut File, String> {
        if self.file.as_ref().is_none_or(|(open, _)| open != id) {
            self.file = None;
            if !valid_id(id) {
                return Err("Session ID is too long or contains illegal characters. Only the A-Z, a-z, 0-9, \"-\", and \",\" characters are allowed".to_string());
            }
            let Some(path) = self.path(id) else {
                return Err("Failed to create session data file path. Too short session ID, invalid save_path or path length exceeds 4096 characters".to_string());
            };
            let shown = String::from_utf8_lossy(&path);
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(self.mode)
                .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
                .open(os_path(&path))
                .map_err(|e| format!("open({shown}, O_RDWR) failed: {}", reason(&e)))?;
            // A file another user made may belong to another application.
            let me = rustix::process::getuid().as_raw();
            let effective = rustix::process::geteuid().as_raw();
            let owner = file.metadata().map(|m| m.uid());
            if !owner.is_ok_and(|owner| owner == 0 || owner == me || owner == effective || me == 0) {
                return Err("Session data file is not created by your uid".to_string());
            }
            file.lock().map_err(|e| format!("flock() failed: {}", reason(&e)))?;
            self.file = Some((id.clone(), file));
        }
        match &mut self.file {
            Some((_, file)) => Ok(file),
            None => Err("Session data file is not open".to_string()),
        }
    }
}

/// "No such file or directory (2)"
fn reason(error: &io::Error) -> String {
    let text = error.to_string();
    let words = text.split(" (os error").next().unwrap_or(&text);
    format!("{words} ({})", error.raw_os_error().unwrap_or(0))
}

/// The characters and length a file name can be made of.
pub(super) fn valid_id(id: &[u8]) -> bool {
    !id.is_empty() && id.len() <= 256 && id.iter().all(|&b| b.is_ascii_alphanumeric() || b == b',' || b == b'-')
}

/// Runs `action` on the open handler; false if none is open.
fn with<T>(interp: &Interp, action: impl FnOnce(&mut Files) -> T) -> Option<T> {
    interp.state::<Session>().files.borrow_mut().as_mut().map(action)
}

/// `save_path` is "[depth;[mode;]]directory".
pub(super) fn open(interp: &Interp, at: &str, save_path: &[u8]) -> Result<bool> {
    let path = if save_path.is_empty() {
        let directory = temporary_directory();
        if !basedir::allowed(interp, at.trim_end_matches("()"), &directory)? {
            return Ok(false);
        }
        directory
    } else {
        save_path.to_vec()
    };
    let parts: Vec<&[u8]> = path.splitn(3, |&b| b == b';').collect();
    let number = |text: &[u8], radix: u32| {
        let digits: String = text.iter().map(|&b| b as char).take_while(|c| c.is_digit(radix)).collect();
        u64::from_str_radix(if digits.is_empty() { "0" } else { &digits }, radix).ok()
    };
    let mut depth = 0;
    let mut mode = 0o600;
    if parts.len() > 1 {
        let Some(given) = number(parts[0], 10) else {
            interp.warning("The first parameter in session.save_path is invalid")?;
            return Ok(false);
        };
        depth = given as usize;
    }
    if parts.len() > 2 {
        match number(parts[1], 8).filter(|&m| m <= 0o7777) {
            Some(given) => mode = given as u32,
            None => {
                interp.warning("The second parameter in session.save_path is invalid")?;
                return Ok(false);
            }
        }
    }
    let directory = parts[parts.len() - 1].to_vec();
    let files = Files { directory, depth, mode, file: None };
    *interp.state::<Session>().files.borrow_mut() = Some(files);
    Ok(true)
}

pub(super) fn close(interp: &Interp) -> bool {
    interp.state::<Session>().files.borrow_mut().take();
    true
}

/// `None` if the file cannot be read.
pub(super) fn read(interp: &Interp, at: &str, id: &Str) -> Result<Option<Str>> {
    let read = with(interp, |files| {
        let file = files.file_for(id)?;
        let mut data = Vec::new();
        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.read_to_end(&mut data))
            .map_err(|e| format!("Read failed: {}", reason(&e)))?;
        Ok::<_, String>(data)
    });
    match read {
        Some(Ok(data)) => Ok(Some(Str::new(data))),
        Some(Err(message)) => {
            warn(interp, at, message)?;
            Ok(None)
        }
        None => Ok(None),
    }
}

pub(super) fn write(interp: &Interp, at: &str, id: &Str, data: &[u8]) -> Result<bool> {
    let written = with(interp, |files| {
        let file = files.file_for(id)?;
        file.set_len(0)
            .and_then(|()| file.seek(SeekFrom::Start(0)))
            .and_then(|_| file.write_all(data))
            .map_err(|e| format!("Write failed: {}", reason(&e)))
    });
    match written {
        Some(Ok(())) => Ok(true),
        Some(Err(message)) => {
            warn(interp, at, message)?;
            Ok(false)
        }
        None => Ok(false),
    }
}

/// Keeps unchanged data from being collected.
pub(super) fn update_timestamp(interp: &Interp, at: &str, id: &Str, data: &[u8]) -> Result<bool> {
    let Some(Some(path)) = with(interp, |files| files.path(id)) else {
        return Ok(false);
    };
    let touched = OpenOptions::new()
        .write(true)
        .open(os_path(&path))
        .and_then(|file| file.set_modified(SystemTime::now()));
    if touched.is_ok() { Ok(true) } else { write(interp, at, id, data) }
}

pub(super) fn destroy(interp: &Interp, id: &Str) -> Result<bool> {
    let destroyed = with(interp, |files| {
        let Some(path) = files.path(id) else {
            return false;
        };
        if files.file.take().is_none() {
            return true;
        }
        // A new identifier may have no file yet.
        std::fs::remove_file(os_path(&path)).is_ok() || !os_path(&path).exists()
    });
    Ok(destroyed.unwrap_or(false))
}

/// Removes the files not written for `lifetime` seconds.
pub(super) fn gc(interp: &Interp, at: &str, lifetime: i64) -> Result<i64> {
    let Some((directory, depth)) = with(interp, |files| (files.directory.clone(), files.depth)) else {
        return Ok(-1);
    };
    clean(interp, at, &directory, lifetime, depth)
}

fn clean(interp: &Interp, at: &str, directory: &[u8], lifetime: i64, depth: usize) -> Result<i64> {
    let entries = match std::fs::read_dir(os_path(directory)) {
        Ok(entries) => entries,
        Err(e) => {
            let directory = String::from_utf8_lossy(directory);
            interp.notice(format!("{at}: ps_files_cleanup_dir: opendir({directory}) failed: {}", reason(&e)))?;
            return Ok(-1);
        }
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        // Folders are never entered through a symbolic link.
        let metadata = if depth == 0 { std::fs::metadata(&path) } else { std::fs::symlink_metadata(&path) };
        let Ok(metadata) = metadata else {
            continue;
        };
        if depth == 0 {
            let age = metadata.modified().ok().and_then(|at| SystemTime::now().duration_since(at).ok());
            if entry.file_name().as_encoded_bytes().starts_with(PREFIX)
                && age.is_some_and(|age| age.as_secs() as i64 > lifetime)
            {
                // A file that cannot be removed is counted, as in PHP.
                let _ = std::fs::remove_file(&path);
                removed += 1;
            }
        } else if metadata.is_dir() {
            let below = path.into_os_string().into_encoded_bytes();
            removed += clean(interp, at, &below, lifetime, depth - 1)?.max(0);
        }
    }
    Ok(removed)
}

pub(super) fn exists(interp: &Interp, id: &Str) -> bool {
    with(interp, |files| files.path(id)).flatten().is_some_and(|path| os_path(&path).exists())
}

/// An identifier no file has yet.
pub(super) fn create_sid(interp: &Interp) -> Option<Str> {
    (0..4).map(|_| random_id(interp)).find(|id| !exists(interp, id))
}
