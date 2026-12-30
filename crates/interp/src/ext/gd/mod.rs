//! The gd extension on the system's libgd (`blitz-gd`).
//!
//! Behaviour and messages follow php-src ext/gd/gd.c as PHP builds it against
//! the system's libgd (BSD-3-Clause, The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md).

mod color;
mod draw;
mod file;
mod filter;
mod image;
mod transform;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{Array, Value};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "gd",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("gd.php"),
    constants: include_str!("constants.tsv"),
    ini: &[("gd.jpeg_ignore_warning", "1")],
    owns: |name| name == "gd_info" || (name.starts_with("image") && !name.starts_with("image_type_to")),
    start: |_| {
        blitz_gd::init();
        blitz_gd::messages();
        Ok(())
    },
    alter: |_, _, _| Ok(true),
};

fn register(table: &mut Table) {
    image::register(table);
    color::register(table);
    draw::register(table);
    transform::register(table);
    filter::register(table);
    file::register(table);
}

/// Raises what libgd had to say during a call, as PHP does.
fn said(interp: &Interp, args: &Args) -> Result<()> {
    for (level, message) in blitz_gd::messages() {
        // The levels of syslog: an error, a warning, and what is less.
        let level = match level {
            ..=3 => 1,
            4 => 2,
            _ => 8,
        };
        let message = [args.function.name.as_bytes(), b"(): ", &message].concat();
        interp.diagnose(level, &message)?;
    }
    Ok(())
}

/// The image an argument holds.
fn image(interp: &Interp, args: &Args, index: usize) -> Result<Rc<blitz_gd::Image>> {
    match args.object(index).and_then(|object| object.internal::<blitz_gd::Image>()) {
        Some(image) => Ok(image),
        None => Err(argument_type(interp, args, index, "must be of type GdImage")),
    }
}

/// A new `GdImage`, or `false` where libgd gave none.
fn wrap(interp: &Interp, image: Option<blitz_gd::Image>) -> Result<Value> {
    let Some(image) = image else { return Ok(Value::Bool(false)) };
    let class = interp.require_class(b"GdImage")?;
    let object = interp.instantiate(&class)?;
    object.set_internal(Rc::new(image));
    Ok(Value::Object(object))
}

/// `name(): Argument #n ($parameter) message`, counted from 0 here.
fn argument(args: &Args, index: usize, message: &str) -> String {
    // Arguments of the variadic tail have no names.
    let parameter = match args.function.params.get(index) {
        Some(parameter) if !parameter.variadic => format!(" (${})", parameter.name),
        _ => String::new(),
    };
    format!("{}(): Argument #{}{parameter} {message}", args.function.name, index + 1)
}

fn argument_value(interp: &Interp, args: &Args, index: usize, message: &str) -> crate::control::Unwind {
    interp.value_error(argument(args, index, message))
}

fn argument_type(interp: &Interp, args: &Args, index: usize, message: &str) -> crate::control::Unwind {
    interp.type_error(argument(args, index, message))
}

/// The number of an argument, as C's `int` takes it.
fn int(args: &Args, index: usize) -> i32 {
    args.int(index) as i32
}

/// What `zval_try_get_long` accepts: numbers and numeric strings.
fn strict_int(value: &Value) -> Option<i64> {
    match value {
        Value::Null | Value::Uninit | Value::Bool(_) | Value::Int(_) | Value::Float(_) => {
            Some(blitz_runtime::convert::to_int(value))
        }
        Value::String(text) => match numeric::parse(text) {
            Some(Number::Int(i)) => Some(i),
            Some(Number::Float(f)) => Some(blitz_runtime::convert::float_to_int(f)),
            None => None,
        },
        _ => None,
    }
}

/// A list of numbers.
fn list(values: impl IntoIterator<Item = Value>) -> Value {
    Value::array(Array::from_values(values))
}
