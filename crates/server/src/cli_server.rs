//! Serving as `php -S` does.
//
// Follows the dispatch and `$_SERVER` of `sapi/cli/php_cli_server.c` of
// php-src 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD
// License (see THIRD_PARTY_NOTICES.md). Author: Moriyoshi Koizumi.

use crate::files::{self, Translated};
use crate::listen::{request_of, Job};
use crate::options::Options;
use crate::respond::Scripted;
use blitz_interp::web::Sapi;
use blitz_interp::{Interp, Unwind};
use blitz_runtime::Value;
use std::cell::Cell;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::rc::Rc;

/// What the path of a request names.
pub struct Target {
    found: Translated,
    query: Option<Vec<u8>>,
}

impl Target {
    pub fn of(options: &Options, target: &[u8]) -> Target {
        let (path, query) = split_target(target);
        Target { found: files::translate(&options.root, &files::normalize(path)), query }
    }

    pub fn is_script(&self) -> bool {
        self.found.file.is_some() && files::extension(&self.found.name).eq_ignore_ascii_case(b"php")
    }

    pub fn file(&self) -> Option<&[u8]> {
        self.found.file.as_deref()
    }
}

/// The path and the query of a request target.
pub fn split_target(target: &[u8]) -> (&[u8], Option<Vec<u8>>) {
    let target = target.split(|&b| b == b'#').next().unwrap_or_default();
    match target.iter().position(|&b| b == b'?') {
        Some(at) => (&target[..at], Some(target[at + 1..].to_vec())),
        None => (target, None),
    }
}

fn server_variables(options: &Options, job: &Job, target: &Target, router: Option<&Path>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let head = &job.head;
    let mut server: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut add = |name: &str, value: &[u8]| server.push((name.as_bytes().to_vec(), value.to_vec()));
    add("DOCUMENT_ROOT", &options.root);
    add("REMOTE_ADDR", job.peer.ip().to_string().as_bytes());
    add("REMOTE_PORT", job.peer.port().to_string().as_bytes());
    add("SERVER_SOFTWARE", b"PHP/8.6.1 (Development Server)");
    add("SERVER_PROTOCOL", format!("HTTP/1.{}", head.minor).as_bytes());
    add("SERVER_NAME", options.host.as_bytes());
    add("SERVER_PORT", options.port.to_string().as_bytes());
    add("REQUEST_URI", &head.target);
    add("REQUEST_METHOD", head.method.as_bytes());
    let found = &target.found;
    add("SCRIPT_NAME", &found.name);
    match (&found.file, router) {
        (Some(file), _) => add("SCRIPT_FILENAME", file),
        (None, Some(router)) => add("SCRIPT_FILENAME", router.as_os_str().as_bytes()),
        (None, None) => {}
    }
    match &found.path_info {
        Some(info) => {
            add("PATH_INFO", info);
            add("PHP_SELF", &[found.name.as_slice(), info].concat());
        }
        None => add("PHP_SELF", &found.name),
    }
    if let Some(query) = &target.query {
        add("QUERY_STRING", query);
    }
    for (name, value) in &head.headers {
        let key: Vec<u8> = name.iter().map(|&b| if b == b'-' { b'_' } else { b.to_ascii_uppercase() }).collect();
        if key == b"CONTENT_TYPE" || key == b"CONTENT_LENGTH" {
            server.push((key.clone(), value.clone()));
        }
        server.push(([b"HTTP_".as_slice(), &key].concat(), value.clone()));
    }
    server
}

/// Runs the router, the script, or both.
pub fn answer(options: &Options, router: Option<&Path>, job: Job) {
    let target = Target::of(options, &job.head.target);
    let mut request = request_of(&job.head, target.query.clone().unwrap_or_default());
    request.server = server_variables(options, &job, &target, router);
    let script = target.is_script().then(|| target.file().unwrap_or_default().to_vec());
    // Kept in case the router leaves a static file to the server.
    let aside = job.connection.try_clone();

    let first = router.map(|r| r.as_os_str().as_bytes().to_vec()).or_else(|| script.clone()).unwrap_or_default();
    let interp = Interp::new(blitz_interp::Options { ini: options.ini.clone(), args: vec![first], sapi: Sapi::CliServer });
    let quiet = Rc::new(Cell::new(false));
    let client = Box::new(Scripted {
        connection: job.connection,
        status_header: false,
        busy: Some(job.busy),
        quiet: quiet.clone(),
    });
    // The router and the script each leave the working folder as it was, for
    // the next request: php_cli_server_dispatch_router, php_execute_script.
    let folder = std::env::current_dir().ok();
    let restore = || {
        if let Some(folder) = &folder {
            let _ = std::env::set_current_dir(folder);
        }
    };
    // What a router sees as the file asked for, too.
    *interp.path_translated.borrow_mut() = target.file().unwrap_or_default().to_vec();
    let started = interp.startup().and_then(|()| interp.begin_request(request, client));
    let mut ran = started;
    if let Some(router) = router
        && ran.is_ok()
    {
        let returned = interp.run_primary(router.as_os_str().as_bytes(), true);
        restore();
        // What the router answers itself has no line in the log.
        quiet.set(!matches!(returned, Ok(Value::Bool(false))));
        match returned {
            // `false` leaves the request to the server.
            Ok(Value::Bool(false)) => {
                if script.is_none() {
                    interp.end_request(Ok(()), true);
                    if let Ok(connection) = aside {
                        files::send_file(&connection, target.file());
                    }
                    return;
                }
            }
            Ok(_) => return interp.end_request(Ok(()), false),
            Err(unwind) => return interp.end_request(Err(unwind), false),
        }
    }
    if ran.is_ok() {
        ran = match &script {
            Some(script) => interp.run_primary(script, false).map(drop),
            None => Err(Unwind::Exit),
        };
        restore();
    }
    interp.end_request(ran, false);
}
