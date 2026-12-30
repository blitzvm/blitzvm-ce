//! Functions about functions, arguments, variables and constants.
//!
//! Follows `ext/standard/array.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::ext::reflection::extension_of_function;
use crate::call::callable::{is_helper_name, Target};
use crate::call::Passed;
use crate::class::Class;
use crate::control::{Result, Unwind};
use crate::frame::Frame;
use crate::interp::{Interp, PRELUDE_FILE};
use blitz_runtime::{Array, Key, Slot, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add_with_frame("func_num_args", func_num_args);
    table.add_with_frame("func_get_arg", func_get_arg);
    table.add_with_frame("func_get_args", func_get_args);
    table.add_with_frame("get_defined_vars", get_defined_vars);
    table.add_with_frame("compact", compact);
    table.add_with_frame("extract", extract);
    table.add("clone", clone);
    table.add("exit", exit);
    table.alias("die", "exit");
    table.add("function_exists", function_exists);
    table.add("get_defined_functions", get_defined_functions);
    table.add("extension_loaded", extension_loaded);
    table.add("get_extension_funcs", get_extension_funcs);
    table.add("get_loaded_extensions", get_loaded_extensions);
    table.add("call_user_func", call_user_func);
    table.add("call_user_func_array", call_user_func_array);
    table.add("forward_static_call", forward_static_call);
    table.add("forward_static_call_array", forward_static_call_array);
    table.add("define", define);
    table.add("defined", defined);
    table.add("constant", constant);
    table.add("get_defined_constants", get_defined_constants);
    table.add("register_shutdown_function", register_shutdown_function);
    table.add("ini_get", ini_get);
    table.add("ini_set", ini_set);
    table.add("ini_get_all", ini_get_all);
    table.add("ini_parse_quantity", ini_parse_quantity);
    table.alias("ini_alter", "ini_set");
    table.add("ini_restore", ini_restore);
    table.add("get_include_path", get_include_path);
    table.add("set_include_path", set_include_path);
    table.add("get_included_files", get_included_files);
    table.alias("get_required_files", "get_included_files");
    table.add("debug_backtrace", debug_backtrace);
    table.add("debug_print_backtrace", debug_print_backtrace);
    table.add("gc_collect_cycles", gc_collect_cycles);
    table.add("gc_enable", gc_enable);
    table.add("gc_disable", gc_disable);
    table.add("gc_mem_caches", gc_mem_caches);
    table.add("gc_status", gc_status);
    table.add("__generator_debug", generator_debug);
    table.add("gc_enabled", gc_enabled);
    table.add("get_debug_type", get_debug_type);
    table.add("php_sapi_name", php_sapi_name);
    table.add("phpversion", phpversion);
}

/// `clone` as a function: what `clone(...)`, `'clone'` and spread arguments
/// call.
fn clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let changes = (args.values.len() > 1).then(|| args.get(1));
    let (scope, _, _) = interp.calling_scope();
    interp.clone_value(args.get(0), changes, scope)
}

/// `exit` and `die`: a string is printed, a number is the exit status.
fn exit(interp: &Interp, args: &mut Args) -> Result<Value> {
    match args.get(0) {
        Value::Int(status) => interp.exit_status.set(status as i32),
        Value::String(text) => interp.echo(&text)?,
        _ => {}
    }
    Err(Unwind::Exit)
}

fn require_function(interp: &Interp, frame: &Frame, name: &str) -> Result<()> {
    if frame.function.is_some() {
        return Ok(());
    }
    Err(interp.error(format!("{name}() cannot be called from the global scope")))
}

fn func_num_args(interp: &Interp, frame: &mut Frame, _args: &mut Args) -> Result<Value> {
    if frame.function.is_none() {
        return Err(interp.error("func_num_args() must be called from a function context"));
    }
    Ok(Value::Int(frame.args.len() as i64))
}

/// The current value of parameter `index`, or the extra argument.
fn argument(frame: &Frame, index: usize) -> Value {
    let parameter = frame.function.as_ref().and_then(|f| f.decl.parameters.get(index));
    match parameter {
        Some(p) if !p.variadic => frame.lookup(&p.name.name).map_or(Value::Null, |c| c.borrow().clone()),
        _ => frame.args.get(index).map(Slot::get).unwrap_or_default(),
    }
}

fn func_get_arg(interp: &Interp, frame: &mut Frame, args: &mut Args) -> Result<Value> {
    require_function(interp, frame, "func_get_arg")?;
    let position = args.int(0);
    if position < 0 {
        return Err(interp.value_error("func_get_arg(): Argument #1 ($position) must be greater than or equal to 0"));
    }
    if position as usize >= frame.args.len() {
        return Err(interp.value_error(
            "func_get_arg(): Argument #1 ($position) must be less than the number of the arguments passed to the currently executed function",
        ));
    }
    Ok(argument(frame, position as usize))
}

fn func_get_args(interp: &Interp, frame: &mut Frame, _args: &mut Args) -> Result<Value> {
    require_function(interp, frame, "func_get_args")?;
    let values = (0..frame.args.len()).map(|i| argument(frame, i));
    Ok(Value::array(Array::from_values(values)))
}

fn get_defined_vars(_interp: &Interp, frame: &mut Frame, _args: &mut Args) -> Result<Value> {
    let mut array = Array::new();
    for (name, cell) in frame.vars.borrow().iter() {
        if name != b"this" && !matches!(*cell.borrow(), Value::Uninit) {
            array.set_slot(Key::from_bytes(name), Slot::Value(cell.borrow().clone()));
        }
    }
    Ok(Value::array(array))
}

fn compact(interp: &Interp, frame: &mut Frame, args: &mut Args) -> Result<Value> {
    fn add(interp: &Interp, frame: &Frame, out: &mut Array, name: &Value, position: usize, parents: &mut Vec<*const Array>) -> Result<()> {
        interp.check_stack()?;
        match name {
            Value::String(s) => {
                let value = if s.as_slice() == b"this" {
                    // Without an object `this` is left out silently.
                    if frame.this.is_none() {
                        return Ok(());
                    }
                    frame.this.clone().map(Value::Object)
                } else {
                    frame.lookup(s).map(|c| c.borrow().clone()).filter(|v| !matches!(v, Value::Uninit))
                };
                match value {
                    Some(value) => out.set(Key::from_str_value(s), value),
                    None => interp.warning(format!("compact(): Undefined variable ${}", String::from_utf8_lossy(s)))?,
                }
            }
            Value::Array(names) => {
                if parents.contains(&Rc::as_ptr(names)) {
                    return Err(interp.error("Recursion detected"));
                }
                parents.push(Rc::as_ptr(names));
                for name in names.values() {
                    add(interp, frame, out, &name, position, parents)?;
                }
                parents.pop();
            }
            other => interp.warning(format!(
                "compact(): Argument #{position} must be string or array of strings, {} given",
                other.type_name()
            ))?,
        }
        Ok(())
    }
    let mut out = Array::new();
    for (i, name) in args.values.clone().iter().enumerate() {
        add(interp, frame, &mut out, name, i + 1, &mut Vec::new())?;
    }
    Ok(Value::array(out))
}

fn extract(interp: &Interp, frame: &mut Frame, args: &mut Args) -> Result<Value> {
    const OVERWRITE: i64 = 0;
    const SKIP: i64 = 1;
    const PREFIX_SAME: i64 = 2;
    const PREFIX_ALL: i64 = 3;
    const PREFIX_INVALID: i64 = 4;
    const PREFIX_IF_EXISTS: i64 = 5;
    const IF_EXISTS: i64 = 6;
    const REFS: i64 = 0x100;
    let flags = args.int_or(1, OVERWRITE);
    let prefix = args.str(2);
    let (kind, by_ref) = (flags & 0xff, flags & REFS != 0);
    if !(OVERWRITE..=IF_EXISTS).contains(&kind) {
        return Err(interp.value_error("extract(): Argument #2 ($flags) must be a valid extract type"));
    }
    if (PREFIX_SAME..=PREFIX_IF_EXISTS).contains(&kind) && args.len() < 3 {
        return Err(interp.value_error("extract(): Argument #3 ($prefix) is required when using this extract type"));
    }
    if !prefix.is_empty() && !valid_variable_name(&prefix) {
        return Err(interp.value_error("extract(): Argument #3 ($prefix) must be a valid identifier"));
    }
    let cell = args.cell(0);
    let mut source = cell.borrow().clone();
    let mut count = 0;
    let keys: Vec<Key> = match &source {
        Value::Array(a) => a.keys().cloned().collect(),
        _ => Vec::new(),
    };
    for key in keys {
        let (name, numeric) = match &key {
            Key::Int(i) => (i.to_string().into_bytes(), true),
            Key::Str(s) => (s.to_vec(), false),
        };
        let exists = !numeric && frame.lookup(&name).is_some_and(|c| !matches!(*c.borrow(), Value::Uninit));
        let prefixed = || [prefix.as_slice(), b"_", &name].concat();
        let this = name == b"this";
        let target = match kind {
            _ if numeric && !matches!(kind, PREFIX_ALL | PREFIX_INVALID) => None,
            OVERWRITE => Some(name.clone()),
            SKIP => (!exists && !this).then(|| name.clone()),
            IF_EXISTS => exists.then(|| name.clone()),
            PREFIX_SAME | PREFIX_ALL if !numeric && name.is_empty() => None,
            PREFIX_SAME => Some(if exists || this { prefixed() } else { name.clone() }),
            PREFIX_ALL => Some(prefixed()),
            PREFIX_INVALID if numeric || this || !valid_variable_name(&name) => Some(prefixed()),
            PREFIX_INVALID => Some(name.clone()),
            _ => exists.then(prefixed),
        };
        let Some(target) = target else { continue };
        if !valid_variable_name(&target) {
            continue;
        }
        // Not a variable of its own: PHP counts it and `$GLOBALS` stays.
        if target == b"GLOBALS" {
            count += i64::from(!exists);
            continue;
        }
        if target == b"this" {
            return Err(interp.error("Cannot re-assign $this"));
        }
        let Value::Array(array) = &mut source else { break };
        if by_ref {
            let shared = std::rc::Rc::make_mut(array).get_slot_mut(&key).map(Slot::make_ref);
            if let Some(shared) = shared {
                frame.bind(&target, shared);
            }
        } else if let Some(value) = array.get(&key) {
            let variable = frame.var(&target);
            // A variable bound to a typed property takes what the type takes.
            let value = interp.typed_reference_value(&variable, value)?;
            let old = variable.replace(value);
            drop(old);
        }
        count += 1;
    }
    if by_ref {
        *cell.borrow_mut() = source;
    }
    Ok(Value::Int(count))
}

fn valid_variable_name(name: &[u8]) -> bool {
    !name.is_empty()
        && !name[0].is_ascii_digit()
        && name.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80)
}

fn function_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(interp.find_listed_function(&args.str(0)).is_some()))
}

fn get_defined_functions(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.len() == 1 {
        interp.deprecated("get_defined_functions(): The $exclude_disabled parameter has no effect since PHP 8.0")?;
    }
    let names = |names: Vec<&[u8]>| {
        let mut list = Array::new();
        for name in names {
            list.push(Value::str(name.to_vec()));
        }
        Value::array(list)
    };
    let mut both = Array::new();
    let declared = interp.functions.borrow();
    // The built-in classes' PHP source has no file; its functions are PHP's
    // own, or helpers of those classes, which are not listed.
    let (prelude, user): (Vec<_>, Vec<_>) = declared.iter().partition(|(_, function)| function.file.as_slice() == PRELUDE_FILE);
    let own = prelude.iter().map(|(name, _)| name.as_slice()).filter(|name| !is_helper_name(name) && !name.contains(&b'\\'));
    both.set(Key::from_bytes(b"internal"), names(interp.builtins.keys().map(Vec::as_slice).filter(|n| !is_helper_name(n)).chain(own).collect()));
    both.set(Key::from_bytes(b"user"), names(user.iter().map(|(name, _)| name.as_slice()).collect()));
    Ok(Value::array(both))
}

/// The extensions whose functions are built in.
const BUILT_IN_EXTENSIONS: &[&str] =
    &["Core", "date", "json", "pcre", "random", "ctype", "mbstring", "iconv", "Reflection", "SPL", "standard", "Phar", "filter", "hash", "tokenizer", "openssl", "libxml", "xmlwriter", "dom", "xml", "SimpleXML", "PDO", "pdo_sqlite", "pdo_mysql", "session", "mysqlnd", "mysqli"];

/// Those above, and the ones this build has by a cargo feature.
pub(crate) fn extensions() -> impl Iterator<Item = &'static str> {
    BUILT_IN_EXTENSIONS.iter().copied().chain(crate::ext::optional::loaded().filter(|e| e.listed).map(|extension| extension.name))
}

fn extension_loaded(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let loaded = extensions().any(|e| e.as_bytes().eq_ignore_ascii_case(&name));
    Ok(Value::Bool(loaded))
}

fn get_extension_funcs(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut name = args.str(0).to_vec();
    if name.eq_ignore_ascii_case(b"zend") {
        name = b"core".to_vec();
    }
    let Some(extension) = extensions().find(|e| e.as_bytes().eq_ignore_ascii_case(&name)) else {
        return Ok(Value::Bool(false));
    };
    let functions: Vec<_> = interp
        .builtins
        .iter()
        .filter(|(name, _)| !is_helper_name(name) && extension_of_function(&String::from_utf8_lossy(name)) == extension)
        .map(|(_, function)| Value::str(function.name.as_bytes().to_vec()))
        .collect();
    if functions.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(Value::array(Array::from_values(functions)))
}

fn get_loaded_extensions(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut list = Array::new();
    // The one Zend extension is in both lists.
    let zend_only = args.bool(0);
    for name in extensions().filter(|name| !zend_only || *name == crate::ext::opcache::NAME) {
        list.push(Value::str(name.as_bytes().to_vec()));
    }
    Ok(Value::array(list))
}

fn call_user_func(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(0))?;
    check_thrown_away(interp, args, &target)?;
    let passed = args.forwarded(1);
    interp.call_with_values(&target, passed)
}

/// A `call_user_func` compiled into the call it makes throws away the result
/// of that call, not its own (`zend_compile_func_cuf`).
fn check_thrown_away(interp: &Interp, args: &Args, target: &Target) -> Result<()> {
    if args.discarded && interp.stack.borrow().last().is_some_and(|entry| entry.inlined) {
        interp.check_discarded_target(target)?;
    }
    Ok(())
}

/// The called class stays the caller's if it descends from the class the
/// callable names.
fn forwarded(interp: &Interp, mut target: Target) -> Target {
    if let Target::Method { static_class, .. } | Target::Magic { static_class, .. } = &mut target
        && let Some(called) = interp.calling_scope().2
        && interp.class(called).is_a(*static_class)
    {
        *static_class = called;
    }
    target
}

fn forward_static_call(interp: &Interp, args: &mut Args) -> Result<Value> {
    if interp.calling_scope().0.is_none() {
        return Err(interp.error("Cannot call forward_static_call() when no class scope is active"));
    }
    let target = forwarded(interp, interp.require_callable(&args.get(0))?);
    let passed = args.forwarded(1);
    interp.call_with_values(&target, passed)
}

fn call_user_func_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(0))?;
    check_thrown_away(interp, args, &target)?;
    call_with_list(interp, target, args)
}

fn forward_static_call_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = forwarded(interp, interp.require_callable(&args.get(0))?);
    call_with_list(interp, target, args)
}

fn call_with_list(interp: &Interp, target: Target, args: &mut Args) -> Result<Value> {
    let list = args.array(1);
    let mut passed = Vec::new();
    let mut named = false;
    for (position, (key, slot)) in list.iter().enumerate() {
        let name = match key {
            Key::Str(s) => Some(s.clone()),
            Key::Int(_) => None,
        };
        named |= name.is_some();
        if named && name.is_none() {
            return Err(interp.error("Cannot use positional argument after named argument"));
        }
        // A reference in the array satisfies a by-reference parameter.
        // `__call` keeps the references among its arguments.
        let magic = matches!(target, Target::Magic { .. });
        let value = match slot {
            Slot::Ref(cell) if magic || target.by_ref_parameter(position, name.as_ref().map(|n| n.as_slice())) => {
                crate::call::PassedValue::Ref(cell.clone())
            }
            _ => crate::call::PassedValue::Value(slot.get()),
        };
        passed.push(Passed { name, value });
    }
    interp.call_with_values(&target, passed)
}

fn define(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    if args.len() > 2 {
        interp.deprecated("define(): Argument #3 ($case_insensitive) is ignored and treated as false since declaration of case-insensitive constants is no longer supported, passing the argument explicitly is unnecessary")?;
    }
    if name.windows(2).any(|w| w == b"::") {
        return Err(interp.value_error("define(): Argument #1 ($constant_name) cannot be a class constant"));
    }
    let value = match args.get(1) {
        Value::Array(array) => Value::array(constant_array(interp, &array, &mut Vec::new())?),
        value => value,
    };
    if args.len() > 2 && blitz_runtime::convert::to_bool(&args.get(2)) {
        interp.warning("define(): Argument #3 ($case_insensitive) is ignored since declaration of case-insensitive constants is no longer supported, this will be an error in PHP 9.0")?;
    }
    Ok(Value::Bool(interp.define_constant(&name, value)?))
}

/// A constant's array holds values: references are followed, and one that
/// leads back into the array is refused.
fn constant_array(interp: &Interp, array: &Array, within: &mut Vec<*const Array>) -> Result<Array> {
    within.push(std::ptr::from_ref(array));
    let mut copy = array.clone();
    for (key, slot) in array.iter() {
        let value = match slot.get() {
            Value::Array(inner) => {
                if within.contains(&Rc::as_ptr(&inner)) {
                    return Err(interp.value_error("define(): Argument #2 ($value) cannot be a recursive array"));
                }
                Value::array(constant_array(interp, &inner, within)?)
            }
            value => value,
        };
        copy.set_slot(key.clone(), Slot::Value(value));
    }
    within.pop();
    Ok(copy)
}

/// The class of `Class::NAME`, where the caller's `self` and the like count.
fn constant_class(interp: &Interp, name: &[u8]) -> Result<Option<Rc<Class>>> {
    let (scope, _, static_class) = interp.calling_scope();
    Ok(match (name.to_ascii_lowercase().as_slice(), scope) {
        (b"self", Some(scope)) => Some(interp.class(scope)),
        (b"static", Some(scope)) => Some(interp.class(static_class.unwrap_or(scope))),
        (b"parent", Some(scope)) => interp.class(scope).parent.clone(),
        _ => interp.autoload_class(name)?,
    })
}

/// The value of `NAME` or `Class::NAME`, if there is one.
fn lookup_constant(interp: &Interp, name: &[u8]) -> Result<Option<Value>> {
    let Some(split) = name.windows(2).position(|w| w == b"::") else {
        return Ok(interp.find_constant(name));
    };
    let (class_name, constant) = (&name[..split], &name[split + 2..]);
    let Some(class) = constant_class(interp, class_name)? else {
        return Ok(None);
    };
    let scope = interp.calling_scope().0;
    match class.constants.get(constant) {
        Some(info) if interp.constant_visible(info, scope) => Ok(Some(interp.class_constant(&class, constant)?)),
        _ => Ok(None),
    }
}

fn defined(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    // A trait's constants are reached only through the classes using it.
    if let Some(split) = name.windows(2).position(|w| w == b"::")
        && interp.autoload_class(&name[..split])?.is_some_and(|c| c.kind == blitz_syntax::ast::ClassKind::Trait)
    {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(lookup_constant(interp, &name)?.is_some()))
}

fn constant(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let found = lookup_constant(interp, &name)?;
    if found.is_none()
        && let Some(split) = name.windows(2).position(|w| w == b"::")
    {
        let class = interp.require_class(name[..split].strip_prefix(b"\\").unwrap_or(&name[..split]))?;
        // Says why a hidden constant cannot be read.
        let member = &name[split + 2..];
        if class.constants.contains_key(member) {
            return interp.visible_class_constant(&class, member, interp.calling_scope().0);
        }
        return Err(interp.error(format!("Undefined constant {}::{}", class.name_str(), String::from_utf8_lossy(member))));
    }
    match found {
        Some(value) => {
            if let Some(split) = name.windows(2).position(|w| w == b"::") {
                if let Some(class) = constant_class(interp, &name[..split])?
                    && let Some(info) = class.constants.get(&name[split + 2..])
                {
                    // Refused for a trait, which is only copied into classes.
                    if class.kind == blitz_syntax::ast::ClassKind::Trait {
                        interp.visible_class_constant(&class, &name[split + 2..], interp.calling_scope().0)?;
                    }
                    interp.check_deprecated_class_constant(info)?;
                }
            }
            interp.check_builtin_constant(&name)?;
            Ok(value)
        }
        None => Err(interp.error(format!("Undefined constant \"{}\"", String::from_utf8_lossy(&name)))),
    }
}

fn get_defined_constants(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.bool(0) {
        return Ok(Value::array(crate::constants::by_extension(interp)));
    }
    let mut array = Array::new();
    for (name, value) in interp.constants.borrow().iter() {
        array.set(Key::from_bytes(name), value.clone());
    }
    Ok(Value::array(array))
}

fn register_shutdown_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    // What the callback names is settled here, while `$this` is at hand.
    let callable = interp.bound_callable(args.get(0))?;
    interp.shutdown_functions.borrow_mut().push((callable, args.rest(1)));
    Ok(Value::Null)
}

fn ini_get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    if name == "error_reporting" {
        return Ok(Value::from(interp.errors.reporting.get().to_string()));
    }
    Ok(interp.ini.get(&name).map_or(Value::Bool(false), Value::str))
}

fn ini_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    let mut value = match args.get(1) {
        Value::Array(_) => {
            let message = "ini_set(): Argument #2 ($value) must be of type string|int|float|bool|null";
            return Err(interp.type_error(message));
        }
        other => interp.to_string(&other)?.to_vec(),
    };
    // Only the configuration can set these: not `PHP_INI_USER`.
    if ini_access(&name) & 1 == 0 {
        return Ok(Value::Bool(false));
    }
    if name == "auto_detect_line_endings" && crate::ini::parse_bool(&value) {
        interp.deprecated("auto_detect_line_endings is deprecated")?;
    }
    if name == "error_reporting" {
        let old = interp.errors.reporting.replace(crate::ini::parse_quantity(&value));
        interp.ini.set(&name, value);
        return Ok(Value::from(old.to_string()));
    }
    if crate::ext::session::is_setting(&name) {
        let old = interp.ini.get(&name).unwrap_or_default();
        let set = crate::ext::session::settable(&name) && crate::ext::session::alter(interp, "ini_set()", &name, &value)?;
        return Ok(if set { Value::str(old) } else { Value::Bool(false) });
    }
    // What the configuration protects stays protected.
    if matches!(name.as_str(), "phar.readonly" | "phar.require_hash") {
        let on = |v: &[u8]| crate::ini::parse_bool(v);
        if interp.ini.initial(&name).is_some_and(|initial| on(&initial)) && !on(&value) {
            return Ok(Value::Bool(false));
        }
        if name == "phar.readonly" {
            crate::ext::phar::set_writeable(interp, !on(&value));
        }
    }
    if name == "include_path" && value.is_empty() {
        return Ok(Value::Bool(false));
    }
    if name.starts_with("mbstring.")
        && !crate::ext::mbstring::check_setting(interp, "ini_set()", &name, &value)?
    {
        return Ok(Value::Bool(false));
    }
    if name.starts_with("assert.") {
        crate::ext::standard::assert::check_new_setting(interp, &name, &value)?;
    }
    if name == "zend.exception_string_param_max_len"
        && !(0..=1_000_000).contains(&blitz_runtime::convert::to_int(&Value::str(value.clone())))
    {
        return Ok(Value::Bool(false));
    }
    // A port number.
    if name == "mysqli.default_port" && !(0..=65535).contains(&crate::ini::parse_quantity(&value)) {
        return Ok(Value::Bool(false));
    }
    if name == "fiber.stack_size" {
        if crate::quantity::parse_quantity(&value) < 0 {
            interp.warning("fiber.stack_size must be a positive number")?;
            return Ok(Value::Bool(false));
        }
        // An empty value is no bytes, and not the default it stands for
        // before the script sets it.
        if value.is_empty() {
            value = b"0".to_vec();
        }
    }
    // OnUpdateAssertions: the code is compiled or it is not.
    if name == "zend.assertions" {
        let now = crate::quantity::parse_quantity(&interp.ini.get(&name).unwrap_or_default());
        let asked = crate::quantity::parse_quantity(&value);
        if now != asked && (now < 0 || asked < 0) {
            interp.warning("zend.assertions may be completely enabled or disabled only in php.ini")?;
            return Ok(Value::Bool(false));
        }
    }
    if name == "max_execution_time" {
        interp.restart_time_limit();
    }
    if name == "memory_limit" {
        let limit = crate::quantity::parse_quantity(&value);
        let ceiling = interp.ini.get("max_memory_limit").unwrap_or_default();
        let most = crate::quantity::parse_quantity(&ceiling);
        if most != -1 && (limit == -1 || limit > most) {
            if limit != -1 {
                interp.warning(format!(
                    "Failed to set memory_limit to {limit} bytes. Setting to max_memory_limit instead (currently: {most} bytes)"
                ))?;
            }
            return Ok(interp.ini.set(&name, ceiling).map_or(Value::Bool(false), Value::str));
        }
    }
    if name == "date.timezone" {
        if !crate::ext::date::check_new_setting(interp, &value)? {
            return Ok(Value::Bool(false));
        }
    }
    if name == "error_log"
        && !value.is_empty()
        && value != b"syslog"
        && !crate::ext::standard::file::basedir::allowed(interp, "ini_set", &value)?
    {
        return Ok(Value::Bool(false));
    }
    // `OnUpdateStringUnempty`.
    if name.starts_with("arg_separator.") && value.is_empty() {
        return Ok(Value::Bool(false));
    }
    if name == "open_basedir" && !crate::ext::standard::file::basedir::narrow(interp, &value) {
        return Ok(Value::Bool(false));
    }
    if matches!(&*name, "java.class.path" | "java.home" | "java.library.path" | "vpopmail.directory")
        && !crate::ext::standard::file::basedir::allowed(interp, "ini_set", &value)?
    {
        return Ok(Value::Bool(false));
    }
    if !crate::ext::optional::alter(interp, &name, &value)? {
        return Ok(Value::Bool(false));
    }
    Ok(interp.ini.set(&name, value).map_or(Value::Bool(false), Value::str))
}

/// Who may change a setting: `INI_ALL` unless listed.
fn ini_access(name: &str) -> i64 {
    match name {
        "openssl.cafile" | "openssl.capath" => 2,
        _ if crate::ext::opcache::is_system_setting(name) => 4,
        _ if crate::ext::session::is_setting(name) && !crate::ext::session::settable(name) => 2,
        "zend.multibyte" => 2,
        "allow_url_fopen" | "allow_url_include" | "disable_functions" | "expose_php" | "file_uploads"
        | "zend.max_allowed_stack_size" | "browscap" | "doc_root" | "enable_dl" | "hard_timeout"
        | "max_memory_limit" | "realpath_cache_size" | "realpath_cache_ttl" | "sendmail_path" | "sys_temp_dir"
        | "syslog.facility" | "syslog.ident" | "upload_tmp_dir" | "user_dir" | "user_ini.cache_ttl" | "user_ini.filename"
        | "xmlrpc_errors"
        | "zend.reserved_stack_size" | "zend.signal_check" => 4,
        "auto_append_file" | "auto_prepend_file" | "auto_globals_jit" | "enable_post_data_reading"
        | "max_file_uploads" | "max_input_nesting_level" | "max_multipart_body_parts" | "register_argc_argv"
        | "request_order" | "variables_order" => 6,
        "mail.cr_lf_mode" | "mail.force_extra_parameters" | "mail.log" | "mail.add_x_header"
        | "mail.mixed_lf_and_crlf" => 6,
        "arg_separator.input" | "max_input_time" | "max_input_vars" | "mbstring.encoding_translation"
        | "output_buffering" | "output_handler" | "post_max_size" | "short_open_tag" | "upload_max_filesize" => 6,
        _ => 7,
    }
}

fn ini_get_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let extension = args.non_null(0).map(|name| interp.to_string(&name)).transpose()?;
    let prefix = match extension {
        None => None,
        Some(name) => {
            let name = String::from_utf8_lossy(&name).to_ascii_lowercase();
            if !extensions().any(|e| e.eq_ignore_ascii_case(&name)) {
                interp.warning(format!("ini_get_all(): Extension \"{name}\" cannot be found"))?;
                return Ok(Value::Bool(false));
            }
            // Its settings are not named after the extension.
            Some(match name.as_str() {
                "zend opcache" => "opcache".to_string(),
                _ => name,
            })
        }
    };
    let details = args.len() < 2 || args.bool(1);
    let mut all = Array::new();
    for (name, value) in interp.ini.all() {
        let listed = prefix.as_deref().is_none_or(|extension| ini_owner(&name) == extension);
        if !listed {
            continue;
        }
        let entry = if details {
            let initial = interp.ini.initial(&name).unwrap_or_default();
            let mut entry = Array::new();
            let builtin = crate::ini::Ini::builtin(&name).map_or_else(|| Value::str(initial.clone()), Value::from);
            // An empty value of these is no value, until one is given.
            let absent = |text: &[u8]| text.is_empty() && crate::ini::NO_DEFAULT.contains(&name.as_str());
            let shown = |text: Vec<u8>| match absent(&text) {
                true => Value::Null,
                false => Value::str(text),
            };
            let builtin = match crate::ini::NO_DEFAULT.contains(&name.as_str()) {
                true => Value::Null,
                false => builtin,
            };
            entry.set_str("global_value", shown(initial));
            entry.set_str("local_value", shown(value));
            entry.set_str("builtin_default_value", builtin);
            entry.set_str("access", Value::Int(ini_access(&name)));
            Value::array(entry)
        } else {
            Value::str(value)
        };
        all.set_str(&name, entry);
    }
    Ok(Value::array(all))
}

/// The settings of `standard` whose names do not say so.
const STANDARD_SETTINGS: [&str; 14] = [
    "assert.active", "assert.bail", "assert.callback", "assert.exception", "assert.warning",
    "auto_detect_line_endings", "default_socket_timeout", "from", "session.trans_sid_hosts",
    "session.trans_sid_tags", "unserialize_max_depth", "url_rewriter.hosts", "url_rewriter.tags", "user_agent",
];

/// The extension a setting belongs to, in lower case: the one its name starts
/// with, else Core.
pub(crate) fn ini_owner(name: &str) -> String {
    if STANDARD_SETTINGS.contains(&name) {
        return "standard".into();
    }
    let prefix = name.split_once('.').map(|(prefix, _)| prefix);
    if prefix == Some("opcache") {
        return "zend opcache".into();
    }
    match prefix.filter(|prefix| extensions().any(|e| e.eq_ignore_ascii_case(prefix))) {
        Some(prefix) => prefix.into(),
        None => "core".into(),
    }
}

fn ini_parse_quantity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (number, wrong) = crate::quantity::quantity(&args.str(0));
    if let Some(wrong) = wrong {
        interp.warning(wrong)?;
    }
    Ok(Value::Int(number))
}

fn ini_restore(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    if crate::ext::session::is_setting(&name) {
        if let Some(value) = interp.ini.initial(&name).filter(|_| crate::ext::session::settable(&name)) {
            crate::ext::session::alter(interp, "ini_restore()", &name, &value)?;
        }
    } else {
        // A narrowed `open_basedir` cannot be widened again.
        if name != "open_basedir" || !crate::ext::standard::file::basedir::restricted(interp) {
            interp.ini.restore(&name);
        }
        if let Some(value) = interp.ini.configured(&name) {
            crate::ext::mbstring::check_setting(interp, "ini_restore()", &name, &value)?;
        }
    }
    Ok(Value::Null)
}

fn get_include_path(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(interp.ini.get("include_path").map_or(Value::Bool(false), Value::str))
}

fn set_include_path(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.str(0).is_empty() {
        return Ok(Value::Bool(false));
    }
    let old = interp.ini.set("include_path", args.str(0).to_vec());
    Ok(old.map_or(Value::Bool(false), Value::str))
}

fn get_included_files(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let files = interp.included.borrow().iter().cloned().map(Value::str).collect::<Vec<_>>();
    Ok(Value::array(Array::from_values(files)))
}

fn debug_backtrace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.int_or(0, 1);
    let limit = args.int_or(1, 0);
    // The call of debug_backtrace itself is not part of it.
    let trace = interp.trace_array(true);
    let mut out = Array::new();
    for frame in trace.values().skip(1) {
        if limit > 0 && out.len() as i64 >= limit {
            break;
        }
        let Value::Array(mut frame) = frame else { continue };
        let entry = std::rc::Rc::make_mut(&mut frame);
        if out.len() == 0 {
            crate::exceptions::drop_included_file(entry);
        }
        if options & 1 == 0 {
            entry.remove(&Key::from("object"));
        }
        if options & 2 != 0 {
            entry.remove(&Key::from("args"));
        }
        out.push(Value::Array(frame));
    }
    Ok(Value::array(out))
}

fn debug_print_backtrace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.int_or(0, 0);
    let limit = args.int_or(1, 0);
    // `zend.exception_ignore_args` is for exceptions only.
    let trace = interp.trace_array(true);
    let mut frames = Array::new();
    for frame in trace.values().skip(1) {
        if limit > 0 && frames.len() as i64 >= limit {
            break;
        }
        let Value::Array(mut frame) = frame else { continue };
        if frames.len() == 0 {
            crate::exceptions::drop_included_file(std::rc::Rc::make_mut(&mut frame));
        }
        if options & 2 != 0 {
            std::rc::Rc::make_mut(&mut frame).remove(&Key::from("args"));
        }
        frames.push(Value::Array(frame));
    }
    let mut text = interp.trace_as_string(&frames)?;
    // Unlike an exception's trace, there is no {main} line.
    let end = text.iter().rposition(|&b| b == b'#').unwrap_or(0);
    text.truncate(end);
    interp.echo(&text)?;
    Ok(Value::Null)
}

fn gc_collect_cycles(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.collect_cycles()? as i64))
}

fn gc_mem_caches(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(0))
}

fn gc_enable(interp: &Interp, _args: &mut Args) -> Result<Value> {
    interp.ini.set("zend.enable_gc", b"1".to_vec());
    Ok(Value::Null)
}

fn gc_disable(interp: &Interp, _args: &mut Args) -> Result<Value> {
    interp.ini.set("zend.enable_gc", b"0".to_vec());
    Ok(Value::Null)
}

fn gc_enabled(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(interp.ini.get_bool("zend.enable_gc")))
}

/// `Generator::__debugInfo()`: the function the generator was made from.
fn generator_debug(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut info = Array::new();
    if let Value::Object(object) = args.get(0)
        && let Some(generator) = object.internal::<crate::generator::Generator>()
    {
        info.set(Key::from_bytes(b"function"), Value::str(generator.function_name()));
    }
    Ok(Value::array(info))
}

fn gc_status(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let gc = &interp.gc;
    let mut status = Array::new();
    for name in ["running", "protected", "full"] {
        status.set_str(name, Value::Bool(false));
    }
    status.set_str("runs", Value::Int(gc.runs.get() as i64));
    status.set_str("collected", Value::Int(gc.collected.get() as i64));
    status.set_str("threshold", Value::Int(gc.threshold.get() as i64));
    status.set_str("buffer_size", Value::Int(16384));
    status.set_str("roots", Value::Int(0));
    for name in ["application_time", "collector_time", "destructor_time", "free_time"] {
        status.set_str(name, Value::Float(0.0));
    }
    Ok(Value::array(status))
}

fn get_debug_type(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    Ok(Value::from(match &value {
        Value::Bool(_) => "bool".to_string(),
        Value::Object(o) => {
            let name = o.class_name();
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            String::from_utf8_lossy(&name[..end]).into_owned()
        }
        Value::Resource(r) if r.is_closed() => "resource (closed)".to_string(),
        Value::Resource(r) => format!("resource ({})", r.kind),
        other => other.type_name(),
    }))
}

fn php_sapi_name(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::from(interp.sapi.name()))
}

fn phpversion(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::from("8.6.1"))
}
