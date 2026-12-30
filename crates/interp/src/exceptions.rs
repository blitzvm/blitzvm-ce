//! Throwing, traces and what happens to an exception nothing catches.
//!
//! Follows `Zend/zend_exceptions.c` and `Zend/zend_smart_str.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::Args;
use crate::call::Function;
use crate::compile::attributes::has_attribute;
use crate::control::{Result, Unwind};
use crate::errors::E_ERROR;
use crate::interp::{Interp, StackEntry};
use blitz_runtime::object::mangle;
use blitz_runtime::Slot;
use blitz_runtime::{convert, Array, Key, Object, Value};

impl Interp {
    /// Raises an instance of a built-in exception class.
    pub fn throw_new(&self, class: &str, message: impl AsRef<[u8]>) -> Unwind {
        let made = self.require_class(class.as_bytes()).and_then(|class| self.instantiate(&class));
        match made {
            Ok(object) => {
                self.set_throwable_property(&object, "message", Value::str(message.as_ref()));
                Unwind::Throw(object)
            }
            Err(e) => e,
        }
    }

    pub fn error(&self, message: impl AsRef<[u8]>) -> Unwind {
        self.throw_new("Error", message)
    }

    pub fn type_error(&self, message: impl AsRef<[u8]>) -> Unwind {
        self.throw_new("TypeError", message)
    }

    pub fn value_error(&self, message: impl AsRef<[u8]>) -> Unwind {
        self.throw_new("ValueError", message)
    }

    /// The `ValueError` "fn(): Argument #N ($name) ..." about one argument.
    pub fn argument_value_error(&self, args: &Args, index: usize, text: &str) -> Unwind {
        let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
        self.value_error(format!("{}(): Argument #{} (${parameter}) {text}", args.function.name, index + 1))
    }

    pub fn argument_count_error(&self, message: impl AsRef<[u8]>) -> Unwind {
        self.throw_new("ArgumentCountError", message)
    }

    /// `throw $value`
    pub fn throw_value(&self, value: Value) -> Unwind {
        match value {
            Value::Object(object) if self.instance_of_name(object.class_id(), b"Throwable") => Unwind::Throw(object),
            Value::Object(_) => self.error("Cannot throw objects that do not implement Throwable"),
            _ => self.error("Can only throw objects"),
        }
    }

    /// The key of a property of `Exception` or `Error`, whose private ones
    /// belong to the base class.
    fn throwable_key(&self, object: &Object, name: &str) -> Key {
        let base = if self.instance_of_name(object.class_id(), b"Exception") { "Exception" } else { "Error" };
        if let "string" | "trace" | "previous" = name {
            return Key::from_bytes(&mangle(name.as_bytes(), Some(base.as_bytes())));
        }
        // A class that declares one of the protected properties `public` keeps
        // it under its plain name.
        let protected = Key::from_bytes(&mangle(name.as_bytes(), Some(b"*")));
        match object.props.borrow().get(&protected) {
            Some(_) => protected,
            None => Key::from_bytes(name.as_bytes()),
        }
    }

    pub fn throwable_property(&self, object: &Object, name: &str) -> Value {
        let key = self.throwable_key(object, name);
        object.props.borrow().get(&key).unwrap_or_default()
    }

    pub fn set_throwable_property(&self, object: &Object, name: &str, value: Value) {
        let key = self.throwable_key(object, name);
        object.props.borrow_mut().set(key, value);
    }

    /// Empties each call's arguments in a throwable's trace.
    #[cfg(feature = "sodium")]
    pub fn hide_trace_arguments(&self, object: &Object) {
        if let Value::Array(trace) = self.throwable_property(object, "trace") {
            self.set_throwable_property(object, "trace", Value::array(without_arguments(&trace)));
        }
    }

    /// A throwable records where it was created, not where it is thrown.
    pub fn init_throwable(&self, object: &Object) -> Result<()> {
        let (mut file, line) = self.location();
        // `zend_get_executed_filename`: a shutdown function that is built in
        // runs in no file.
        if self.file.borrow().is_empty() {
            file = std::rc::Rc::new(b"[no active file]".to_vec());
        }
        // PHP's trace takes some 400 bytes for each call.
        let depth = self.stack.borrow().len();
        self.check_string_growth(depth.saturating_mul(400))?;
        let trace = Value::array(self.trace_array(false));
        // Writing through the keys in place keeps the declared order.
        for (name, value) in [("file", Value::String(file)), ("line", Value::Int(i64::from(line))), ("trace", trace)] {
            let key = self.throwable_key(object, name);
            object.props.borrow_mut().set(key, value);
        }
        Ok(())
    }

    /// The calls in progress, innermost first, as `getTrace()` and
    /// `debug_backtrace()` report them.
    pub fn trace_array(&self, with_objects: bool) -> Array {
        let ignore_args = !with_objects && self.ini.get_bool("zend.exception_ignore_args");
        let mut trace = Array::new();
        let stack = self.stack.borrow();
        for entry in stack.iter().rev() {
            if entry.inlined {
                continue;
            }
            // The Reflection classes are written in PHP; their calls among
            // themselves are not calls PHP would report.
            if entry.internal && entry.file.is_empty() && is_reflection_call(entry) {
                continue;
            }
            // Nor are the steps of a method that is partly PHP here and
            // one method there.
            if entry.internal && is_phar_step(entry) {
                continue;
            }
            // Nor the private steps and the handlers of a built-in class
            // that is written in PHP here.
            if entry.internal && is_prelude_step(entry) {
                continue;
            }
            let mut frame = frame_array(entry, with_objects, ignore_args);
            if !ignore_args {
                self.hide_password(entry, &mut frame);
                if let Some(function) = &entry.sensitive {
                    self.hide_sensitive(function, &mut frame);
                }
            }
            if trace.is_empty() {
                drop_included_file(&mut frame);
            }
            trace.push(Value::array(frame));
        }
        trace
    }

    /// Wraps the arguments of `#[SensitiveParameter]` parameters in
    /// `SensitiveParameterValue`, as `zend_fetch_debug_backtrace` does when
    /// the trace is made: the wrappers are numbered then. A named argument is
    /// one the variadic parameter collected.
    fn hide_sensitive(&self, function: &Function, frame: &mut Array) {
        let Some(Value::Array(arguments)) = frame.get_str("args") else { return };
        let parameters = &function.decl.parameters;
        let variadic = parameters.last().filter(|p| p.variadic);
        let mut wrapped = Array::new();
        for (key, value) in arguments.iter() {
            let parameter = match key {
                Key::Int(i) => parameters.get(*i as usize).or(variadic),
                _ => variadic,
            };
            let mut value = value.get();
            if parameter.is_some_and(|p| has_attribute(&p.attributes, "SensitiveParameter")) {
                value = self.sensitive_value(value).unwrap_or_default();
            }
            wrapped.set(key.clone(), value);
        }
        frame.set_str("args", Value::array(wrapped));
    }

    /// The same for a built-in function, whose parameters PHP's stubs mark.
    /// The wrapper is only made with a trace, as objects are numbered in the
    /// order they are made.
    fn hide_password(&self, entry: &StackEntry, frame: &mut Array) {
        if entry.secret == 0 {
            return;
        }
        let Some(Value::Array(args)) = frame.get_str("args") else { return };
        let mut args = (*args).clone();
        for at in (0..u32::BITS).filter(|at| entry.secret & (1 << at) != 0) {
            let key = Key::Int(i64::from(at));
            let Some(password) = args.get(&key) else { continue };
            let Ok(hidden) = self.sensitive_value(password.clone()) else { return };
            args.set(key, hidden);
        }
        frame.set_str("args", args);
    }

    /// `zend_trace_to_string`. A script can change a trace through
    /// reflection, so what is not of the expected type is warned about.
    pub fn trace_as_string(&self, trace: &Array) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut number = 0;
        for (index, (_, slot)) in trace.iter().enumerate() {
            let Value::Array(frame) = slot.get() else {
                self.warning(format!("Expected array for frame {index}"))?;
                continue;
            };
            out.extend_from_slice(format!("#{number} ").as_bytes());
            match frame.get_str("file") {
                Some(Value::String(file)) => {
                    let line = match frame.get_str("line") {
                        Some(Value::Int(line)) => line,
                        Some(_) => {
                            self.warning("Line is not an int")?;
                            0
                        }
                        None => 0,
                    };
                    out.extend_from_slice(&file);
                    out.extend_from_slice(format!("({line}): ").as_bytes());
                }
                Some(_) => {
                    self.warning("File name is not a string")?;
                    out.extend_from_slice(b"[unknown file]: ");
                }
                None => out.extend_from_slice(b"[internal function]: "),
            }
            for part in ["class", "type", "function"] {
                match frame.get_str(part) {
                    Some(Value::String(s)) => {
                        // An anonymous class is named up to its NUL byte.
                        let end = s.iter().position(|&b| b == 0).filter(|_| part == "class");
                        out.extend_from_slice(&s[..end.unwrap_or(s.len())]);
                    }
                    Some(_) => {
                        self.warning(format!("Value for {part} is not a string"))?;
                        out.extend_from_slice(b"[unknown]");
                    }
                    None => {}
                }
            }
            out.push(b'(');
            match frame.get_str("args") {
                Some(Value::Array(args)) => {
                    for (i, (key, slot)) in args.iter().enumerate() {
                        if i > 0 {
                            out.extend_from_slice(b", ");
                        }
                        if let Key::Str(name) = key {
                            out.extend_from_slice(name);
                            out.extend_from_slice(b": ");
                        }
                        self.trace_argument(&mut out, &slot.get());
                    }
                }
                Some(_) => self.warning("args element is not an array")?,
                None => {}
            }
            out.extend_from_slice(b")\n");
            number += 1;
        }
        out.extend_from_slice(format!("#{number} {{main}}").as_bytes());
        Ok(out)
    }

    pub(crate) fn trace_argument(&self, out: &mut Vec<u8>, value: &Value) {
        match value {
            Value::Uninit | Value::Null => out.extend_from_slice(b"NULL"),
            Value::Bool(b) => out.extend_from_slice(b.to_string().as_bytes()),
            Value::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
            Value::Float(f) => {
                let precision = self.ini.get_int("precision");
                out.extend_from_slice(blitz_runtime::float::format(*f, precision, true).as_bytes());
            }
            Value::String(s) => {
                let limit = self.ini.get_int("zend.exception_string_param_max_len").max(0) as usize;
                out.push(b'\'');
                for &b in &s[..s.len().min(limit)] {
                    match b {
                        b'\n' => out.extend_from_slice(b"\\n"),
                        b'\r' => out.extend_from_slice(b"\\r"),
                        b'\t' => out.extend_from_slice(b"\\t"),
                        0x0c => out.extend_from_slice(b"\\f"),
                        0x0b => out.extend_from_slice(b"\\v"),
                        b'\\' => out.extend_from_slice(b"\\\\"),
                        0x1b => out.extend_from_slice(b"\\e"),
                        0..32 | 127.. => out.extend_from_slice(format!("\\x{b:02X}").as_bytes()),
                        _ => out.push(b),
                    }
                }
                if s.len() > limit {
                    out.extend_from_slice(b"...");
                }
                out.push(b'\'');
            }
            Value::Array(_) => out.extend_from_slice(b"Array"),
            // An enum case is written as it is named.
            Value::Object(o) if self.class_of(o).is_enum() => {
                let case = o.props.borrow().get(&Key::from_bytes(b"name")).unwrap_or_default();
                out.extend_from_slice(&o.class_name());
                out.extend_from_slice(b"::");
                if let Value::String(case) = case {
                    out.extend_from_slice(&case);
                }
            }
            Value::Object(o) => {
                out.extend_from_slice(b"Object(");
                let name = o.class_name();
                let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                out.extend_from_slice(&name[..end]);
                out.push(b')');
            }
            Value::Resource(r) => out.extend_from_slice(format!("Resource id #{}", r.id).as_bytes()),
        }
    }

    pub fn current_trace_string(&self) -> String {
        let trace = self.trace_as_string(&self.trace_array(false)).unwrap_or_default();
        String::from_utf8_lossy(&trace).into_owned()
    }

    /// `Exception::__toString`: this exception after the ones that led to it.
    pub fn throwable_to_string(&self, object: &Object) -> Result<Vec<u8>> {
        let mut chain = vec![object.clone()];
        while let Value::Object(previous) = self.throwable_property(chain.last().expect("not empty"), "previous") {
            if chain.iter().any(|seen| seen.ptr_eq(&previous)) {
                break;
            }
            chain.push(previous);
        }
        let mut out = Vec::new();
        for (index, exception) in chain.iter().rev().enumerate() {
            if index > 0 {
                out.extend_from_slice(b"\n\nNext ");
            }
            let class = exception.class_name();
            let end = class.iter().position(|&b| b == 0).unwrap_or(class.len());
            out.extend_from_slice(&class[..end]);
            let mut message = self.to_string(&self.throwable_property(exception, "message"))?.to_vec();
            // Where the call was made goes before where the function is.
            if matches!(class.as_slice(), b"TypeError" | b"ArgumentCountError")
                && message.windows(12).any(|part| part == b", called in ")
            {
                message.extend_from_slice(b" and defined");
            }
            if !message.is_empty() {
                out.extend_from_slice(b": ");
                out.extend_from_slice(&message);
            }
            out.extend_from_slice(b" in ");
            out.extend_from_slice(&self.to_string(&self.throwable_property(exception, "file"))?);
            let line = convert::to_int(&self.throwable_property(exception, "line"));
            out.extend_from_slice(format!(":{line}\nStack trace:\n").as_bytes());
            match self.throwable_property(exception, "trace") {
                Value::Array(trace) => out.extend_from_slice(&self.trace_as_string(&trace)?),
                _ => out.extend_from_slice(b"#0 {main}"),
            }
        }
        // Kept in the private property, as `var_export` shows.
        self.set_throwable_property(object, "string", Value::str(out.as_slice()));
        Ok(out)
    }

    /// Appends `previous` to the end of the new exception's chain.
    pub fn chain_previous(&self, new: &Object, previous: Object) {
        if new.ptr_eq(&previous) {
            return;
        }
        // Nothing of the new chain may already lead to `previous`'s, or the
        // two would make a circle.
        let mut last = new.clone();
        loop {
            let mut ancestor = self.throwable_property(&previous, "previous");
            let mut seen: Vec<Object> = Vec::new();
            while let Value::Object(object) = ancestor {
                if object.ptr_eq(&last) {
                    return;
                }
                if seen.iter().any(|s| s.ptr_eq(&object)) {
                    break;
                }
                ancestor = self.throwable_property(&object, "previous");
                seen.push(object);
            }
            match self.throwable_property(&last, "previous") {
                Value::Object(next) if next.ptr_eq(&previous) => return,
                Value::Object(next) => last = next,
                _ => break,
            }
        }
        self.set_throwable_property(&last, "previous", Value::Object(previous));
    }

    /// An exception nothing caught: the exception handler, or a fatal error.
    pub fn uncaught(&self, exception: Object) {
        let handler = self.errors.exception_handlers.borrow().last().cloned();
        let Some(handler) = handler.filter(|h| !h.is_null()) else {
            self.report_uncaught(exception);
            return;
        };
        // While it runs there is no handler, and it is below for
        // restore_exception_handler().
        let placeholder = self.errors.exception_handlers.borrow().len();
        self.errors.exception_handlers.borrow_mut().push(Value::Null);
        // No line of the script calls it.
        self.outside_script();
        let result = self.call_value(&handler, vec![Value::Object(exception)]);
        // It comes back unless the handler set another.
        let mut handlers = self.errors.exception_handlers.borrow_mut();
        let set_another = handlers.len() > placeholder + 1;
        if set_another {
            handlers.remove(placeholder);
        } else if handlers.last().is_some_and(Value::is_null) {
            handlers.pop();
        }
        drop(handlers);
        match result {
            // What the handler throws goes to the one it set, as in
            // zend_throw_exception_internal without a frame.
            Err(Unwind::Throw(thrown)) if set_another => self.uncaught(thrown),
            Err(Unwind::Throw(thrown)) => self.report_uncaught(thrown),
            _ => self.exit_status.set(255),
        }
    }

    pub fn report_uncaught(&self, exception: Object) {
        self.report_uncaught_as(exception, E_ERROR);
    }

    /// The interactive shell goes on after an exception, which it reports as
    /// a warning.
    pub(crate) fn report_uncaught_as(&self, exception: Object, level: i64) {
        self.report_uncaught_exception(exception, level, false);
    }

    /// `zend_exception_error`. `inner` is set for what `__toString` threw
    /// while another exception was being reported.
    fn report_uncaught_exception(&self, exception: Object, level: i64, inner: bool) {
        let class = self.class_of(&exception);
        let file = self
            .to_string(&self.throwable_property(&exception, "file"))
            .unwrap_or_default();
        let line = convert::to_int(&self.throwable_property(&exception, "line")) as u32;
        let compile_level = match class.name.as_slice() {
            b"ParseError" => Some(crate::errors::E_PARSE),
            b"CompileError" => Some(crate::errors::E_COMPILE_ERROR),
            _ => None,
        };
        if let Some(compile_level) = compile_level {
            let message = self.to_string(&self.throwable_property(&exception, "message")).unwrap_or_default();
            self.report_fatal_at(compile_level, &message, file, line);
            return;
        }
        // No code of the script is running while the text is made.
        self.outside_script();
        let text = self
            .call_named_method(&exception, "__toString", Vec::new())
            .and_then(|v| self.to_string(&v));
        let mut report = b"Uncaught ".to_vec();
        match text {
            Ok(text) => report.extend_from_slice(&text),
            Err(Unwind::Throw(thrown)) if !inner => {
                if matches!(self.throwable_property(&thrown, "file"), Value::String(f) if f.as_slice() == b"Unknown") {
                    self.set_throwable_property(&thrown, "file", Value::from("[no active file]"));
                }
                return self.report_uncaught_exception(thrown, level, true);
            }
            Err(_) => report.extend_from_slice(&class.name),
        }
        report.extend_from_slice(b"\n  thrown");
        let file = if file.is_empty() { std::rc::Rc::new(b"Unknown".to_vec()) } else { file };
        self.stack.borrow_mut().clear();
        self.report_uncaught_text(level, &report, file, line);
    }

    fn report_uncaught_text(&self, level: i64, message: &[u8], file: blitz_runtime::Str, line: u32) {
        if level != E_ERROR {
            // What a handler of warnings throws has nowhere to go.
            let _ = self.diagnose_at(level, message, file, line);
            return;
        }
        // No backtrace follows: the message has the exception's own.
        let saved = self.ini.set("fatal_error_backtraces", b"0".to_vec());
        self.report_fatal_at(E_ERROR, message, file, line);
        if let Some(saved) = saved {
            self.ini.set("fatal_error_backtraces", saved);
        }
    }
}

/// A method of a built-in class that PHP's class does not have.
pub(crate) fn is_prelude_step(entry: &StackEntry) -> bool {
    let name = entry.function.to_ascii_lowercase();
    let shown: [&[u8]; 8] =
        [b"__construct", b"__destruct", b"__tostring", b"__serialize", b"__unserialize", b"__debuginfo", b"__clone", b"__wakeup"];
    match &entry.class {
        // `__call`, `__soapCall` and the rest of SoapClient are public methods.
        Some((class, _)) if class.as_slice() == b"SoapClient" => false,
        // PHP's `FFI\CData` has handlers where this one has methods.
        Some((class, _)) if class.as_slice() == b"FFI\\CData" => true,
        Some(_) => name.starts_with(b"__") && !shown.contains(&name.as_slice()),
        // Helpers of the classes written in PHP.
        None => name.starts_with(b"__"),
    }
}

/// The trace with each call's arguments left empty.
#[cfg(feature = "sodium")]
fn without_arguments(trace: &Array) -> Array {
    let key = Key::from_bytes(b"args");
    Array::from_values(trace.iter().map(|(_, frame)| match frame.get() {
        Value::Array(mut frame) if frame.get(&key).is_some() => {
            std::rc::Rc::make_mut(&mut frame).set(key.clone(), Value::array(Array::new()));
            Value::Array(frame)
        }
        frame => frame,
    }))
}

/// PHP learns what was included from the call made in the file, so the
/// innermost frame of a trace does not say it.
pub fn drop_included_file(frame: &mut Array) {
    if matches!(frame.get_str("function"), Some(Value::String(f))
        if matches!(f.as_slice(), b"include" | b"include_once" | b"require" | b"require_once"))
    {
        frame.remove(&Key::from_bytes(b"args"));
    }
}

fn frame_array(entry: &StackEntry, with_objects: bool, ignore_args: bool) -> Array {
    let mut frame = Array::new();
    if !entry.file.is_empty() {
        frame.set_str("file", Value::String(entry.file.clone()));
        frame.set_str("line", i64::from(entry.line));
    }
    frame.set_str("function", Value::String(entry.function.clone()));
    if let Some((class, is_static)) = &entry.class {
        frame.set_str("class", Value::String(class.clone()));
        if with_objects && let Some(object) = &entry.object {
            frame.set_str("object", Value::Object(object.clone()));
        }
        frame.set_str("type", if *is_static { "::" } else { "->" });
    }
    // `eval` and a constant expression have no arguments to list.
    let lists_none = entry.class.is_none()
        && entry.args.is_empty()
        && matches!(entry.function.as_slice(), b"eval" | b"[constant expression]");
    if !ignore_args && !lists_none {
        let mut args = Array::from_values(entry.args.iter().map(Slot::get));
        for (name, value) in &entry.named_args {
            args.set(Key::from_str_value(name), value.clone());
        }
        frame.set_str("args", args);
    }
    frame
}

fn is_phar_step(entry: &StackEntry) -> bool {
    let class = entry.class.as_ref().is_some_and(|(name, _)| name.as_slice() == b"Phar" || name.as_slice() == b"PharData");
    class && matches!(entry.function.as_slice(), b"__open" | b"__web")
}

fn is_reflection_call(entry: &StackEntry) -> bool {
    let class = entry.class.as_ref().is_some_and(|(name, _)| name.starts_with(b"Reflection"));
    class || entry.function.starts_with(b"Reflection\\") || entry.function.starts_with(b"reflection\\")
}
