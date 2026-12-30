//! Warnings, notices, deprecations and fatal errors: PHP's error levels, the
//! user's error handler, `@` and `error_reporting`.
//!
//! Follows `main/main.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::control::Result;
use crate::ini::Ini;
use crate::interp::Interp;
use blitz_runtime::{Array, Str, Value};
use std::cell::{Cell as Flag, RefCell};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

pub const E_ERROR: i64 = 1;
pub const E_WARNING: i64 = 2;
pub const E_PARSE: i64 = 4;
pub const E_NOTICE: i64 = 8;
pub const E_CORE_ERROR: i64 = 16;
pub const E_CORE_WARNING: i64 = 32;
pub const E_COMPILE_ERROR: i64 = 64;
pub const E_COMPILE_WARNING: i64 = 128;
pub const E_USER_ERROR: i64 = 256;
pub const E_USER_WARNING: i64 = 512;
pub const E_USER_NOTICE: i64 = 1024;
pub const E_RECOVERABLE_ERROR: i64 = 4096;
pub const E_DEPRECATED: i64 = 8192;
pub const E_USER_DEPRECATED: i64 = 16384;
pub const E_ALL: i64 = 30719;

/// Levels `@` cannot silence.
pub(crate) const FATAL: i64 = E_ERROR | E_CORE_ERROR | E_COMPILE_ERROR | E_USER_ERROR | E_RECOVERABLE_ERROR | E_PARSE;

#[derive(Default)]
pub struct ErrorState {
    pub reporting: Flag<i64>,
    /// `set_error_handler`'s stack: the callable and the levels it takes.
    pub handlers: RefCell<Vec<(Value, i64)>>,
    pub exception_handlers: RefCell<Vec<Value>>,
    /// Level, message, file and line, for `error_get_last()`.
    pub last: RefCell<Option<(i64, Str, Str, u32)>>,
    /// The calls that led to the last error, if it was fatal and reported
    /// with them.
    pub last_trace: RefCell<Option<Array>>,
    /// Whether a fatal error has ended the script.
    pub bailed: Flag<bool>,
}

impl ErrorState {
    pub fn init(&self, ini: &Ini) {
        let level = ini.get("error_reporting").filter(|v| !v.is_empty());
        self.reporting.set(level.map_or(E_ALL, |v| crate::ini::parse_quantity(&v)));
    }
}

pub(crate) fn escape_html(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &byte in text {
        match byte {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            _ => out.push(byte),
        }
    }
    out
}

fn label(level: i64) -> &'static str {
    match level {
        E_ERROR | E_CORE_ERROR | E_COMPILE_ERROR | E_USER_ERROR => "Fatal error",
        E_RECOVERABLE_ERROR => "Recoverable fatal error",
        E_WARNING | E_CORE_WARNING | E_COMPILE_WARNING | E_USER_WARNING => "Warning",
        E_PARSE => "Parse error",
        E_NOTICE | E_USER_NOTICE => "Notice",
        E_DEPRECATED | E_USER_DEPRECATED => "Deprecated",
        _ => "Unknown error",
    }
}

impl Interp {
    pub fn warning(&self, message: impl AsRef<[u8]>) -> Result<()> {
        self.diagnose(E_WARNING, message.as_ref())
    }

    pub fn notice(&self, message: impl AsRef<[u8]>) -> Result<()> {
        self.diagnose(E_NOTICE, message.as_ref())
    }

    pub fn deprecated(&self, message: impl AsRef<[u8]>) -> Result<()> {
        self.diagnose(E_DEPRECATED, message.as_ref())
    }

    /// Raises an error that execution continues after. The user's handler may
    /// throw.
    pub fn diagnose(&self, level: i64, message: &[u8]) -> Result<()> {
        let (file, line) = self.location();
        self.diagnose_at(level, message, file, line)
    }

    pub fn diagnose_at(&self, level: i64, message: &[u8], file: Str, line: u32) -> Result<()> {
        let with_arguments = self.ini.get_bool("error_include_args").then(|| self.with_call_arguments(message));
        let message = match &with_arguments {
            Some(Some(changed)) => changed.as_slice(),
            _ => message,
        };
        // PHP never hands compile warnings to the script's handler.
        if level != E_COMPILE_WARNING && self.call_error_handler(level, message, &file, line)? {
            return Ok(());
        }
        self.display_error(level, message, file, line, None);
        Ok(())
    }

    /// Hands a diagnostic to the script's handler; whether it took it.
    /// While it runs no handler is set, so that what goes wrong inside is
    /// displayed unless it sets one of its own (php_error_impl).
    pub(crate) fn call_error_handler(&self, level: i64, message: &[u8], file: &Str, line: u32) -> Result<bool> {
        let handler = self.errors.handlers.borrow().last().cloned();
        let Some((handler, mask)) = handler.filter(|(handler, mask)| mask & level != 0 && !handler.is_null()) else {
            return Ok(false);
        };
        // The place of the handler while it runs.
        let aside = (Value::Null, 0);
        let depth = {
            let mut handlers = self.errors.handlers.borrow_mut();
            if let Some(current) = handlers.last_mut() {
                *current = aside;
            }
            handlers.len()
        };
        let args = vec![
            Value::Int(level),
            Value::str(message),
            Value::String(file.clone()),
            Value::Int(i64::from(line)),
        ];
        let result = self.call_value(&handler, args);
        // One the handler set and left there stays instead.
        let mut handlers = self.errors.handlers.borrow_mut();
        let none_set = handlers.len() == depth && matches!(handlers.last(), Some((Value::Null, 0)));
        // What is not kept is destroyed with the list free: a destructor may
        // set a handler.
        let unused = match handlers.last_mut() {
            Some(current) if none_set => std::mem::replace(current, (handler, mask)),
            _ => (handler, mask),
        };
        drop(handlers);
        drop(unused);
        Ok(!matches!(result?, Value::Bool(false)))
    }

    /// `error_include_args`: what a function says starts with the call as a
    /// trace would show it, not with `name()` (`php_verror`).
    fn with_call_arguments(&self, message: &[u8]) -> Option<Vec<u8>> {
        let calls = self.trace_array(false);
        let Value::Array(call) = calls.values().next()? else { return None };
        let mut name = Vec::new();
        for part in ["class", "type", "function"] {
            if let Some(Value::String(part)) = call.get_str(part) {
                name.extend_from_slice(&part);
            }
        }
        let rest = message.strip_prefix(name.as_slice())?.strip_prefix(b"()")?;
        let Some(Value::Array(arguments)) = call.get_str("args") else { return None };
        name.push(b'(');
        for (i, (_, argument)) in arguments.iter().enumerate() {
            if i > 0 {
                name.extend_from_slice(b", ");
            }
            self.trace_argument(&mut name, &argument.get());
        }
        name.push(b')');
        name.extend_from_slice(rest);
        Some(name)
    }

    /// Keeps what compiling or linking reports until the code is declared, as
    /// PHP does: the error handler runs only once there is something it can
    /// use (zend_emit_recorded_errors in zend.c).
    pub(crate) fn delay_diagnostic(&self, level: i64, message: &[u8]) {
        let (file, line) = self.location();
        self.delayed_diagnostics.borrow_mut().push((level, message.to_vec(), file, line));
    }

    /// Hands on what was delayed. The handler may throw: the rest is dropped.
    pub(crate) fn emit_delayed_diagnostics(&self) -> Result<()> {
        let delayed = self.delayed_diagnostics.take();
        for (level, message, file, line) in delayed {
            self.diagnose_at(level, &message, file, line)?;
        }
        Ok(())
    }

    /// Before a fatal error the handler is not asked: what was delayed is
    /// shown as it is.
    fn show_delayed_diagnostics(&self) {
        let delayed = self.delayed_diagnostics.take();
        for (level, message, file, line) in delayed {
            self.display_error(level, &message, file, line, None);
        }
    }

    /// Keeps, logs and shows an error that no handler took (`php_error_cb`).
    /// A fatal error may come with the calls it happened in, as an array and
    /// as the text that follows the line number.
    fn display_error(&self, level: i64, message: &[u8], file: Str, line: u32, trace: Option<(Array, Vec<u8>)>) {
        // `ignore_repeated_errors`, as `php_error_cb`: the last message shown
        // is not shown again.
        if self.ini.get_bool("ignore_repeated_errors") {
            let repeated = self.errors.last.borrow().as_ref().is_some_and(|(_, last, last_file, last_line)| {
                last.as_slice() == message
                    && (self.ini.get_bool("ignore_repeated_source") || (*last_line == line && *last_file == file))
            });
            if repeated {
                return;
            }
        }
        let (calls, trace) = match trace {
            Some((calls, trace)) => (Some(calls), trace),
            None => (None, Vec::new()),
        };
        *self.errors.last_trace.borrow_mut() = calls;
        *self.errors.last.borrow_mut() = Some((level, std::rc::Rc::new(message.to_vec()), file.clone(), line));
        // A web server says a script failed if nothing of it has gone out.
        if FATAL & level != 0 {
            self.fail_response(&self.ini.get("display_errors").unwrap_or_default());
        }
        if self.errors.reporting.get() & level == 0 {
            return;
        }
        let display = self.ini.get("display_errors").unwrap_or_default();
        let to_stderr = display.eq_ignore_ascii_case(b"stderr");
        let log = self.ini.get_bool("log_errors");
        let mut text = Vec::new();
        text.extend_from_slice(label(level).as_bytes());
        text.extend_from_slice(b": ");
        text.extend_from_slice(message);
        text.extend_from_slice(b" in ");
        text.extend_from_slice(&file);
        text.extend_from_slice(format!(" on line {line}").as_bytes());
        text.extend_from_slice(&trace);
        if log {
            // The log takes two spaces after the label.
            let log_line = [b"PHP ".as_slice(), label(level).as_bytes(), b":  ", &text[label(level).len() + 2..]].concat();
            let _ = self.write_log(&log_line);
        }
        if !to_stderr && !crate::ini::parse_bool(&display) {
            return;
        }
        if self.ini.get_bool("xmlrpc_errors") {
            // As `php_error_cb` of main.c writes it: nothing is escaped.
            let code = self.ini.get_int("xmlrpc_error_number");
            let shown = [
                format!("<?xml version=\"1.0\"?><methodResponse><fault><value><struct><member><name>faultCode</name><value><int>{code}</int></value></member><member><name>faultString</name><value><string>{}:", label(level)).as_bytes(),
                message,
                b" in ",
                &file,
                format!(" on line {line}").as_bytes(),
                &trace,
                b"</string></value></member></struct></value></fault></methodResponse>",
            ]
            .concat();
            let _ = self.echo(&shown);
        } else if self.ini.get_bool("html_errors") {
            // An E_ERROR shown as HTML has no trace; the others do.
            let trace = if level == E_ERROR { b"".as_slice() } else { &trace };
            let shown = self.html_error(level, message, &file, line, trace);
            let _ = self.echo(&shown);
        } else if to_stderr && self.sapi != crate::web::Sapi::CliServer {
            // Nothing is put before or after what goes to standard error.
            text.push(b'\n');
            let _ = std::io::stderr().write_all(&text);
        } else {
            let mut shown = self.ini.get("error_prepend_string").unwrap_or_default();
            shown.push(b'\n');
            shown.extend_from_slice(&text);
            shown.push(b'\n');
            shown.extend(self.ini.get("error_append_string").unwrap_or_default());
            // A fatal error inside a handler must still be printed.
            let _ = self.echo(&shown);
        }
    }

    /// A line for the log: appended with its time to the file `error_log`
    /// names, or else handed to the server's log. False if it cannot be
    /// written.
    pub(crate) fn write_log(&self, message: &[u8]) -> Result<bool> {
        let target = self.ini.get("error_log").unwrap_or_default();
        if target.is_empty() || &target[..] == b"syslog" {
            self.log_message(message);
            return Ok(true);
        }
        // A NUL byte is written out.
        let message = message.split(|byte| *byte == 0).collect::<Vec<_>>().join(&b"\\0"[..]);
        let now = self.call_value(&Value::from("date"), vec![Value::from("d-M-Y H:i:s e")])?;
        let line = [b"[".as_slice(), &self.to_string(&now)?, b"] ", &message, b"\n"].concat();
        let mode = u32::try_from(self.ini.get_int("error_log_mode")).ok().filter(|mode| *mode <= 0o7777).unwrap_or(0o644);
        let written = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(mode)
            .open(crate::include::os_path(&target))
            .and_then(|mut file| file.write_all(&line));
        Ok(written.is_ok())
    }

    /// The status 500 of a fatal error that is not shown.
    fn fail_response(&self, display: &[u8]) {
        let unsent = !self.output.sent.get() && self.output.response_code.get() == 200;
        if self.sapi.is_web() && unsent && !crate::ini::parse_bool(display) {
            crate::web::response::set_status(self, 500);
            self.output.status_line.replace(Some(b"HTTP/1.0 500 Internal Server Error".to_vec()));
        }
    }

    /// The message as `html_errors` shows it.
    fn html_error(&self, level: i64, message: &[u8], file: &[u8], line: u32, trace: &[u8]) -> Vec<u8> {
        // PHP escapes what its functions report, and every fatal error.
        let origin = self.reporting_function();
        let escape = origin.is_some() || level == E_ERROR || level == E_PARSE;
        let mut message = if escape { escape_html(message) } else { message.to_vec() };
        if let Some(origin) = origin
            && let Some(linked) = self.with_docref(&origin, &message)
        {
            message = linked;
        }
        let prepend = self.ini.get("error_prepend_string").unwrap_or_default();
        let append = self.ini.get("error_append_string").unwrap_or_default();
        [
            prepend.as_slice(),
            format!("<br />\n<b>{}</b>:  ", label(level)).as_bytes(),
            &message,
            b" in <b>",
            file,
            format!("</b> on line <b>{line}</b><br />").as_bytes(),
            trace,
            b"\n",
            &append,
        ]
        .concat()
    }

    /// The built-in function or `include` at work, which what is reported
    /// starts with.
    fn reporting_function(&self) -> Option<Vec<u8>> {
        let stack = self.stack.borrow();
        let entry = stack.last()?;
        let name = entry.function.as_slice();
        let include = matches!(name, b"include" | b"include_once" | b"require" | b"require_once");
        if !include && (!entry.internal || matches!(name, b"trigger_error" | b"user_error")) {
            return None;
        }
        Some(match &entry.class {
            Some((class, _)) => [class.as_slice(), b"::", name].concat(),
            None => name.to_vec(),
        })
    }

    /// With `docref_root` set, a link to the function's page follows its name
    /// (`php_verror`).
    fn with_docref(&self, origin: &[u8], message: &[u8]) -> Option<Vec<u8>> {
        let root = self.ini.get("docref_root").filter(|root| !root.is_empty())?;
        if !message.strip_prefix(origin)?.starts_with(b"(") {
            return None;
        }
        let end = message.windows(3).position(|part| part == b"): ")? + 1;
        let mut page = match origin.windows(2).position(|part| part == b"::") {
            Some(at) => [&origin[..at], b".", &origin[at + 2..]].concat(),
            None => {
                let name = &origin[origin.iter().take_while(|&&byte| byte == b'_').count()..];
                [b"function.".as_slice(), name].concat()
            }
        };
        page.make_ascii_lowercase();
        page.iter_mut().filter(|byte| **byte == b'_').for_each(|byte| *byte = b'-');
        page.extend(self.ini.get("docref_ext").unwrap_or_default());
        let link = [b" [<a href='".as_slice(), &root, &page, b"'>", &page, b"</a>]"].concat();
        Some([&message[..end], &link, &message[end..]].concat())
    }

    /// Prints a fatal error (no handler can take it) and marks the script as
    /// failed.
    pub fn report_fatal(&self, level: i64, message: &[u8]) {
        let (file, line) = self.location();
        self.report_fatal_at(level, message, file, line);
        // No destructor runs after it (zend_objects_store_mark_destructed).
        self.errors.bailed.set(true);
        for object in self.objects.live_objects() {
            object.disable_destructor();
        }
    }

    pub fn report_fatal_at(&self, level: i64, message: &[u8], file: Str, line: u32) {
        if self.catch_link_error(message, &file, line) {
            return;
        }
        self.show_delayed_diagnostics();
        let mut trace = None;
        if level != E_PARSE && self.ini.get_bool("fatal_error_backtraces") {
            let calls = self.trace_array(false);
            let text = self.trace_as_string(&calls).unwrap_or_default();
            trace = Some((calls, [b"\nStack trace:\n".as_slice(), &text].concat()));
        }
        self.display_error(level, message, file, line, trace);
        self.exit_status.set(255);
    }

    /// Runs `action` with only fatal errors reported (the `@` operator).
    pub fn silenced<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        let saved = self.quiet_reporting();
        let result = action();
        self.restore_reporting(saved);
        result
    }

    /// Runs `action` silenced, and keeps what it warns about from
    /// `error_get_last()` too.
    #[cfg(feature = "soap")]
    pub(crate) fn discarding<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        let last = self.errors.last.borrow().clone();
        let result = self.silenced(action);
        drop(self.errors.last.replace(last));
        result
    }

    /// Starts `@`: only fatal errors are reported. Gives the level before.
    pub fn quiet_reporting(&self) -> i64 {
        let saved = self.errors.reporting.get();
        self.errors.reporting.set(saved & FATAL);
        saved
    }

    pub fn restore_reporting(&self, saved: i64) {
        // A call to error_reporting() inside is kept, unless it too asked for
        // nothing but fatal errors.
        let only_fatal = |level: i64| level & !FATAL == 0;
        if only_fatal(self.errors.reporting.get()) && !only_fatal(saved) {
            self.errors.reporting.set(saved);
        }
    }
}
