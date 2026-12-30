//! Opening a file name or URL as a stream. The data: URL rules follow php-src
//! main/streams/memory.c (BSD-3-Clause, The PHP Group and Contributors).
//!
//! Follows `ext/standard/php_fopen_wrapper.c` and `main/streams/memory.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::filter;
use super::basedir;
use super::context;
use super::errors;
use super::http;
use super::stream::{reason, Backend, Stream};
use super::userstream;
use super::wrappers::{self, Located};
use crate::control::Result;
use crate::ext::phar::{self, wrapper as phar_wrapper};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The options a wrapper class is told of.
const USE_PATH: i64 = 1;
const ASSUME_REALPATH: i64 = 0x4000;

pub fn os_path(path: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(path))
}

/// A path argument: NUL bytes are refused.
pub fn check_path(interp: &Interp, function: &str, position: u32, name: &str, path: &[u8]) -> Result<()> {
    if path.contains(&0) {
        return Err(interp.value_error(format!(
            "{function}(): Argument #{position} (${name}) must not contain any null bytes"
        )));
    }
    Ok(())
}

/// A local file name, without the `file://` some callers put before it.
pub fn local(path: &[u8]) -> &[u8] {
    match path.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case(b"file://") => &path[7..],
        _ => path,
    }
}

/// Where a relative name is looked for with `use_include_path`.
pub fn include_path_search(interp: &Interp, path: &[u8]) -> Vec<u8> {
    if !path.starts_with(b"/") && !path.starts_with(b"./") && !path.starts_with(b"../") {
        let include_path = interp.ini.get("include_path").unwrap_or_default();
        // After the include path comes the directory of the running script.
        // For a built-in written in PHP, that of its caller.
        let script = interp.location().0;
        let beside = crate::include::directory(&script);
        for directory in crate::include::split_include_path(&include_path).into_iter().chain([beside.as_slice()]) {
            let candidate = [directory, b"/", path].concat();
            let found = match super::has_wrapper(interp, &candidate) {
                true => super::is_wrapped_file(interp, &candidate),
                false if phar::names::is_phar(&candidate) => phar_wrapper::included_name(interp, &candidate).is_some(),
                false => os_path(&candidate).exists(),
            };
            if found {
                return candidate;
            }
        }
    }
    path.to_vec()
}

fn failed(interp: &Interp, function: &str, why: &str) -> Result<Option<Stream>> {
    failed_in(interp, function, why, "plainfile", &Value::Null)
}

/// An opening that `wrapper` could not do, reported as the context says.
fn failed_in(interp: &Interp, function: &str, why: &str, wrapper: &str, context: &Value) -> Result<Option<Stream>> {
    let message = format!("Failed to open stream: {why}");
    errors::report(interp, context, "OpenFailed", wrapper, function, message, true)?;
    Ok(None)
}

/// Opens `path` as `fopen` does; `None` after a warning.
pub fn open_with_context(
    interp: &Interp,
    function: &str,
    path: &[u8],
    mode: &[u8],
    use_include_path: bool,
    context: &Value,
) -> Result<Option<Stream>> {
    open_for(interp, function, path, mode, use_include_path, context, false)
}

/// The same, `for_include` when what is read is to be run as code
/// (`STREAM_OPEN_FOR_INCLUDE`), which holds for every URL under this one too.
pub(super) fn open_for(
    interp: &Interp,
    function: &str,
    path: &[u8],
    mode: &[u8],
    use_include_path: bool,
    context: &Value,
    for_include: bool,
) -> Result<Option<Stream>> {
    if path.is_empty() {
        return Err(interp.value_error("Path must not be empty"));
    }
    super::context::check(interp, function, context)?;
    let mode_text = String::from_utf8_lossy(mode).into_owned();
    let intercepted = phar::intercepting(interp, path);
    let path = intercepted.as_deref().unwrap_or(path);
    // The include path may name wrapper classes.
    let found = match use_include_path && wrappers::protocol(path).is_none() {
        true => include_path_search(interp, path),
        false => path.to_vec(),
    };
    // What a wrapper class is told: the path has been searched, or may be.
    let options = match use_include_path {
        true if found != path => ASSUME_REALPATH,
        true => USE_PATH,
        false => 0,
    };
    let path = found.as_slice();
    let name = match wrappers::locate(interp, function, path, for_include)? {
        Located::Plain(name) => name,
        Located::BuiltIn("phar") => return open_phar(interp, function, path, &mode_text, context),
        Located::BuiltIn("php") => return open_php(interp, function, path, &mode_text, context, for_include),
        Located::BuiltIn("data") => return open_data(interp, function, path, &mode_text),
        #[cfg(feature = "bz2")]
        Located::BuiltIn("compress.bzip2") => return crate::ext::bz2::open(interp, function, path, mode, context),
        #[cfg(feature = "zlib")]
        Located::BuiltIn("compress.zlib") => return crate::ext::zlib::open(interp, function, path, mode, context),
        #[cfg(feature = "zip")]
        Located::BuiltIn("zip") => return crate::ext::zip::open_url(interp, function, path, mode, context),
        Located::BuiltIn("ftp" | "ftps") => {
            let context = context::or_default(interp, context);
            return match super::ftp::open(interp, function, path, &mode_text, &context)? {
                Ok(stream) => Ok(Some(stream)),
                Err(why) if why.is_empty() => failed_in(interp, function, "operation failed", "ftp", &context),
                Err(why) => failed_in(interp, function, &why, "ftp", &context),
            };
        }
        Located::BuiltIn("glob") => {
            interp.warning(format!("{function}(): Failed to open stream: wrapper does not support stream open"))?;
            return Ok(None);
        }
        Located::BuiltIn(_) => return open_http(interp, function, path, mode, context),
        Located::User(wrapper, name) => {
            let context = context::or_default(interp, context);
            return match userstream::open(interp, &wrapper, &name, &mode_text, options, &context)? {
                Ok((stream, _)) => Ok(Some(stream)),
                Err(why) => failed_in(interp, function, &why, "user-space", &context),
            };
        }
        Located::Refused => return failed(interp, function, "no suitable wrapper could be found"),
    };
    let Some(mut name) = basedir::checked(interp, function, &name)? else {
        return failed_in(interp, function, "Operation not permitted", "plainfile", context);
    };

    let update = mode.contains(&b'+');
    let mut options = OpenOptions::new();
    match mode.first() {
        Some(b'r') => options.read(true).write(update),
        // `basedir::open` empties the file.
        Some(b'w') => options.write(true).create(true).read(update),
        Some(b'a') => options.append(true).create(true).read(update),
        Some(b'x') => options.write(true).create_new(true).read(update),
        Some(b'c') => options.write(true).create(true).truncate(false).read(update),
        _ => {
            let why = format!("`{mode_text}' is not a valid mode for fopen");
            return failed_in(interp, function, &why, "plainfile", context);
        }
    };
    // 'n' is O_NONBLOCK on Linux.
    if mode.contains(&b'n') {
        options.custom_flags(0o4000);
    }
    if name.split(|&b| b == b'/').any(|part| part == b"..") {
        name = expand(&name);
    }
    match basedir::open(interp, &name, &mut options, mode.starts_with(b"w")) {
        Ok(file) => Ok(Some(Stream::new(Backend::File(file), &mode_text, path))),
        Err(e) => failed_in(interp, function, &reason(&e), "plainfile", context),
    }
}

/// Takes ".." out of a name before it is opened, as PHP does: after a
/// directory that does not exist it still leads back.
fn expand(path: &[u8]) -> Vec<u8> {
    let mut full = if path.starts_with(b"/") {
        std::path::PathBuf::from("/")
    } else {
        std::env::current_dir().unwrap_or_default()
    };
    for part in path.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                // Links before the ".." are followed first.
                full = std::fs::canonicalize(&full).unwrap_or(full);
                full.pop();
            }
            name => full.push(OsStr::from_bytes(name)),
        }
    }
    let mut full = full.into_os_string().into_vec();
    // A trailing slash asks for a directory.
    if path.ends_with(b"/") {
        full.push(b'/');
    }
    full
}

fn open_http(interp: &Interp, function: &str, path: &[u8], mode: &[u8], context: &Value) -> Result<Option<Stream>> {
    if mode.contains(&b'+') || !mode.starts_with(b"r") {
        return failed(interp, function, "HTTP wrapper does not support writeable connections");
    }
    match http::open(interp, function, path, context, false)? {
        Ok(mut stream) => {
            stream.mode = String::from_utf8_lossy(mode).into_owned();
            Ok(Some(stream))
        }
        Err(why) => failed_in(interp, function, &why, "http", context),
    }
}

/// A file inside a phar archive.
fn open_phar(interp: &Interp, function: &str, path: &[u8], mode: &str, context: &Value) -> Result<Option<Stream>> {
    match phar_wrapper::open(interp, path, mode, context, false, function)? {
        Ok((stream, _)) => Ok(Some(stream)),
        Err(why) => failed(interp, function, &why),
    }
}

/// php://stdin, stdout, stderr, output, input, memory and temp.
fn open_php(
    interp: &Interp,
    function: &str,
    path: &[u8],
    mode: &str,
    context: &Value,
    for_include: bool,
) -> Result<Option<Stream>> {
    let name = path[6..].to_ascii_lowercase();
    if name.starts_with(b"filter/") {
        return open_filtered(interp, function, path, mode, context, for_include);
    }
    // What a request or another process sends is not run as code
    // (`php_stream_url_wrap_php`).
    let sent = matches!(name.as_slice(), b"input" | b"stdin") || name.starts_with(b"fd/");
    if for_include && sent && !interp.ini.get_bool("allow_url_include") {
        return failed_in(interp, function, "operation failed", "PHP", context);
    }
    let update = mode.contains('+');
    let writes = update || mode.contains(['w', 'a', 'x', 'c']);
    let (backend, mode) = match name.as_slice() {
        b"stdin" | b"fd/0" => (Backend::Stdin, "rb"),
        b"stdout" | b"fd/1" => (Backend::Stdout, "wb"),
        b"stderr" | b"fd/2" => (Backend::Stderr, "wb"),
        b"output" => (Backend::Output, "wb"),
        // Empty on the command line, which has no request.
        b"input" => (Backend::Memory(interp.request_body()), "rb"),
        // `php://temp` with anything after it, `/maxmemory:N` among it.
        _ if name == b"memory" || name.starts_with(b"temp") => {
            let mode = if mode.contains('a') { "a+b" } else if writes { "w+b" } else { "rb" };
            (Backend::Memory(Vec::new()), mode)
        }
        _ if name.starts_with(b"fd/") => return open_descriptor(interp, function, path, mode, context),
        _ => {
            return failed_in(interp, function, "operation failed", "PHP", context);
        }
    };
    Ok(Some(Stream::new(backend, mode, path)))
}

/// `php://fd/N`: a copy of an open descriptor, as `php_stream_url_wrap_php`
/// makes it.
fn open_descriptor(
    interp: &Interp,
    function: &str,
    path: &[u8],
    mode: &str,
    context: &Value,
) -> Result<Option<Stream>> {
    let fail = |why: &str| failed_in(interp, function, why, "PHP", context);
    let number = std::str::from_utf8(&path[b"php://fd/".len()..]).ok().and_then(|n| n.trim_start().parse::<i64>().ok());
    let Some(number) = number else {
        return fail("php://fd/ stream must be specified in the form php://fd/<orig fd>");
    };
    let limit = blitz_posix::descriptor_limit();
    let Some(descriptor) = i32::try_from(number).ok().filter(|_| (0..limit).contains(&number)) else {
        return fail(&format!("The file descriptors must be non-negative numbers smaller than {limit}"));
    };
    match blitz_posix::duplicate(descriptor) {
        Ok(copy) => Ok(Some(Stream::new(Backend::File(std::fs::File::from(copy)), mode, path))),
        Err(errno) => {
            let text = super::stream::reason(&std::io::Error::from_raw_os_error(errno));
            fail(&format!("Error duping file descriptor {number}; possibly it doesn't exist: [{errno}]: {text}"))
        }
    }
}

/// `php://filter/read=a|b/write=c/resource=url`: the URL with filters on.
fn open_filtered(
    interp: &Interp,
    function: &str,
    path: &[u8],
    mode: &str,
    context: &Value,
    for_include: bool,
) -> Result<Option<Stream>> {
    const RESOURCE: &[u8] = b"/resource=";
    let spec = &path[b"php://filter".len()..];
    let Some(at) = spec.windows(RESOURCE.len()).position(|w| w == RESOURCE) else {
        return failed(interp, function, "No URL resource specified");
    };
    let url = &spec[at + RESOURCE.len()..];
    let Some(mut stream) = open_for(interp, function, url, mode.as_bytes(), false, context, for_include)? else {
        return Ok(None);
    };
    let reads = mode.contains('r') || mode.contains('+');
    let writes = mode.contains(['w', '+', 'a']);
    /// The most filters a URL puts on a stream before it is deprecated.
    const MOST: i64 = 16;
    let configured = super::context::option(context, "filter", "max_filter_count").map(|v| blitz_runtime::convert::to_int(&v));
    let most = configured.unwrap_or(MOST);
    // With "/resource=" first the NUL PHP writes over it ends up before what
    // it reads, so the URL itself is taken apart for filter names.
    let named = if at == 0 { &spec[1..] } else { &spec[..at] };
    for part in named.split(|&b| b == b'/').filter(|part| !part.is_empty()) {
        let after = |prefix: &str| {
            let (start, rest) = part.split_at_checked(prefix.len())?;
            start.eq_ignore_ascii_case(prefix.as_bytes()).then_some(rest)
        };
        let (names, read, write) = match (after("read="), after("write=")) {
            (Some(names), _) => (names, true, false),
            (None, Some(names)) => (names, false, true),
            (None, None) => (part, reads, writes),
        };
        for name in names.split(|&b| b == b'|').filter(|name| !name.is_empty()) {
            let full = |wanted: bool, chain: usize| wanted && i64::try_from(chain) == Ok(most);
            if full(read, stream.filters.read.len()) || full(write, stream.filters.write.len()) {
                if configured.is_some() {
                    return failed_in(interp, function, "too many filters", "PHP", context);
                }
                interp.deprecated(format!(
                    "Using more than {MOST} filters in a php://filter URL is deprecated, set this limit using the \
                     stream context option max_filter_count, or use stream_filter_append"
                ))?;
            }
            let name = percent_decode(name);
            for (wanted, chain) in [(read, &mut stream.filters.read), (write, &mut stream.filters.write)] {
                if !wanted {
                    continue;
                }
                match filter::create(interp, function, &name, &Value::Null)? {
                    Some(made) => chain.push(made),
                    None => {
                        let name = String::from_utf8_lossy(&name);
                        let function = filter::warner(interp, function);
                        interp.warning(format!("{function}(): Unable to create filter ({name})"))?;
                    }
                }
            }
        }
    }
    Ok(Some(stream))
}

/// `data:[type][;base64],content` (RFC 2397).
fn open_data(interp: &Interp, function: &str, path: &[u8], mode: &str) -> Result<Option<Stream>> {
    let rest = &path[5..];
    let rest = rest.strip_prefix(b"//").unwrap_or(rest);
    let Some(comma) = rest.iter().position(|&b| b == b',') else {
        return failed(interp, function, "rfc2397: no comma in URL");
    };
    let (kind, content) = (&rest[..comma], &rest[comma + 1..]);
    let (meta, base64) = match media_type(kind) {
        Ok(found) => found,
        Err(why) => return failed(interp, function, why),
    };
    let content = if base64 {
        match decode_base64(content) {
            Some(decoded) => decoded,
            None => return failed(interp, function, "rfc2397: unable to decode"),
        }
    } else {
        percent_decode(content)
    };
    let mut stream = Stream::new(Backend::Memory(content), mode, path);
    stream.writable = mode.contains('+') || !mode.starts_with('r');
    stream.data_url = Some(meta);
    Ok(Some(stream))
}

/// `[type/subtype](;name=value)*[;base64]`: what it says, and whether the
/// content is base64.
fn media_type(mut text: &[u8]) -> std::result::Result<(Array, bool), &'static str> {
    const ILLEGAL: &str = "rfc2397: illegal media type";
    let mut meta = Array::new();
    let mut base64 = false;
    let semicolon = text.iter().position(|&b| b == b';');
    let slash = text.iter().position(|&b| b == b'/');
    if !text.is_empty() {
        match (semicolon, slash) {
            (None, None) => return Err(ILLEGAL),
            (None, Some(_)) => {
                meta.set_str("mediatype", Value::str(text));
                text = b"";
            }
            (Some(end), Some(slash)) if slash < end => {
                meta.set_str("mediatype", Value::str(&text[..end]));
                text = &text[end..];
            }
            _ if text == b";base64" => {}
            _ => return Err(ILLEGAL),
        }
    }
    while let Some(rest) = text.strip_prefix(b";") {
        let end = rest.iter().position(|&b| b == b';').unwrap_or(rest.len());
        match rest[..end].iter().position(|&b| b == b'=') {
            Some(equals) => {
                let name = &rest[..equals];
                if name != b"mediatype" {
                    meta.set(Key::from_bytes(name), Value::str(&rest[equals + 1..end]));
                }
                text = &rest[end..];
            }
            None if rest == b"base64" => {
                base64 = true;
                text = b"";
            }
            None => return Err("rfc2397: illegal parameter"),
        }
    }
    if !text.is_empty() {
        return Err("rfc2397: illegal URL");
    }
    meta.set_str("base64", base64);
    Ok((meta, base64))
}

fn decode_base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for &b in text.iter().filter(|b| !b.is_ascii_whitespace() && **b != b'=') {
        let digit = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(digit);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

fn percent_decode(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let hex = |at: usize| text.get(at).and_then(|&b| char::from(b).to_digit(16));
        match (text[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}
