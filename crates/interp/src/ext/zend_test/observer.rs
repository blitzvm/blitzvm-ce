//! `zend_test.observer.*`: says when a function or file is first called, when
//! it begins and when it ends.
//!
//! Behaviour follows php-src ext/zend_test/observer.c (BSD-3-Clause, The PHP
//! Group and Contributors; see THIRD_PARTY_NOTICES.md).

use crate::builtin::Builtin;
use crate::control::{Result, Unwind};
use crate::interp::{Interp, PRELUDE_FILE};
use crate::machine::Frame;
use blitz_runtime::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

/// What `zend_try_compile_special_func` makes instructions of.
const COMPILED_AWAY: &[&str] = &[
    "array_key_exists", "boolval", "call_user_func", "call_user_func_array", "chr", "count", "defined", "floatval",
    "func_get_args", "func_num_args", "get_called_class", "get_class", "gettype", "intval", "is_array", "is_bool",
    "is_float", "is_int", "is_null", "is_object", "is_resource", "is_scalar", "is_string", "ord", "sizeof", "strlen",
    "strval",
];

#[derive(Default)]
pub struct Observer {
    depth: Cell<usize>,
    /// What has been announced already.
    initialised: RefCell<HashSet<Vec<u8>>>,
}

/// `zend_test.observer.execute_internal`: says when a built-in is entered and
/// left.
const EXECUTE_INTERNAL: &str = "zend_test.observer.execute_internal";

/// What is running, as the observer knows it.
pub enum Observed {
    Function { class: Option<Vec<u8>>, name: Vec<u8> },
    File(Vec<u8>),
}

impl Observed {
    fn name(&self) -> Vec<u8> {
        match self {
            Observed::Function { class: Some(class), name } => [class.as_slice(), b"::", name].concat(),
            Observed::Function { class: None, name } => name.clone(),
            Observed::File(file) => [b"'".as_slice(), file, b"'"].concat(),
        }
    }
}

impl Interp {
    /// What a frame runs; `None` for what PHP has no op array of its own for.
    pub(crate) fn observed_frame(&self, frame: &Frame) -> Option<Observed> {
        self.observer.get()?;
        if let Some(function) = &frame.function {
            // A part of a built-in calling another is not seen.
            if function.file.as_slice() == PRELUDE_FILE && frame.outer.0.as_slice() == PRELUDE_FILE {
                return None;
            }
            let stack = self.stack.borrow();
            let entry = stack.last()?;
            return Some(Observed::Function {
                class: entry.class.as_ref().map(|(class, _)| class.to_vec()),
                name: entry.function.to_vec(),
            });
        }
        // The main script has the global variables; a constant expression
        // has neither these nor the mark of an included file.
        (frame.included || Rc::ptr_eq(&frame.vars, &self.globals)).then(|| Observed::File(self.file.borrow().to_vec()))
    }

    /// `zend_test_execute_internal`, before the built-in runs.
    pub(crate) fn enter_internal(&self, observed: &Observed) -> Result<()> {
        let Some(observer) = self.observer.get() else {
            return Ok(());
        };
        if !self.ini.get_bool(EXECUTE_INTERNAL) {
            return Ok(());
        }
        let depth = observer.depth.get();
        self.observer_line(depth, &[b"<!-- internal enter ", &observed.name(), b"() -->"])?;
        observer.depth.set(depth + 1);
        Ok(())
    }

    /// `zend_test_execute_internal`, after it.
    pub(crate) fn leave_internal(&self, observed: &Observed, returned: std::result::Result<&Value, &Unwind>) -> Result<()> {
        let Some(observer) = self.observer.get() else {
            return Ok(());
        };
        if !self.ini.get_bool(EXECUTE_INTERNAL) {
            return Ok(());
        }
        let depth = observer.depth.get().saturating_sub(1);
        observer.depth.set(depth);
        if let Err(Unwind::Throw(thrown)) = returned {
            let class = self.class_of(thrown).name.clone();
            self.observer_line(depth, &[b"<!-- Exception: ", &class, b" -->"])?;
        }
        let shown = self.observed_value(returned.unwrap_or(&Value::Null), depth)?;
        self.observer_line(depth, &[b"<!-- internal leave ", &observed.name(), b"()", &shown, b" -->"])
    }

    pub(crate) fn observed_builtin(&self, builtin: &Builtin) -> Option<Observed> {
        self.observer.get()?;
        if self.file.borrow().as_slice() == PRELUDE_FILE {
            return None;
        }
        let (class, name) = match builtin.name.split_once("::") {
            Some((class, name)) => (Some(class.as_bytes().to_vec()), name),
            None => (None, builtin.name.as_str()),
        };
        // PHP compiles a call of these into instructions of its own.
        if class.is_none() && COMPILED_AWAY.contains(&name) {
            return None;
        }
        Some(Observed::Function { class, name: name.as_bytes().to_vec() })
    }

    fn is_selected(&self, observed: &Observed) -> bool {
        let on = |name: &str| self.ini.get_bool(name);
        if on("zend_test.observer.observe_all") {
            return true;
        }
        match observed {
            Observed::Function { name, .. } => {
                on("zend_test.observer.observe_functions")
                    || self
                        .ini
                        .get("zend_test.observer.observe_function_names")
                        .is_some_and(|names| names.split(|&b| b == b',').any(|one| one == name))
            }
            Observed::File(_) => on("zend_test.observer.observe_includes"),
        }
    }

    /// A line of the observer's, indented by the nesting depth.
    fn observer_line(&self, depth: usize, parts: &[&[u8]]) -> Result<()> {
        let mut line = vec![b' '; 2 * depth];
        for part in parts {
            line.extend_from_slice(part);
        }
        line.push(b'\n');
        self.echo(&line)
    }

    /// `observer_show_init_backtrace`: what is running, from the innermost
    /// call to the script.
    fn observer_backtrace(&self, depth: usize) -> Result<()> {
        self.observer_line(depth, &[b"<!--"])?;
        let mut file = self.file.borrow().to_vec();
        let mut lines = Vec::new();
        for entry in self.stack.borrow().iter().rev() {
            let function = entry.function.as_slice();
            let included = !entry.internal
                && entry.class.is_none()
                && matches!(function, b"include" | b"include_once" | b"require" | b"require_once" | b"eval");
            lines.push(match &entry.class {
                _ if included => [b"{main} ".as_slice(), &file].concat(),
                Some((class, _)) => [class.as_slice(), b"::", function, b"()"].concat(),
                None => [function, b"()"].concat(),
            });
            if !entry.file.is_empty() {
                file = entry.file.to_vec();
            }
        }
        lines.push([b"{main} ".as_slice(), &file].concat());
        for line in lines {
            self.observer_line(depth + 2, &[&line])?;
        }
        self.observer_line(depth, &[b"-->"])
    }

    /// `observer_fcall_init` and `observer_begin`
    pub(crate) fn observe_begin(&self, observed: &Observed) -> Result<()> {
        let Some(observer) = self.observer.get() else {
            return Ok(());
        };
        if !self.ini.get_bool("zend_test.observer.enabled") || !self.ini.get_bool("zend_test.observer.show_output") {
            return Ok(());
        }
        let name = observed.name();
        let depth = observer.depth.get();
        if observer.initialised.borrow_mut().insert(name.clone()) {
            let brackets: &[u8] = match observed {
                Observed::Function { .. } => b"()",
                Observed::File(_) => b"",
            };
            self.observer_line(depth, &[b"<!-- init ", &name, brackets, b" -->"])?;
            if self.ini.get_bool("zend_test.observer.show_init_backtrace") {
                self.observer_backtrace(depth)?;
            }
        }
        if !self.is_selected(observed) {
            return Ok(());
        }
        let word: &[u8] = match observed {
            Observed::Function { .. } => b"",
            Observed::File(_) => b"file ",
        };
        self.observer_line(depth, &[b"<", word, &name, b">"])?;
        observer.depth.set(depth + 1);
        Ok(())
    }

    /// `observer_end`. `returned` is what the call gives, or what ended it.
    pub(crate) fn observe_end(&self, observed: &Observed, returned: std::result::Result<&Value, &Unwind>) -> Result<()> {
        let Some(observer) = self.observer.get() else {
            return Ok(());
        };
        let shows = |name| self.ini.get_bool(name);
        if !shows("zend_test.observer.enabled") || !shows("zend_test.observer.show_output") || !self.is_selected(observed) {
            return Ok(());
        }
        let depth = observer.depth.get();
        if let Err(Unwind::Throw(thrown)) = returned {
            let class = self.class_of(thrown).name.clone();
            self.observer_line(depth, &[b"<!-- Exception: ", &class, b" -->"])?;
        }
        let depth = depth.saturating_sub(1);
        observer.depth.set(depth);
        let name = observed.name();
        match observed {
            Observed::File(_) => self.observer_line(depth, &[b"</file ", &name, b">"]),
            Observed::Function { .. } => {
                let value = returned.unwrap_or(&Value::Null);
                let shown = self.observed_value(value, depth)?;
                self.observer_line(depth, &[b"</", &name, &shown, b">"])
            }
        }
    }

    /// `get_retval_info`
    fn observed_value(&self, value: &Value, depth: usize) -> Result<Vec<u8>> {
        let mut shown = b":".to_vec();
        if self.ini.get_bool("zend_test.observer.show_return_value") {
            match value {
                Value::Object(object) => {
                    shown.extend_from_slice(b"object(");
                    shown.extend_from_slice(&self.class_of(object).name);
                    shown.extend_from_slice(format!(")#{}", object.id()).as_bytes());
                }
                _ => shown.extend(self.exported(value, 2 * depth + 3)?),
            }
        } else if self.ini.get_bool("zend_test.observer.show_return_type") {
            match value {
                Value::Bool(_) => shown.extend_from_slice(b"bool"),
                other => shown.extend_from_slice(other.type_name().as_bytes()),
            }
        } else {
            shown.clear();
        }
        Ok(shown)
    }
}
