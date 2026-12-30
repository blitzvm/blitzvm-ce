//! Calling user functions: the function itself, what is passed, and the frame
//! it runs in.

mod bind;
pub mod callable;
pub mod closure;
mod expr;
pub mod partial;
pub use expr::{is_relative_class, visibility_word};

use crate::interp::Interp;
use blitz_runtime::{Cell, Object, Str, Value, Slot};
use blitz_syntax::ast::FunctionDecl;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
pub struct Function {
    /// The name messages use: `foo`, a method name, `{closure:...}`.
    pub name: Str,
    pub decl: Rc<FunctionDecl>,
    pub file: Str,
    pub strict: bool,
    pub namespace: Str,
    /// The trait the code was written in, for `__TRAIT__`.
    pub trait_name: Option<Str>,
    /// The class the code belongs to (`self`).
    pub class: Option<usize>,
    /// `static $x` variables.
    pub statics: Rc<RefCell<HashMap<Vec<u8>, Cell>>>,}

impl Function {
    pub fn by_ref_parameter(&self, index: usize, name: Option<&[u8]>) -> bool {
        let parameters = &self.decl.parameters;
        let parameter = match name {
            Some(name) => parameters
                .iter()
                .find(|p| p.name.name == name)
                .or_else(|| parameters.iter().find(|p| p.variadic)),
            None => parameters.get(index).or_else(|| parameters.last().filter(|p| p.variadic)),
        };
        parameter.is_some_and(|p| p.by_ref)
    }
}

/// One argument as passed: by value, or the storage itself for a by-reference
/// parameter. `name` is set for named arguments.
pub struct Passed {
    pub name: Option<Str>,
    pub value: PassedValue,
}

pub enum PassedValue {
    Value(Value),
    Ref(Cell),
}

impl Passed {
    pub fn value(value: Value) -> Passed {
        Passed { name: None, value: PassedValue::Value(value) }
    }

    /// What traces and `func_get_args()` keep: a by-reference argument stays
    /// the reference, so that no second holder makes a change copy the value.
    pub fn slot(&self) -> Slot {
        match &self.value {
            PassedValue::Value(v) => Slot::Value(v.clone()),
            PassedValue::Ref(cell) => Slot::Ref(cell.clone()),
        }
    }

    pub fn get(&self) -> Value {
        match &self.value {
            PassedValue::Value(v) => v.clone(),
            PassedValue::Ref(cell) => cell.borrow().clone(),
        }
    }
}

/// What a method or closure call adds to a plain function call.
#[derive(Default)]
pub struct Context {
    pub this: Option<Object>,
    pub class: Option<usize>,
    pub static_class: Option<usize>,
    /// The `use` variables of a closure.
    pub bound: Vec<(Vec<u8>, Cell)>,
    /// The closure being run.
    pub closure: Option<Object>,
}

impl Interp {
    /// The name of the running function as messages write it:
    /// `Class::method` or `function`.
    pub fn function_display_name(&self, function: &Function, class: Option<usize>) -> String {
        let name = String::from_utf8_lossy(&function.name);
        match class {
            Some(id) => format!("{}::{name}", self.class(id).name_str()),
            _ => name.into_owned(),
        }
    }
}

