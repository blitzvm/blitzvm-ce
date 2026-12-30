//! Which wrapper a path belongs to, and the registry of wrappers that
//! `stream_wrapper_register` adds to. Follows
//! `php_stream_locate_url_wrapper` in php-src `main/streams/streams.c`
//! (BSD-3-Clause, The PHP Group and Contributors).

use super::userstream;
use std::os::unix::ffi::OsStringExt;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use blitz_syntax::ast::ClassKind;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;

/// A class registered for a protocol.
pub struct UserWrapper {
    pub class: Rc<crate::class::Class>,
    /// `STREAM_IS_URL`: subject to `allow_url_fopen` and `allow_url_include`.
    pub is_url: bool,
}

#[derive(Clone)]
enum Wrapper {
    BuiltIn,
    User(Rc<UserWrapper>),
}

const BUILT_IN: &[&str] = &[
    "https",
    "ftps",
    #[cfg(feature = "zlib")]
    "compress.zlib",
    #[cfg(feature = "bz2")]
    "compress.bzip2",
    #[cfg(feature = "zip")]
    "zip",
    "php",
    "file",
    "glob",
    "data",
    "http",
    "ftp",
    "phar",
];

struct Registry(RefCell<IndexMap<Vec<u8>, Wrapper>>);

impl Default for Registry {
    fn default() -> Registry {
        Registry(RefCell::new(BUILT_IN.iter().map(|name| (name.as_bytes().to_vec(), Wrapper::BuiltIn)).collect()))
    }
}

/// Where a path leads.
pub enum Located {
    /// An ordinary file, by this name.
    Plain(Vec<u8>),
    /// `php`, `data`, `phar`, `http` or `https`.
    BuiltIn(&'static str),
    /// A registered class, and the name it is given.
    User(Rc<UserWrapper>, Vec<u8>),
    /// Nothing may be opened; what was wrong has been said.
    Refused,
}

/// Whether this build reads the path as a gzip file.
pub fn is_compressed(path: &[u8]) -> bool {
    cfg!(feature = "zlib") && protocol(path).is_some_and(|name| name.eq_ignore_ascii_case(b"compress.zlib"))
}

/// Whether the path is a `glob://` pattern.
pub fn is_glob(path: &[u8]) -> bool {
    protocol(path).is_some_and(|name| name.eq_ignore_ascii_case(b"glob"))
}

/// The protocol a path names: `name://`, or `data:`.
pub fn protocol(path: &[u8]) -> Option<&[u8]> {
    let n = path.iter().take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')).count();
    let rest = &path[n..];
    let named = n > 1 && (rest.starts_with(b"://") || (&path[..n] == b"data" && rest.starts_with(b":")));
    named.then(|| &path[..n])
}

/// `function` names who asks, for warnings.
pub fn locate(interp: &Interp, function: &str, path: &[u8], for_include: bool) -> Result<Located> {
    let registry = interp.state::<Registry>();
    let find = |name: &[u8]| registry.0.borrow().get(name).cloned();
    let mut named = protocol(path);
    let mut found = None;
    let mut unknown = false;
    if let Some(name) = named {
        found = find(name).or_else(|| find(&name.to_ascii_lowercase()));
        if found.is_none() {
            let shown = &name[..name.len().min(31)];
            interp.warning(format!(
                "{function}(): Unable to find the wrapper \"{}\" - did you forget to enable it when you configured PHP?",
                String::from_utf8_lossy(shown)
            ))?;
            named = None;
            unknown = true;
        }
    }
    let Some(name) = named.filter(|name| !name.eq_ignore_ascii_case(b"file")) else {
        let mut local = path;
        if named.is_some() {
            let mut rest = &path[b"file://".len()..];
            let localhost = rest.len() >= 10 && rest[..10].eq_ignore_ascii_case(b"localhost/");
            if localhost {
                rest = &rest[9..];
            }
            if !rest.is_empty() && !rest.starts_with(b"/") {
                interp.warning(format!(
                    "{function}(): Remote host file access not supported, {}",
                    String::from_utf8_lossy(path)
                ))?;
                return Ok(Located::Refused);
            }
            let slashes = rest.iter().take_while(|&&b| b == b'/').count();
            local = &rest[slashes.saturating_sub(1)..];
        }
        return Ok(match found.or_else(|| find(b"file")) {
            // The plain files wrapper takes "." and ".." out by their text
            // (`expand_filepath`), so the URL need not name directories.
            Some(Wrapper::BuiltIn) if unknown => Located::Plain(super::basedir::expand(local).into_os_string().into_vec()),
            Some(Wrapper::BuiltIn) => Located::Plain(local.to_vec()),
            Some(Wrapper::User(wrapper)) => Located::User(wrapper, local.to_vec()),
            None => {
                interp.warning(format!("{function}(): file:// wrapper is disabled in the server configuration"))?;
                Located::Refused
            }
        });
    };
    match found {
        Some(Wrapper::User(wrapper)) => {
            if wrapper.is_url {
                let forbidding = if !interp.ini.get_bool("allow_url_fopen") {
                    Some("allow_url_fopen")
                } else {
                    let including = for_include || userstream::in_include(interp);
                    (including && !interp.ini.get_bool("allow_url_include")).then_some("allow_url_include")
                };
                if let Some(setting) = forbidding {
                    interp.warning(format!(
                        "{function}(): {}:// wrapper is disabled in the server configuration by {setting}=0",
                        String::from_utf8_lossy(name)
                    ))?;
                    return Ok(Located::Refused);
                }
            }
            Ok(Located::User(wrapper, path.to_vec()))
        }
        _ => {
            let name = BUILT_IN.iter().find(|b| b.as_bytes().eq_ignore_ascii_case(name));
            Ok(name.map_or_else(|| Located::Plain(path.to_vec()), |name| Located::BuiltIn(name)))
        }
    }
}

/// The user wrapper of a path, and the name it is given; nothing is said when
/// there is none.
pub fn user_wrapper(interp: &Interp, path: &[u8]) -> Option<(Rc<UserWrapper>, Vec<u8>)> {
    let registry = interp.state::<Registry>();
    let registry = registry.0.borrow();
    let find = |name: &[u8]| registry.get(name).cloned();
    let (wrapper, name) = match protocol(path) {
        Some(name) if !name.eq_ignore_ascii_case(b"file") => {
            (find(name).or_else(|| find(&name.to_ascii_lowercase())), path)
        }
        Some(_) => (find(b"file"), path.strip_prefix(b"file://").unwrap_or(path)),
        None => (find(b"file"), path),
    };
    match wrapper? {
        Wrapper::User(wrapper) => Some((wrapper, name.to_vec())),
        Wrapper::BuiltIn => None,
    }
}

/// Whether `path` is a plain file name while the `file` wrapper is gone.
pub fn plain_files_disabled(interp: &Interp, path: &[u8]) -> bool {
    let plain = protocol(path).is_none_or(|name| name.eq_ignore_ascii_case(b"file"));
    plain && !interp.state::<Registry>().0.borrow().contains_key(b"file".as_slice())
}

pub fn register(table: &mut Table) {
    table.add("stream_wrapper_register", stream_wrapper_register);
    table.alias("stream_register_wrapper", "stream_wrapper_register");
    table.add("stream_wrapper_unregister", stream_wrapper_unregister);
    table.add("stream_wrapper_restore", stream_wrapper_restore);
    table.add("stream_get_wrappers", stream_get_wrappers);
}

fn stream_get_wrappers(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let registry = interp.state::<Registry>();
    let names: Vec<Value> = registry.0.borrow().keys().map(|name| Value::str(name.clone())).collect();
    Ok(Value::array(Array::from_values(names)))
}

fn stream_wrapper_register(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = args.function.name.clone();
    let protocol = args.str(0);
    let named = args.str(1);
    let class_name = named.strip_prefix(b"\\").unwrap_or(&named);
    let Some(class) = interp.autoload_class(class_name)? else {
        return Err(interp.type_error(format!(
            "{function}(): Argument #2 ($class) must be a valid class name, \"{}\" given",
            String::from_utf8_lossy(&named)
        )));
    };
    if class.kind != ClassKind::Class || class.is_abstract {
        return Err(interp.value_error(format!("{function}(): Argument #2 ($class) must be a concrete class")));
    }
    let registry = interp.state::<Registry>();
    let shown = String::from_utf8_lossy(&protocol).into_owned();
    if registry.0.borrow().contains_key(protocol.as_slice()) {
        interp.warning(format!("{function}(): Protocol {shown}:// is already defined."))?;
        return Ok(Value::Bool(false));
    }
    if protocol.iter().any(|&b| !b.is_ascii_alphanumeric() && !matches!(b, b'+' | b'-' | b'.')) {
        interp.warning(format!(
            "{function}(): Invalid protocol scheme specified. Unable to register wrapper class {} to {shown}://",
            String::from_utf8_lossy(&class.name)
        ))?;
        return Ok(Value::Bool(false));
    }
    let wrapper = UserWrapper { class, is_url: args.int(2) & 1 != 0 };
    registry.0.borrow_mut().insert(protocol.to_vec(), Wrapper::User(Rc::new(wrapper)));
    Ok(Value::Bool(true))
}

fn stream_wrapper_unregister(interp: &Interp, args: &mut Args) -> Result<Value> {
    let protocol = args.str(0);
    let removed = interp.state::<Registry>().0.borrow_mut().shift_remove(protocol.as_slice());
    if removed.is_none() {
        interp.warning(format!(
            "stream_wrapper_unregister(): Unable to unregister protocol {}://",
            String::from_utf8_lossy(&protocol)
        ))?;
    }
    Ok(Value::Bool(removed.is_some()))
}

fn stream_wrapper_restore(interp: &Interp, args: &mut Args) -> Result<Value> {
    let protocol = args.str(0);
    let shown = String::from_utf8_lossy(&protocol).into_owned();
    if !BUILT_IN.iter().any(|name| name.as_bytes() == protocol.as_slice()) {
        interp.warning(format!("stream_wrapper_restore(): {shown}:// never existed, nothing to restore"))?;
        return Ok(Value::Bool(false));
    }
    let registry = interp.state::<Registry>();
    let unchanged = matches!(registry.0.borrow().get(protocol.as_slice()), Some(Wrapper::BuiltIn));
    if unchanged {
        interp.notice(format!("stream_wrapper_restore(): {shown}:// was never changed, nothing to restore"))?;
    } else {
        let mut registry = registry.0.borrow_mut();
        registry.shift_remove(protocol.as_slice());
        registry.insert(protocol.to_vec(), Wrapper::BuiltIn);
    }
    Ok(Value::Bool(true))
}
