//! Closures: code plus the variables, `$this` and class it is bound to.

use super::callable::Target;
use super::{Context, Function, Passed};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Object, Slot, Value};
use std::rc::Rc;

#[derive(Clone)]
pub enum ClosureCode {
    Code(Rc<Function>),
    /// A closure made from another callable: `strlen(...)`.
    Target(Box<Target>),
}

#[derive(Clone)]
pub struct ClosureData {
    pub code: ClosureCode,
    pub this: Option<Object>,
    pub scope: Option<usize>,
    pub static_class: Option<usize>,
    /// The `use` variables: values, or references shared with the creator.
    pub bound: Vec<(Vec<u8>, Slot)>,
}

impl Interp {
    pub fn make_closure(&self, data: ClosureData) -> Result<Value> {
        let object = self.new_internal_object(b"Closure")?;
        object.set_internal(Rc::new(data));
        Ok(Value::Object(object))
    }

    pub fn call_closure(&self, object: &Object, args: Vec<Passed>) -> Result<(Value, Option<Cell>)> {
        let Some(closure) = object.internal::<ClosureData>() else {
            return Err(self.error("Closure is not initialized"));
        };
        self.call_closure_data(&closure, closure.this.clone(), closure.scope, closure.static_class, args)
    }

    pub fn call_closure_data(
        &self,
        closure: &ClosureData,
        this: Option<Object>,
        scope: Option<usize>,
        static_class: Option<usize>,
        args: Vec<Passed>,
    ) -> Result<(Value, Option<Cell>)> {
        match &closure.code {
            ClosureCode::Code(function) => {
                // A by-value variable starts from the captured value on every
                // call; a reference is shared.
                let bound = closure
                    .bound
                    .iter()
                    .map(|(name, slot)| {
                        let cell = match slot {
                            Slot::Ref(cell) => cell.clone(),
                            Slot::Value(value) => value.clone().cell(),
                        };
                        (name.clone(), cell)
                    })
                    .collect();
                let context = Context { this, class: scope, static_class, bound, closure: None };
                self.call_function_by_ref(function, context, args)
            }
            ClosureCode::Target(target) => {
                if let Target::Magic { variadic: false, .. } = **target
                    && let Some(name) = args.iter().find_map(|a| a.name.as_ref())
                {
                    return Err(self.error(format!("Unknown named parameter ${}", String::from_utf8_lossy(name))));
                }
                self.call_target_by_ref(target, args)
            }
        }
    }

    /// What `var_dump` shows of a closure.
    pub fn closure_debug_info(&self, closure: &ClosureData) -> Array {
        let mut info = Array::new();
        let parameters = match &closure.code {
            ClosureCode::Code(function) => {
                info.set_str("name", Value::String(function.name.clone()));
                info.set_str("file", Value::String(function.file.clone()));
                info.set_str("line", i64::from(function.decl.span.line));
                let mut statics = Array::new();
                for (name, slot) in closure.bound.iter().filter(|(n, _)| !n.starts_with(b"\0")) {
                    statics.set(blitz_runtime::Key::from_bytes(name), slot.get());
                }
                for (name, value) in crate::ext::reflection::static_variables(self, function, false).unwrap_or_default() {
                    statics.set(blitz_runtime::Key::from_bytes(&name), value);
                }
                if !statics.is_empty() {
                    info.set_str("static", statics);
                }
                Some(function.decl.clone())
            }
            ClosureCode::Target(target) => {
                info.set_str("function", Value::from(self.target_name(target)));
                let statics = match &**target {
                    Target::Function(f) => Some(f),
                    Target::Method { method, .. } => method.function(),
                    _ => None,
                };
                if let Some(function) = statics {
                    let mut list = Array::new();
                    for (name, value) in crate::ext::reflection::static_variables(self, function, false).unwrap_or_default() {
                        list.set(blitz_runtime::Key::from_bytes(&name), value);
                    }
                    if !list.is_empty() {
                        info.set_str("static", list);
                    }
                }
                match &**target {
                    Target::Function(f) => Some(f.decl.clone()),
                    Target::Method { method, .. } => method.function().map(|f| f.decl.clone()),
                    _ => None,
                }
            }
        };
        if let Some(this) = &closure.this {
            info.set_str("this", Value::Object(this.clone()));
        }
        let mut shown = Array::new();
        let required = |total: usize| total;
        if let Some(decl) = &parameters {
            let last_required = decl
                .parameters
                .iter()
                .rposition(|p| p.default.is_none() && !p.variadic)
                .map_or(0, |i| required(i + 1));
            for (index, parameter) in decl.parameters.iter().enumerate() {
                let name = format!(
                    "{}${}",
                    if parameter.by_ref { "&" } else { "" },
                    String::from_utf8_lossy(&parameter.name.name)
                );
                let kind = if index < last_required { "<required>" } else { "<optional>" };
                shown.set_str(&name, Value::from(kind));
            }
        } else if let ClosureCode::Target(target) = &closure.code
            && let Target::Builtin(builtin) = &**target
        {
            for (index, parameter) in builtin.params.iter().enumerate() {
                let name = format!("{}${}", if parameter.by_ref { "&" } else { "" }, parameter.name);
                let kind = if index < builtin.required { "<required>" } else { "<optional>" };
                shown.set_str(&name, Value::from(kind));
            }
        }
        if let ClosureCode::Target(target) = &closure.code
            && let Target::Magic { variadic: true, .. } = **target
        {
            shown.set_str("$arguments", Value::from("<optional>"));
        }
        if !shown.is_empty() {
            info.set_str("parameter", shown);
        }
        info
    }
}
