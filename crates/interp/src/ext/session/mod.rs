//! The session extension: `$_SESSION`, the `files` and user save handlers and
//! the session cookie. What a request's session is lives in [`Session`], kept
//! with the interpreter.
//
// A close port of `ext/session` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Sascha Schumann, Andrei Zmievski,
// Arpad Ray and others.

mod files;
mod functions;
mod headers;
mod save_handler;
mod serializers;
mod settings;
mod upload;
mod user;

pub use settings::{alter, defaults, is_setting, settable};
pub(crate) use upload::{Part, Upload, uploaded};

use crate::builtin::{Builtin, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Str, Value};
use indexmap::IndexMap;
use std::cell::{Cell as Flag, RefCell};
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("session.php");

const DISABLED: i64 = 0;
const NONE: i64 = 1;
const ACTIVE: i64 = 2;

/// The name messages have while the request starts and ends.
const AT_STARTUP: &str = "PHP Request Startup";
const AT_SHUTDOWN: &str = "PHP Request Shutdown";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Module {
    Files,
    User,
}

impl Module {
    fn named(name: &[u8]) -> Option<Module> {
        if name.eq_ignore_ascii_case(b"files") {
            Some(Module::Files)
        } else if name.eq_ignore_ascii_case(b"user") {
            Some(Module::User)
        } else {
            None
        }
    }

    fn name(self) -> &'static str {
        match self {
            Module::Files => "files",
            Module::User => "user",
        }
    }
}

/// The state of one request's session.
#[derive(Default)]
struct Session {
    /// The URL rewriter's settings the script changed.
    altered: RefCell<Vec<String>>,
    active: Flag<bool>,
    id: RefCell<Option<Str>>,
    /// What `$_SESSION` refers to; the same storage for the whole request.
    vars: RefCell<Option<Cell>>,
    /// Set while the session holds `vars`, from the start until the session is
    /// destroyed.
    tracked: Flag<bool>,
    /// The data as read, for `session.lazy_write`.
    read: RefCell<Option<Str>>,
    send_cookie: Flag<bool>,
    /// The upload progress is being written, before the script runs
    /// (`PS(in_rfc1867_update)`).
    updating: Flag<bool>,
    define_sid: Flag<bool>,
    /// Where the session was started, for messages.
    started: RefCell<Option<(Str, u32)>>,
    /// The handler `SessionHandler` passes its calls to.
    default_module: Flag<Option<Module>>,
    files: RefCell<Option<files::Files>>,
    user: user::User,
    /// Where `session_set_save_handler` put its function among the shutdown
    /// functions.
    shutdown_entry: Flag<Option<usize>>,
    /// The parts of an uploading request and the length of its body.
    uploads: RefCell<Option<(Vec<Part>, usize)>>,
}

pub fn register(table: &mut Table) {
    functions::register(table);
    save_handler::register(table);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    save_handler::methods(table);
}

/// What happens before the script runs: the variable is set up and
/// `session.auto_start` obeyed.
pub fn start_request(interp: &Interp) -> Result<()> {
    let session = interp.state::<Session>();
    let fresh = || {
        let cell = Value::Uninit.cell();
        *session.vars.borrow_mut() = Some(cell.clone());
        interp.globals.borrow_mut().insert(b"_SESSION".to_vec(), cell);
    };
    fresh();
    settings::check_startup(interp)?;
    if upload::record(interp)? {
        fresh();
    }
    if interp.ini.get_bool("session.auto_start") && session.status(interp) == NONE {
        start(interp, AT_STARTUP)?;
    }
    Ok(())
}

/// The end of the request: an open session is written.
pub fn end_request(interp: &Interp) -> Result<()> {
    interp.outside_script();
    let session = interp.state::<Session>();
    // Reported before the handler is closed, which may have more to say.
    if let Err(Unwind::Throw(exception)) = flush(interp, AT_SHUTDOWN, true) {
        interp.uncaught(exception);
        interp.outside_script();
    }
    let forgotten = forget(interp, AT_SHUTDOWN);
    session.user.release();
    forgotten?;
    settings::restore(interp)
}

fn warn(interp: &Interp, at: &str, message: impl AsRef<[u8]>) -> Result<()> {
    interp.warning([at.as_bytes(), b": ", message.as_ref()].concat())
}

/// "(sent from FILE on line N)" after a message about headers.
fn warn_sent(interp: &Interp, at: &str, message: &str) -> Result<()> {
    let started = interp.output.started.borrow().clone().filter(|_| interp.output.sent.get());
    match started {
        Some((file, line)) => {
            let file = String::from_utf8_lossy(&file);
            warn(interp, at, format!("{message} (sent from {file} on line {line})"))
        }
        None => warn(interp, at, message),
    }
}

fn headers_sent(interp: &Interp) -> bool {
    interp.output.sent.get()
}

impl Session {
    fn module(&self, interp: &Interp) -> Option<Module> {
        Module::named(&interp.ini.get("session.save_handler").unwrap_or_default())
    }

    fn status(&self, interp: &Interp) -> i64 {
        if self.active.get() {
            ACTIVE
        } else if self.module(interp).is_none() || serializers::current(interp).is_none() {
            DISABLED
        } else {
            NONE
        }
    }

    /// The notice or warning that a session is already active.
    fn already_started(&self, interp: &Interp, at: &str, message: &str, notice: bool) -> Result<()> {
        let started = self.started.borrow().clone();
        let text = match started {
            Some((file, line)) => {
                let file = String::from_utf8_lossy(&file);
                format!("{at}: {message} (started from {file} on line {line})")
            }
            None if interp.ini.get_bool("session.auto_start") => {
                format!("{at}: {message} (session started automatically)")
            }
            None => format!("{at}: {message}"),
        };
        if notice { interp.notice(text) } else { interp.warning(text) }
    }

    /// Whether a save handler has been opened and not closed.
    fn opened(&self) -> bool {
        self.files.borrow().is_some() || self.user.is_open()
    }

    fn vars(&self) -> Cell {
        self.vars.borrow().clone().unwrap_or_else(|| Value::Null.cell())
    }

    /// The array in `$_SESSION`, if the session holds one.
    fn array(&self) -> Option<Rc<Array>> {
        if !self.tracked.get() {
            return None;
        }
        match &*self.vars().borrow() {
            Value::Array(array) => Some(array.clone()),
            _ => None,
        }
    }

    /// Makes `$_SESSION` an empty array again.
    fn track(&self, interp: &Interp) {
        let cell = self.vars();
        let old = cell.replace(Value::array(Array::new()));
        drop(old);
        self.tracked.set(true);
        let same = interp.globals.borrow().get(b"_SESSION".as_slice()).is_some_and(|held| Rc::ptr_eq(held, &cell));
        if !same {
            interp.globals.borrow_mut().insert(b"_SESSION".to_vec(), cell);
            interp.globals_changes.set(interp.globals_changes.get() + 1);
        }
    }

    fn id_text(&self) -> Str {
        self.id.borrow().clone().unwrap_or_default()
    }

    fn save_path(&self, interp: &Interp) -> String {
        String::from_utf8_lossy(&interp.ini.get("session.save_path").unwrap_or_default()).into_owned()
    }
}

/// A save handler's call, whichever handler it is.
fn open(interp: &Interp, module: Module, at: &str, path: &[u8], name: &[u8]) -> Result<bool> {
    match module {
        Module::Files => files::open(interp, at, path),
        Module::User => user::open(interp, path, name),
    }
}

fn close(interp: &Interp, module: Module, at: &str) -> Result<bool> {
    match module {
        Module::Files => Ok(files::close(interp)),
        Module::User => user::close(interp, at),
    }
}

fn read(interp: &Interp, module: Module, at: &str, id: &Str) -> Result<Option<Str>> {
    match module {
        Module::Files => files::read(interp, at, id),
        Module::User => user::read(interp, at, id),
    }
}

fn write(interp: &Interp, module: Module, at: &str, id: &Str, data: &Str) -> Result<bool> {
    match module {
        Module::Files => files::write(interp, at, id, data),
        Module::User => user::write(interp, at, id, data),
    }
}

fn update_timestamp(interp: &Interp, module: Module, at: &str, id: &Str, data: &Str) -> Result<bool> {
    match module {
        Module::Files => files::update_timestamp(interp, at, id, data),
        Module::User => user::update_timestamp(interp, at, id, data),
    }
}

fn destroy(interp: &Interp, module: Module, at: &str, id: &Str) -> Result<bool> {
    match module {
        Module::Files => files::destroy(interp, id),
        Module::User => user::destroy(interp, at, id),
    }
}

/// The number of sessions removed, or -1.
fn collect(interp: &Interp, module: Module, at: &str, lifetime: i64) -> Result<i64> {
    match module {
        Module::Files => files::gc(interp, at, lifetime),
        Module::User => user::gc(interp, at, lifetime),
    }
}

/// `None` when no identifier could be made.
fn create_sid(interp: &Interp, module: Module, at: &str) -> Result<Option<Str>> {
    match module {
        Module::Files => Ok(files::create_sid(interp)),
        Module::User => user::create_sid(interp, at),
    }
}

/// Whether a session of this identifier exists.
fn validate_sid(interp: &Interp, module: Module, at: &str, id: &Str) -> Result<bool> {
    match module {
        Module::Files => Ok(files::exists(interp, id)),
        Module::User => user::validate_sid(interp, at, id),
    }
}

/// A random identifier of the configured length and alphabet.
fn random_id(interp: &Interp) -> Str {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ,-";
    let length = interp.ini.get_int("session.sid_length").clamp(22, 256) as usize;
    let bits = interp.ini.get_int("session.sid_bits_per_character").clamp(4, 6) as u32;
    let mut random = vec![0u8; length];
    // Without randomness from the system there is nothing safe to give.
    getrandom::fill(&mut random).expect("the system gives random bytes");
    let mut input = random.into_iter();
    let (mut word, mut have) = (0u32, 0);
    let id = (0..length)
        .map(|_| {
            if have < bits {
                word |= u32::from(input.next().unwrap_or(0)) << have;
                have += 8;
            }
            let character = ALPHABET[(word & ((1 << bits) - 1)) as usize];
            word >>= bits;
            have -= bits;
            character
        })
        .collect();
    Rc::new(id)
}

/// Collects old sessions, always or by the configured chance.
fn gc(interp: &Interp, at: &str, immediate: bool) -> Result<i64> {
    let session = interp.state::<Session>();
    let Some(module) = session.module(interp).filter(|_| session.opened()) else {
        return Ok(-1);
    };
    let mut wanted = immediate;
    let probability = interp.ini.get_int("session.gc_probability");
    if !wanted && probability > 0 {
        let divisor = interp.ini.get_int("session.gc_divisor").max(1);
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).expect("the system gives random bytes");
        wanted = ((u64::from_ne_bytes(random) % divisor as u64) as i64) < probability;
    }
    if !wanted {
        return Ok(-1);
    }
    collect(interp, module, at, interp.ini.get_int("session.gc_maxlifetime"))
}

/// Opens the handler, settles the identifier and reads the data.
fn initialize(interp: &Interp, at: &str) -> Result<bool> {
    let session = interp.state::<Session>();
    let result = read_session(interp, at);
    // After an exception no handler is called again.
    if result.is_err() {
        session.active.set(false);
    }
    result
}

fn read_session(interp: &Interp, at: &str) -> Result<bool> {
    let session = interp.state::<Session>();
    session.active.set(true);
    let Some(module) = session.module(interp) else {
        session.active.set(false);
        warn(interp, at, "No storage module chosen - failed to initialize session")?;
        return Ok(false);
    };
    let path = interp.ini.get("session.save_path").unwrap_or_default();
    let name = interp.ini.get("session.name").unwrap_or_default();
    let failure = |what: &str| format!("{what}: {} (path: {})", module.name(), session.save_path(interp));
    if !open(interp, module, at, &path, &name)? {
        abort(interp, at)?;
        warn(interp, at, failure("Failed to initialize storage module"))?;
        return Ok(false);
    }

    let id = session.id.borrow().clone().filter(|id| !id.is_empty() && id[0] != 0);
    let replace = match &id {
        None => true,
        Some(id) => interp.ini.get_bool("session.use_strict_mode") && !validate_sid(interp, module, at, id)?,
    };
    if replace {
        session.id.borrow_mut().take();
        let Some(id) = create_sid(interp, module, at)? else {
            abort(interp, at)?;
            return Err(interp.error(failure("Failed to create session ID")));
        };
        *session.id.borrow_mut() = Some(id);
        if interp.ini.get_bool("session.use_cookies") {
            session.send_cookie.set(true);
        }
    }

    if !headers::reset_id(interp, at)? {
        abort(interp, at)?;
        return Ok(false);
    }

    session.track(interp);
    let Some(data) = read(interp, module, at, &session.id_text())? else {
        abort(interp, at)?;
        warn(interp, at, failure("Failed to read session data"))?;
        return Ok(false);
    };
    // Only after reading, so that the session being read is not collected.
    gc(interp, at, false)?;

    let lazy = interp.ini.get_bool("session.lazy_write");
    *session.read.borrow_mut() = lazy.then(|| data.clone());
    serializers::decode(interp, at, &data)?;

    // Nothing to tell when no code of the script is running.
    *session.started.borrow_mut() = Some(interp.location()).filter(|&(_, line)| line > 0);
    Ok(true)
}

/// `php_session_start`: finds the identifier the client sent, then reads.
fn start(interp: &Interp, at: &str) -> Result<bool> {
    let session = interp.state::<Session>();
    if session.active.get() {
        session.already_started(interp, at, "Ignoring session_start() because a session has already been started", true)?;
        return Ok(false);
    }
    if session.module(interp).is_none() {
        let value = interp.ini.get("session.save_handler").unwrap_or_default();
        let value = String::from_utf8_lossy(&value);
        warn(interp, at, format!("Cannot find session save handler \"{value}\" - session startup failed"))?;
        return Ok(false);
    }
    if serializers::current(interp).is_none() {
        let value = interp.ini.get("session.serialize_handler").unwrap_or_default();
        let value = String::from_utf8_lossy(&value);
        warn(interp, at, format!("Cannot find session serialization handler \"{value}\" - session startup failed"))?;
        return Ok(false);
    }
    let use_cookies = interp.ini.get_bool("session.use_cookies");
    let only_cookies = interp.ini.get_bool("session.use_only_cookies");
    session.define_sid.set(!only_cookies);
    session.send_cookie.set(use_cookies || only_cookies);

    if session.id.borrow().is_none() {
        if use_cookies && find_id(interp, b"_COOKIE") {
            session.send_cookie.set(false);
            session.define_sid.set(false);
        }
        if !only_cookies {
            for global in [b"_GET".as_slice(), b"_POST"] {
                if session.id.borrow().is_none() {
                    find_id(interp, global);
                }
            }
            if from_elsewhere(interp) {
                session.id.borrow_mut().take();
            }
        }
    }

    // The identifier may end up in a page.
    let unsafe_id = session.id.borrow().as_ref().is_some_and(|id| id.iter().any(|b| b"\r\n\t <>'\"\\".contains(b)));
    if unsafe_id {
        session.id.borrow_mut().take();
    }

    let started = initialize(interp, at).and_then(|read| Ok(read && headers::cache_limiter(interp, at)?));
    if !matches!(started, Ok(true)) {
        session.active.set(false);
        session.id.borrow_mut().take();
    }
    started
}

pub(crate) fn global_entry(interp: &Interp, global: &[u8], name: &[u8]) -> Option<Value> {
    let cell = interp.globals.borrow().get(global)?.clone();
    let value = cell.borrow();
    match &*value {
        Value::Array(array) => array.get(&blitz_runtime::Key::from_bytes(name)),
        _ => None,
    }
}

/// Takes the identifier from a request variable named like the session.
/// Returns whether the variable is there.
fn find_id(interp: &Interp, global: &[u8]) -> bool {
    let name = interp.ini.get("session.name").unwrap_or_default();
    let Some(value) = global_entry(interp, global, &name) else {
        return false;
    };
    let session = interp.state::<Session>();
    match value {
        Value::String(id) => {
            *session.id.borrow_mut() = Some(id);
            session.send_cookie.set(false);
        }
        _ => session.send_cookie.set(true),
    }
    true
}

/// `session.referer_check`: the request came from a page without the text.
fn from_elsewhere(interp: &Interp) -> bool {
    let wanted = interp.ini.get("session.referer_check").unwrap_or_default();
    if wanted.is_empty() || interp.state::<Session>().id.borrow().is_none() {
        return false;
    }
    match global_entry(interp, b"_SERVER", b"HTTP_REFERER") {
        Some(Value::String(referer)) if !referer.is_empty() => !referer.windows(wanted.len()).any(|w| w == wanted),
        _ => false,
    }
}

/// Writes (if asked to) and closes the active session.
fn flush(interp: &Interp, at: &str, save: bool) -> Result<bool> {
    let session = interp.state::<Session>();
    if !session.active.get() {
        return Ok(false);
    }
    let result = save_and_close(interp, at, save);
    session.active.set(false);
    result.map(|()| true)
}

fn save_and_close(interp: &Interp, at: &str, save: bool) -> Result<()> {
    let session = interp.state::<Session>();
    let Some(module) = session.module(interp) else {
        return Ok(());
    };
    if save && session.array().is_some() {
        let mut written = false;
        let mut handler = "write";
        if session.opened() {
            let data = serializers::encode(interp, at);
            // The files handler is closed even when writing a value threw.
            if data.is_err() && module == Module::Files {
                close(interp, module, at)?;
            }
            let Some(data) = data? else {
                close(interp, module, at)?;
                return Ok(());
            };
            let data: Str = Rc::new(data);
            let unchanged = session.read.borrow().as_ref() == Some(&data);
            let id = session.id_text();
            written = if interp.ini.get_bool("session.lazy_write") && unchanged {
                if session.user.has(user::UPDATE_TIMESTAMP) {
                    handler = "update_timestamp";
                }
                update_timestamp(interp, module, at, &id, &data)?
            } else {
                write(interp, module, at, &id, &data)?
            };
        }
        if !written {
            let path = session.save_path(interp);
            if session.user.is_open() {
                let called = session.user.callable_name(interp, handler)?;
                warn(interp, at, format!("Failed to write session data using user defined save handler. (session.save_path: {path}, handler: {called})"))?;
            } else {
                let module = module.name();
                warn(interp, at, format!("Failed to write session data ({module}). Please verify that the current setting of session.save_path is correct ({path})"))?;
            }
        }
    }
    if session.opened() {
        close(interp, module, at)?;
    }
    Ok(())
}

/// Closes the active session without writing it.
fn abort(interp: &Interp, at: &str) -> Result<bool> {
    let session = interp.state::<Session>();
    if !session.active.get() {
        return Ok(false);
    }
    let closed = match session.module(interp).filter(|_| session.opened()) {
        Some(module) => close(interp, module, at).map(|_| ()),
        None => Ok(()),
    };
    session.active.set(false);
    closed.map(|()| true)
}

/// Lets go of everything about the current session.
fn forget(interp: &Interp, at: &str) -> Result<()> {
    let session = interp.state::<Session>();
    session.tracked.set(false);
    let closed = match session.module(interp).filter(|_| session.opened()) {
        Some(module) => close(interp, module, at).map(|_| ()),
        None => Ok(()),
    };
    session.id.borrow_mut().take();
    session.read.borrow_mut().take();
    session.started.borrow_mut().take();
    session.active.set(false);
    session.define_sid.set(true);
    session.user.reset();
    closed
}

/// `session_destroy`
fn destroy_session(interp: &Interp, at: &str) -> Result<bool> {
    let session = interp.state::<Session>();
    if !session.active.get() {
        warn(interp, at, "Trying to destroy uninitialized session")?;
        return Ok(false);
    }
    let mut destroyed = true;
    let id = session.id.borrow().clone();
    if let (Some(module), Some(id)) = (session.module(interp), id) {
        match destroy(interp, module, at, &id) {
            Ok(true) => {}
            Ok(false) => {
                destroyed = false;
                warn(interp, at, "Session object destruction failed")?;
            }
            Err(thrown) => {
                session.active.set(false);
                return Err(thrown);
            }
        }
    }
    forget(interp, at)?;
    Ok(destroyed)
}
