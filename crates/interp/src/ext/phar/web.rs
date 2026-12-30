//! `Phar::webPhar`: serving the files of the running phar.
//! Follows php-src 8.6 ext/phar/phar_object.c and phar.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::classes::{open_executed, throw};
use super::registry::{self, phars, Handle};
use crate::builtin::Args;
use crate::control::{Result, Unwind};
use crate::ext::session::global_entry;
use crate::interp::Interp;
use crate::web::{response, Sapi};
use blitz_runtime::{Array, Key, Value};
use std::rc::Rc;

/// Stands for the value of `Phar::PHP` and `Phar::PHPS`, or a mime type.
enum Kind {
    Php,
    Phps,
    Other(Vec<u8>),
}

fn kind_of(name: &[u8]) -> Kind {
    let Some(at) = name.iter().rposition(|&b| b == b'.') else { return Kind::Other(b"text/plain".to_vec()) };
    let mime: &[u8] = match &name[at + 1..] {
        b"phps" => return Kind::Phps,
        b"php" | b"inc" => return Kind::Php,
        b"c" | b"cc" | b"cpp" | b"c++" | b"dtd" | b"h" | b"log" | b"rng" | b"txt" | b"xsd" => b"text/plain",
        b"avi" => b"video/avi",
        b"bmp" => b"image/bmp",
        b"css" => b"text/css",
        b"gif" => b"image/gif",
        b"htm" | b"html" | b"htmls" => b"text/html",
        b"ico" => b"image/x-ico",
        b"jpe" | b"jpg" | b"jpeg" => b"image/jpeg",
        b"js" => b"application/x-javascript",
        b"midi" | b"mid" => b"audio/midi",
        b"mod" => b"audio/mod",
        b"mov" => b"movie/quicktime",
        b"mp3" => b"audio/mp3",
        b"mpg" | b"mpeg" => b"video/mpeg",
        b"pdf" => b"application/pdf",
        b"png" => b"image/png",
        b"swf" => b"application/shockwave-flash",
        b"tif" | b"tiff" => b"image/tiff",
        b"wav" => b"audio/wav",
        b"xbm" => b"image/xbm",
        b"xml" => b"text/xml",
        _ => b"application/octet-stream",
    };
    Kind::Other(mime.to_vec())
}

/// What the request asks for.
struct Request {
    /// The name asked for inside the archive, starting with a slash or empty.
    entry: Vec<u8>,
    /// The path of the request, for redirects.
    path_info: Vec<u8>,
    /// The part of it that leads to the archive.
    archive_path: Vec<u8>,
    cgi: bool,
}

fn server(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    match global_entry(interp, b"_SERVER", name)? {
        Value::String(value) => Some(value.to_vec()),
        _ => None,
    }
}

/// A variable of the server's: of `$_SERVER`, or where `variables_order`
/// leaves that empty, of what the server gave, as `sapi_getenv` reads it.
fn given(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    let order = interp.ini.get("variables_order").unwrap_or_default();
    if order.to_ascii_uppercase().contains(&b'S') {
        return server(interp, name);
    }
    let request = interp.web.request.borrow().clone();
    request.server.iter().find(|(known, _)| AsRef::<[u8]>::as_ref(known) == name).map(|(_, value)| value.clone())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len().max(1)).position(|w| w == needle)
}

fn request(interp: &Interp, basename: &[u8]) -> Option<Request> {
    if interp.sapi == Sapi::CliServer {
        let uri = server(interp, b"REQUEST_URI")?;
        let at = find(&uri, basename)?;
        let end = at + basename.len();
        let entry = uri[end..].to_vec();
        return Some(Request { entry, archive_path: uri[..end].to_vec(), path_info: uri, cgi: false });
    }
    let script = given(interp, b"SCRIPT_NAME")?;
    let at = find(&script, basename)?;
    let entry = given(interp, b"PATH_INFO").unwrap_or_default();
    let path_info = [&script[..], &entry].concat();
    Some(Request { entry, path_info, archive_path: script[..at + basename.len()].to_vec(), cgi: true })
}

/// Splits off what follows the name of a file of the archive: the rest of
/// `/index.php/more` is the script's `PATH_INFO`.
fn known_entry(archive: &Archive, entry: &[u8]) -> Vec<u8> {
    let mut end = entry.len();
    while end > 1 {
        if archive.manifest.contains_key(&entry[1..end]) {
            return entry[..end].to_vec();
        }
        match entry[1..end].iter().rposition(|&b| b == b'/') {
            Some(at) => end = at + 1,
            None => break,
        }
    }
    entry.to_vec()
}

fn set_server(interp: &Interp, changes: Vec<(&str, Vec<u8>)>) {
    let Some(cell) = interp.globals.borrow().get(b"_SERVER".as_slice()).cloned() else { return };
    let mut value = cell.borrow_mut();
    let Value::Array(array) = &mut *value else { return };
    let array = Rc::make_mut(array);
    for (name, new) in changes {
        array.set(Key::from_bytes(name.as_bytes()), Value::str(new));
    }
}

/// Makes the variables a script expects to be those of a file of the archive,
/// keeping the real ones under `PHAR_` names.
fn mung_server(interp: &Interp, fname: &[u8], entry: &[u8], basename: &[u8], rest: usize) {
    let mut changes = Vec::new();
    let url = [b"phar://".as_slice(), fname, entry].concat();
    let mut change = |name: &'static str, saved: &'static str, new: Vec<u8>| {
        if let Some(old) = server(interp, name.as_bytes()) {
            changes.push((saved, old));
            changes.push((name, new));
        }
    };
    if let Some(info) = server(interp, b"PATH_INFO")
        && info.len() > entry.len()
        && info.starts_with(entry)
    {
        let end = (entry.len() + rest).min(info.len());
        change("PATH_INFO", "PHAR_PATH_INFO", info[entry.len()..end].to_vec());
    }
    change("PATH_TRANSLATED", "PHAR_PATH_TRANSLATED", url.clone());
    let mung = phars(interp).mung.get();
    for (bit, name, saved) in [(2, "REQUEST_URI", "PHAR_REQUEST_URI"), (1, "PHP_SELF", "PHAR_PHP_SELF")] {
        if mung & bit != 0
            && let Some(value) = server(interp, name.as_bytes())
            && value.len() > basename.len()
            && value.starts_with(basename)
        {
            change(name, saved, value[basename.len()..].to_vec());
        }
    }
    if mung & 4 != 0 {
        change("SCRIPT_NAME", "PHAR_SCRIPT_NAME", entry.to_vec());
    }
    if mung & 8 != 0 {
        change("SCRIPT_FILENAME", "PHAR_SCRIPT_FILENAME", url);
    }
    set_server(interp, changes);
}

fn exit_page(interp: &Interp, status: i64, line: &str, title: &str, heading: &str) -> Result<Value> {
    response::header(interp, line.as_bytes(), true, status)?;
    interp.send_headers()?;
    let page = format!("<html>\n <head>\n  <title>{title}</title>\n </head>\n <body>\n  <h1>{status} - File {heading}</h1>\n </body>\n</html>");
    interp.echo(page.as_bytes())?;
    Err(Unwind::Exit)
}

/// The file of the archive to run, with its name as `__FILE__` shows it.
fn run(fname: &[u8], name: &[u8]) -> Value {
    let name = name.strip_prefix(b"/").unwrap_or(name);
    Value::str([b"phar://".as_slice(), fname, b"/", name].concat())
}

fn not_found(interp: &Interp, handle: &Handle, fname: &[u8], script: Option<Vec<u8>>) -> Result<Value> {
    if let Some(script) = script.filter(|s| !s.is_empty()) {
        let name = script.strip_prefix(b"/").unwrap_or(&script);
        if handle.borrow().manifest.contains_key(name) {
            return Ok(run(fname, name));
        }
    }
    exit_page(interp, 404, "HTTP/1.0 404 Not Found", "File Not Found", "Not Found")
}

/// Answers the request. Gives the PHP file the caller is to run, or `null`
/// outside a web request; anything else is sent from here.
pub fn web_phar(interp: &Interp, args: &mut Args) -> Result<Value> {
    let alias = args.non_null(0).map(|v| interp.to_string(&v)).transpose()?;
    let index = args.non_null(1).map(|v| interp.to_string(&v).map(|s| s.to_vec())).transpose()?;
    let not_found_script = args.non_null(2).map(|v| interp.to_string(&v).map(|s| s.to_vec())).transpose()?;
    let mime_types = match args.get(3) {
        Value::Array(types) => (*types).clone(),
        _ => Array::new(),
    };
    let rewrite = args.non_null(4);
    if let Some(callback) = &rewrite
        && let Err(reason) = interp.resolve_callable(callback)?
    {
        let reason = crate::builtin::callback_reason(callback, &reason);
        return Err(interp.type_error(format!(
            "Phar::webPhar(): Argument #5 ($rewrite) must be a valid callback or null, {reason}"
        )));
    }
    open_executed(interp, alias.as_deref().map(Vec::as_slice))?;
    let method = interp.web.request.borrow().method.clone();
    if !matches!(method.as_slice(), b"GET" | b"POST" | b"DELETE" | b"HEAD" | b"OPTIONS" | b"PATCH" | b"PUT") {
        return Ok(Value::Null);
    }
    let file = interp.location().0.to_vec();
    let basename = file.rsplit(|&b| b == b'/').next().unwrap_or_default().to_vec();
    let Some(request) = request(interp, &basename) else { return Ok(Value::Null) };
    let mut entry = request.entry.clone();
    if let Some(rewrite) = rewrite {
        let answer = match interp.call_value(&rewrite, vec![Value::str(entry)]) {
            // What the callback throws is replaced by the complaint below.
            Err(Unwind::Throw(_)) => Value::Null,
            answer => answer?,
        };
        entry = match answer {
            Value::String(entry) => entry.to_vec(),
            Value::Bool(_) => {
                return exit_page(interp, 403, "HTTP/1.0 403 Access Denied", "Access Denied", "Access Denied");
            }
            _ => return Err(throw(interp, "PharException", "phar error: rewrite callback must return a string or false")),
        };
    }
    let phars = phars(interp);
    let handle = match phars.get(&file, None) {
        Ok(Some(handle)) => handle,
        _ => match registry::open(interp, &file, None)? {
            Ok(handle) => handle,
            Err(why) => return Err(throw(interp, "PharException", why)),
        },
    };
    let fname = handle.borrow().fname.clone();
    let mut rest = 0;
    if entry.len() > 1 {
        let known = known_entry(&handle.borrow(), &entry);
        rest = entry.len() - known.len();
        entry = known;
    }
    if entry.is_empty() || entry == b"/" {
        let index = index.filter(|i| !i.is_empty()).unwrap_or_else(|| b"index.php".to_vec());
        let index = index.strip_prefix(b"/").unwrap_or(&index);
        if !handle.borrow().manifest.contains_key(index) {
            return not_found(interp, &handle, &fname, not_found_script);
        }
        response::header(interp, b"HTTP/1.1 301 Moved Permanently", true, 301)?;
        let mut location = if request.cgi { request.path_info } else { request.archive_path };
        if location.last() != Some(&b'/') {
            location.push(b'/');
        }
        location.extend_from_slice(index);
        response::header(interp, &[b"Location: ".as_slice(), &location].concat(), true, 0)?;
        interp.send_headers()?;
        return Err(Unwind::Exit);
    }
    let name = entry.strip_prefix(b"/").unwrap_or(&entry).to_vec();
    let Some(size) = handle.borrow().manifest.get(&name).filter(|e| !e.is_dir).map(|e| e.size) else {
        return not_found(interp, &handle, &fname, not_found_script);
    };
    let extension = name.iter().rposition(|&b| b == b'.').map(|at| &name[at + 1..]);
    let chosen = extension.and_then(|e| mime_types.get(&Key::from_bytes(e)));
    let kind = match chosen {
        Some(Value::Int(0)) => Kind::Php,
        Some(Value::Int(1)) => Kind::Phps,
        Some(Value::Int(_)) => {
            let why = "Unknown mime type specifier used, only Phar::PHP, Phar::PHPS and a mime type string are allowed";
            return Err(throw(interp, "PharException", why));
        }
        Some(Value::String(mime)) => Kind::Other(mime.to_vec()),
        Some(_) => {
            let why = "Unknown mime type specifier used (not a string or int), only Phar::PHP, Phar::PHPS and a mime type string are allowed";
            return Err(throw(interp, "PharException", why));
        }
        None => kind_of(&name),
    };
    match kind {
        Kind::Php => {
            let entry = [b"/".as_slice(), &name].concat();
            mung_server(interp, &fname, &entry, &request.archive_path, rest);
            let directory = name.iter().rposition(|&b| b == b'/').map_or(0, |at| at);
            *phars.cwd.borrow_mut() = Some(name[..directory].to_vec());
            Ok(run(&fname, &name))
        }
        Kind::Phps => {
            interp.call_value(&Value::str(b"highlight_file".to_vec()), vec![run(&fname, &name)])?;
            Err(Unwind::Exit)
        }
        Kind::Other(mime) => {
            response::header(interp, &[b"Content-type: ".as_slice(), &mime].concat(), true, 0)?;
            response::header(interp, format!("Content-length: {size}").as_bytes(), true, 0)?;
            interp.send_headers()?;
            let content = super::entry::content(interp, &handle.borrow(), &name).map_err(|why| throw(interp, "PharException", why))?;
            interp.echo(&content)?;
            Err(Unwind::Exit)
        }
    }
}
