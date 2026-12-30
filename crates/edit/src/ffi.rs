//! The declarations of libedit's readline interface (editline/readline.h),
//! linked against the system's libedit.so.2.

use std::ffi::{c_char, c_int, c_void};

#[repr(C)]
pub struct HistEntry {
    pub line: *const c_char,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct HistoryState {
    pub length: c_int,
}

pub type LineHandler = unsafe extern "C" fn(*mut c_char);
pub type Generator = unsafe extern "C" fn(*const c_char, c_int) -> *mut c_char;
pub type Completion = unsafe extern "C" fn(*const c_char, c_int, c_int) -> *mut *mut c_char;

#[link(name = "libedit.so.2", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn readline(prompt: *const c_char) -> *mut c_char;
    pub fn add_history(line: *const c_char) -> c_int;
    pub fn clear_history();
    pub fn using_history();
    pub fn history_get_history_state() -> *mut HistoryState;
    pub fn history_list() -> *mut *mut HistEntry;
    pub fn read_history(path: *const c_char) -> c_int;
    pub fn write_history(path: *const c_char) -> c_int;
    pub fn rl_callback_handler_install(prompt: *const c_char, handler: LineHandler);
    pub fn rl_callback_read_char();
    pub fn rl_callback_handler_remove();
    pub fn rl_redisplay();
    pub fn rl_on_new_line() -> c_int;
    pub fn rl_completion_matches(text: *const c_char, generator: Generator) -> *mut *mut c_char;

    pub static mut rl_line_buffer: *mut c_char;
    pub static mut rl_point: c_int;
    pub static mut rl_end: c_int;
    pub static mut rl_readline_name: *const c_char;
    pub static mut rl_library_version: *const c_char;
    pub static mut rl_attempted_completion_over: c_int;
    pub static mut rl_completion_append_character: c_int;
    pub static mut rl_special_prefixes: *const c_char;
    pub static mut rl_attempted_completion_function: Option<Completion>;
}
