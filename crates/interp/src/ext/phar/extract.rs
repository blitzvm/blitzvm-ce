//! `Phar::extractTo`.
//! Follows php-src 8.6 ext/phar/phar_object.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::classes::{archive, throw};
use super::entry;
use super::names;
use super::registry::Handle;
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::include::os_path;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

/// A name kept inside the directory it is extracted to.
fn inside(name: &[u8]) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in name.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join(&b'/')
}

fn make_directories(path: &[u8], mode: u32) -> bool {
    std::fs::DirBuilder::new().recursive(true).mode(mode).create(os_path(path)).is_ok()
}

/// Writes one entry below `destination`.
fn extract(interp: &Interp, handle: &Handle, name: &[u8], destination: &[u8], overwrite: bool) -> Result<std::result::Result<(), String>> {
    let (is_dir, mounted, flags) = {
        let archive = handle.borrow();
        let entry = &archive.manifest[name];
        (entry.is_dir, entry.is_mounted(), entry.flags)
    };
    if mounted || names::is_magic(name) {
        return Ok(Ok(()));
    }
    let shown = show(name);
    let relative = inside(name);
    if relative.is_empty() {
        return Ok(Err(format!("Cannot extract \"{shown}\", internal error")));
    }
    let full = [destination, b"/", &relative].concat();
    let path = show(&full);
    if full.len() >= 4096 {
        let short = if name.len() > 50 { format!("{}...", show(&name[..50])) } else { shown.to_string() };
        let start = show(&full[..50]);
        return Ok(Err(format!("Cannot extract \"{short}\" to \"{start}...\", extracted filename is too long for filesystem")));
    }
    // Everything below is done to the name that was judged.
    let Some(full) = basedir::checked(interp, "Phar::extractTo", &full)? else {
        return Ok(Err(format!("Cannot extract \"{shown}\" to \"{path}\", open_basedir restrictions in effect")));
    };
    let exists = std::fs::metadata(os_path(&full)).is_ok();
    if !overwrite && exists {
        return Ok(Err(format!("Cannot extract \"{shown}\" to \"{path}\", path already exists")));
    }
    let parent = full.iter().rposition(|&b| b == b'/').map_or(destination, |at| &full[..at]);
    // Of a directory entry only the parent is made, with the entry's
    // permissions, as phar_extract_file does.
    let mode = if is_dir { flags & PERMISSIONS } else { 0o777 };
    if std::fs::metadata(os_path(parent)).is_err() && !make_directories(parent, mode) {
        return Ok(Err(format!("Cannot extract \"{shown}\", could not create directory \"{}\"", show(parent))));
    }
    if is_dir {
        return Ok(Ok(()));
    }
    let checked = entry::check_content(interp, handle, name);
    let content = match checked.and_then(|()| entry::content(interp, &handle.borrow(), name)) {
        Ok(content) => content,
        Err(why) => {
            return Ok(Err(format!(
                "Cannot extract \"{shown}\" to \"{path}\", unable to open internal file pointer: {why}"
            )));
        }
    };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true);
    let written = basedir::open(interp, &full, &mut options, true).and_then(|mut file| file.write_all(&content));
    if written.is_err() {
        return Ok(Err(format!("Cannot extract \"{shown}\", could not open for writing \"{path}\"")));
    }
    let permissions = std::fs::Permissions::from_mode(flags & PERMISSIONS);
    if std::fs::set_permissions(os_path(&full), permissions).is_err() {
        return Ok(Err(format!("Cannot extract \"{shown}\" to \"{path}\", setting file permissions failed")));
    }
    Ok(Ok(()))
}

pub fn extract_to(interp: &Interp, args: &mut Args) -> Result<Value> {
    let destination = args.str(0).to_vec();
    let files = args.non_null(1);
    let overwrite = args.len() > 2 && args.bool(2);
    let handle = archive(interp, args)?;
    let fname = handle.borrow().fname.clone();
    let phar = show(&fname);
    let invalid = |why: String| throw(interp, "InvalidArgumentException", why);
    if std::fs::metadata(os_path(&fname)).is_err() {
        return Err(invalid(format!("Invalid argument, {phar} cannot be found")));
    }
    if destination.is_empty() {
        return Err(invalid("Invalid argument, extraction path must be non-zero length".to_string()));
    }
    let shown = show(&destination);
    if destination.len() >= 4096 {
        let start = show(&destination[..50]);
        return Err(invalid(format!("Cannot extract to \"{start}...\", destination directory is too long for filesystem")));
    }
    match std::fs::metadata(os_path(&destination)) {
        Err(_) => {
            if !make_directories(&destination, 0o777) {
                let why = format!("Unable to create path \"{shown}\" for extraction");
                return Err(throw(interp, "RuntimeException", why));
            }
        }
        Ok(meta) if !meta.is_dir() => {
            let why = format!("Unable to use path \"{shown}\" for extraction, it is a file, must be a directory");
            return Err(throw(interp, "RuntimeException", why));
        }
        Ok(_) => {}
    }
    let wanted: Vec<Option<Vec<u8>>> = match files {
        None => vec![None],
        Some(Value::Array(files)) => {
            if files.is_empty() {
                return Ok(Value::Bool(false));
            }
            let mut wanted = Vec::new();
            for file in files.values() {
                let Value::String(file) = file else {
                    return Err(invalid("Invalid argument, array of filenames to extract contains non-string value".to_string()));
                };
                wanted.push(Some(file.to_vec()));
            }
            wanted
        }
        Some(file) => vec![Some(interp.to_string(&file)?.to_vec())],
    };
    for search in wanted {
        let names: Vec<Vec<u8>> = {
            let archive = handle.borrow();
            match &search {
                None => archive.manifest.keys().cloned().collect(),
                Some(s) if s.ends_with(b"/") => archive.manifest.keys().filter(|n| n.starts_with(s)).cloned().collect(),
                Some(s) => archive.manifest.get_key_value(s).map(|(n, _)| n.clone()).into_iter().collect(),
            }
        };
        if names.is_empty()
            && let Some(search) = &search
        {
            let why = format!(
                "phar error: attempted to extract non-existent file or directory \"{}\" from phar \"{phar}\"",
                show(search)
            );
            return Err(throw(interp, "PharException", why));
        }
        for name in names {
            extract(interp, &handle, &name, &destination, overwrite)?.map_err(|why| {
                throw(interp, "PharException", format!("Extraction from phar \"{phar}\" failed: {why}"))
            })?;
        }
    }
    Ok(Value::Bool(true))
}
