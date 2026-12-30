//! The Reflection extension. The classes PHP code sees are written in PHP (the
//! `*.php` files here); they ask the interpreter for facts through the functions
//! in the `reflection\internal` namespace, which are the Rust files here.

mod attributes;
pub(crate) mod classes;
mod code;
pub(crate) mod export;
mod functions;
pub(crate) use functions::extension_of_function;
pub(crate) mod lazy;
mod members;
mod runtime;
pub(crate) mod types;

use crate::builtin::{method, Args, Handler, Table};
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::rc::Rc;
pub(crate) use code::static_variables;

pub fn preludes() -> Vec<&'static str> {
    vec![
        include_str!("reflector.php"),
        include_str!("to_string.php"),
        include_str!("type.php"),
        include_str!("class.php"),
        include_str!("function.php"),
        include_str!("parameter.php"),
        include_str!("property.php"),
        include_str!("constant.php"),
        include_str!("enum.php"),
        include_str!("attribute.php"),
        include_str!("other.php"),
    ]
}

pub fn functions(table: &mut Table) {
    let mut add = |name: &str, params: &str, required: usize, handler: Handler| {
        let full = format!("reflection\\internal\\{name}");
        table.functions.insert(full.clone().into_bytes(), Rc::new(method(&full, params, required, handler)));
    };
    classes::register(&mut add);
    members::register(&mut add);
    functions::register(&mut add);
    attributes::register(&mut add);
    runtime::register(&mut add);
}

/// How each file adds its functions.
type Register<'a> = dyn FnMut(&str, &str, usize, Handler) + 'a;

/// A PHP array with the given string keys.
fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    let mut array = Array::new();
    for (key, value) in fields {
        array.set_str(key, value);
    }
    Value::array(array)
}

/// What was told before about classes and functions. It describes what is
/// written, which stays the same once a thing is declared.
#[derive(Default)]
pub struct Told {
    classes: std::collections::HashMap<usize, Value>,
    /// By class, when a method, and lower-case name.
    functions: std::collections::HashMap<(Option<usize>, Vec<u8>), Value>,
}

/// A PHP list.
fn list(values: impl IntoIterator<Item = Value>) -> Value {
    Value::array(Array::from_values(values))
}

fn map(entries: impl IntoIterator<Item = (Vec<u8>, Value)>) -> Value {
    let mut array = Array::new();
    for (key, value) in entries {
        array.set(Key::from_bytes(&key), value);
    }
    Value::array(array)
}

fn string(bytes: &[u8]) -> Value {
    Value::str(bytes)
}

/// PHP's `string|false` for things such as doc comments and file names.
fn string_or_false(bytes: Option<&[u8]>) -> Value {
    match bytes {
        Some(bytes) => string(bytes),
        None => Value::Bool(false),
    }
}

/// The class named by argument `index`, which may also be an object. `None`
/// when there is no such class.
fn class_argument(interp: &Interp, args: &Args, index: usize) -> Result<Option<Rc<Class>>> {
    match args.get(index) {
        Value::Object(object) => Ok(Some(interp.class_of(&object))),
        Value::String(name) => interp.autoload_class(&name),
        _ => Ok(None),
    }
}

/// The distance from `class` to the ancestor `declaring`; PHP lists a class's
/// own members first, then the parent's, then those of interfaces.
pub(crate) fn inheritance_depth(class: &Class, declaring: usize) -> usize {
    let mut depth = 0;
    let mut current = Some(class);
    while let Some(c) = current {
        if c.id == declaring {
            return depth;
        }
        depth += 1;
        current = c.parent.as_deref();
    }
    depth
}
