//! A script answering an HTTP request: what a server hands over, where the
//! response goes, and how a request starts and ends.
//!
//! - `input`: the superglobals of a request;
//! - `multipart`: form data with uploaded files;
//! - `response`: the header lines and the status;
//! - `functions`: the functions only web servers have.

pub mod functions;
pub mod input;
mod multipart;
mod uploads;
pub mod response;
mod worker_state;

pub use crate::ext::standard::strings::encoding::url_decode;

use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
pub use uploads::{Uploads, remove_all_uploads};
use std::io;
use std::rc::Rc;

/// The kind of server a script runs under, as `PHP_SAPI` names it.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Sapi {
    #[default]
    Cli,
    /// `php-cgi`
    Cgi,
    /// `php -S`
    CliServer,
    /// php-fpm
    Fpm,
    /// A FrankenPHP worker script.
    Worker,
}

impl Sapi {
    pub fn name(self) -> &'static str {
        match self {
            Sapi::Cli => "cli",
            Sapi::Cgi => "cgi-fcgi",
            Sapi::CliServer => "cli-server",
            Sapi::Fpm => "fpm-fcgi",
            Sapi::Worker => "frankenphp",
        }
    }

    pub fn is_web(self) -> bool {
        self != Sapi::Cli
    }
}

/// One request, as the server read it.
#[derive(Clone, Default)]
pub struct Request {
    pub method: Vec<u8>,
    /// The request is HTTP/1.1 or later.
    pub http11: bool,
    pub query_string: Vec<u8>,
    pub content_type: Option<Vec<u8>>,
    /// What the client announced, which `body` may fall short of.
    pub content_length: usize,
    pub cookie: Option<Vec<u8>>,
    pub authorization: Option<Vec<u8>>,
    /// The request's headers with the client's spelling, for `getallheaders`.
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
    /// What `$_SERVER` starts with, in order.
    pub server: Vec<(Vec<u8>, Vec<u8>)>,
    pub body: Vec<u8>,
}

/// The status and headers of a response.
pub struct Head<'a> {
    pub status: i64,
    /// What `header('HTTP/...')` gave.
    pub status_line: Option<&'a [u8]>,
    pub lines: &'a [Vec<u8>],
}

/// How a request ended, for the server's log.
pub struct Ending {
    pub status: i64,
    /// The last error, if it was fatal: message, file and line.
    pub fatal: Option<(Vec<u8>, Vec<u8>, u32)>,
}

/// Where a response goes.
pub trait Client {
    fn send_head(&mut self, head: &Head) -> io::Result<()>;
    fn write(&mut self, data: &[u8]) -> io::Result<()>;
    /// The response is complete.
    fn finish(&mut self, ending: &Ending);
    /// A line for the server's log, from `error_log` or `log_errors`.
    fn log(&mut self, message: &[u8]) {
        use io::Write;
        let _ = io::stderr().write_all(&[message, b"\n"].concat());
    }
}

/// The requests a worker script takes one after the other.
pub trait Requests {
    /// Waits for the next request; `None` when the server is going away.
    fn next(&mut self) -> Option<(Request, Box<dyn Client>)>;
}

/// What an interpreter knows about the server it runs under.
#[derive(Default)]
pub struct Web {
    pub request: RefCell<Rc<Request>>,
    /// Gone once the response is finished.
    pub client: RefCell<Option<Box<dyn Client>>>,
    /// The superglobals as the request brought them, for `filter_input`.
    pub(crate) input: RefCell<HashMap<&'static str, Rc<Array>>>,
    /// The temporary files of this request's uploads.
    pub uploads: RefCell<Uploads>,
    pub source: RefCell<Option<Box<dyn Requests>>>,
    /// The working folder and the file mode mask before the request, which
    /// the script may change and the process keeps.
    folder: RefCell<Option<std::path::PathBuf>>,
    mask: Cell<Option<rustix::fs::Mode>>,
    /// The requests a worker script has taken.
    pub handled: Cell<u64>,
}

impl Interp {
    /// Takes a request: the superglobals are filled and the response is
    /// begun. Comes before the first `run_primary`.
    pub fn begin_request(&self, request: Request, client: Box<dyn Client>) -> Result<()> {
        *self.web.folder.borrow_mut() = std::env::current_dir().ok();
        self.web.mask.set(Some(worker_state::file_mode_mask()));
        *self.web.request.borrow_mut() = Rc::new(request);
        *self.web.client.borrow_mut() = Some(client);
        self.restart_time_limit();
        self.reset_response();
        self.activate_input()?;
        crate::ext::session::start_request(self)?;
        crate::ext::optional::start_request(self)
    }

    /// Readies the interpreter for the requests that follow.
    pub fn startup(&self) -> Result<()> {
        self.start()
    }

    /// Whether php-cgi has no input file for this script, which it then has
    /// answered, without a word about why (`php_fopen_primary_script`).
    pub fn answered_no_input(&self, path: &[u8]) -> Result<bool> {
        let full = crate::include::real_path(path).unwrap_or_else(|| path.to_vec());
        let Err(error) = self.read_script(&full) else {
            return Ok(false);
        };
        // EACCES
        let denied = error.raw_os_error() == Some(13);
        self.output.response_code.set(if denied { 403 } else { 404 });
        self.echo(if denied { b"Access denied.\n".as_slice() } else { b"No input file specified.\n" })?;
        Ok(true)
    }

    /// Runs a script of a request in the script's own folder, unless
    /// `stay`, and gives what it returned.
    pub fn run_primary(&self, path: &[u8], stay: bool) -> Result<Value> {
        let full = crate::include::real_path(path).unwrap_or_else(|| path.to_vec());
        let file = crate::include::os_path(&full);
        let source = match self.read_script(&full) {
            Ok(source) => source,
            Err(error) => return Err(self.script_unopened(&full, path, &error)?),
        };
        if !stay && let Some(folder) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::env::set_current_dir(folder);
        }
        // A router that runs before the script is not the file asked for.
        if !stay {
            *self.path_translated.borrow_mut() = path.to_vec();
        }
        self.included.borrow_mut().insert(full.clone());
        self.run_configured_file("auto_prepend_file")?;
        let unit = self.compile_main(&source, &full)?;
        self.argv_from_query(&full, &source)?;
        let result = self.run_returning(&unit)?;
        self.run_configured_file("auto_append_file")?;
        Ok(result)
    }

    /// The deprecated `register_argc_argv` of a web request: `$_SERVER['argv']`
    /// is the query string split at "+". PHP says so where the script first
    /// names `$_SERVER`.
    fn argv_from_query(&self, script: &[u8], source: &[u8]) -> Result<()> {
        if !self.sapi.is_web() || !self.ini.get_bool("register_argc_argv") {
            return Ok(());
        }
        let named = source.windows(8).position(|w| w == b"$_SERVER");
        let line = named.map_or(1, |at| 1 + source[..at].iter().filter(|&&b| b == b'\n').count());
        *self.file.borrow_mut() = script.to_vec().into();
        self.line.set(line as u32);
        self.deprecated(
            "Deriving $_SERVER['argv'] from the query string is deprecated. Configure register_argc_argv=0 to turn this message off",
        )?;
        let query = self.web.request.borrow().query_string.clone();
        let words = query.split(|&b| b == b'+').filter(|_| !query.is_empty());
        let argv = Array::from_values(words.map(|word| Value::str(word.to_vec())));
        let server = self.globals.borrow().get(b"_SERVER".as_slice()).map(|cell| cell.borrow().clone());
        if let Some(Value::Array(mut server)) = server {
            let held = Rc::make_mut(&mut server);
            held.set_str("argc", Value::Int(argv.len() as i64));
            held.set_str("argv", Value::array(argv));
            self.set_global("_SERVER", Value::Array(server));
        }
        Ok(())
    }

    /// Ends a request begun with `begin_request`: everything a script's end
    /// does, then the response is complete. `discard` drops what is still to
    /// be sent, as when a router leaves the request to the server.
    pub fn end_request(&self, ran: Result<()>, discard: bool) {
        if discard {
            *self.web.client.borrow_mut() = None;
        }
        self.finish(ran);
        self.finish_response();
        self.remove_uploads();
        self.release();
        if let Some(folder) = self.web.folder.take() {
            let _ = std::env::set_current_dir(folder);
        }
        if let Some(mask) = self.web.mask.take() {
            rustix::process::umask(mask);
        }
    }

    /// Lets go of what the script made. Its cycles would outlive the
    /// interpreter otherwise, request after request.
    fn release(&self) {
        let globals = std::mem::take(&mut *self.globals.borrow_mut());
        drop(globals);
        for object in self.objects.live_objects() {
            object.clear();
        }
        for reference in self.gc.array_references() {
            let value = reference.replace(Value::Null);
            drop(value);
        }
    }

    /// Tells the client that nothing more comes.
    pub(crate) fn finish_response(&self) {
        let client = self.web.client.borrow_mut().take();
        if let Some(mut client) = client {
            let fatal = self.errors.last.borrow().as_ref().filter(|e| e.0 & crate::errors::FATAL != 0).map(
                |(_, message, file, line)| (message.to_vec(), file.to_vec(), *line),
            );
            client.finish(&Ending { status: self.output.response_code.get(), fatal });
        }
    }

    pub(crate) fn remove_uploads(&self) {
        self.web.uploads.borrow_mut().clear();
    }

    /// What `php://input` reads. Form data with files is not kept by PHP.
    pub(crate) fn request_body(&self) -> Vec<u8> {
        self.web.request.borrow().body.clone()
    }

    /// A line for the log of whatever runs the script.
    pub fn log_message(&self, message: &[u8]) {
        match self.web.client.borrow_mut().as_mut() {
            Some(client) => client.log(message),
            None => {
                use std::io::Write;
                let _ = std::io::stderr().write_all(&[message, b"\n"].concat());
            }
        }
    }

    /// Writes to the client. A client that went away ends the script, unless
    /// `ignore_user_abort` is on.
    pub(crate) fn send_body(&self, bytes: &[u8]) -> Result<()> {
        if !self.sapi.is_web() {
            self.write_stdout(bytes);
            return Ok(());
        }
        // `HEAD` gets no body.
        if bytes.is_empty() || self.web.request.borrow().method == b"HEAD" {
            return Ok(());
        }
        let failed = self.web.client.borrow_mut().as_mut().is_some_and(|c| c.write(bytes).is_err());
        if failed {
            self.client_gone()?;
        }
        Ok(())
    }

    pub(crate) fn client_gone(&self) -> Result<()> {
        if self.aborted.replace(true) || self.ini.get_bool("ignore_user_abort") {
            return Ok(());
        }
        Err(Unwind::Exit)
    }
}
