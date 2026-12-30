//! What `FFI`, `FFI\CData` and `FFI\CType` do: the functions their methods
//! call.
//!
//! Follows php-src ext/ffi/ffi.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use super::calls;
use super::data::{self, Data, error, load_pointer};
use super::parser::{self, Declarations, Symbol};
use super::types::{self, Kind, Type};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use crate::web::Sapi;
use blitz_ffi::{Library, memory};
use blitz_runtime::{Array, Key, Object, Value, convert};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

/// What an `FFI` object holds.
struct Instance {
    declarations: Declarations,
    /// Where each variable and function is.
    addresses: HashMap<String, usize>,
}

/// The instances `FFI::load` named a scope for.
#[derive(Default)]
struct Scopes(RefCell<HashMap<Vec<u8>, Rc<Instance>>>);

/// What an `FFI\CType` holds.
struct TypeHandle(Type);

/// `zend_ffi_validate_api_restriction`: with `ffi.enable` at "preload" only
/// the command line may use the API. Every object of the extension starts at
/// one of the functions that ask.
fn allowed(interp: &Interp) -> Result<()> {
    let setting = interp.ini.get("ffi.enable").unwrap_or_default().to_ascii_lowercase();
    let allowed = match setting.as_slice() {
        b"preload" => interp.sapi == Sapi::Cli,
        b"on" | b"yes" | b"true" => true,
        other => std::str::from_utf8(other).is_ok_and(|number| number.parse::<i64>().is_ok_and(|number| number != 0)),
    };
    if allowed {
        return Ok(());
    }
    Err(error(interp, "FFI API is restricted by \"ffi.enable\" configuration directive"))
}

pub fn register(table: &mut Table) {
    table.add_helper("__ffi_cdef", "code::;lib::", |interp, args| {
        allowed(interp)?;
        let lib = args.non_null(1).map(|_| args.str(1));
        let instance = define(interp, &args.str(0), lib.as_ref().map(|l| l.as_slice()))?;
        wrap(interp, "FFI", instance)
    });
    table.add_helper("__ffi_load", "filename::", load);
    table.add_helper("__ffi_scope", "name::", |interp, args| {
        allowed(interp)?;
        let name = args.str(0);
        let found = interp.state::<Scopes>().0.borrow().get(name.as_slice()).cloned();
        match found {
            Some(instance) => wrap(interp, "FFI", instance),
            None => Err(error(interp, format!("Failed loading scope '{}'", String::from_utf8_lossy(&name)))),
        }
    });
    table.add_helper("__ffi_call", "ffi::;name::;args::", call);
    table.add_helper("__ffi_variable", "ffi::;name::", variable);
    table.add_helper("__ffi_set_variable", "ffi::;name::;value::", set_variable);
    table.add_helper("__ffi_read", "data::;name::", read_property);
    table.add_helper("__ffi_write", "data::;name::;value::", write_property);
    table.add_helper("__ffi_dim_read", "data::;offset::", read_dimension);
    table.add_helper("__ffi_dim_write", "data::;offset::;value::", write_dimension);
    table.add_helper("__ffi_count", "data::", |interp, args| match cdata(interp, args, 0)?.type_.kind {
        Kind::Array { length, .. } => Ok(Value::Int(length.unwrap_or(0) as i64)),
        _ => Err(error(interp, "Attempt to count() on non C array")),
    });
    table.add_helper("__ffi_iterable", "data::", |interp, args| match cdata(interp, args, 0)?.type_.kind {
        Kind::Array { length, .. } => Ok(Value::Int(length.unwrap_or(0) as i64)),
        _ => Err(error(interp, "Attempt to iterate on non C array")),
    });
    table.add_helper("__ffi_invoke", "data::;args::", invoke);
    table.add_helper("__ffi_to_string", "data::", to_string);
    table.add_helper("__ffi_debug", "data::", debug);
    table.add_helper("__ffi_ctype", "type::;method::;argument::", ctype);
    table.add_helper("__ffi_free", "data::", free);
    table.add_helper("__ffi_typeof", "data::", |interp, args| {
        let type_ = cdata(interp, args, 0)?.type_.clone();
        type_object(interp, type_)
    });
    table.add_helper("__ffi_array_type", "type::;dimensions::", array_type);
    table.add_helper("__ffi_addr", "data::", address_of);
    table.add_helper("__ffi_sizeof", "data::", |interp, args| {
        Ok(Value::Int(type_of_argument(interp, args)?.size() as i64))
    });
    table.add_helper("__ffi_alignof", "data::", |interp, args| {
        Ok(Value::Int(type_of_argument(interp, args)?.align() as i64))
    });
    table.add_helper("__ffi_memcpy", "to::;from::;size::", memcpy);
    table.add_helper("__ffi_memcmp", "ptr1::;ptr2::;size::", memcmp);
    table.add_helper("__ffi_memset", "data::;value::;size::", |interp, args| {
        let size = length(interp, args, "FFI::memset", 3, "size")?;
        let target = region(interp, &args.get(0), size, "attempt to write over data boundary")?;
        memory::fill(target, args.int(1) as u8, size);
        Ok(Value::Null)
    });
    table.add_helper("__ffi_string", "data::;size::", string);
    table.add_helper("__ffi_is_null", "data::", |interp, args| {
        let data = cdata(interp, args, 0)?;
        match data.type_.kind {
            Kind::Pointer(_) => Ok(Value::Bool(load_pointer(data.live(interp)?) == 0)),
            _ => Err(error(interp, "FFI\\Cdata is not a pointer")),
        }
    });
}

fn wrap<T: 'static>(interp: &Interp, class: &str, inside: Rc<T>) -> Result<Value> {
    let object = interp.new_internal_object(class.as_bytes())?;
    object.set_internal(inside);
    Ok(Value::Object(object))
}

fn type_object(interp: &Interp, type_: Type) -> Result<Value> {
    let value = wrap(interp, "FFI\\CType", Rc::new(TypeHandle(type_)))?;
    if let Value::Object(object) = &value {
        object.set_order(type_order);
    }
    Ok(value)
}

/// Two `CType`s are equal if they are the same type
/// (`zend_ffi_ctype_compare_objects`).
fn type_order(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    let (a, b) = (a.internal::<TypeHandle>()?, b.internal::<TypeHandle>()?);
    Some(Some(if same_type(&a.0, &b.0) { Ordering::Equal } else { Ordering::Greater }))
}

fn same_type(a: &Type, b: &Type) -> bool {
    match (&a.kind, &b.kind) {
        (Kind::Pointer(x), Kind::Pointer(y)) => same_type(x, y),
        (Kind::Array { of: x, length: n, .. }, Kind::Array { of: y, length: m, .. }) => n == m && same_type(x, y),
        (Kind::Record(x), Kind::Record(y)) => Rc::ptr_eq(x, y),
        (Kind::Function(_), Kind::Function(_)) => types::compatible(a, b),
        (Kind::Int(x), Kind::Int(y)) => x == y,
        _ => a.kind_number() == b.kind_number() && a.name() == b.name(),
    }
}

fn held<T: 'static>(value: &Value) -> Option<Rc<T>> {
    match value {
        Value::Object(object) => object.internal::<T>(),
        _ => None,
    }
}

/// Pointers are compared by where they point.
pub fn order(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    let address = |object: &Object| {
        let data = object.internal::<Data>()?;
        match data.type_.kind {
            Kind::Pointer(_) => Some(load_pointer(data.address)),
            Kind::Array { .. } => Some(data.address),
            _ => None,
        }
    };
    Some(Some(address(a)?.cmp(&address(b)?)))
}

fn cdata(interp: &Interp, args: &Args, index: usize) -> Result<Rc<Data>> {
    data::of(&args.get(index)).ok_or_else(|| error(interp, "Use of an uninitialized FFI\\CData object"))
}

/// The class as dumps print it, with the C type after it
/// (`zend_ffi_get_class_name`).
pub fn class_name(object: &Object) -> Option<Vec<u8>> {
    let type_ = match (object.internal::<Data>(), object.internal::<TypeHandle>()) {
        (Some(data), _) => data.type_.clone(),
        (None, Some(handle)) => handle.0.clone(),
        _ => return None,
    };
    let mut name = object.class_name().to_vec();
    name.push(b':');
    name.extend_from_slice(type_.name().as_bytes());
    Some(name)
}

pub fn is_instance(value: &Value) -> bool {
    held::<Instance>(value).is_some()
}

/// Freed memory cannot be cloned.
pub fn check_clone(interp: &Interp, original: &Object) -> Result<()> {
    if let Some(data) = original.internal::<Data>() {
        data.live(interp)?;
    }
    Ok(())
}

/// Whether an object of this extension can be called: a `CData` that is a C
/// function or a pointer to one (`zend_ffi_cdata_get_closure`). `None` for
/// other objects.
pub fn callable(object: &Object) -> Option<bool> {
    let data = object.internal::<Data>()?;
    Some(match &data.type_.kind {
        Kind::Function(_) => true,
        Kind::Pointer(to) => matches!(to.kind, Kind::Function(_)),
        _ => false,
    })
}

/// A clone of a `CData` has a copy of the memory.
pub fn clone_state(original: &Object, copy: &Object) {
    let Some(data) = original.internal::<Data>() else { return };
    if data.address == 0 || data.block.as_ref().is_some_and(|b| b.address() == 0) {
        return;
    }
    let mut made = Data::new(data.type_.clone(), true);
    memory::copy(made.address, data.address, data.type_.size());
    made.keep = data.keep.clone();
    copy.set_internal(Rc::new(made));
}

fn parse_error(interp: &Interp, error: parser::Error) -> Unwind {
    interp.throw_new("FFI\\ParserException", error.0)
}

fn define(interp: &Interp, code: &[u8], lib: Option<&[u8]>) -> Result<Rc<Instance>> {
    let library = match lib {
        Some(name) => Library::open(name).map_err(|reason| {
            error(interp, format!("Failed loading '{}' ({reason})", String::from_utf8_lossy(name)))
        })?,
        None => Library::loaded(),
    };
    let mut declarations = Declarations::default();
    parser::declare(code, &mut declarations).map_err(|e| parse_error(interp, e))?;
    let mut addresses = HashMap::new();
    for (name, symbol) in &declarations.symbols {
        let what = match symbol {
            Symbol::Constant(_) => continue,
            Symbol::Variable(_) => "variable",
            Symbol::Function(_) => "function",
        };
        let real = declarations.aliases.get(name).unwrap_or(name);
        let Some(address) = library.symbol(real) else {
            return Err(error(interp, format!("Failed resolving C {what} '{name}'")));
        };
        addresses.insert(name.clone(), address);
    }
    Ok(Rc::new(Instance { declarations, addresses }))
}

/// The text of a `#define NAME "value"` line.
fn directive(interp: &Interp, code: &[u8], name: &str, file: &str) -> Result<Option<Vec<u8>>> {
    let mut found = None;
    for line in code.split(|&b| b == b'\n') {
        let line = String::from_utf8_lossy(line);
        let Some(rest) = line.trim().strip_prefix("#define") else { continue };
        let Some(rest) = rest.trim_start().strip_prefix(name) else { continue };
        let value = rest.trim().strip_prefix('"').and_then(|v| v.split_once('"'));
        let Some((value, _)) = value else {
            return Err(error(interp, format!("Failed loading '{file}', bad {name} define")));
        };
        if found.replace(value.as_bytes().to_vec()).is_some() {
            return Err(error(interp, format!("Failed loading '{file}', {name} defined twice")));
        }
    }
    Ok(found)
}

fn load(interp: &Interp, args: &mut Args) -> Result<Value> {
    allowed(interp)?;
    let path = args.str(0);
    let file = String::from_utf8_lossy(&path).into_owned();
    let read = interp.call_value(&Value::str("file_get_contents"), vec![Value::String(path)])?;
    let Value::String(code) = read else {
        return Err(error(interp, format!("Failed loading '{file}'")));
    };
    let scope = directive(interp, &code, "FFI_SCOPE", &file)?;
    let lib = directive(interp, &code, "FFI_LIB", &file)?;
    let instance = define(interp, &code, lib.as_deref())?;
    if let Some(scope) = scope {
        interp.state::<Scopes>().0.borrow_mut().insert(scope, instance.clone());
    }
    wrap(interp, "FFI", instance)
}

/// The type a `CType` or a type name stands for.
fn type_argument(interp: &Interp, instance: Option<&Instance>, value: &Value) -> Result<Type> {
    if let Some(handle) = held::<TypeHandle>(value) {
        return Ok(handle.0.clone());
    }
    let text = interp.to_string(value)?;
    let mut declarations = instance.map_or_else(Declarations::default, |i| i.declarations.clone());
    parser::type_name(&text, &mut declarations).map_err(|e| parse_error(interp, e))
}

/// A method call on an `FFI` object, or on the class.
fn call(interp: &Interp, args: &mut Args) -> Result<Value> {
    allowed(interp)?;
    let instance = held::<Instance>(&args.get(0));
    let name = String::from_utf8_lossy(&args.str(1)).into_owned();
    let list: Vec<Value> = args.array(2).iter().map(|(_, slot)| slot.get()).collect();
    let method = name.to_ascii_lowercase();
    if matches!(method.as_str(), "new" | "cast" | "type") {
        if instance.is_none() {
            interp.deprecated(format!("Calling FFI::{method}() statically is deprecated"))?;
        }
        let needed = if method == "cast" { 2 } else { 1 };
        if list.len() < needed {
            return Err(interp.throw_new(
                "ArgumentCountError",
                format!("FFI::{method}() expects at least {needed} argument(s), {} given", list.len()),
            ));
        }
        let type_ = type_argument(interp, instance.as_deref(), &list[0])?;
        return match method.as_str() {
            "type" => type_object(interp, type_),
            "cast" => cast(interp, type_, &list[1]),
            _ => {
                if type_.size() == 0 {
                    return Err(error(interp, "Cannot instantiate FFI\\CData of zero size"));
                }
                let owned = list.get(1).is_none_or(convert::to_bool);
                data::object(interp, Data::new(type_, owned))
            }
        };
    }
    let Some(instance) = instance else {
        return Err(error(interp, format!("Call to undefined method FFI::{name}()")));
    };
    match (instance.declarations.symbols.get(&name), instance.addresses.get(&name)) {
        (Some(Symbol::Function(type_)), Some(&address)) => match &type_.kind {
            Kind::Function(function) => calls::call(interp, &name, function, address, &list),
            _ => Err(error(interp, "Attempt to call non C function pointer")),
        },
        (Some(Symbol::Variable(type_)), Some(&address)) => {
            let target = match &type_.kind {
                Kind::Pointer(to) => Some((to, load_pointer(address))),
                _ => None,
            };
            match target {
                Some((to, target)) if target != 0 => match &to.kind {
                    Kind::Function(function) => calls::call(interp, &name, function, target, &list),
                    _ => Err(error(interp, "Attempt to call non C function pointer")),
                },
                _ => Err(error(interp, "Attempt to call non C function pointer")),
            }
        }
        _ => Err(error(interp, format!("Attempt to call undefined C function '{name}'"))),
    }
}

fn instance(interp: &Interp, args: &Args) -> Result<Rc<Instance>> {
    held::<Instance>(&args.get(0)).ok_or_else(|| error(interp, "Use of an uninitialized FFI object"))
}

fn variable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let instance = instance(interp, args)?;
    let name = String::from_utf8_lossy(&args.str(1)).into_owned();
    match (instance.declarations.symbols.get(&name), instance.addresses.get(&name)) {
        (Some(Symbol::Constant(value)), _) => Ok(Value::Int(*value)),
        (Some(Symbol::Variable(type_) | Symbol::Function(type_)), Some(&address)) => {
            let here = Data { type_: type_.clone(), address, block: None, owned: false, keep: Vec::new() };
            data::read(interp, &here, type_, address)
        }
        _ => Err(error(interp, format!("Attempt to read undefined C variable '{name}'"))),
    }
}

fn set_variable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let instance = instance(interp, args)?;
    let name = String::from_utf8_lossy(&args.str(1)).into_owned();
    match (instance.declarations.symbols.get(&name), instance.addresses.get(&name)) {
        (Some(Symbol::Variable(type_)), Some(&address)) => {
            if type_.is_const {
                return Err(error(interp, format!("Attempt to assign read-only C variable '{name}'")));
            }
            data::write(interp, type_, address, &args.get(2))?;
            Ok(Value::Null)
        }
        _ => Err(error(interp, format!("Attempt to assign undefined C variable '{name}'"))),
    }
}

/// The struct `$data->name` looks in, and where it is: itself or what it
/// points to.
fn record(interp: &Interp, data: &Data) -> Result<Option<(Type, usize)>> {
    Ok(match &data.type_.kind {
        Kind::Record(_) => Some((data.type_.clone(), data.live(interp)?)),
        Kind::Pointer(to) if matches!(to.kind, Kind::Record(_)) => {
            let target = load_pointer(data.live(interp)?);
            if target == 0 {
                return Err(error(interp, "NULL pointer dereference"));
            }
            Some((to.clone(), target))
        }
        _ => None,
    })
}

fn find_field(interp: &Interp, record: &Type, name: &str, verb: &str) -> Result<types::Field> {
    let found = match &record.kind {
        Kind::Record(r) => r.body.borrow().as_ref().and_then(|b| b.fields.iter().find(|f| f.name == name).cloned()),
        _ => None,
    };
    found.ok_or_else(|| error(interp, format!("Attempt to {verb} undefined field '{name}' of C struct/union")))
}

fn is_scalar(type_: &Type) -> bool {
    matches!(
        type_.kind,
        Kind::Bool | Kind::Char | Kind::Int(_) | Kind::Enum { .. } | Kind::Float | Kind::Double | Kind::LongDouble
    )
}

fn read_property(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    let name = String::from_utf8_lossy(&args.str(1)).into_owned();
    if is_scalar(&data.type_) {
        if name != "cdata" {
            return Err(error(interp, "Only 'cdata' property may be read"));
        }
        let address = data.live(interp)?;
        return data::read(interp, &data, &data.type_, address);
    }
    let Some((type_, address)) = record(interp, &data)? else {
        return Err(error(interp, format!("Attempt to read field '{name}' of non C struct/union")));
    };
    let field = find_field(interp, &type_, &name, "read")?;
    if let Some((first, width)) = field.bits {
        return Ok(data::read_bit_field(address, &field, first, width));
    }
    data::read(interp, &data, &field.type_, address + field.offset)
}

fn write_property(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = String::from_utf8_lossy(&args.str(1)).into_owned();
    // One made other than by this extension has no data.
    let Some(data) = data::of(&args.get(0)) else {
        return Err(error(interp, format!("Attempt to assign field '{name}' to uninitialized FFI\\CData object")));
    };
    let value = args.get(2);
    if is_scalar(&data.type_) {
        if name != "cdata" {
            return Err(error(interp, "Only 'cdata' property may be set"));
        }
        if data.type_.is_const {
            return Err(error(interp, "Attempt to assign read-only location"));
        }
        data::write(interp, &data.type_, data.live(interp)?, &value)?;
        return Ok(Value::Null);
    }
    let Some((type_, address)) = record(interp, &data)? else {
        return Err(error(interp, format!("Attempt to assign field '{name}' of non C struct/union")));
    };
    let field = find_field(interp, &type_, &name, "assign")?;
    if type_.is_const || data.type_.is_const {
        return Err(error(interp, "Attempt to assign read-only location"));
    }
    if field.type_.is_const {
        return Err(error(interp, format!("Attempt to assign read-only field '{name}'")));
    }
    match field.bits {
        Some((first, width)) => data::write_bit_field(address, &field, first, width, &value),
        None => data::write(interp, &field.type_, address + field.offset, &value)?,
    }
    Ok(Value::Null)
}

/// The element `$data[$offset]` names.
fn element(interp: &Interp, data: &Data, offset: &Value, verb: &str) -> Result<(Type, usize)> {
    let index = convert::to_int(offset);
    let (of, base) = match &data.type_.kind {
        Kind::Array { of, length, .. } => {
            if let Some(length) = *length
                && length > 0
                && (index < 0 || index as u64 >= length)
            {
                return Err(error(interp, "C array index out of bounds"));
            }
            (of.clone(), data.live(interp)?)
        }
        Kind::Pointer(to) => {
            let target = load_pointer(data.live(interp)?);
            if target == 0 {
                return Err(error(interp, "NULL pointer dereference"));
            }
            (to.clone(), target)
        }
        _ => return Err(error(interp, format!("Attempt to {verb} element of non C array"))),
    };
    let address = base.wrapping_add((index as usize).wrapping_mul(of.size()));
    Ok((of, address))
}

fn read_dimension(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    let (type_, address) = element(interp, &data, &args.get(1), "read")?;
    data::read(interp, &data, &type_, address)
}

fn write_dimension(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    if args.get(1).is_null() {
        return Err(error(interp, "Cannot add next element to object of type FFI\\CData"));
    }
    let (type_, address) = element(interp, &data, &args.get(1), "assign")?;
    if type_.is_const || (data.type_.is_const && matches!(data.type_.kind, Kind::Array { .. })) {
        return Err(error(interp, "Attempt to assign read-only location"));
    }
    data::write(interp, &type_, address, &args.get(2))?;
    Ok(Value::Null)
}

fn invoke(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    let list: Vec<Value> = args.array(1).iter().map(|(_, slot)| slot.get()).collect();
    let (type_, address) = match &data.type_.kind {
        Kind::Function(_) => (data.type_.clone(), data.live(interp)?),
        Kind::Pointer(to) => (to.clone(), load_pointer(data.live(interp)?)),
        _ => return Err(error(interp, "Attempt to call non C function pointer")),
    };
    let Kind::Function(function) = &type_.kind else {
        return Err(error(interp, "Attempt to call non C function pointer"));
    };
    if address == 0 {
        return Err(error(interp, "NULL pointer dereference"));
    }
    calls::call(interp, "{closure}", function, address, &list)
}

fn to_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    let address = data.live(interp)?;
    let value = match &data.type_.kind {
        Kind::Pointer(to) if data.type_.is_const || to.is_const => data::read(interp, &data, &data.type_, address)?,
        _ => data::scalar(&data.type_, address).unwrap_or_default(),
    };
    if !matches!(value, Value::String(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_)) {
        return Err(interp.error("Object of class FFI\\CData could not be converted to string"));
    }
    Ok(Value::String(interp.to_string(&value)?))
}

/// What `var_dump` shows (`zend_ffi_cdata_get_debug_info`).
fn debug(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    let address = data.live(interp)?;
    let mut shown = Array::new();
    match &data.type_.kind {
        Kind::Void | Kind::Function(_) => {}
        Kind::Pointer(to) => {
            let target = load_pointer(address);
            let value = if target == 0 {
                Value::Null
            } else if matches!(to.kind, Kind::Void) {
                Value::Int(target as i64)
            } else {
                data::read(interp, &data, to, target)?
            };
            shown.set(Key::Int(0), value);
        }
        Kind::Record(record) => {
            let fields = record.body.borrow().as_ref().map_or_else(Vec::new, |b| b.fields.clone());
            for field in fields {
                let at = address + field.offset;
                let value = match (field.bits, &field.type_.kind) {
                    (Some((first, width)), _) => data::read_bit_field(address, &field, first, width),
                    // A member of a union is not followed.
                    (None, Kind::Pointer(_)) if record.union && load_pointer(at) != 0 => {
                        Value::str(format!("{:#x}", load_pointer(at)))
                    }
                    (None, _) => data::read(interp, &data, &field.type_, at)?,
                };
                shown.set(Key::from_bytes(field.name.as_bytes()), value);
            }
        }
        Kind::Array { of, length, .. } => {
            for index in 0..length.unwrap_or(0) {
                let value = data::read(interp, &data, of, address + index as usize * of.size())?;
                shown.set(Key::Int(index as i64), value);
            }
        }
        _ => {
            let value = data::scalar(&data.type_, address).unwrap_or_default();
            shown.set(Key::from_bytes(b"cdata"), value);
        }
    }
    Ok(Value::array(shown))
}

/// `FFI::cast`.
fn cast(interp: &Interp, type_: Type, value: &Value) -> Result<Value> {
    let Some(old) = data::of(value) else {
        let number = !matches!(value, Value::String(_) | Value::Array(_) | Value::Object(_));
        if is_scalar(&type_) && number {
            let made = Data::new(type_.clone(), true);
            data::write(interp, &type_, made.address, value)?;
            return data::object(interp, made);
        }
        if matches!(type_.kind, Kind::Pointer(_)) && matches!(value, Value::Int(_) | Value::Null) {
            return data::object(interp, Data::pointer(type_, convert::to_int(value) as usize));
        }
        return Err(interp.type_error(format!(
            "FFI::cast(): Argument #2 ($ptr) must be of type FFI\\CData, {} given",
            value.type_name()
        )));
    };
    let address = old.live(interp)?;
    let made = match (&old.type_.kind, &type_.kind) {
        // A `void *` cast to what is not a pointer is followed.
        (Kind::Pointer(to), kind) if matches!(to.kind, Kind::Void) && !matches!(kind, Kind::Pointer(_)) => {
            old.view(type_.clone(), load_pointer(address))
        }
        (Kind::Array { of, .. }, Kind::Pointer(to)) if types::compatible(of, to) => {
            let mut pointer = Data::pointer(type_.clone(), address);
            pointer.keep = old.keep.clone();
            pointer.keep.extend(old.block.clone());
            pointer
        }
        (Kind::Pointer(to), Kind::Array { of, .. }) if types::compatible(to, of) => {
            old.view(type_.clone(), load_pointer(address))
        }
        _ if type_.size() > old.type_.size() => return Err(error(interp, "attempt to cast to larger type")),
        _ => {
            let mut view = old.view(type_.clone(), address);
            view.owned = old.owned;
            view
        }
    };
    data::object(interp, made)
}

/// The size or alignment asked about: of a type or of data.
fn type_of_argument(interp: &Interp, args: &Args) -> Result<Type> {
    match held::<TypeHandle>(&args.get(0)) {
        Some(handle) => Ok(handle.0.clone()),
        None => Ok(cdata(interp, args, 0)?.type_.clone()),
    }
}

fn address_of(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    let mut pointer = Data::pointer(types::pointer(data.type_.clone()), data.live(interp)?);
    pointer.keep = data.keep.clone();
    pointer.keep.extend(data.block.clone());
    data::object(interp, pointer)
}

fn free(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = cdata(interp, args, 0)?;
    let address = data.live(interp)?;
    if matches!(data.type_.kind, Kind::Pointer(_)) {
        let target = load_pointer(address);
        if target == 0 {
            return Err(error(interp, "NULL pointer dereference"));
        }
        // Memory made here is freed once, by its block.
        match data.keep.iter().find(|block| block.address() == target) {
            Some(block) => block.release(),
            None => memory::release(target),
        }
        memory::write(address, &0usize.to_ne_bytes());
    } else {
        match &data.block {
            Some(block) if block.address() == address => block.release(),
            _ => return Err(error(interp, "free() non a C pointer")),
        }
    }
    Ok(Value::Null)
}

fn array_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut type_ = type_of_argument(interp, args)?;
    if matches!(type_.kind, Kind::Function(_)) {
        return Err(error(interp, "Array of functions is not allowed"));
    }
    if matches!(type_.kind, Kind::Array { length: None, .. }) {
        return Err(error(interp, "Only the leftmost array can be undimensioned"));
    }
    if matches!(type_.kind, Kind::Void) {
        return Err(error(interp, "Array of void type is not allowed"));
    }
    if type_.incomplete() {
        return Err(error(interp, "Array of incomplete type is not allowed"));
    }
    let dimensions: Vec<Value> = args.array(1).iter().map(|(_, slot)| slot.get()).collect();
    for (index, dimension) in dimensions.iter().enumerate().rev() {
        let length = convert::to_int(dimension);
        if length < 0 {
            return Err(error(interp, "negative array index"));
        }
        if length == 0 && index != 0 {
            return Err(error(interp, "only the leftmost array can be undimensioned"));
        }
        if (length as u64).checked_mul(type_.size() as u64).is_none_or(|total| total > i64::MAX as u64) {
            return Err(error(interp, "Array size is too large"));
        }
        type_ = types::of(Kind::Array { of: type_, length: Some(length as u64), variable: false });
    }
    type_object(interp, type_)
}

/// A `$size` argument.
fn length(interp: &Interp, args: &Args, function: &str, position: usize, name: &str) -> Result<usize> {
    let size = args.int(position - 1);
    usize::try_from(size).map_err(|_| {
        interp.value_error(format!("{function}(): Argument #{position} (${name}) must be greater than or equal to 0"))
    })
}

/// The address of `size` bytes of C data: what a pointer points to, else the
/// data itself, which must be that large.
fn region(interp: &Interp, value: &Value, size: usize, boundary: &str) -> Result<usize> {
    let Some(data) = data::of(value) else {
        return Err(interp.type_error(format!("Expected FFI\\CData, {} given", value.type_name())));
    };
    let address = data.live(interp)?;
    if matches!(data.type_.kind, Kind::Pointer(_)) {
        return match load_pointer(address) {
            0 if size > 0 => Err(error(interp, "NULL pointer dereference")),
            target => Ok(target),
        };
    }
    if size > data.type_.size() {
        return Err(error(interp, boundary));
    }
    Ok(address)
}

fn memcpy(interp: &Interp, args: &mut Args) -> Result<Value> {
    let size = length(interp, args, "FFI::memcpy", 3, "size")?;
    let to = region(interp, &args.get(0), size, "Attempt to write over data boundary")?;
    match args.get(1) {
        Value::String(text) => {
            if size > text.len() {
                return Err(error(interp, "Attempt to read over string boundary"));
            }
            memory::write(to, &text[..size]);
        }
        from => memory::copy(to, region(interp, &from, size, "Attempt to read over data boundary")?, size),
    }
    Ok(Value::Null)
}

fn memcmp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let size = length(interp, args, "FFI::memcmp", 3, "size")?;
    let bytes = |index: usize| -> Result<Vec<u8>> {
        match args.get(index) {
            Value::String(text) => match text.get(..size) {
                Some(bytes) => Ok(bytes.to_vec()),
                None => Err(error(interp, "Attempt to read over string boundary")),
            },
            value => Ok(memory::read(region(interp, &value, size, "Attempt to read over data boundary")?, size)),
        }
    };
    Ok(Value::Int(bytes(0)?.cmp(&bytes(1)?) as i64))
}

fn string(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.non_null(1).is_some() {
        let size = length(interp, args, "FFI::string", 2, "size")?;
        let from = region(interp, &args.get(0), size, "attempt to read over data boundary")?;
        return Ok(Value::str(memory::read(from, size)));
    }
    let data = cdata(interp, args, 0)?;
    let address = data.live(interp)?;
    match &data.type_.kind {
        Kind::Pointer(to) if matches!(to.kind, Kind::Char) => match load_pointer(address) {
            0 => Err(error(interp, "NULL pointer dereference")),
            target => Ok(Value::str(memory::c_string(target))),
        },
        // An array ends at its first NUL or at its end.
        Kind::Array { of, length, .. } if matches!(of.kind, Kind::Char) => Ok(Value::str(match length {
            Some(length) if *length > 0 => {
                let mut bytes = memory::read(address, *length as usize);
                bytes.truncate(bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len()));
                bytes
            }
            _ => memory::c_string(address),
        })),
        _ => Err(error(interp, "FFI\\Cdata is not a C string")),
    }
}

fn ctype(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(handle) = held::<TypeHandle>(&args.get(0)) else {
        return Err(error(interp, "Use of an uninitialized FFI\\CType object"));
    };
    let type_ = &handle.0;
    let method = args.str(1);
    let number = |n: usize| Ok(Value::Int(n as i64));
    let wrong = |what: &str| Err(error(interp, format!("FFI\\CType is not {what}")));
    match method.as_slice() {
        b"getName" => Ok(Value::str(type_.name())),
        b"getKind" => Ok(Value::Int(type_.kind_number())),
        b"getSize" => number(type_.size()),
        b"getAlignment" => number(type_.align()),
        b"getAttributes" => Ok(Value::Int(type_.attributes())),
        b"getEnumKind" => match &type_.kind {
            Kind::Enum { base, .. } => Ok(Value::Int(types::integer(base.size, base.signed).kind_number())),
            _ => wrong("an enumeration"),
        },
        b"getArrayElementType" => match &type_.kind {
            Kind::Array { of, .. } => type_object(interp, of.clone()),
            _ => wrong("an array"),
        },
        b"getArrayLength" => match &type_.kind {
            Kind::Array { length, .. } => number(length.unwrap_or(0) as usize),
            _ => wrong("an array"),
        },
        b"getPointerType" => match &type_.kind {
            Kind::Pointer(to) => type_object(interp, to.clone()),
            _ => wrong("a pointer"),
        },
        b"getStructFieldNames" | b"getStructFieldOffset" | b"getStructFieldType" => {
            let Kind::Record(record) = &type_.kind else { return wrong("a structure") };
            let body = record.body.borrow();
            let fields = body.as_ref().map_or(&[][..], |b| &b.fields);
            if method.as_slice() == b"getStructFieldNames" {
                let names: Vec<Value> = fields.iter().map(|f| Value::str(f.name.as_bytes())).collect();
                return Ok(Value::array(Array::from_values(names)));
            }
            let name = args.str(2);
            let Some(field) = fields.iter().find(|f| f.name.as_bytes() == name.as_slice()) else {
                return Err(error(interp, "Wrong field name"));
            };
            match method.as_slice() {
                b"getStructFieldOffset" => number(field.offset),
                _ => type_object(interp, field.type_.clone()),
            }
        }
        _ => {
            let Kind::Function(function) = &type_.kind else { return wrong("a function") };
            match method.as_slice() {
                b"getFuncABI" => Ok(Value::Int(1)),
                b"getFuncReturnType" => type_object(interp, function.result.clone()),
                b"getFuncParameterCount" => number(function.params.len()),
                _ => match usize::try_from(args.int(2)).ok().and_then(|i| function.params.get(i)) {
                    Some(param) => type_object(interp, param.clone()),
                    None => Err(error(interp, "Wrong argument number")),
                },
            }
        }
    }
}
