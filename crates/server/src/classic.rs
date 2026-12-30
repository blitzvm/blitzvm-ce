//! Serving as php-fpm does behind nginx with a front controller: a file that
//! is there is sent or run, everything else goes to `index.php`. Each request
//! has an interpreter of its own.

use crate::cli_server::split_target;
use crate::files::{self, is_file};
use crate::listen::{request_of, Job};
use crate::options::Options;
use crate::respond::Scripted;
use blitz_interp::web::Sapi;
use blitz_interp::Interp;

/// What answers a path.
enum Route {
    /// A file sent as it is, or none at all.
    File(Option<Vec<u8>>),
    Script { name: Vec<u8>, path_info: Vec<u8> },
}

fn route(options: &Options, path: &[u8]) -> Route {
    let root = &options.root;
    let path = files::normalize(path);
    let full = |name: &[u8]| [root.as_slice(), name].concat();
    // `/a.php/more`: the script and its PATH_INFO.
    let lower = path.to_ascii_lowercase();
    let php = (0..lower.len())
        .find(|&at| lower[at..].starts_with(b".php") && matches!(lower.get(at + 4), None | Some(b'/')))
        .map(|at| at + 4);
    if let Some(end) = php {
        return match is_file(&full(&path[..end])) {
            true => Route::Script { name: path[..end].to_vec(), path_info: path[end..].to_vec() },
            false => Route::File(None),
        };
    }
    if is_file(&full(&path)) {
        return Route::File(Some(full(&path)));
    }
    let folder = path.strip_suffix(b"/").unwrap_or(&path);
    let index = |name: &str| [folder, b"/", name.as_bytes()].concat();
    let front = b"/index.php".to_vec();
    if is_file(&full(&index("index.php"))) {
        Route::Script { name: index("index.php"), path_info: Vec::new() }
    } else if is_file(&full(&index("index.html"))) {
        Route::File(Some(full(&index("index.html"))))
    } else if is_file(&full(&front)) {
        Route::Script { name: front, path_info: Vec::new() }
    } else {
        Route::File(None)
    }
}

/// The file to send, if no script answers.
pub fn file_to_send(options: &Options, target: &[u8]) -> Option<Option<Vec<u8>>> {
    match route(options, split_target(target).0) {
        Route::File(file) => Some(file),
        Route::Script { .. } => None,
    }
}

/// The variables nginx passes to php-fpm with its usual `fastcgi_params`.
pub fn server_variables(options: &Options, job: &Job, name: &[u8], path_info: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let head = &job.head;
    let (_, query) = split_target(&head.target);
    let query = query.unwrap_or_default();
    let script = [options.root.as_slice(), name].concat();
    let mut server: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut add = |key: &str, value: &[u8]| server.push((key.as_bytes().to_vec(), value.to_vec()));
    add("QUERY_STRING", &query);
    add("REQUEST_METHOD", head.method.as_bytes());
    add("CONTENT_TYPE", head.header("content-type").unwrap_or_default());
    add("CONTENT_LENGTH", head.header("content-length").unwrap_or_default());
    add("SCRIPT_NAME", name);
    add("REQUEST_URI", &head.target);
    add("DOCUMENT_URI", &[name, path_info].concat());
    add("DOCUMENT_ROOT", &options.root);
    add("SERVER_PROTOCOL", format!("HTTP/1.{}", head.minor).as_bytes());
    add("REQUEST_SCHEME", b"http");
    add("GATEWAY_INTERFACE", b"CGI/1.1");
    add("SERVER_SOFTWARE", b"blitz-core");
    add("REMOTE_ADDR", job.peer.ip().to_string().as_bytes());
    add("REMOTE_PORT", job.peer.port().to_string().as_bytes());
    add("SERVER_ADDR", job.local.ip().to_string().as_bytes());
    add("SERVER_PORT", job.local.port().to_string().as_bytes());
    add("SERVER_NAME", options.host.as_bytes());
    add("REDIRECT_STATUS", b"200");
    add("SCRIPT_FILENAME", &script);
    if !path_info.is_empty() {
        add("PATH_INFO", path_info);
    }
    for (header, value) in &head.headers {
        let key: Vec<u8> = header.iter().map(|&b| if b == b'-' { b'_' } else { b.to_ascii_uppercase() }).collect();
        server.push(([b"HTTP_".as_slice(), &key].concat(), value.clone()));
    }
    server.push((b"FCGI_ROLE".to_vec(), b"RESPONDER".to_vec()));
    server.push((b"PHP_SELF".to_vec(), [name, path_info].concat()));
    server
}

pub fn answer(options: &Options, job: Job) {
    let (path, query) = split_target(&job.head.target);
    let Route::Script { name, path_info } = route(options, path) else {
        // The files changed since the request was read.
        return files::send_file(&job.connection, None);
    };
    let mut request = request_of(&job.head, query.unwrap_or_default());
    request.server = server_variables(options, &job, &name, &path_info);
    let script = [options.root.as_slice(), &name].concat();
    let interp = Interp::new(blitz_interp::Options { ini: options.ini.clone(), args: vec![script.clone()], sapi: Sapi::Fpm });
    let client = Box::new(Scripted { connection: job.connection, status_header: true, busy: Some(job.busy), quiet: Default::default() });
    let ran = interp.startup().and_then(|()| interp.begin_request(request, client));
    let ran = ran.and_then(|()| interp.run_primary(&script, false).map(drop));
    interp.end_request(ran, false);
}
