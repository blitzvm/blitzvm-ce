//! Which file the path of a request names, and sending a file as it is.
//
// `normalize` and `translate` follow `sapi/cli/php_cli_server.c` of php-src
// 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Moriyoshi Koizumi.

use crate::respond::{head, Connection};
use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;

const INDEX_FILES: [&[u8]; 2] = [b"index.php", b"index.html"];

fn stat(path: &[u8]) -> Option<Metadata> {
    std::fs::metadata(OsStr::from_bytes(path)).ok()
}

pub fn is_file(path: &[u8]) -> bool {
    stat(path).is_some_and(|m| m.is_file())
}

/// The request path decoded, with "." and ".." taken out. It never leaves
/// the root.
pub fn normalize(path: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::new();
    let mut rest = path;
    while let Some((&first, after)) = rest.split_first() {
        let hex = |b: u8| (b as char).to_digit(16);
        if first == b'%'
            && let [high, low, ..] = after
            && let (Some(high), Some(low)) = (hex(*high), hex(*low))
        {
            decoded.push((high * 16 + low) as u8);
            rest = &after[2..];
        } else {
            decoded.push(first);
            rest = after;
        }
    }
    let mut parts: Vec<&[u8]> = Vec::new();
    let mut slash = false;
    for part in decoded.split(|&b| b == b'/') {
        slash = matches!(part, b"" | b"." | b"..");
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let mut out = vec![b'/'];
    out.extend(parts.join(&b'/'));
    if slash && !parts.is_empty() {
        out.push(b'/');
    }
    out
}

pub struct Translated {
    /// The part of the path that names the script or file.
    pub name: Vec<u8>,
    /// What follows it.
    pub path_info: Option<Vec<u8>>,
    /// The file, if one was found.
    pub file: Option<Vec<u8>>,
}

/// The longest leading part of `path` that exists under `root`; a folder
/// stands for its index file.
pub fn translate(root: &[u8], path: &[u8]) -> Translated {
    let not_found = || Translated { name: path.to_vec(), path_info: None, file: None };
    let full = [root, path].concat();
    // How much of `full` is looked at.
    let mut end = full.len();
    while end > root.len() {
        let mut found = full[..end].to_vec();
        if let Some(metadata) = stat(&found) {
            if metadata.is_dir() {
                if !found.ends_with(b"/") {
                    found.push(b'/');
                }
                let index = INDEX_FILES.iter().map(|name| [found.as_slice(), name].concat()).find(|p| is_file(p));
                match index {
                    Some(index) => found = index,
                    None => return not_found(),
                }
            }
            let path_info = (end < full.len()).then(|| full[end..].to_vec());
            return Translated { name: found[root.len()..].to_vec(), path_info, file: Some(found) };
        }
        end = full[..end].iter().rposition(|&b| b == b'/').unwrap_or(0);
    }
    // Only the root itself is left.
    let index = INDEX_FILES.iter().map(|name| [root, b"/", name].concat()).find(|p| is_file(p));
    match index {
        Some(index) => Translated {
            name: index[root.len()..].to_vec(),
            path_info: (path.len() > 1).then(|| path.to_vec()),
            file: Some(index),
        },
        None => not_found(),
    }
}

/// The extension of the last part of a path.
pub fn extension(path: &[u8]) -> &[u8] {
    path.iter().rposition(|&b| b == b'.').map_or(b"", |at| &path[at + 1..])
}

fn send(connection: &Connection, status: i64, lines: &[Vec<u8>], body: &mut dyn io::Read) -> io::Result<()> {
    let mut stream = &connection.stream;
    stream.write_all(&head(connection.minor, status, None, lines))?;
    if connection.method != "HEAD" {
        io::copy(body, &mut stream)?;
    }
    Ok(())
}

/// The file as it is, or the page saying why not.
pub fn send_file(connection: &Connection, path: Option<&[u8]>) {
    if matches!(connection.method.as_str(), "DELETE" | "PUT" | "PATCH") {
        return send_error(connection, 405, "No such file or directory");
    }
    if path.is_some_and(|p| p.contains(&0)) {
        return send_error(connection, 400, "Invalid argument");
    }
    let opened = path.and_then(|path| {
        let file = File::open(OsStr::from_bytes(path)).ok()?;
        let length = file.metadata().ok().filter(Metadata::is_file)?.len();
        Some((path, file, length))
    });
    let Some((path, mut file, length)) = opened else {
        return send_error(connection, 404, "No such file or directory");
    };
    let mut lines = Vec::new();
    if let Some(kind) = crate::mime::of(extension(path)) {
        let charset = if kind.starts_with("text/") { "; charset=UTF-8" } else { "" };
        lines.push(format!("Content-Type: {kind}{charset}").into_bytes());
    }
    lines.push(format!("Content-Length: {length}").into_bytes());
    connection.log_status(200, b"");
    // A client that left is no concern.
    let _ = send(connection, 200, &lines, &mut file);
    connection.close();
}

const CSS: &str = "<style>
body { background-color: #fcfcfc; color: #333333; margin: 0; padding:0; }
h1 { font-size: 1.5em; font-weight: normal; background-color: #9999cc; min-height:2em; line-height:2em; border-bottom: 1px inset black; margin: 0; }
h1, p { padding-left: 10px; }
code.url { background-color: #eeeeee; font-family:monospace; padding:0 2px;}
</style>
";

fn escaped(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &byte in text {
        match byte {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            b'\'' => out.extend_from_slice(b"&#039;"),
            _ => out.push(byte),
        }
    }
    out
}

/// The server's own page for an error, as `php -S` words it. `post_max_size`
/// only matters to 413.
pub fn error_page(connection: &Connection, status: i64, post_max_size: usize) -> Vec<u8> {
    let name = crate::status::reason(status);
    let text = match status {
        400 => b"Your browser sent a request that this server could not understand.".to_vec(),
        404 => [
            b"The requested resource <code class=\"url\">".as_slice(),
            &escaped(&connection.target),
            b"</code> was not found on this server.",
        ]
        .concat(),
        405 => b"Requested method not allowed.".to_vec(),
        413 => format!("The request body exceeds the configured <code>post_max_size</code> of {post_max_size} bytes.")
            .into_bytes(),
        501 => b"Request method not supported.".to_vec(),
        _ => b"The server is temporarily unavailable.".to_vec(),
    };
    [
        format!("<!doctype html><html><head><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{status} {name}</title>").as_bytes(),
        CSS.as_bytes(),
        format!("</head><body><h1>{name}</h1><p>").as_bytes(),
        &text,
        b"</p></body></html>",
    ]
    .concat()
}

fn send_page(connection: &Connection, status: i64, post_max_size: usize, message: &str) {
    // PHP builds no page at all for HEAD, and says it has no length.
    let page = match connection.method.as_str() {
        "HEAD" => Vec::new(),
        _ => error_page(connection, status, post_max_size),
    };
    let mut lines = vec![
        b"X-Powered-By: PHP/8.6.1".to_vec(),
        b"Content-Type: text/html; charset=UTF-8".to_vec(),
        format!("Content-Length: {}", page.len()).into_bytes(),
    ];
    if status == 405 {
        lines.push(b"Allow: GET, HEAD, POST".to_vec());
    }
    connection.log_status(status, message.as_bytes());
    let _ = send(connection, status, &lines, &mut page.as_slice());
    connection.close();
}

pub fn send_error(connection: &Connection, status: i64, message: &str) {
    send_page(connection, status, 0, message);
}

pub fn send_too_large(connection: &Connection, post_max_size: usize) {
    send_page(connection, 413, post_max_size, "?");
}
