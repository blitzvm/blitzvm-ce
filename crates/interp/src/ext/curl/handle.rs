//! `CurlHandle`: what it keeps beside the easy handle, and the functions that
//! make, run and reset one.
//
// Follows `ext/curl/interface.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).

use super::calls::Calls;
use super::setopt::{option, set_url};
use crate::builtin::{Args, Table};
use crate::call::callable::Target as Callable;
use crate::control::Result;
use crate::interp::Interp;
use blitz_curl::Easy;
use blitz_runtime::{Array, Object, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Where body or header bytes go.
#[derive(Clone)]
pub enum Target {
    /// The script's output.
    Output,
    Ignore,
    /// What `curl_exec` returns.
    Return,
    Stream(Value),
    Call(Callable),
}

/// Where the bytes of an upload come from.
#[derive(Clone)]
pub enum Source {
    /// The stream of `CURLOPT_INFILE`, if any.
    Stream,
    Call(Callable),
}

#[derive(Clone)]
pub struct Options {
    pub write: Target,
    pub header: Target,
    /// The streams last given for the body and the headers. PHP watches them
    /// even when another option has taken their place since.
    pub body_file: Option<Value>,
    pub header_file: Option<Value>,
    pub read: Source,
    pub input: Option<Value>,
    pub error_stream: Option<Value>,
    pub seek: Option<Callable>,
    pub progress: Option<Callable>,
    pub transfer_info: Option<Callable>,
    pub matches: Option<Callable>,
    pub debug: Option<Callable>,
    pub connected: Option<Callable>,
    pub host_key: Option<Callable>,
    pub private: Option<Value>,
    pub header_out: bool,
    /// The array of a multipart POST, for copies of the handle.
    pub form: Option<Rc<Array>>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            write: Target::Output,
            header: Target::Ignore,
            body_file: None,
            header_file: None,
            read: Source::Stream,
            input: None,
            error_stream: None,
            seek: None,
            progress: None,
            transfer_info: None,
            matches: None,
            debug: None,
            connected: None,
            host_key: None,
            private: None,
            header_out: false,
            form: None,
        }
    }
}

/// The inside of a `CurlHandle`.
pub struct Handle {
    pub easy: Rc<Easy>,
    pub options: RefCell<Options>,
    pub errno: Cell<i32>,
    /// What `CURLOPT_RETURNTRANSFER` has gathered.
    pub returned: RefCell<Vec<u8>>,
    /// The request's headers, kept for `CURLINFO_HEADER_OUT`.
    pub sent: RefCell<Option<Vec<u8>>>,
    /// A file of the form could not be read.
    pub unreadable: Cell<bool>,
    pub in_callback: Cell<bool>,
}

impl Handle {
    fn new(easy: Easy, options: Options) -> Handle {
        Handle {
            easy: Rc::new(easy),
            options: RefCell::new(options),
            errno: Cell::new(0),
            returned: Default::default(),
            sent: Default::default(),
            unreadable: Cell::new(false),
            in_callback: Cell::new(false),
        }
    }

    /// Keeps a result code; whether it is success.
    pub fn saved(&self, code: i32) -> bool {
        self.errno.set(code);
        code == 0
    }

    /// Before a transfer: the results of the last one go.
    pub fn clean(&self) {
        self.returned.borrow_mut().clear();
        self.sent.borrow_mut().take();
        self.easy.clear_error();
        self.errno.set(0);
    }

    /// Streams that were closed since they were given are let go.
    pub fn verify(&self, interp: &Interp, function: &str) -> Result<()> {
        let closed = |value: &Option<Value>| matches!(value, Some(Value::Resource(r)) if r.data.borrow().is_none());
        let mut gone = Vec::new();
        {
            let mut options = self.options.borrow_mut();
            if closed(&options.error_stream) {
                options.error_stream = None;
                gone.push("CURLOPT_STDERR resource has gone away, resetting to stderr");
            }
            if closed(&options.input) {
                options.input = None;
                gone.push("CURLOPT_INFILE resource has gone away, resetting to default");
            }
            if closed(&options.header_file) {
                options.header_file = None;
                options.header = Target::Ignore;
                gone.push("CURLOPT_WRITEHEADER resource has gone away, resetting to default");
            }
            if closed(&options.body_file) {
                options.body_file = None;
                options.write = Target::Output;
                gone.push("CURLOPT_FILE resource has gone away, resetting to default");
            }
        }
        for message in gone {
            interp.warning(format!("{function}(): {message}"))?;
        }
        Ok(())
    }

    /// What `curl_multi_getcontent` and `curl_exec` give for a gathered body.
    pub fn content(&self) -> Option<Value> {
        matches!(self.options.borrow().write, Target::Return).then(|| Value::str(&self.returned.borrow()[..]))
    }
}

pub fn register(table: &mut Table) {
    table.add("curl_init", curl_init);
    table.add("curl_exec", curl_exec);
    table.add("curl_close", curl_close);
    table.add("curl_reset", curl_reset);
    table.add("curl_copy_handle", curl_copy_handle);
    table.add("curl_errno", curl_errno);
    table.add("curl_error", curl_error);
    table.add("curl_strerror", curl_strerror);
    table.add("curl_escape", curl_escape);
    table.add("curl_unescape", curl_unescape);
    table.add("curl_pause", curl_pause);
    table.add("curl_upkeep", curl_upkeep);
}

/// The handle an argument holds.
pub fn easy(interp: &Interp, args: &Args, index: usize) -> Result<(Object, Rc<Handle>)> {
    let object = args.object(index);
    match object.and_then(|object| Some((object.clone(), object.internal::<Handle>()?))) {
        Some(found) => Ok(found),
        None => Err(interp.type_error(format!("{}(): Argument #{} must be of type CurlHandle", args.function.name, index + 1))),
    }
}

/// The settings every new or reset handle gets.
fn defaults(interp: &Interp, easy: &Easy) {
    easy.set_long(option::NOPROGRESS as i32, 1);
    easy.set_long(option::VERBOSE as i32, 0);
    easy.set_long(option::DNS_CACHE_TIMEOUT as i32, 120);
    easy.set_long(option::MAXREDIRS as i32, 20);
    let authorities = ["openssl.cafile", "curl.cainfo"].into_iter().find_map(|name| interp.ini.get(name).filter(|v| !v.is_empty()));
    if let Some(file) = authorities {
        easy.set_text(option::CAINFO as i32, Some(&file));
    }
}

fn wrap(interp: &Interp, handle: Handle) -> Result<Value> {
    let class = interp.require_class(b"CurlHandle")?;
    let object = interp.instantiate(&class)?;
    object.set_internal(Rc::new(handle));
    Ok(Value::Object(object))
}

fn curl_init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(easy) = Easy::new(super::next_id(interp)) else {
        interp.warning("curl_init(): Could not initialize a new cURL handle")?;
        return Ok(Value::Bool(false));
    };
    defaults(interp, &easy);
    let handle = Handle::new(easy, Options::default());
    if !matches!(args.get(0), Value::Null) && !set_url(interp, args, &handle, &args.str(0))? {
        return Ok(Value::Bool(false));
    }
    wrap(interp, handle)
}

/// A handle with the options of another, as `clone` and `curl_copy_handle` make.
pub fn copy(interp: &Interp, args: &Args, source: &Handle) -> Result<Option<Handle>> {
    let Some(easy) = source.easy.duplicate(super::next_id(interp)) else { return Ok(None) };
    let options = source.options.borrow().clone();
    let form = options.form.clone();
    let handle = Handle::new(easy, options);
    if let Some(form) = form {
        super::post::set(interp, args, &handle, Value::Array(form))?;
    }
    Ok(Some(handle))
}

fn curl_copy_handle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, source) = easy(interp, args, 0)?;
    match copy(interp, args, &source)? {
        Some(handle) => wrap(interp, handle),
        None => {
            interp.warning("curl_copy_handle(): Cannot duplicate cURL handle")?;
            Ok(Value::Bool(false))
        }
    }
}

fn curl_exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, handle) = easy(interp, args, 0)?;
    if handle.in_callback.get() {
        return Err(interp.error("curl_exec(): Attempt to execute cURL handle from a callback"));
    }
    handle.verify(interp, "curl_exec")?;
    handle.clean();
    let code = if handle.unreadable.get() {
        26
    } else {
        let calls = Calls::new(interp, vec![(object, handle.clone())]);
        let code = handle.easy.perform(&calls);
        handle.saved(code);
        calls.finish()?;
        code
    };
    if !handle.saved(code) {
        handle.returned.borrow_mut().clear();
        return Ok(Value::Bool(false));
    }
    Ok(handle.content().unwrap_or(Value::Bool(true)))
}

fn curl_close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    if handle.in_callback.get() {
        return Err(interp.error("curl_close(): Attempt to close cURL handle from a callback"));
    }
    Ok(Value::Null)
}

fn curl_reset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    if handle.in_callback.get() {
        return Err(interp.error("curl_reset(): Attempt to reset cURL handle from a callback"));
    }
    handle.easy.reset();
    let old = handle.options.replace(Options::default());
    drop(old);
    handle.unreadable.set(false);
    defaults(interp, &handle.easy);
    Ok(Value::Null)
}

fn curl_errno(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    Ok(Value::Int(i64::from(handle.errno.get())))
}

fn curl_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    let code = handle.errno.get();
    if code == 0 {
        return Ok(Value::str(b""));
    }
    let mut text = handle.easy.error_text();
    if text.is_empty() {
        text = blitz_curl::easy_message(code).unwrap_or_default();
    }
    Ok(Value::str(&text[..]))
}

fn curl_strerror(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(blitz_curl::easy_message(args.int(0) as i32).map_or(Value::Null, |text| Value::str(&text[..])))
}

fn curl_escape(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    Ok(handle.easy.escape(&args.str(1)).map_or(Value::Bool(false), |text| Value::str(&text[..])))
}

fn curl_unescape(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    Ok(handle.easy.unescape(&args.str(1)).map_or(Value::Bool(false), |text| Value::str(&text[..])))
}

fn curl_pause(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    Ok(Value::Int(i64::from(handle.easy.pause(args.int(1) as i32))))
}

fn curl_upkeep(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    Ok(Value::Bool(handle.saved(handle.easy.upkeep())))
}
