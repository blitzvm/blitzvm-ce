//! Class constants and properties: what they are and their values.
//!
//! Follows `ext/reflection/php_reflection.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::classes::visibility_bit;
use super::code;
use super::types::describe_type;
use super::{class_argument, inheritance_depth, map, record, string_or_false, Register};
use crate::builtin::Args;
use crate::class::{Class, PropertyInfo};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Key, Object, Value};
use blitz_syntax::ast::{ExprKind, Visibility};
use std::rc::Rc;

pub(super) fn register(add: &mut Register) {
    add("constants", "class:mixed:", 1, constants);
    add("constant_value", "class:mixed:;name:string:", 2, constant_value);
    add("properties", "class:mixed:", 1, properties);
    add("property_default", "class:mixed:;name:string:", 2, property_default);
    add("property_get", "class:mixed:;name:string:;object:?object:", 3, property_get);
    add("property_set", "class:mixed:;name:string:;object:?object:;value:mixed:", 4, property_set);
    add("property_raw_get", "class:mixed:;name:string:;object:object:", 3, property_raw_get);
    add("property_raw_set", "class:mixed:;name:string:;object:object:;value:mixed:", 4, property_raw_set);
    add("property_state", "class:mixed:;name:string:;object:object:", 3, property_state);
    add("property_initialized", "class:mixed:;name:string:;object:?object:", 3, property_initialized);
}

/// Where a member stands in a listing: a class written in PHP lists its own
/// first and then its parents', an internal one has its parents' first, as it
/// inherits before declaring (`zend_register_internal_class_ex`).
fn listing_place(interp: &Interp, class: &Class, declaring: usize) -> (bool, usize) {
    let depth = inheritance_depth(class, declaring);
    match interp.class(declaring).internal {
        true => (true, usize::MAX - depth),
        false => (false, depth),
    }
}

fn constants(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let mut constants: Vec<_> = class.constants.iter().collect();
    constants.sort_by_key(|(_, c)| listing_place(interp, &class, c.class_id));
    let mut entries = Vec::new();
    for (name, constant) in constants {
        let final_bit = if constant.is_final { 32 } else { 0 };
        let entry = record([
            ("class", Value::String(interp.class(constant.class_id).name.clone())),
            ("modifiers", Value::Int(visibility_bit(constant.visibility) | final_bit)),
            ("case", Value::Bool(constant.is_case)),
            ("type", describe_type(interp, constant.type_.as_ref(), Some(constant.class_id))),
            ("doc", string_or_false(constant.doc_comment.as_deref())),
        ]);
        entries.push((name.clone(), entry));
    }
    Ok(map(entries))
}

fn constant_value(interp: &Interp, args: &mut Args) -> Result<Value> {
    match class_argument(interp, args, 0)? {
        Some(class) => interp.class_constant(&class, &args.str(1)),
        None => Ok(Value::Null),
    }
}

/// ReflectionProperty::IS_*.
fn property_modifiers(property: &PropertyInfo) -> i64 {
    let mut bits = visibility_bit(property.visibility);
    if property.is_static {
        bits |= 16;
    }
    if property.is_final {
        bits |= 32;
    }
    if property.is_abstract {
        bits |= 64;
    }
    if property.is_readonly {
        bits |= 128;
    }
    if property.is_virtual {
        bits |= 512;
    }
    // The set visibility only shows when it narrows the read visibility.
    if property.set_visibility != property.visibility {
        match property.set_visibility {
            Visibility::Protected => bits |= 2048,
            // `private(set)` also makes the property final.
            Visibility::Private => bits |= 4096 | 32,
            Visibility::Public => {}
        }
    }
    bits
}

fn is_promoted(interp: &Interp, property: &PropertyInfo) -> bool {
    let declaring = interp.class(property.class_id);
    let constructor = declaring.method(b"__construct").and_then(|m| m.function());
    constructor.is_some_and(|f| code::facts(f).parameters.iter().any(|p| p.promoted && p.name == *property.name))
}

fn describe_property(interp: &Interp, class: &Class, property: &PropertyInfo) -> Value {
    let declaring = interp.class(property.class_id);
    let hidden = property.visibility == Visibility::Private && property.class_id != class.id;
    let has_default = !property.is_virtual && (property.default.is_some() || property.type_.is_none());
    // A hooked property of an interface is abstract.
    let abstract_bit = if declaring.is_interface() && property.has_hooks() { 64 } else { 0 };
    record([
        ("class", Value::String(declaring.name.clone())),
        ("modifiers", Value::Int(property_modifiers(property) | abstract_bit)),
        ("hidden", Value::Bool(hidden)),
        ("type", describe_type(interp, property.type_.as_ref(), Some(property.class_id))),
        ("doc", string_or_false(property.doc_comment.as_deref())),
        ("hasDefault", Value::Bool(has_default)),
        ("promoted", Value::Bool(is_promoted(interp, property))),
        ("getHook", hook(property.get_hook.as_ref().map(|f| code::facts(f).is_final))),
        ("setHook", hook(property.set_hook.as_ref().map(|f| code::facts(f).is_final))),
    ])
}

/// Null without the hook, else whether it is final.
fn hook(is_final: Option<bool>) -> Value {
    is_final.map_or(Value::Null, Value::Bool)
}

fn properties(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let mut properties: Vec<_> = class.properties.iter().collect();
    properties.sort_by_key(|(_, p)| listing_place(interp, &class, p.class_id));
    let mut entries: Vec<_> =
        properties.into_iter().map(|(name, p)| (name.clone(), describe_property(interp, &class, p))).collect();
    if class.is_enum() {
        // The interpreter makes these without declaring them.
        entries.insert(0, (b"name".to_vec(), enum_property(interp, &class, "string")));
        if let Some(backing) = class.enum_backing {
            entries.insert(1, (b"value".to_vec(), enum_property(interp, &class, backing)));
        }
    }
    Ok(map(entries))
}

/// An enum's `public protected(set) readonly` property.
fn enum_property(interp: &Interp, class: &Class, type_: &str) -> Value {
    let type_ = crate::builtin::parse_type(type_);
    record([
        ("class", Value::String(class.name.clone())),
        ("modifiers", Value::Int(1 | 128 | 2048)),
        ("hidden", Value::Bool(false)),
        ("type", describe_type(interp, type_.as_ref(), None)),
        ("doc", Value::Bool(false)),
        ("hasDefault", Value::Bool(false)),
        ("promoted", Value::Bool(false)),
        ("getHook", Value::Null),
        ("setHook", Value::Null),
    ])
}

fn property_default(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Null);
    };
    let info = class.properties.get(args.str(1).as_slice());
    match info.and_then(|p| p.default.as_ref().map(|d| (d, p.class_id))) {
        Some((default, declaring)) if !matches!(default.kind, ExprKind::Null) => {
            interp.evaluate_constant(default, Some(declaring))
        }
        _ => Ok(Value::Null),
    }
}

/// The key of a property in an object's table: the declared one, or the plain
/// name for a dynamic property.
fn object_key(class: &Class, name: &[u8]) -> Key {
    match class.properties.get(name) {
        Some(info) if !info.is_static => Key::Str(info.key.clone()),
        _ => Key::from_bytes(name),
    }
}

/// Reading through reflection ignores visibility but runs hooks, so hooked
/// and untouched properties go the usual way, seen from the declaring class.
fn property_get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Null);
    };
    let name = args.str(1);
    let info = class.properties.get(name.as_slice()).cloned();
    if let Some(info) = info.as_ref().filter(|p| p.is_static) {
        let cell = interp.static_cell_of(&class, &name, Some(info.class_id))?;
        let value = cell.borrow().clone();
        return match value {
            Value::Uninit => Err(interp.error(format!(
                "Typed static property {}::${} must not be accessed before initialization",
                interp.class(info.class_id).name_str(),
                String::from_utf8_lossy(&name)
            ))),
            value => Ok(value),
        };
    }
    let Some(object) = args.object(2) else {
        return Ok(Value::Null);
    };
    let stored = object.props.borrow().get(&object_key(&class, &name));
    let hooked = info.as_ref().is_some_and(|p| p.has_hooks());
    match stored {
        Some(value) if !hooked && !matches!(value, Value::Uninit) => Ok(value),
        _ => in_scope_of(interp, info.map(|p| p.class_id), || interp.read_property(&object, &name)),
    }
}

fn property_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Null);
    };
    let name = args.str(1);
    let value = args.get(3);
    let info = class.properties.get(name.as_slice()).cloned();
    if let Some(info) = info.as_ref().filter(|p| p.is_static) {
        let cell = interp.static_cell_of(&class, &name, Some(info.class_id))?;
        let value = typed(interp, &class, info, value)?;
        // Another property may hold this one by reference.
        let value = interp.typed_reference_value(&cell, value)?;
        let old = cell.replace(value);
        drop(old);
        return Ok(Value::Null);
    }
    if let Some(object) = args.object(2) {
        in_scope_of(interp, info.map(|p| p.class_id), || interp.write_property(&object, &name, value))?;
    }
    Ok(Value::Null)
}

fn property_initialized(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    let name = args.str(1);
    if let Some(info) = class.properties.get(name.as_slice()).filter(|p| p.is_static) {
        let cell = interp.static_cell_of(&class, &name, Some(info.class_id))?;
        let initialized = !matches!(*cell.borrow(), Value::Uninit);
        return Ok(Value::Bool(initialized));
    }
    let virtual_ = class.properties.get(name.as_slice()).is_some_and(|p| p.is_virtual);
    let stored = match args.object(2) {
        Some(object) => stored_value(interp, &object, &object_key(&class, &name))?,
        None => None,
    };
    Ok(Value::Bool(virtual_ || stored.is_some_and(|v| !matches!(v, Value::Uninit))))
}

/// What is stored under `key`; a lazy property is initialized first.
fn stored_value(interp: &Interp, object: &Object, key: &Key) -> Result<Option<Value>> {
    let object = match object.is_lazy_property(key) || object.is_lazy() {
        true => interp.lazy_target(object)?,
        false => object.clone(),
    };
    let value = object.props.borrow().get(key);
    Ok(value)
}

/// The property raw access to `object` is about: a private one is that of the
/// reflector's class, any other that of the object's (`reflection_property_get_effective_prop`).
pub(super) fn effective_property(declaring: &Class, class: &Class, name: &[u8]) -> Option<Rc<PropertyInfo>> {
    declaring
        .properties
        .get(name)
        .filter(|p| p.visibility == Visibility::Private)
        .or_else(|| class.properties.get(name))
        .cloned()
}

/// The stored value, hooks and visibility aside.
fn property_raw_get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (Some(class), Some(object)) = (class_argument(interp, args, 0)?, args.object(2)) else {
        return Ok(Value::Null);
    };
    let name = args.str(1);
    let key = match effective_property(&class, &interp.class_of(&object), &name) {
        Some(info) if !info.is_static => Key::Str(info.key.clone()),
        _ => Key::from_bytes(&name),
    };
    let stored = object.props.borrow().get(&key);
    match stored {
        Some(value) if !matches!(value, Value::Uninit) => Ok(value),
        // The usual read reports the undefined or uninitialized property.
        _ => in_scope_of(interp, Some(class.id), || interp.read_property(&object, &name)),
    }
}

fn property_raw_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (Some(class), Some(object)) = (class_argument(interp, args, 0)?, args.object(2)) else {
        return Ok(Value::Null);
    };
    let name = args.str(1);
    let value = args.get(3);
    let of_object = interp.class_of(&object);
    match effective_property(&class, &of_object, &name) {
        Some(info) => write_raw(interp, &of_object, &object, &info, value)?,
        None => in_scope_of(interp, Some(class.id), || interp.write_property(&object, &name, value))?,
    }
    Ok(Value::Null)
}

/// Writes the stored value of a property, past its hooks.
pub(super) fn write_raw(
    interp: &Interp,
    class: &Class,
    object: &Object,
    info: &PropertyInfo,
    value: Value,
) -> Result<()> {
    if info.has_hooks() {
        let value = typed(interp, class, info, value)?;
        return interp.store_backing(object, &Key::from_str_value(&info.key), value);
    }
    in_scope_of(interp, Some(info.class_id), || interp.write_property(object, &info.name, value))
}

/// The value converted to the property's type, or PHP's TypeError.
fn typed(interp: &Interp, class: &Class, info: &PropertyInfo, value: Value) -> Result<Value> {
    let Some(type_) = &info.type_ else {
        return Ok(value);
    };
    match interp.coerce_to_type(value, type_, Some(info.class_id), Some(info.class_id), false)? {
        Ok(value) => Ok(value),
        Err(value) => Err(interp.type_error(format!(
            "Cannot assign {} to property {}::${} of type {}",
            value.type_name(),
            class.name_str(),
            String::from_utf8_lossy(&info.name),
            interp.declared_type_display(type_, info.class_id)
        ))),
    }
}

/// "set", "uninitialized" (typed, never written) or "unset".
fn property_state(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (Some(class), Some(object)) = (class_argument(interp, args, 0)?, args.object(2)) else {
        return Ok(Value::Null);
    };
    let stored = stored_value(interp, &object, &object_key(&class, &args.str(1)))?;
    Ok(Value::str(match stored {
        Some(Value::Uninit) => "uninitialized",
        Some(_) if interp.may_reinitialize(&object, &args.str(1)) => "reinitializable",
        Some(_) => "set",
        None => "unset",
    }))
}

/// Runs `action` as if it were code of the class `scope`.
fn in_scope_of<T>(interp: &Interp, scope: Option<usize>, action: impl FnOnce() -> Result<T>) -> Result<T> {
    let old = interp.scope.replace((scope, None, scope));
    let result = action();
    let inner = interp.scope.replace(old);
    drop(inner);
    result
}
