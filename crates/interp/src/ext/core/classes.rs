//! The Rust methods of `Closure`, `Generator` and the throwables.
//!
//! Follows `Zend/zend_closures.c` of php-src 8.6, The PHP Group and
//! Contributors (Christian Seiler); BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use crate::builtin::{method, Args, Builtin, Handler};
use crate::call::callable::Target;
use crate::call::closure::{ClosureCode, ClosureData};
use crate::control::Result;
use crate::generator::{Generator, Resume};
use crate::interp::Interp;
use blitz_compiler::bytecode::Instruction;
use blitz_runtime::{Object, Slot, Value};
use indexmap::IndexMap;
use std::rc::Rc;

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: &str, params: &str, required: usize, handler: Handler| {
        table.insert(name.to_string(), Rc::new(method(name, params, required, handler)));
    };
    add("Closure::bind", "closure:Closure:;newThis:?object:;newScope:object|string|null:", 2, closure_bind);
    add("Closure::bindTo", "newThis:?object:;newScope:object|string|null:", 1, closure_bind_to);
    add("Closure::call", "newThis:object:;args:mixed:v", 1, closure_call);
    add("Closure::fromCallable", "callback:callable:", 1, closure_from_callable);
    // Answered by the machine; from elsewhere there is no calling closure.
    add("Closure::getCurrent", "", 0, |interp, _| Err(interp.error("Current function is not a closure")));
    add("Generator::rewind", "", 0, generator_rewind);
    add("Generator::valid", "", 0, generator_valid);
    add("Generator::current", "", 0, generator_current);
    add("Generator::key", "", 0, generator_key);
    add("Generator::next", "", 0, generator_next);
    add("Generator::send", "value:mixed:", 1, generator_send);
    add("Generator::throw", "exception:Throwable:", 1, generator_throw);
    add("Generator::getReturn", "", 0, generator_get_return);
    add("Exception::getTraceAsString", "", 0, trace_as_string);
    add("Exception::__toString", "", 0, throwable_to_string);
    add("Error::getTraceAsString", "", 0, trace_as_string);
    add("Error::__toString", "", 0, throwable_to_string);
}

fn this(interp: &Interp, args: &Args) -> Result<Object> {
    match &args.this {
        Some(this) => Ok(this.clone()),
        None => Err(interp.error(format!("Non-static method {}() cannot be called statically", args.function.name))),
    }
}

/// `zend_valid_closure_binding`, with its warnings.
fn valid_binding(interp: &Interp, data: &ClosureData, new_this: Option<&Object>, new_scope: Option<usize>) -> Result<bool> {
    // A closure of a function or method, or a partial application of one.
    let made_from = match &data.code {
        ClosureCode::Target(_) => true,
        ClosureCode::Code(f) => f.name.starts_with(b"{closure:pfa:"),
    };
    let is_static = match &data.code {
        ClosureCode::Code(f) => f.decl.modifiers.is_static,
        ClosureCode::Target(target) => matches!(&**target, Target::Method { method, .. } if method.is_static),
    };
    let warning = |message: String| -> Result<bool> {
        interp.warning(format!("{message}, this will be an error in PHP 9"))?;
        Ok(false)
    };
    if let Some(this) = new_this {
        if is_static {
            return warning("Cannot bind an instance to a static closure".into());
        }
        if made_from
            && let Some(scope) = data.scope
            && !interp.class(this.class_id()).is_a(scope)
        {
            let method = match &data.code {
                ClosureCode::Code(f) => interp.function_display_name(f, data.scope),
                ClosureCode::Target(t) => interp.describe_target(t),
            };
            let class = interp.class(this.class_id()).name_str();
            return warning(format!("Cannot bind method {method}() to object of class {class}"));
        }
    } else if made_from && data.scope.is_some() && !is_static {
        return warning("Cannot unbind $this of method".into());
    } else if !made_from
        && data.this.is_some()
        && let ClosureCode::Code(function) = &data.code
        && interp.code_of(function)?.function.instructions.iter().any(|i| {
            matches!(i, Instruction::LoadThis { .. } | Instruction::QuietThis { .. } | Instruction::ReferenceThis { .. })
        })
    {
        return warning("Cannot unbind $this of closure using $this".into());
    }
    if let Some(id) = new_scope
        && new_scope != data.scope
        && interp.class(id).internal
    {
        return warning(format!("Cannot bind closure to scope of internal class {}", interp.class(id).name_str()));
    }
    if made_from && new_scope != data.scope {
        let what = if data.scope.is_none() { "function" } else { "method" };
        return warning(format!("Cannot rebind scope of closure created from {what}"));
    }
    Ok(true)
}

/// A closure with another `$this` and class scope; null (with a warning) when
/// PHP does not allow the combination.
fn rebind(interp: &Interp, closure: &Object, new_this: Value, scope: Option<Value>) -> Result<Value> {
    let Some(data) = closure.internal::<ClosureData>() else {
        return Ok(Value::Null);
    };
    let new_this = match new_this {
        Value::Object(o) => Some(o),
        _ => None,
    };
    let (given_this, given_scope) = (new_this.clone().map_or(Value::Null, Value::Object), scope.clone());
    let new_scope = match scope {
        // "static" keeps the current scope.
        None => data.scope,
        Some(Value::String(s)) if s.eq_ignore_ascii_case(b"static") => data.scope,
        Some(Value::Object(o)) => Some(o.class_id()),
        Some(Value::String(name)) => match interp.autoload_class(&name)? {
            Some(class) => Some(class.id),
            None => {
                interp.warning(format!("Class \"{}\" not found", String::from_utf8_lossy(&name)))?;
                return Ok(Value::Null);
            }
        },
        Some(_) => None,
    };
    if !valid_binding(interp, &data, new_this.as_ref(), new_scope)? {
        return Ok(Value::Null);
    }
    let mut copy: ClosureData = (*data).clone();
    copy.scope = new_scope.or_else(|| new_this.as_ref().map(|_| interp.find_class(b"Closure").map_or(0, |c| c.id)));
    copy.static_class = new_this.as_ref().map(Object::class_id).or(copy.scope);
    copy.this = new_this;
    // A partial application of a closure has that closure rebound with it
    // (`ZEND_PARTIAL_OF_CLOSURE`).
    let partial = matches!(&copy.code, ClosureCode::Code(f) if f.name.starts_with(b"{closure:pfa:"));
    if partial
        && let Some((name, slot)) = copy.bound.first_mut()
        && !name.starts_with(b"\0")
        && let Slot::Value(Value::Object(inner)) = slot
    {
        let inner = inner.clone();
        *slot = Slot::Value(rebind(interp, &inner, given_this, given_scope)?);
    }
    // Of a method, it calls its original on the new object.
    if let Some(this) = &copy.this {
        for (name, slot) in &mut copy.bound {
            if name.starts_with(b"\0")
                && let Slot::Value(Value::Object(original)) = slot
                && let Some(inner) = original.internal::<ClosureData>()
                && let ClosureCode::Target(target) = &inner.code
                && let Target::Method { method, this: Some(_), .. } = &**target
            {
                let target = Target::Method { method: method.clone(), this: Some(this.clone()), static_class: this.class_id() };
                let mut moved = (*inner).clone();
                moved.this = Some(this.clone());
                moved.static_class = Some(this.class_id());
                moved.code = ClosureCode::Target(Box::new(target));
                *slot = Slot::Value(interp.make_closure(moved)?);
            }
        }
    }
    if let ClosureCode::Code(function) = &copy.code {
        // The copy has static variables of its own.
        let mut function = (**function).clone();
        let statics = function.statics.borrow().clone();
        function.statics = Rc::new(std::cell::RefCell::new(statics));
        copy.code = ClosureCode::Code(Rc::new(function));
    }
    interp.make_closure(copy)
}

fn closure_bind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(closure) = args.object(0) else {
        return Ok(Value::Null);
    };
    rebind(interp, &closure, args.get(1), args.values.get(2).cloned())
}

fn closure_bind_to(interp: &Interp, args: &mut Args) -> Result<Value> {
    let closure = this(interp, args)?;
    rebind(interp, &closure, args.get(0), args.values.get(1).cloned())
}

fn closure_call(interp: &Interp, args: &mut Args) -> Result<Value> {
    let closure = this(interp, args)?;
    let Some(data) = closure.internal::<ClosureData>() else {
        return Ok(Value::Null);
    };
    let Some(new_this) = args.object(0) else {
        return Ok(Value::Null);
    };
    let scope = new_this.class_id();
    if !valid_binding(interp, &data, Some(&new_this), Some(scope))? {
        return Ok(Value::Null);
    }
    let passed = args.forwarded(1);
    // A closure made from a method of one object runs it on the other.
    if let ClosureCode::Target(target) = &data.code
        && let Target::Method { method, this: Some(_), static_class } = &**target
    {
        let target = Target::Method { method: method.clone(), this: Some(new_this), static_class: *static_class };
        return Ok(interp.call_target_by_ref(&target, passed)?.0);
    }
    Ok(interp.call_closure_data(&data, Some(new_this), Some(scope), Some(scope), passed)?.0)
}

fn closure_from_callable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(0))?;
    interp.closure_from_target(target)
}

fn generator(interp: &Interp, args: &Args) -> Result<(Object, Rc<Generator>)> {
    let object = this(interp, args)?;
    match object.internal::<Generator>() {
        Some(generator) => Ok((object, generator)),
        None => Err(interp.error("Generator is not initialized")),
    }
}

fn generator_rewind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.rewind_generator(&generator)?;
    Ok(Value::Null)
}

fn generator_valid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.ensure_started(&generator)?;
    let finished = generator.state.borrow().finished;
    Ok(Value::Bool(!finished))
}

fn generator_current(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.ensure_started(&generator)?;
    let (_, value) = interp.yielded_by(&generator);
    Ok(value)
}

fn generator_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.ensure_started(&generator)?;
    let (key, _) = interp.yielded_by(&generator);
    Ok(key)
}

fn generator_next(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.ensure_started(&generator)?;
    interp.resume(&generator, Resume::Send(Value::Null))?;
    Ok(Value::Null)
}

fn generator_send(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.ensure_started(&generator)?;
    if generator.state.borrow().finished {
        return Ok(Value::Null);
    }
    interp.resume(&generator, Resume::Send(args.get(0)))?;
    let (_, value) = interp.yielded_by(&generator);
    Ok(value)
}

fn generator_throw(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.ensure_started(&generator)?;
    let Some(exception) = args.object(0) else {
        return Ok(Value::Null);
    };
    interp.resume(&generator, Resume::Throw(exception))?;
    let (_, value) = interp.yielded_by(&generator);
    Ok(value)
}

fn generator_get_return(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_keep, generator) = generator(interp, args)?;
    interp.ensure_started(&generator)?;
    let value = generator.state.borrow().return_value.clone();
    value.ok_or_else(|| interp.throw_new("Exception", "Cannot get return value of a generator that hasn't returned"))
}

fn trace_as_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    Ok(match interp.throwable_property(&object, "trace") {
        Value::Array(trace) => Value::str(interp.trace_as_string(&trace)?),
        _ => Value::from("#0 {main}"),
    })
}

fn throwable_to_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    Ok(Value::str(interp.throwable_to_string(&object)?))
}
