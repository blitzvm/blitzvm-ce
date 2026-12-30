//! A worker script stays loaded and takes one request after the other from
//! `frankenphp_handle_request()`, as under FrankenPHP. When it ends, a fresh
//! interpreter runs it again.

use crate::classic::server_variables;
use crate::cli_server::split_target;
use crate::listen::{request_of, Job};
use crate::options::Options;
use crate::processes::GIVE_UP;
use crate::respond::{log, Scripted};
use blitz_interp::web::{Client, Ending, Head, Request, Requests, Sapi};
use blitz_interp::Interp;
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::Receiver;

struct Queue {
    jobs: Rc<Receiver<Job>>,
    options: Options,
    /// The script below the document root, as `SCRIPT_NAME`.
    name: Vec<u8>,
}

/// The process environment, which a worker script has in `$_SERVER`.
fn environment() -> Vec<(Vec<u8>, Vec<u8>)> {
    std::env::vars_os().map(|(k, v)| (k.into_vec(), v.into_vec())).collect()
}

impl Requests for Queue {
    fn next(&mut self) -> Option<(Request, Box<dyn Client>)> {
        let job = self.jobs.recv().ok()?;
        let (_, query) = split_target(&job.head.target);
        let mut request = request_of(&job.head, query.unwrap_or_default());
        request.server = environment();
        request.server.extend(server_variables(&self.options, &job, &self.name, b""));
        request.server.push((b"FRANKENPHP_WORKER".to_vec(), b"1".to_vec()));
        let client = Scripted { connection: job.connection, status_header: true, busy: Some(job.busy), quiet: Default::default() };
        Some((request, Box::new(client)))
    }
}

/// What the script prints outside of any request goes to the log.
struct Boot;

impl Client for Boot {
    fn send_head(&mut self, _head: &Head) -> io::Result<()> {
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        io::stderr().write_all(data)
    }

    fn finish(&mut self, ending: &Ending) {
        if let Some((message, file, line)) = &ending.fatal {
            let (message, file) = (String::from_utf8_lossy(message), String::from_utf8_lossy(file));
            log(&format!("Worker script failed: {message} in {file} on line {line}"));
        }
    }
}

pub fn run(options: &Options, script: &Path, jobs: Receiver<Job>) -> u8 {
    let jobs = Rc::new(jobs);
    let path = script.as_os_str().as_bytes();
    let name = [b"/".as_slice(), script.file_name().unwrap_or_default().as_bytes()].concat();
    loop {
        let interp = Interp::new(blitz_interp::Options {
            ini: options.ini.clone(),
            args: vec![path.to_vec()],
            sapi: Sapi::Worker,
        });
        let queue = Queue { jobs: jobs.clone(), options: options.clone(), name: name.clone() };
        *interp.web.source.borrow_mut() = Some(Box::new(queue));
        let mut server = environment();
        server.push((b"FRANKENPHP_WORKER".to_vec(), b"1".to_vec()));
        server.push((b"SCRIPT_FILENAME".to_vec(), path.to_vec()));
        server.push((b"DOCUMENT_ROOT".to_vec(), options.root.clone()));
        let boot = Request { method: b"GET".to_vec(), server, ..Request::default() };
        let ran = interp.startup().and_then(|()| interp.begin_request(boot, Box::new(Boot)));
        let ran = ran.and_then(|()| interp.run_primary(path, false).map(drop));
        interp.end_request(ran, false);
        if interp.web.handled.get() == 0 {
            log(&format!("Worker script {} ended without taking a request", script.display()));
            return GIVE_UP;
        }
    }
}
