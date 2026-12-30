//! `open_basedir`: the directories files may be used in. The rules follow
//! php-src main/fopen_wrappers.c (BSD-3-Clause, The PHP Group and
//! Contributors).

use super::open::os_path;
use crate::control::Result;
use crate::interp::Interp;
use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

/// The path made absolute, with "." and ".." taken out.
pub fn expand(path: &[u8]) -> PathBuf {
    let mut full = std::env::current_dir().unwrap_or_default();
    for part in os_path(path).components() {
        match part {
            Component::RootDir => full = PathBuf::from("/"),
            Component::ParentDir => {
                full.pop();
            }
            Component::Normal(name) => full.push(name),
            Component::CurDir | Component::Prefix(_) => {}
        }
    }
    full
}

/// The most links one name may lead through (`LINK_MAX`).
const LINKS: usize = 32;

/// The full name of the file a name leads to (`expand_filepath`, and
/// `tsrm_realpath_r` of Zend/zend_virtual_cwd.c): every link is followed,
/// also one that leads to nothing, and ".." leaves the directory a link led
/// to. What does not exist keeps its written name, and a slash at the end
/// stays. `None` for a name PHP cannot expand: an empty or too long one, one
/// with too many links, and one with something after what is no directory,
/// be it only "/" or "/.". Also `None` for a name with a NUL: whoever takes
/// it as a C string would open another file than the one judged here.
pub fn resolve(path: &[u8]) -> Option<PathBuf> {
    if path.is_empty() || path.len() >= PATH_MAX - 1 || path.contains(&0) {
        return None;
    }
    let mut full = match path.starts_with(b"/") {
        true => PathBuf::from("/"),
        false => std::env::current_dir().unwrap_or_default(),
    };
    // The parts still to go, the next one last.
    let mut parts: Vec<Vec<u8>> = path.rsplit(|&b| b == b'/').map(<[u8]>::to_vec).collect();
    let mut links = 0;
    while let Some(part) = parts.pop() {
        match part.as_slice() {
            b"" | b"." => {}
            b".." => {
                full.pop();
            }
            name => {
                full.push(OsStr::from_bytes(name));
                let Ok(found) = std::fs::symlink_metadata(&full) else {
                    continue;
                };
                if found.is_symlink() {
                    links += 1;
                    if links > LINKS {
                        return None;
                    }
                    let target = std::fs::read_link(&full).ok()?.into_os_string().into_vec();
                    full.pop();
                    if target.starts_with(b"/") {
                        full = PathBuf::from("/");
                    }
                    parts.extend(target.rsplit(|&b| b == b'/').map(<[u8]>::to_vec));
                } else if !found.is_dir() && !parts.is_empty() {
                    return None;
                }
            }
        }
    }
    let mut full = full.into_os_string().into_vec();
    if path.ends_with(b"/") && !full.ends_with(b"/") {
        full.push(b'/');
    }
    (full.len() < PATH_MAX).then(|| PathBuf::from(OsString::from_vec(full)))
}

/// Whether a resolved name is inside one of the directories of `setting`
/// (`php_check_specific_open_basedir`). Of the name the longest part that
/// exists counts.
fn inside(setting: &[u8], resolved: &Path) -> bool {
    let mut longest = resolved.to_path_buf();
    let real = loop {
        if let Ok(real) = std::fs::canonicalize(&longest) {
            break real;
        }
        if !longest.pop() {
            return false;
        }
    };
    setting
        .split(|&b| b == b':')
        .filter(|base| !base.is_empty())
        .any(|base| resolve(base).is_some_and(|base| real.starts_with(base)))
}

/// The longest path `open_basedir` can judge (`MAXPATHLEN`).
const PATH_MAX: usize = 4096;

/// What a script has narrowed `open_basedir` to: the directories by their
/// full names, while `ini_get` still answers with what the script wrote.
#[derive(Default)]
struct Narrowed(RefCell<Option<Vec<u8>>>);

/// The directories in force; empty if there is no restriction.
pub fn setting(interp: &Interp) -> Vec<u8> {
    let narrowed = interp.state::<Narrowed>().0.borrow().clone();
    narrowed.unwrap_or_else(|| interp.ini.get("open_basedir").unwrap_or_default().to_vec())
}

pub fn restricted(interp: &Interp) -> bool {
    !setting(interp).is_empty()
}

/// `ini_set("open_basedir")`: a script may only narrow the restriction
/// (`OnUpdateBaseDir`). False if it may not take `value`.
pub fn narrow(interp: &Interp, value: &[u8]) -> bool {
    let old = setting(interp);
    let mut parts: Vec<&[u8]> = value.split(|&b| b == b':').collect();
    if parts.last().is_some_and(|part| part.is_empty()) {
        parts.pop();
    }
    let mut full = Vec::new();
    for part in &parts {
        if part.is_empty() || part.len() >= PATH_MAX {
            return false;
        }
        let Some(part) = resolve(part) else {
            return false;
        };
        if !old.is_empty() && !inside(&old, &part) {
            return false;
        }
        full.push(part.into_os_string().into_vec());
    }
    if full.is_empty() {
        return false;
    }
    *interp.state::<Narrowed>().0.borrow_mut() = Some(full.join(&b':'));
    true
}

/// Whether `path` leads into one of the directories of `setting`
/// (`php_check_open_basedir_ex` without the warning).
pub fn within(setting: &[u8], path: &[u8]) -> bool {
    resolve(path).is_some_and(|resolved| inside(setting, &resolved))
}

/// `within` the directories in force, with no warning, for what opens
/// nothing.
pub fn permits(interp: &Interp, path: &[u8]) -> bool {
    permitted(interp, path).is_some()
}

/// The name to open for `path`, with no warning; `None` if `open_basedir`
/// shuts it out. Under a restriction that is the resolved name, the one that
/// was judged; without one, `path` itself.
pub fn permitted(interp: &Interp, path: &[u8]) -> Option<Vec<u8>> {
    let setting = setting(interp);
    if setting.is_empty() {
        return Some(path.to_vec());
    }
    let resolved = resolve(path)?;
    inside(&setting, &resolved).then(|| resolved.into_os_string().into_vec())
}

/// `permitted`, after a warning if the path is shut out
/// (`php_check_open_basedir`). Whatever opens a file a script named opens
/// the name given here.
pub fn checked(interp: &Interp, function: &str, path: &[u8]) -> Result<Option<Vec<u8>>> {
    match judged(interp, function, path) {
        Ok(name) => Ok(Some(name)),
        Err(warning) => {
            interp.warning(warning)?;
            Ok(None)
        }
    }
}

/// `checked`, for a caller that reports the refusal itself: the name to open,
/// or the text of the warning.
pub fn judged(interp: &Interp, function: &str, path: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let setting = setting(interp);
    if setting.is_empty() {
        return Ok(path.to_vec());
    }
    if path.len() >= PATH_MAX {
        return Err(format!(
            "{function}(): File name is longer than the maximum allowed path length on this platform ({PATH_MAX}): {}",
            String::from_utf8_lossy(path)
        ));
    }
    permitted(interp, path).ok_or_else(|| {
        format!(
            "{function}(): open_basedir restriction in effect. File({}) is not within the allowed path(s): ({})",
            String::from_utf8_lossy(path),
            String::from_utf8_lossy(&setting)
        )
    })
}

/// `checked`, for what PHP opens by the expanded name even where nothing is
/// restricted.
pub fn expanded(interp: &Interp, function: &str, path: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(name) = checked(interp, function, path)? else {
        return Ok(None);
    };
    if restricted(interp) {
        return Ok(Some(name));
    }
    Ok(Some(resolve(&name).map_or(name, |full| full.into_os_string().into_vec())))
}

/// Whether `open_basedir` lets `path` be used, for what reads or changes a
/// name and opens nothing.
pub fn allowed(interp: &Interp, function: &str, path: &[u8]) -> Result<bool> {
    Ok(checked(interp, function, path)?.is_some())
}

/// The restriction as it is when a file is opened later, by what has no
/// interpreter at hand by then.
#[derive(Clone)]
pub struct Later {
    narrowed: Rc<Narrowed>,
    configured: Vec<u8>,
}

impl Later {
    pub fn new(interp: &Interp) -> Later {
        let configured = interp.ini.get("open_basedir").unwrap_or_default().to_vec();
        Later { narrowed: interp.state::<Narrowed>(), configured }
    }

    /// Opens a file for reading, if the restriction in force lets it.
    pub fn read(&self, path: &[u8]) -> io::Result<File> {
        let narrowed = self.narrowed.0.borrow().clone();
        let setting = narrowed.unwrap_or_else(|| self.configured.clone());
        let name = match setting.is_empty() {
            true => path.to_vec(),
            false => resolve(path)
                .filter(|resolved| inside(&setting, resolved))
                // EPERM
                .ok_or_else(|| io::Error::from_raw_os_error(1))?
                .into_os_string()
                .into_vec(),
        };
        open_under(&setting, &name, OpenOptions::new().read(true), false)
    }
}

/// Opens a name that `checked` gave; `truncate` empties the file. Under a
/// restriction what was opened is judged as well, since the name may have
/// come to lead elsewhere, and only then is it emptied.
pub fn open(interp: &Interp, name: &[u8], options: &mut OpenOptions, truncate: bool) -> io::Result<File> {
    open_under(&setting(interp), name, options, truncate)
}

fn open_under(setting: &[u8], name: &[u8], options: &mut OpenOptions, truncate: bool) -> io::Result<File> {
    if setting.is_empty() {
        return options.truncate(truncate).open(os_path(name));
    }
    let file = options.open(os_path(name))?;
    // A pipe or a socket has no path here.
    if let Ok(opened) = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
        && opened.is_absolute()
        && !inside(setting, &opened)
    {
        // EPERM
        return Err(io::Error::from_raw_os_error(1));
    }
    if truncate && file.metadata()?.is_file() {
        file.set_len(0)?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::{resolve, within};

    #[test]
    fn a_name_with_a_nul_is_inside_no_directory() {
        let name = b"/etc/passwd\0/../../tmp/x";
        assert!(resolve(name).is_none());
        assert!(!within(b"/tmp", name));
    }
}
