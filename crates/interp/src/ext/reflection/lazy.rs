//! The lazy object methods of `ReflectionClass` and `ReflectionProperty`.
//!
//! Follows the behaviour and messages of `ext/reflection/php_reflection.c` from
//! php-src (PHP 8.6). Authors: Arnaud Le Blanc, Timm Friebe, George
//! Schlossnagle, Andrei Zmievski, Marcus Boerger, Johannes Schlueter; Copyright
//! © The PHP Group and Contributors. Licence: Modified BSD License
//! (BSD-3-Clause).

use crate::builtin::{method, Args, Builtin, Handler};
use crate::call::Passed;
use crate::class::lazy::{Request, SKIP_DESTRUCTOR, SKIP_INITIALIZATION_ON_SERIALIZE};
use crate::class::{Class, PropertyInfo};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Key, Object, Value};
use indexmap::IndexMap;
use std::rc::Rc;

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: &str, params: &str, required: usize, handler: Handler| {
        table.insert(name.to_string(), Rc::new(method(name, params, required, handler)));
    };
    let new = "initializer:callable:;options:int:";
    let reset = "object:object:;initializer:callable:;options:int:";
    let new_proxy = "factory:callable:;options:int:";
    let reset_proxy = "object:object:;factory:callable:;options:int:";
    let object = "object:object:";
    add("ReflectionClass::newLazyGhost", new, 1, new_ghost);
    add("ReflectionClass::newLazyProxy", new_proxy, 1, new_lazy_proxy);
    add("ReflectionClass::resetAsLazyGhost", reset, 2, reset_ghost);
    add("ReflectionClass::resetAsLazyProxy", reset_proxy, 2, reset_lazy_proxy);
    add("ReflectionClass::initializeLazyObject", object, 1, initialize);
    add("ReflectionClass::isUninitializedLazyObject", object, 1, is_uninitialized);
    add("ReflectionClass::markLazyObjectAsInitialized", object, 1, mark_initialized);
    add("ReflectionClass::getLazyInitializer", object, 1, initializer);
    add("ReflectionProperty::setRawValueWithoutLazyInitialization", "object:object:;value:mixed:", 2, set_raw);
    add("ReflectionProperty::skipLazyInitialization", object, 1, skip);
    add("ReflectionProperty::isLazy", object, 1, is_lazy);
}

fn this(interp: &Interp, args: &Args) -> Result<Object> {
    match &args.this {
        Some(this) => Ok(this.clone()),
        None => Err(interp.error(format!("Non-static method {}() cannot be called statically", args.function.name))),
    }
}

/// A public property of the reflector itself.
fn name_of(reflector: &Object, property: &str) -> Vec<u8> {
    match reflector.props.borrow().get_str(property) {
        Some(Value::String(name)) => name.to_vec(),
        _ => Vec::new(),
    }
}

fn reflected_class(interp: &Interp, args: &Args, property: &str) -> Result<Rc<Class>> {
    let reflector = this(interp, args)?;
    interp.require_class(&name_of(&reflector, property))
}

/// The argument `index`, which must be an instance of `class`.
fn instance(interp: &Interp, args: &Args, index: usize, class: &Class) -> Result<Object> {
    let value = args.get(index);
    match &value {
        Value::Object(object) if interp.class_of(object).is_a(class.id) => Ok(object.clone()),
        _ => Err(interp.type_error(format!(
            "{}(): Argument #{} ($object) must be of type {}, {} given",
            args.function.name,
            index + 1,
            class.name_str(),
            value.type_name()
        ))),
    }
}

/// The callable and options that start at argument `first`.
fn request(interp: &Interp, args: &Args, first: usize, proxy: bool) -> Result<Request> {
    let initializer = args.get(first);
    let options = args.int_or(first + 1, 0);
    let refuse = |why: &str| {
        let message = format!("{}(): Argument #{} ($options) {why}", args.function.name, first + 2);
        interp.throw_new("ReflectionException", message)
    };
    if options & !(SKIP_INITIALIZATION_ON_SERIALIZE | SKIP_DESTRUCTOR) != 0 {
        return Err(refuse("contains invalid flags"));
    }
    if first == 0 && options & SKIP_DESTRUCTOR != 0 {
        return Err(refuse("does not accept ReflectionClass::SKIP_DESTRUCTOR"));
    }
    // A closure keeps the scope the callable was given from.
    let from_callable = interp.require_class(b"Closure")?;
    let method = from_callable.method(b"fromcallable").expect("Closure::fromCallable").clone();
    let passed = vec![Passed::value(initializer.clone())];
    let (closure, _) = interp.call_method(&method, None, from_callable.id, passed)?;
    Ok(Request { proxy, initializer, closure, options })
}

fn new_object(interp: &Interp, args: &mut Args, proxy: bool) -> Result<Value> {
    let class = reflected_class(interp, args, "name")?;
    let request = request(interp, args, 0, proxy)?;
    Ok(Value::Object(interp.new_lazy_object(&class, request)?))
}

fn new_ghost(interp: &Interp, args: &mut Args) -> Result<Value> {
    new_object(interp, args, false)
}

fn new_lazy_proxy(interp: &Interp, args: &mut Args) -> Result<Value> {
    new_object(interp, args, true)
}

fn reset(interp: &Interp, args: &mut Args, proxy: bool) -> Result<Value> {
    let class = reflected_class(interp, args, "name")?;
    let object = instance(interp, args, 0, &class)?;
    let request = request(interp, args, 1, proxy)?;
    if object.is_uninitialized_lazy() {
        return Err(interp.throw_new("ReflectionException", "Object is already lazy"));
    }
    interp.reset_as_lazy(&object, &class, request)?;
    Ok(Value::Null)
}

fn reset_ghost(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp, args, false)
}

fn reset_lazy_proxy(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp, args, true)
}

/// The instance an initialized lazy object stands for.
fn real_instance(object: &Object) -> Value {
    Value::Object(object.lazy_instance().unwrap_or_else(|| object.clone()))
}

fn initialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = reflected_class(interp, args, "name")?;
    let object = instance(interp, args, 0, &class)?;
    if object.is_uninitialized_lazy() {
        interp.lazy_target(&object)?;
    }
    Ok(real_instance(&object))
}

fn mark_initialized(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = reflected_class(interp, args, "name")?;
    let object = instance(interp, args, 0, &class)?;
    interp.mark_lazy_as_initialized(&object)?;
    Ok(real_instance(&object))
}

fn is_uninitialized(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = reflected_class(interp, args, "name")?;
    Ok(Value::Bool(instance(interp, args, 0, &class)?.is_uninitialized_lazy()))
}

fn initializer(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = reflected_class(interp, args, "name")?;
    let object = instance(interp, args, 0, &class)?;
    Ok(match object.lazy() {
        Some(lazy) if object.is_uninitialized_lazy() => lazy.initializer,
        _ => Value::Null,
    })
}

/// The object given to a `ReflectionProperty` method, its class and the
/// property as that class has it.
struct Target {
    object: Object,
    class: Rc<Class>,
    name: Vec<u8>,
    property: Option<Rc<PropertyInfo>>,
}

fn target(interp: &Interp, args: &Args) -> Result<Target> {
    let reflector = this(interp, args)?;
    let declaring = interp.require_class(&name_of(&reflector, "class"))?;
    let name = name_of(&reflector, "name");
    // An initialized proxy stands for its instance.
    let object = instance(interp, args, 0, &declaring)?.holder();
    let class = interp.class_of(&object);
    let property = super::members::effective_property(&declaring, &class, &name);
    Ok(Target { object, class, name, property })
}

/// The stored property, which is what lazy initialization is about.
fn backed(interp: &Interp, args: &Args, target: &Target) -> Result<Rc<PropertyInfo>> {
    let name = String::from_utf8_lossy(&target.name);
    let (kind, class) = match &target.property {
        None => ("dynamic", target.class.name_str()),
        Some(p) if p.is_static => ("static", interp.class(p.class_id).name_str()),
        Some(p) if p.is_virtual => ("virtual", interp.class(p.class_id).name_str()),
        // The reflectors write their properties in their own way.
        Some(_) if target.class.internal && target.class.name.starts_with(b"Reflection") => {
            let method = args.function.name.rsplit("::").next().unwrap_or_default();
            let message = format!("Cannot use {method}() on internal class {}", target.class.name_str());
            return Err(interp.throw_new("ReflectionException", message));
        }
        Some(p) => return Ok(p.clone()),
    };
    let method = args.function.name.rsplit("::").next().unwrap_or_default();
    let message = format!("Cannot use {method}() on {kind} property {class}::${name}");
    Err(interp.throw_new("ReflectionException", message))
}

fn set_raw(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = target(interp, args)?;
    let property = backed(interp, args, &target)?;
    let key = Key::from_str_value(&property.key);
    interp.write_without_initialization(&target.object, &key, || {
        super::members::write_raw(interp, &target.class, &target.object, &property, args.get(1))
    })?;
    Ok(Value::Null)
}

fn skip(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = target(interp, args)?;
    let property = backed(interp, args, &target)?;
    interp.skip_lazy_initialization(&target.object, &Key::from_str_value(&property.key))?;
    Ok(Value::Null)
}

fn is_lazy(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = target(interp, args)?;
    Ok(Value::Bool(match &target.property {
        Some(p) if !p.is_static && !p.is_virtual => target.object.is_lazy_property(&Key::from_str_value(&p.key)),
        _ => false,
    }))
}
