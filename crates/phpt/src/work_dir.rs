//! Finding tests, and copying them out of their source tree: the sources are
//! never written to, and tests still find their neighbouring files.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::redirect::Redirect;

/// One test given to the runner.
pub struct FoundTest {
    /// Path from the source root, such as "Zend/tests/add_001.phpt".
    pub name: String,
    /// The copy that is run.
    pub copy: PathBuf,
    /// The copy of the source root it lives in.
    pub copied_root: PathBuf,
    /// The source root itself.
    pub root: PathBuf,
    /// Set for a test that another one redirected here.
    pub redirect: Option<Arc<Redirect>>,
}

/// Copies what each argument (a .phpt file or a folder) needs into `work_dir`
/// and lists the tests.
pub fn prepare(arguments: &[PathBuf], work_dir: &Path) -> Result<Vec<FoundTest>, String> {
    // Arguments from the same source tree share one copy of it.
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut tests = Vec::new();
    for argument in arguments {
        let source = argument
            .canonicalize()
            .map_err(|e| format!("cannot find {}: {e}", argument.display()))?;
        let root = source_root(&source);
        let index = roots.iter().position(|r| *r == root).unwrap_or_else(|| {
            roots.push(root.clone());
            roots.len() - 1
        });
        let copied_root = work_dir.join(format!("tree{index}"));
        tests.extend(prepare_tree(&source, &root, &copied_root)?);
    }
    // In name order, each test once.
    tests.sort_by(|a, b| (&a.name, &a.copy).cmp(&(&b.name, &b.copy)));
    tests.dedup_by(|a, b| a.copy == b.copy);
    Ok(tests)
}

/// Copies what `source`, a test or a folder below `root`, needs into
/// `copied_root` and lists its tests.
pub fn prepare_tree(source: &Path, root: &Path, copied_root: &Path) -> Result<Vec<FoundTest>, String> {
    let failed = |e: io::Error| format!("cannot copy {}: {e}", source.display());
    // Tests of php-src include .inc files from all over the tree, and name the
    // certificates of other extensions.
    if root.join("run-tests.php").is_file() && !copied_root.exists() {
        copy_includes(root, copied_root).map_err(failed)?;
    }
    copy_needed(source, root, copied_root).map_err(failed)?;

    let mut files = Vec::new();
    find_tests(source, &mut files).map_err(|e| e.to_string())?;
    Ok(files
        .iter()
        .filter_map(|file| file.strip_prefix(root).ok())
        .map(|relative| FoundTest {
            name: relative.to_string_lossy().into_owned(),
            copy: copied_root.join(relative),
            copied_root: copied_root.to_path_buf(),
            root: root.to_path_buf(),
            redirect: None,
        })
        .collect())
}

/// `REDIR_TEST_DIR` names the folder whose tests and includes a redirected run
/// uses. run-tests.php runs them where they are, so for a folder of a tree
/// that was copied it is the copy that is named, or a file would be included
/// from both.
pub fn redirect_copy(directory: &Path, tests: &[FoundTest]) -> Option<PathBuf> {
    let directory = directory.canonicalize().ok()?;
    tests.iter().find_map(|test| {
        let copy = test.copied_root.join(directory.strip_prefix(&test.root).ok()?);
        copy.is_dir().then_some(copy)
    })
}

/// The argument itself if it is a php-src tree; else the nearest folder above
/// that is one, or a cargo workspace; failing that, the folder holding the
/// argument. Tests name files from the root of their tree, as they run there.
fn source_root(source: &Path) -> PathBuf {
    if source.join("run-tests.php").is_file() {
        return source.to_path_buf();
    }
    let parent = source.parent().unwrap_or(source);
    let marked = |dir: &&Path| dir.join("run-tests.php").is_file() || dir.join("Cargo.lock").is_file();
    parent.ancestors().find(marked).unwrap_or(parent).to_path_buf()
}

/// Copies the argument's folder with everything below it, and the loose files
/// of the folders between it and the root (tests include "../x.inc").
fn copy_needed(source: &Path, root: &Path, copied_root: &Path) -> io::Result<()> {
    let folder = if source.is_dir() { source } else { source.parent().unwrap_or(root) };
    copy_tree(folder, &copied_root.join(folder.strip_prefix(root).unwrap_or(folder)))?;

    for above in folder.ancestors().skip(1).take_while(|dir| dir.starts_with(root)) {
        let target = copied_root.join(above.strip_prefix(root).unwrap_or(above));
        for entry in fs::read_dir(above)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                fs::copy(entry.path(), target.join(entry.file_name()))?;
            }
        }
    }
    Ok(())
}

/// Copies every .inc and .pem file below `from`, in its place.
fn copy_includes(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_includes(&entry.path(), &target)?;
        } else if entry.path().extension().is_some_and(|e| e == "inc" || e == "pem") {
            fs::create_dir_all(to)?;
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if target.symlink_metadata().is_ok() {
            // Already copied for an earlier argument.
        } else if kind.is_symlink() {
            symlink(fs::read_link(entry.path())?, target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn find_tests(path: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let is_link = entry.file_type()?.is_symlink();
            // Hidden files are not tests.
            let is_phpt = entry.path().extension().is_some_and(|e| e == "phpt")
                && !entry.file_name().as_encoded_bytes().starts_with(b".");
            if (entry.path().is_dir() && !is_link) || is_phpt {
                find_tests(&entry.path(), found)?;
            }
        }
    } else {
        found.push(path.to_path_buf());
    }
    Ok(())
}
