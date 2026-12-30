//! The autoloader functions, `iterator_to_array`, `iterator_count` and
//! `iterator_apply`.

use crate::builtin::{Args, Table};
use crate::call::Passed;
use crate::call::callable::Target;
use crate::call::closure::{ClosureCode, ClosureData};
use crate::control::Result;
use crate::ext::standard::serialize::{Sequence, serialize_members, with_one_numbering, with_one_written_numbering};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Object, Str, Value};
use std::cell::RefCell;

pub fn register(table: &mut Table) {
    table.add_helper("__spl_serialize_each", "values:array:", serialize_each);
    table.add_helper("__spl_numbered", "read:string:;arguments:array:", numbered);
    table.add_helper("__spl_numbered_write", "write:mixed:", numbered_write);
    table.add_helper("__spl_numbered_read", "read:mixed:", numbered_read);
    table.add_helper("__spl_unserialize_next", "data:string:;offset:int:r;value:mixed:r;at:string:", unserialize_next);
    table.add("iterator_to_array", iterator_to_array);
    table.add("iterator_count", iterator_count);
    table.add("iterator_apply", iterator_apply);
    table.add("spl_classes", spl_classes);
    table.add("spl_autoload_call", spl_autoload_call);
    table.add("spl_autoload_register", spl_autoload_register);
    table.add("spl_autoload_unregister", spl_autoload_unregister);
    table.add("spl_autoload_functions", spl_autoload_functions);
    table.add("spl_autoload_extensions", spl_autoload_extensions);
    table.add_helper("__spl_reserve", "elements:int:", reserve);
}

/// Before a class written in PHP builds an array of `elements` values where
/// PHP allocates it in one piece.
fn reserve(interp: &Interp, args: &mut Args) -> Result<Value> {
    let elements = usize::try_from(args.int(0)).unwrap_or(0);
    interp.check_room(elements.saturating_mul(size_of::<Value>().max(16)))?;
    Ok(Value::Null)
}

/// The values of an SPL class's `C:` payload, written with one numbering so
/// that they can refer to each other (`spl_array`'s `var_hash`).
fn serialize_each(interp: &Interp, args: &mut Args) -> Result<Value> {
    let written = serialize_members(interp, &args.array(0), false)?;
    Ok(Value::array(Array::from_values(written.into_iter().map(Value::str))))
}

/// Runs `$read` with one numbering for all the pieces it reads.
fn numbered(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let read = interp.find_function(&name).expect("a helper of the SPL classes");
    let arguments: Vec<Value> = args.array(1).values().collect();
    let arguments = arguments.into_iter().map(Passed::value).collect();
    with_one_numbering(interp, || interp.call_with_values(&read, arguments))
}

/// Runs `$read` with one numbering for all it reads.
fn numbered_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let read = args.get(0);
    with_one_numbering(interp, || interp.call_value(&read, Vec::new()))
}

/// Runs `$write` with one numbering for all it serializes.
fn numbered_write(interp: &Interp, args: &mut Args) -> Result<Value> {
    let write = args.get(0);
    with_one_written_numbering(interp, || interp.call_value(&write, Vec::new()))
}

/// Reads the value at `$offset` of an SPL class's `C:` payload, numbered with
/// the values around it, as `php_var_unserialize` with the shared hash does.
/// `$offset` moves past the value, or to where reading failed.
fn unserialize_next(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    let at = String::from_utf8_lossy(&args.str(3)).into_owned();
    let offset = usize::try_from(args.int(1)).unwrap_or(0).min(data.len());
    let (value, end) = Sequence::new(interp, &at, &data).read_piece(offset)?;
    let found = value.is_some();
    let old = (args.cell(1).replace(Value::Int(end as i64)), args.cell(2).replace(value.unwrap_or(Value::Null)));
    drop(old);
    Ok(Value::Bool(found))
}

/// Calls `visit` at each position of a Traversable, until it returns false.
fn walk(interp: &Interp, object: Object, mut visit: impl FnMut(&Object) -> Result<bool>) -> Result<()> {
    let iterator = interp.iterator_of(object)?;
    interp.check_traversable(&iterator)?;
    interp.iterator_call(&iterator, "rewind")?;
    while convert::to_bool(&interp.iterator_call(&iterator, "valid")?) {
        if !visit(&iterator)? {
            break;
        }
        interp.iterator_call(&iterator, "next")?;
    }
    Ok(())
}

fn iterator_to_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let preserve_keys = args.len() < 2 || args.bool(1);
    let object = match args.get(0) {
        Value::Object(object) => object,
        Value::Array(array) if preserve_keys => return Ok(Value::Array(array)),
        Value::Array(array) => return Ok(Value::array(Array::from_values(array.values()))),
        _ => return Ok(Value::array(Array::new())),
    };
    let mut result = Array::new();
    walk(interp, object, |iterator| {
        let value = interp.iterator_call(iterator, "current")?;
        if preserve_keys {
            let key = interp.iterator_call(iterator, "key")?;
            let key = interp.array_key(&key)?;
            result.set(key, value);
        } else {
            result.push(value);
        }
        Ok(true)
    })?;
    Ok(Value::array(result))
}

/// Only moves through the positions: `current()` and `key()` are not called.
fn iterator_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = match args.get(0) {
        Value::Object(object) => object,
        Value::Array(array) => return Ok(Value::Int(array.len() as i64)),
        _ => return Ok(Value::Int(0)),
    };
    let mut count = 0;
    walk(interp, object, |_| {
        count += 1;
        Ok(true)
    })?;
    Ok(Value::Int(count))
}

/// The result counts the calls, including the one that returned a false value
/// and so stopped the walk.
fn iterator_apply(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(object) = args.object(0) else {
        return Ok(Value::Int(0));
    };
    let callback = args.get(1);
    let arguments: Vec<Value> = match args.get(2) {
        Value::Array(array) => array.values().collect(),
        _ => Vec::new(),
    };
    let mut count = 0;
    walk(interp, object, |_| {
        let keep_going = interp.call_value(&callback, arguments.clone())?;
        count += 1;
        Ok(convert::to_bool(&keep_going))
    })?;
    Ok(Value::Int(count))
}

/// The classes and interfaces that belong to SPL, as PHP lists them.
const CLASSES: &str = "AppendIterator ArrayIterator ArrayObject BadFunctionCallException BadMethodCallException \
    CachingIterator CallbackFilterIterator DirectoryIterator DomainException EmptyIterator FilesystemIterator \
    FilterIterator GlobIterator InfiniteIterator InvalidArgumentException IteratorIterator LengthException \
    LimitIterator LogicException MultipleIterator NoRewindIterator OuterIterator OutOfBoundsException \
    OutOfRangeException OverflowException ParentIterator RangeException RecursiveArrayIterator \
    RecursiveCachingIterator RecursiveCallbackFilterIterator RecursiveDirectoryIterator RecursiveFilterIterator \
    RecursiveIterator RecursiveIteratorIterator RecursiveRegexIterator RecursiveTreeIterator RegexIterator \
    RuntimeException SeekableIterator SplDoublyLinkedList SplFileInfo SplFileObject SplFixedArray SplHeap \
    SplMinHeap SplMaxHeap SplObjectStorage SplObserver SplPriorityQueue SplQueue SplStack SplSubject \
    SplTempFileObject UnderflowException UnexpectedValueException";

fn spl_classes(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let mut out = Array::new();
    for name in CLASSES.split_ascii_whitespace() {
        out.set(Key::from_bytes(name.as_bytes()), Value::from(name));
    }
    Ok(Value::array(out))
}

/// Two loaders are the same if they call the same function of the same object,
/// however they were written.
pub(crate) fn same_loader(a: &Target, b: &Target) -> bool {
    fn called(target: &Target) -> Target {
        if let Target::Closure(object) = target
            && let Some(closure) = object.internal::<ClosureData>()
            && let ClosureCode::Target(inner) = &closure.code
        {
            return (**inner).clone();
        }
        match target {
            // A static method is the same one with or without an object.
            Target::Method { method, static_class, .. } if method.is_static => {
                Target::Method { method: method.clone(), this: None, static_class: *static_class }
            }
            _ => target.clone(),
        }
    }
    called(a).is_same(&called(b))
}

fn position(interp: &Interp, loader: &Target) -> Option<usize> {
    interp.autoloaders.borrow().iter().position(|(known, _)| same_loader(known, loader))
}

fn is_autoload_call(target: &Target) -> bool {
    matches!(target, Target::Builtin(builtin) if builtin.name == "spl_autoload_call")
}

fn spl_autoload_register(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.len() > 1 && !args.bool(1) {
        interp.notice("spl_autoload_register(): Argument #2 ($do_throw) has been ignored, spl_autoload_register() will always throw")?;
    }
    let callback = args.non_null(0).unwrap_or_else(|| Value::str("spl_autoload"));
    let loader = interp.require_callable(&callback)?;
    if is_autoload_call(&loader) {
        return Err(interp.value_error(
            "spl_autoload_register(): Argument #1 ($callback) must not be the spl_autoload_call() function",
        ));
    }
    if position(interp, &loader).is_none() {
        let mut loaders = interp.autoloaders.borrow_mut();
        let at = if args.bool(2) { 0 } else { loaders.len() };
        let object = match callback {
            Value::Object(object) => Some(object),
            _ => None,
        };
        loaders.insert(at, (loader, object));
    }
    Ok(Value::Bool(true))
}

fn spl_autoload_unregister(interp: &Interp, args: &mut Args) -> Result<Value> {
    let loader = interp.require_callable(&args.get(0))?;
    if is_autoload_call(&loader) {
        interp.deprecated(
            "spl_autoload_unregister(): Using spl_autoload_call() as a callback for spl_autoload_unregister() is deprecated, to remove all registered autoloaders, call spl_autoload_unregister() for all values returned from spl_autoload_functions()",
        )?;
        let old = std::mem::take(&mut *interp.autoloaders.borrow_mut());
        drop(old);
        return Ok(Value::Bool(true));
    }
    let Some(found) = position(interp, &loader) else {
        return Ok(Value::Bool(false));
    };
    // The loader is dropped after the borrow ends: destructors may run.
    let old = interp.autoloaders.borrow_mut().remove(found);
    drop(old);
    Ok(Value::Bool(true))
}

/// A registered loader as `spl_autoload_functions` shows it.
fn callable_value(interp: &Interp, loader: &Target) -> Value {
    let pair = |this: &Option<Object>, class: usize, name: &Str| {
        let first = match this {
            Some(object) => Value::Object(object.clone()),
            None => Value::String(interp.class(class).name.clone()),
        };
        Value::array(Array::from_values([first, Value::String(name.clone())]))
    };
    match loader {
        Target::Function(function) => Value::String(function.name.clone()),
        Target::Builtin(builtin) => Value::from(builtin.name.clone()),
        Target::Method { method, this, static_class } => pair(this, *static_class, &method.name),
        Target::Magic { name, this, static_class, .. } => pair(this, *static_class, name),
        Target::Closure(object) => Value::Object(object.clone()),
    }
}

fn spl_autoload_functions(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let loaders = interp.autoloaders.borrow().clone();
    Ok(Value::array(Array::from_values(loaders.iter().map(|(loader, object)| match object {
        Some(object) => Value::Object(object.clone()),
        None => callable_value(interp, loader),
    }))))
}

/// Runs the registered autoloaders for a class that does not exist yet.
fn spl_autoload_call(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.autoload_class(&args.str(0))?;
    Ok(Value::Null)
}

/// The file endings `spl_autoload` tries.
#[derive(Default)]
struct Extensions(RefCell<Option<Vec<u8>>>);

fn spl_autoload_extensions(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = interp.state::<Extensions>();
    if args.non_null(0).is_some() {
        *state.0.borrow_mut() = Some(args.str(0).to_vec());
    }
    let current = state.0.borrow().clone();
    Ok(Value::str(current.unwrap_or_else(|| b".inc,.php".to_vec())))
}
