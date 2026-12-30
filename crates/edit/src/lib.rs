//! Line editing and its history by libedit.
//!
//! libedit keeps one editor for the process, so only the thread that asks
//! first is given the [`Editor`].

mod ffi;

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int};
use std::marker::PhantomData;
use std::ptr;
use std::sync::OnceLock;
use std::thread::{self, ThreadId};

/// Asked for the candidates of a word, with where it starts and ends in the
/// line. `None` leaves the completion to libedit, which offers file names.
pub type Completer<'a> = dyn FnMut(&[u8], usize, usize) -> Option<Vec<Vec<u8>>> + 'a;

/// Given each finished line, and `None` at the end of the input.
pub type Handler<'a> = dyn FnMut(Option<Vec<u8>>) + 'a;

/// What the functions libedit calls back reach, while a call into it runs.
#[derive(Clone, Copy, Default)]
struct Hooks {
    completer: Option<*mut Completer<'static>>,
    handler: Option<*mut Handler<'static>>,
    /// The candidates are the matches already: none is left out for not
    /// starting with the word.
    matched: bool,
}

thread_local! {
    static HOOKS: Cell<Hooks> = Cell::default();
    /// Set for a call of [`Editor::read_matched`].
    static MATCHED: Cell<bool> = Cell::default();
    /// The candidates still to hand to libedit.
    static CANDIDATES: RefCell<std::vec::IntoIter<Vec<u8>>> = RefCell::default();
}

/// The process's line editor. It stays on its thread.
#[derive(Clone, Copy)]
pub struct Editor(PhantomData<*const ()>);

/// As C sees the bytes: up to the first NUL.
fn c_string(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

/// The bytes of a C string that may be missing.
///
/// # Safety
/// `text` is null or ends with a NUL.
unsafe fn bytes(text: *const c_char) -> Vec<u8> {
    if text.is_null() {
        return Vec::new();
    }
    unsafe { CStr::from_ptr(text) }.to_bytes().to_vec()
}

/// Runs `call` with the hooks in place for the callbacks.
fn hooked<R>(
    completer: Option<&mut Completer<'_>>,
    handler: Option<&mut Handler<'_>>,
    call: impl FnOnce() -> R,
) -> R {
    // The lifetimes are forgotten only until `call` returns, when the hooks
    // of before are put back.
    let hooks = Hooks {
        completer: completer.map(|f| unsafe {
            std::mem::transmute::<*mut Completer<'_>, *mut Completer<'static>>(f)
        }),
        handler: handler
            .map(|f| unsafe { std::mem::transmute::<*mut Handler<'_>, *mut Handler<'static>>(f) }),
        matched: MATCHED.get(),
    };
    let before = HOOKS.replace(hooks);
    unsafe {
        ffi::rl_attempted_completion_function = hooks.completer.map(|_| complete as ffi::Completion);
    }
    let result = call();
    HOOKS.set(before);
    unsafe {
        ffi::rl_attempted_completion_function = before.completer.map(|_| complete as ffi::Completion);
    }
    result
}

unsafe extern "C" fn complete(text: *const c_char, start: c_int, end: c_int) -> *mut *mut c_char {
    let Some(completer) = HOOKS.get().completer else {
        return ptr::null_mut();
    };
    let word = unsafe { bytes(text) };
    let Some(candidates) = (unsafe { (*completer)(&word, start as usize, end as usize) }) else {
        return ptr::null_mut();
    };
    if candidates.is_empty() {
        // No candidates at all: a list holding the empty word, so that file
        // names are not offered instead.
        let matches = unsafe { libc::calloc(3, size_of::<*mut c_char>()) }.cast::<*mut c_char>();
        if !matches.is_null() {
            unsafe { *matches = libc::strdup(c"".as_ptr()) };
        }
        return matches;
    }
    CANDIDATES.set(candidates.into_iter());
    unsafe { ffi::rl_completion_matches(text, generate) }
}

/// The next candidate that starts with the word, for libedit to free.
unsafe extern "C" fn generate(text: *const c_char, _state: c_int) -> *mut c_char {
    let word = unsafe { bytes(text) };
    let matched = HOOKS.get().matched;
    let found = CANDIDATES.with_borrow_mut(|rest| rest.find(|candidate| matched || candidate.starts_with(&word)));
    match found {
        Some(candidate) => unsafe { libc::strdup(c_string(&candidate).as_ptr()) },
        None => ptr::null_mut(),
    }
}

unsafe extern "C" fn handle(line: *mut c_char) {
    let given = (!line.is_null()).then(|| unsafe { bytes(line) });
    unsafe { libc::free(line.cast()) };
    if let Some(handler) = HOOKS.get().handler {
        unsafe { (*handler)(given) };
    }
}

impl Editor {
    /// The editor, unless another thread has it.
    pub fn get() -> Option<Editor> {
        static OWNER: OnceLock<ThreadId> = OnceLock::new();
        let current = thread::current().id();
        (*OWNER.get_or_init(|| current) == current).then_some(Editor(PhantomData))
    }

    /// One edited line; `None` at the end of the input.
    pub fn read_line(self, prompt: Option<&[u8]>, completer: Option<&mut Completer<'_>>) -> Option<Vec<u8>> {
        let prompt = prompt.map(c_string);
        let prompt = prompt.as_ref().map_or(ptr::null(), |p| p.as_ptr());
        let line = hooked(completer, None, || unsafe { ffi::readline(prompt) });
        if line.is_null() {
            return None;
        }
        let read = unsafe { bytes(line) };
        unsafe { libc::free(line.cast()) };
        Some(read)
    }

    /// As [`Editor::read_line`], with a completer whose candidates are all
    /// matches of the word, however they are written.
    pub fn read_matched(self, prompt: &[u8], completer: &mut Completer<'_>) -> Option<Vec<u8>> {
        MATCHED.set(true);
        let line = self.read_line(Some(prompt), Some(completer));
        MATCHED.set(false);
        line
    }

    /// The character libedit puts after a completed word; 0 for none.
    pub fn set_completion_append(self, character: u8) {
        unsafe { ffi::rl_completion_append_character = character.into() };
    }

    /// Characters that begin a word and stay part of it.
    pub fn set_special_prefixes(self, prefixes: &'static CStr) {
        unsafe { ffi::rl_special_prefixes = prefixes.as_ptr() };
    }

    pub fn add_history(self, line: &[u8]) {
        unsafe { ffi::add_history(c_string(line).as_ptr()) };
    }

    pub fn clear_history(self) {
        unsafe {
            ffi::using_history();
            ffi::clear_history();
        }
    }

    pub fn history(self) -> Vec<Vec<u8>> {
        unsafe {
            ffi::using_history();
            let state = ffi::history_get_history_state();
            if state.is_null() {
                return Vec::new();
            }
            let length = usize::try_from((*state).length).unwrap_or(0);
            libc::free(state.cast());
            if length == 0 {
                return Vec::new();
            }
            let entries = ffi::history_list();
            if entries.is_null() {
                return Vec::new();
            }
            (0..length).map(|i| bytes((**entries.add(i)).line)).collect()
        }
    }

    /// Without a path, the file libedit uses by default.
    pub fn read_history(self, path: Option<&[u8]>) -> bool {
        let path = path.map(c_string);
        let path = path.as_ref().map_or(ptr::null(), |p| p.as_ptr());
        unsafe { ffi::read_history(path) == 0 }
    }

    pub fn write_history(self, path: Option<&[u8]>) -> bool {
        let path = path.map(c_string);
        let path = path.as_ref().map_or(ptr::null(), |p| p.as_ptr());
        unsafe { ffi::write_history(path) == 0 }
    }

    /// Shows the prompt and waits, key by key, for [`Editor::read_key`].
    pub fn install_handler(self, prompt: &[u8]) {
        unsafe { ffi::rl_callback_handler_install(c_string(prompt).as_ptr(), handle) };
    }

    /// Takes one key; a line it finishes goes to `handler`, which may remove
    /// or replace the installed one.
    pub fn read_key(self, handler: &mut Handler<'_>, completer: Option<&mut Completer<'_>>) {
        hooked(completer, Some(handler), || unsafe { ffi::rl_callback_read_char() });
    }

    pub fn remove_handler(self) {
        unsafe { ffi::rl_callback_handler_remove() };
    }

    pub fn redisplay(self) {
        unsafe {
            ffi::using_history();
            ffi::rl_redisplay();
        }
    }

    pub fn on_new_line(self) {
        unsafe { ffi::rl_on_new_line() };
    }

    pub fn line_buffer(self) -> Vec<u8> {
        unsafe { bytes(ffi::rl_line_buffer) }
    }

    /// The copies made here are never freed: libedit may still hold them.
    pub fn set_line_buffer(self, line: &[u8]) {
        unsafe {
            ffi::rl_line_buffer = libc::strdup(c_string(line).as_ptr());
            ffi::rl_end = c_int::try_from(line.len()).unwrap_or(c_int::MAX);
        }
    }

    pub fn point(self) -> i64 {
        unsafe { ffi::rl_point.into() }
    }

    pub fn end(self) -> i64 {
        unsafe { ffi::rl_end.into() }
    }

    pub fn readline_name(self) -> Vec<u8> {
        unsafe { bytes(ffi::rl_readline_name) }
    }

    pub fn set_readline_name(self, name: &[u8]) {
        unsafe { ffi::rl_readline_name = libc::strdup(c_string(name).as_ptr()) };
    }

    pub fn library_version(self) -> Vec<u8> {
        unsafe { bytes(ffi::rl_library_version) }
    }

    pub fn attempted_completion_over(self) -> i64 {
        unsafe { ffi::rl_attempted_completion_over.into() }
    }

    pub fn set_attempted_completion_over(self, value: i64) {
        unsafe { ffi::rl_attempted_completion_over = value as c_int };
    }
}
