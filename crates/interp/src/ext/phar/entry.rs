//! Finding, opening and creating the files of an archive by name.
//! Follows php-src 8.6 ext/phar/util.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::names;
use super::registry::{readonly, Handle, Outcome};
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use std::io::Read;

/// What a name leads to.
pub enum Found {
    Entry(Vec<u8>),
    /// A directory only the names of files imply.
    Directory(Vec<u8>),
}

/// Puts a file or directory from outside into the manifest.
pub fn mount(interp: &Interp, handle: &Handle, outside: &[u8], inside: &[u8]) -> crate::control::Result<bool> {
    let Ok(path) = names::check_path(inside) else { return Ok(false) };
    if names::is_magic(path) {
        return Ok(false);
    }
    let mut outside = if names::is_phar(outside) { outside.to_vec() } else { super::registry::full_path(outside) };
    let status = if names::is_phar(&outside) {
        super::wrapper::status(interp, &outside)?
    } else {
        // What is mounted is the name that was judged.
        let Some(full) = crate::ext::standard::file::basedir::checked(interp, "Phar::mount", &outside)? else {
            return Ok(false);
        };
        outside = full;
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(crate::include::os_path(&outside)).ok().map(|m| {
            let mut status = [0; 13];
            status[2] = i64::from(m.mode());
            status[7] = m.size() as i64;
            status
        })
    };
    let Some(status) = status else { return Ok(false) };
    let is_dir = status[2] & 0o170_000 == 0o040_000;
    let mut archive = handle.borrow_mut();
    if archive.manifest.contains_key(path) || (is_dir && !archive.mounted_dirs.insert(path.to_vec())) {
        return Ok(false);
    }
    let mut entry = Entry::new(is_dir, false);
    entry.content = Content::Mounted(outside);
    entry.size = if is_dir { 0 } else { status[7] as u32 };
    entry.stored_size = entry.size;
    entry.flags = status[2] as u32 & PERMISSIONS;
    entry.is_modified = false;
    archive.manifest.insert(path.to_vec(), entry);
    Ok(true)
}

/// Mounts what is below a mounted directory when it is first asked for.
pub fn mount_below(interp: &Interp, handle: &Handle, path: &[u8]) -> crate::control::Result<bool> {
    let outside = {
        let archive = handle.borrow();
        archive.mounted_dirs.iter().find_map(|dir| {
            let rest = path.strip_prefix(dir.as_slice()).filter(|r| !r.is_empty())?;
            match &archive.manifest.get(dir)?.content {
                Content::Mounted(outside) => Some([outside, rest].concat()),
                _ => None,
            }
        })
    };
    match outside {
        Some(outside) => mount(interp, handle, &outside, path),
        None => Ok(false),
    }
}

/// Looks a name up. `directory` is 0 to want a file, 1 to take either and 2
/// to want a directory; `security` keeps the `.phar` files out of reach.
pub fn find(interp: &Interp, handle: &Handle, path: &[u8], directory: u8, security: bool) -> Outcome<Option<Found>> {
    let shown = show(path);
    let is_dir = path.ends_with(b"/");
    if security && names::is_magic(path) {
        return Err("phar error: cannot directly access magic \".phar\" directory or files within it".to_string());
    }
    if path.is_empty() && directory == 0 {
        return Err(format!("phar error: invalid path \"{shown}\" must not be empty"));
    }
    let mut path = names::check_path(path)
        .map_err(|why| format!("phar error: invalid path \"{shown}\" contains {why}"))?;
    if is_dir {
        if path.len() <= 1 {
            return Ok(None);
        }
        path = &path[..path.len() - 1];
    }
    let shown = show(path);
    let found = |directory: u8| -> Option<Outcome<Option<Found>>> {
        let archive = handle.borrow();
        if let Some(entry) = archive.manifest.get(path) {
            return Some(match (entry.is_dir, directory) {
                (true, 0) => Err(format!("phar error: path \"{shown}\" is a directory")),
                (false, 2) => Err(format!("phar error: path \"{shown}\" exists and is not a directory")),
                _ => Ok(Some(Found::Entry(path.to_vec()))),
            });
        }
        (directory != 0 && archive.virtual_dirs.contains(path)).then(|| Ok(Some(Found::Directory(path.to_vec()))))
    };
    if let Some(found) = found(directory) {
        return found;
    }
    // An exception from reading the outside is thrown when the caller ends.
    if let Ok(true) = mount_below(interp, handle, path)
        && let Some(found) = found(directory)
    {
        return found;
    }
    Ok(None)
}

/// The content of a file, wherever it is. A mounted file is judged by
/// `open_basedir` each time it is read, as PHP's open of it is
/// (`phar_open_entry_fp`).
pub fn content(interp: &Interp, archive: &Archive, name: &[u8]) -> Outcome<Vec<u8>> {
    let Some(path) = archive.mounted_outside(name) else {
        return archive.content(name);
    };
    let read = || {
        let full = basedir::permitted(interp, path)?;
        let mut file = basedir::open(interp, &full, std::fs::OpenOptions::new().read(true), false).ok()?;
        let mut data = Vec::new();
        file.read_to_end(&mut data).ok()?;
        Some(data)
    };
    read().ok_or_else(|| archive.unopened(path))
}

/// The check of an entry's checksum, made when it is first opened.
pub fn check_content(interp: &Interp, handle: &Handle, name: &[u8]) -> Outcome<()> {
    let checked = handle.borrow().manifest.get(name).is_none_or(|e| e.is_crc_checked && e.damage.is_none());
    if !checked {
        content(interp, &handle.borrow(), name)?;
        if let Some(entry) = handle.borrow_mut().manifest.get_mut(name) {
            entry.is_crc_checked = true;
        }
    }
    Ok(())
}

/// Gets an existing entry ready for reading or writing, as a mode of `fopen`
/// says. `None` means there is none and it may be made.
pub fn open(
    interp: &Interp,
    handle: &Handle,
    path: &[u8],
    mode: &[u8],
    directory: u8,
    security: bool,
) -> Outcome<Option<Found>> {
    let for_write = mode.first() != Some(&b'r') || mode.get(1) == Some(&b'+');
    let for_create = mode.first() != Some(&b'r');
    let phar = show(&handle.borrow().fname).into_owned();
    let shown = show(path);
    let may_change = !readonly(interp) || handle.borrow().is_data;
    if for_write && !may_change {
        return Err(format!(
            "phar error: file \"{shown}\" in phar \"{phar}\" cannot be opened for writing, disabled by ini setting"
        ));
    }
    if path.is_empty() {
        return Err(format!("phar error: file \"\" in phar \"{phar}\" must not be empty"));
    }
    let missing = |error: Option<String>| match error {
        _ if for_create && may_change => Ok(None),
        Some(error) => Err(error),
        None => Err(String::new()),
    };
    let found = match find(interp, handle, path, directory, security) {
        Ok(Some(found)) => found,
        Ok(None) => return missing(None),
        Err(e) => return missing(Some(e)),
    };
    let Found::Entry(name) = &found else { return Ok(Some(found)) };
    {
        let archive = handle.borrow();
        let entry = &archive.manifest[name];
        if entry.is_modified && !for_write {
            return Err(format!(
                "phar error: file \"{shown}\" in phar \"{phar}\" cannot be opened for reading, writable file pointers are open"
            ));
        }
        if for_write && entry.handles.readers.get() + entry.handles.writers.get() > 0 {
            return Err(format!(
                "phar error: file \"{shown}\" in phar \"{phar}\" cannot be opened for writing, readable file pointers are open"
            ));
        }
        if entry.is_dir {
            drop(archive);
            return Ok(Some(found));
        }
    }
    if mode.first() == Some(&b'w') {
        let mut archive = handle.borrow_mut();
        archive.is_modified = true;
        let entry = &mut archive.manifest[name];
        entry.set_data(Vec::new());
        entry.flags = FILE_PERMISSIONS;
        entry.crc32 = 0;
        entry.link = None;
        entry.damage = None;
    } else if for_write {
        let data = content(interp, &handle.borrow(), name)?;
        let mut archive = handle.borrow_mut();
        let entry = &mut archive.manifest[name];
        entry.set_data(data);
        entry.link = None;
    } else {
        check_content(interp, handle, name)?;
    }
    Ok(Some(found))
}

/// The entry to write to, made if it is not there. `is_dir` says what to make.
pub fn open_or_create(
    interp: &Interp,
    handle: &Handle,
    path: &[u8],
    mode: &[u8],
    is_dir: bool,
    security: bool,
) -> Outcome<Vec<u8>> {
    let directory = if is_dir { 2 } else { 0 };
    if let Some(found) = open(interp, handle, path, mode, directory, security)? {
        return Ok(match found {
            Found::Entry(name) | Found::Directory(name) => name,
        });
    }
    let shown = show(path);
    let mut name = names::check_path(path)
        .map_err(|why| format!("phar error: invalid path \"{shown}\" contains {why}"))?;
    if path.ends_with(b"/") && !name.is_empty() {
        name = &name[..name.len() - 1];
    }
    let mut archive = handle.borrow_mut();
    archive.add_virtual_dirs(name);
    let entry = Entry::new(is_dir, archive.is_tar);
    archive.is_modified = true;
    archive.manifest.insert(name.to_vec(), entry);
    Ok(name.to_vec())
}
