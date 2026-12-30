//! Calling C functions and handing PHP callables to C.
//!
//! Follows `ffi_trampoline`, `zend_ffi_pass_arg`, `zend_ffi_pass_var_arg` and
//! `zend_ffi_callback_trampoline` of php-src ext/ffi/ffi.c.
//!
//! Ported from BSD-3-Clause code of The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md.

use super::data::{self, Block, Data, error};
use super::types::{self, Function, Kind, Type};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_ffi::{Closure, Layout, Signature, memory};
use blitz_runtime::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// The C function pointers made for PHP callables; they live as long as the
/// request.
#[derive(Default)]
struct Callbacks(RefCell<Vec<Callback>>);

struct Callback {
    closure: Closure,
    callable: Value,
    function: Rc<Function>,
}

/// A function pointer that runs `callable`.
pub fn callback(interp: &Interp, type_: &Type, callable: &Value) -> Result<usize> {
    let Kind::Function(function) = &type_.kind else {
        return Err(error(interp, "Attempt to assign an invalid callback"));
    };
    if function.variadic {
        return Err(error(interp, "Variadic function closures are not supported"));
    }
    if let Err(reason) = interp.resolve_callable(callable)? {
        return Err(error(interp, format!("Attempt to assign an invalid callback, {reason}")));
    }
    let Some(signature) = signature(function).filter(blitz_ffi::preparable) else {
        return Err(error(interp, "Cannot prepare callback CIF"));
    };
    let callbacks = interp.state::<Callbacks>();
    let id = callbacks.0.borrow().len();
    let Some(closure) = Closure::new(id, signature) else {
        return Err(error(interp, "Cannot allocate callback"));
    };
    let address = closure.address();
    callbacks.0.borrow_mut().push(Callback { closure, callable: callable.clone(), function: function.clone() });
    Ok(address)
}

fn signature(function: &Function) -> Option<Signature> {
    let params = function.params.iter().map(|p| p.layout()).collect::<Option<Vec<_>>>()?;
    Some(Signature { result: function.result.layout()?, params, fixed: None })
}

fn run_callback(interp: &Interp, id: usize, args: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    let callbacks = interp.state::<Callbacks>();
    let (callable, function) = {
        let list = callbacks.0.borrow();
        let Some(callback) = list.get(id) else { return Ok(Vec::new()) };
        debug_assert!(callback.closure.address() != 0);
        (callback.callable.clone(), callback.function.clone())
    };
    let mut values = Vec::new();
    for (type_, bytes) in function.params.iter().zip(args) {
        let data = Data::new(type_.clone(), true);
        memory::write(data.address, &bytes);
        values.push(data::read(interp, &data, type_, data.address)?);
    }
    let result = interp.call_value(&callable, values)?;
    if matches!(function.result.kind, Kind::Void) {
        return Ok(Vec::new());
    }
    let data = Data::new(function.result.clone(), true);
    data::write(interp, &function.result, data.address, &result)?;
    Ok(memory::read(data.address, function.result.size()))
}

/// The arguments of one call as C has them.
struct Passing<'a> {
    interp: &'a Interp,
    name: &'a str,
    layouts: Vec<Layout>,
    bytes: Vec<Vec<u8>>,
    /// The strings the pointers point into.
    keep: Vec<Rc<Block>>,
}

impl Passing<'_> {
    fn push(&mut self, layout: Layout, bytes: Vec<u8>) {
        self.layouts.push(layout);
        self.bytes.push(bytes);
    }

    fn text(&mut self, text: &[u8]) {
        let block = Block::new(text.len() + 1, true);
        memory::write(block.address(), text);
        self.push(Layout::Pointer, block.address().to_ne_bytes().to_vec());
        self.keep.push(block);
    }

    fn incompatible(&self, type_: &Type, value: &Value) -> Unwind {
        let found = match data::of(value) {
            Some(data) => format!("'{}'", data.type_.name()),
            None => format!("PHP '{}'", value.type_name()),
        };
        error(
            self.interp,
            format!(
                "Passing incompatible argument {} of C function '{}', expecting '{}', found {found}",
                self.bytes.len() + 1,
                self.name,
                type_.name()
            ),
        )
    }

    /// An argument for a declared parameter.
    fn declared(&mut self, type_: &Type, value: &Value) -> Result<()> {
        let Some(layout) = type_.layout() else {
            let what = match type_.kind {
                Kind::Record(_) => "FFI passing struct/union is not implemented",
                Kind::Array { .. } => "FFI passing array is not implemented",
                _ => "FFI internal error. Unsupported parameter type",
            };
            return Err(error(self.interp, what));
        };
        let data = data::of(value);
        match &type_.kind {
            Kind::Pointer(to) => {
                if let Value::String(text) = value
                    && matches!(to.kind, Kind::Char | Kind::Void)
                {
                    self.text(text);
                    return Ok(());
                }
                let address = match &data {
                    None if value.is_null() => 0,
                    None if matches!(to.kind, Kind::Function(_)) => callback(self.interp, to, value)?,
                    Some(data) if types::compatible(type_, &data.type_) => match data.type_.kind {
                        Kind::Pointer(_) => data::load_pointer(data.live(self.interp)?),
                        _ => data.live(self.interp)?,
                    },
                    _ => return Err(self.incompatible(type_, value)),
                };
                self.push(layout, address.to_ne_bytes().to_vec());
            }
            Kind::Record(_) => match &data {
                Some(data) if types::compatible(type_, &data.type_) => {
                    let length = blitz_ffi::size_of(&layout);
                    self.push(layout, memory::read(data.live(self.interp)?, length));
                }
                _ => return Err(self.incompatible(type_, value)),
            },
            Kind::Char if data.is_none() && self.interp.to_string(value)?.len() != 1 => {
                return Err(self.incompatible(type_, value));
            }
            _ => {
                let holder = Data::new(type_.clone(), true);
                data::write(self.interp, type_, holder.address, value)?;
                self.push(layout, memory::read(holder.address, type_.size()));
            }
        }
        Ok(())
    }

    /// An argument after `...`, passed by what it is.
    fn extra(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::Null => self.push(Layout::Pointer, 0usize.to_ne_bytes().to_vec()),
            Value::Bool(b) => self.push(Layout::Unsigned(1), vec![*b as u8]),
            Value::Int(i) => self.push(Layout::Signed(8), i.to_le_bytes().to_vec()),
            Value::Float(f) => self.push(Layout::Double, f.to_le_bytes().to_vec()),
            Value::String(text) => self.text(text),
            _ => match data::of(value) {
                Some(data) => return self.declared(&data.type_.clone(), value),
                None => return Err(error(self.interp, "Unsupported argument type")),
            },
        }
        Ok(())
    }
}

/// Calls the function of type `function` at `address`.
pub fn call(interp: &Interp, name: &str, function: &Function, address: usize, args: &[Value]) -> Result<Value> {
    let count = function.params.len();
    if args.len() < count || (!function.variadic && args.len() != count) {
        let how = if function.variadic { "at least" } else { "exactly" };
        let plural = if count == 1 { "" } else { "s" };
        return Err(error(
            interp,
            format!("Incorrect number of arguments for C function '{name}', expecting {how} {count} parameter{plural}"),
        ));
    }
    let mut passing = Passing { interp, name, layouts: Vec::new(), bytes: Vec::new(), keep: Vec::new() };
    for (index, value) in args.iter().enumerate() {
        match function.params.get(index) {
            Some(type_) => passing.declared(type_, value)?,
            None => passing.extra(value)?,
        }
    }
    let Some(result) = function.result.layout() else {
        let what = match function.result.kind {
            Kind::Record(_) => "FFI return struct/union is not implemented",
            _ => "FFI internal error. Unsupported return type",
        };
        return Err(error(interp, what));
    };
    let signature = Signature { result, params: passing.layouts, fixed: function.variadic.then_some(count) };

    // What a callback raised, to be passed on once C has returned.
    let mut failed: Option<Unwind> = None;
    let returned = blitz_ffi::call(address, &signature, &passing.bytes, &mut |id, args| {
        if failed.is_some() {
            return Vec::new();
        }
        run_callback(interp, id, args).unwrap_or_else(|unwind| {
            failed = Some(unwind);
            Vec::new()
        })
    });
    match failed {
        Some(Unwind::Throw(_)) => return Err(interp.fatal("Throwing from FFI callbacks is not allowed")),
        Some(other) => return Err(other),
        None => {}
    }
    let Some(returned) = returned else {
        return Err(error(interp, "FFI internal error. Unsupported parameter type"));
    };
    if matches!(function.result.kind, Kind::Void) {
        return Ok(Value::Null);
    }
    let mut holder = Data::new(function.result.clone(), true);
    holder.owned = false;
    holder.keep = passing.keep;
    memory::write(holder.address, &returned);
    data::read(interp, &holder, &function.result, holder.address)
}
