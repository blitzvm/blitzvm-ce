//! Functions about classes and objects.

use crate::builtin::{Args, Table};
use crate::class::Class;
use crate::control::{Result, Unwind};
use crate::ext::reflection::{classes::ordered_methods, inheritance_depth};
use crate::frame::Frame;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use blitz_syntax::ast::{ClassKind, Visibility};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add_with_frame("get_class", get_class);
    table.add_with_frame("get_parent_class", get_parent_class);
    table.add_with_frame("get_called_class", get_called_class);
    table.add_with_frame("get_object_vars", get_object_vars);
    table.add("get_mangled_object_vars", get_mangled_object_vars);
    table.add("get_class_methods", get_class_methods);
    table.add("get_class_vars", get_class_vars);
    table.add("method_exists", method_exists);
    table.add("property_exists", property_exists);
    table.add("class_exists", class_exists);
    table.add("interface_exists", interface_exists);
    table.add("trait_exists", trait_exists);
    table.add("enum_exists", enum_exists);
    table.add("is_a", is_a);
    table.add("is_subclass_of", is_subclass_of);
    table.add("class_implements", class_implements);
    table.add("class_parents", class_parents);
    table.add("class_uses", class_uses);
    table.add("class_alias", class_alias);
    table.add("spl_object_id", spl_object_id);
    table.add("spl_object_hash", spl_object_hash);
    table.add("get_declared_classes", get_declared_classes);
    table.add("get_declared_interfaces", get_declared_interfaces);
    table.add("get_declared_traits", get_declared_traits);
}

fn get_class(interp: &Interp, frame: &mut Frame, args: &mut Args) -> Result<Value> {
    if let Some(object) = args.object(0) {
        return Ok(Value::String(object.class_name()));
    }
    match frame.class {
        Some(class) => {
            interp.deprecated("Calling get_class() without arguments is deprecated")?;
            Ok(Value::String(interp.class(class).name.clone()))
        }
        None => Err(interp.error("get_class() without arguments must be called from within a class")),
    }
}

fn class_of_value(interp: &Interp, value: &Value, allow_string: bool) -> Result<Option<Rc<Class>>> {
    Ok(match value {
        Value::Object(o) => Some(interp.class_of(o)),
        Value::String(s) if allow_string => interp.autoload_class(s)?,
        _ => None,
    })
}

/// An argument that names no class is quoted if it is a string.
fn class_name_error(interp: &Interp, function: &str, value: &Value) -> Unwind {
    let given = match value {
        Value::String(s) => format!("\"{}\"", String::from_utf8_lossy(s)),
        other => other.type_name().to_string(),
    };
    interp.type_error(format!(
        "{function}(): Argument #1 ($object_or_class) must be an object or a valid class name, {given} given"
    ))
}

fn get_parent_class(interp: &Interp, frame: &mut Frame, args: &mut Args) -> Result<Value> {
    let class = if args.is_empty() {
        interp.deprecated("Calling get_parent_class() without arguments is deprecated")?;
        frame.class.map(|c| interp.class(c))
    } else {
        let value = args.get(0);
        match class_of_value(interp, &value, true)? {
            Some(class) => Some(class),
            None => {
                return Err(class_name_error(interp, "get_parent_class", &value));
            }
        }
    };
    let parent = class.and_then(|c| c.parent.clone());
    Ok(parent.map_or(Value::Bool(false), |p| Value::String(p.name.clone())))
}

fn get_called_class(interp: &Interp, frame: &mut Frame, _args: &mut Args) -> Result<Value> {
    match frame.static_class {
        Some(class) => Ok(Value::String(interp.class(class).name.clone())),
        None => Err(interp.error("get_called_class() must be called from within a class")),
    }
}

fn get_object_vars(interp: &Interp, frame: &mut Frame, args: &mut Args) -> Result<Value> {
    let Some(object) = args.object(0) else {
        return Ok(Value::Null);
    };
    if let Some(properties) = crate::ext::simplexml::properties(interp, &object, false)? {
        return Ok(Value::array(properties));
    }
    let mut out = Array::new();
    for (name, slot) in interp.visible_properties(&object, frame.class)? {
        out.set_slot(blitz_runtime::Key::from_str_value(&name), slot);
    }
    crate::ext::date::arrange_properties(&object, &mut out);
    Ok(Value::array(out))
}

fn get_mangled_object_vars(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(object) = args.object(0) else {
        return Ok(Value::Null);
    };
    Ok(Value::array(interp.object_members(&object, false)))
}

fn get_class_methods(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let Some(class) = class_of_value(interp, &value, true)? else {
        return Err(class_name_error(interp, "get_class_methods", &value));
    };
    let (scope, _, _) = interp.calling_scope();
    let names = ordered_methods(&class)
        .into_iter()
        .map(|(_, method)| method)
        .filter(|m| interp.method_visible(m, scope))
        .map(|m| Value::String(m.name.clone()));
    // A closure's `__invoke` is not in the class's table of methods.
    let invoke = (class.name.as_slice() == b"Closure").then(|| Value::from("__invoke"));
    Ok(Value::array(Array::from_values(invoke.into_iter().chain(names))))
}

fn get_class_vars(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let Some(class) = interp.autoload_class(&name)? else {
        return Err(interp.type_error(format!(
            "get_class_vars(): Argument #1 ($class) must be a valid class name, \"{}\" given",
            String::from_utf8_lossy(&name)
        )));
    };
    let (scope, _, _) = interp.calling_scope();
    let mut out = Array::new();
    // The instance properties, then the static ones, the class's own first.
    let mut properties: Vec<_> = class.properties.values().collect();
    properties.sort_by_key(|info| (info.is_static, inheritance_depth(&class, info.class_id)));
    for info in properties {
        let visible = match info.visibility {
            blitz_syntax::ast::Visibility::Public => true,
            blitz_syntax::ast::Visibility::Private => scope == Some(info.class_id),
            blitz_syntax::ast::Visibility::Protected => scope.is_some_and(|s| interp.related(s, info.class_id)),
        };
        if !visible || info.is_virtual {
            continue;
        }
        let value = match &info.default {
            _ if info.is_static => interp.static_cell_of(&class, &info.name, scope)?.borrow().clone(),
            Some(default) => interp.evaluate_constant(default, Some(info.class_id))?,
            None => Value::Null,
        };
        out.set(blitz_runtime::Key::from_str_value(&info.name), value);
    }
    Ok(Value::array(out))
}

fn method_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    if !matches!(value, Value::Object(_) | Value::String(_)) {
        return Err(interp.type_error(format!(
            "method_exists(): Argument #1 ($object_or_class) must be of type object|string, {} given",
            value.type_name()
        )));
    }
    let class = class_of_value(interp, &value, true)?;
    let name = args.str(1);
    // Asked by class name, a parent's private method is not the class's.
    let by_name = matches!(value, Value::String(_));
    let own = class.is_some_and(|c| {
        c.method(&name).is_some_and(|m| !by_name || m.visibility != Visibility::Private || m.class_id == c.id)
            || (name.eq_ignore_ascii_case(b"__invoke") && c.name.as_slice() == b"Closure")
    });
    Ok(Value::Bool(own || inner_iterator_has(interp, &value, &name)))
}

/// `spl_dual_it_get_method`: a wrapping iterator also has its inner iterator's
/// methods.
fn inner_iterator_has(interp: &Interp, value: &Value, name: &[u8]) -> bool {
    let Value::Object(object) = value else { return false };
    if !interp.find_class(b"IteratorIterator").is_some_and(|wrapper| interp.class_of(object).is_a(wrapper.id)) {
        return false;
    }
    let inner = object.props.borrow().get(&Key::from_bytes(b"\0*\0__it"));
    let Some(Value::Object(inner)) = inner else { return false };
    interp.class_of(&inner).method(name).is_some() || inner_iterator_has(interp, &Value::Object(inner.clone()), name)
}

fn property_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    if !matches!(value, Value::Object(_) | Value::String(_)) {
        return Err(interp.type_error(format!(
            "property_exists(): Argument #1 ($object_or_class) must be of type object|string, {} given",
            value.type_name()
        )));
    }
    let name = args.str(1);
    let declared = class_of_value(interp, &value, true)?.is_some_and(|c| {
        c.properties
            .get(name.as_slice())
            .is_some_and(|p| p.visibility != blitz_syntax::ast::Visibility::Private || p.class_id == c.id)
    });
    if let Value::Object(object) = &value
        && interp.warns_incomplete(object)?
    {
        return Ok(Value::Bool(declared));
    }
    let dynamic = match &value {
        // Also a private property of a parent, asked from inside it.
        Value::Object(o) => interp.stores_property(o, &name),
        _ => false,
    };
    let element = match &value {
        Value::Object(o) if !declared && !dynamic => interp.array_object_has_property(o, &name)?,
        _ => false,
    };
    Ok(Value::Bool(declared || dynamic || element))
}

fn exists(interp: &Interp, args: &mut Args, wanted: &[ClassKind]) -> Result<Value> {
    let name = args.str(0);
    let autoload = args.values.get(1).is_none_or(blitz_runtime::convert::to_bool);
    let class = if autoload { interp.autoload_class(&name)? } else { interp.find_class(&name) };
    Ok(Value::Bool(class.is_some_and(|c| wanted.contains(&c.kind))))
}

fn class_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    exists(interp, args, &[ClassKind::Class, ClassKind::Enum])
}

fn interface_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    exists(interp, args, &[ClassKind::Interface])
}

fn trait_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    exists(interp, args, &[ClassKind::Trait])
}

fn enum_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    exists(interp, args, &[ClassKind::Enum])
}

fn is_a_common(interp: &Interp, args: &mut Args, allow_self: bool, default_string: bool) -> Result<Value> {
    let value = args.get(0);
    let allow_string = args.values.get(2).map_or(default_string, blitz_runtime::convert::to_bool);
    if !allow_string && matches!(value, Value::String(_)) {
        let name = &args.function.name;
        interp.deprecated(format!("Calling {name}() with a string when $allow_string is false"))?;
        return Ok(Value::Bool(false));
    }
    let Some(class) = class_of_value(interp, &value, allow_string)? else {
        return Ok(Value::Bool(false));
    };
    let wanted = interp.find_class(&args.str(1));
    Ok(Value::Bool(wanted.is_some_and(|w| class.is_a(w.id) && (allow_self || class.id != w.id))))
}

fn is_a(interp: &Interp, args: &mut Args) -> Result<Value> {
    is_a_common(interp, args, true, false)
}

fn is_subclass_of(interp: &Interp, args: &mut Args) -> Result<Value> {
    is_a_common(interp, args, false, true)
}

/// An array with each name as key and value.
fn name_map(names: impl IntoIterator<Item = Rc<Vec<u8>>>) -> Value {
    let mut out = Array::new();
    for name in names {
        out.set(blitz_runtime::Key::from_str_value(&name), Value::String(name));
    }
    Value::array(out)
}

fn named_class(interp: &Interp, args: &mut Args, function: &str) -> Result<Option<Rc<Class>>> {
    let value = args.get(0);
    let autoload = args.values.get(1).is_none_or(blitz_runtime::convert::to_bool);
    Ok(match &value {
        Value::Object(o) => Some(interp.class_of(o)),
        Value::String(s) => {
            let class = if autoload { interp.autoload_class(s)? } else { interp.find_class(s) };
            if class.is_none() {
                interp.warning(format!(
                    "{function}(): Class {} does not exist{}",
                    String::from_utf8_lossy(s),
                    if autoload { " and could not be loaded" } else { "" }
                ))?;
            }
            class
        }
        other => {
            return Err(interp.type_error(format!(
                "{function}(): Argument #1 ($object_or_class) must be of type object|string, {} given",
                other.type_name()
            )));
        }
    })
}

fn class_implements(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match named_class(interp, args, "class_implements")? {
        Some(class) => name_map(class.interfaces.iter().map(|&i| interp.class(i).name.clone())),
        None => Value::Bool(false),
    })
}

fn class_parents(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match named_class(interp, args, "class_parents")? {
        Some(mut class) => {
            let mut names = Vec::new();
            while let Some(parent) = class.parent.clone() {
                names.push(parent.name.clone());
                class = parent;
            }
            name_map(names)
        }
        None => Value::Bool(false),
    })
}

fn class_uses(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match named_class(interp, args, "class_uses")? {
        Some(class) => name_map(class.traits.iter().cloned()),
        None => Value::Bool(false),
    })
}

/// Words that cannot name a class.
const RESERVED_NAMES: [&[u8]; 17] = [
    b"array", b"callable", b"self", b"parent", b"static", b"bool", b"int", b"float", b"string", b"true", b"false",
    b"null", b"void", b"iterable", b"object", b"mixed", b"never",
];

fn class_alias(interp: &Interp, args: &mut Args) -> Result<Value> {
    let original = args.str(0);
    let alias = args.str(1);
    let autoload = args.values.get(2).is_none_or(blitz_runtime::convert::to_bool);
    let class = if autoload { interp.autoload_class(&original)? } else { interp.find_class(&original) };
    let Some(class) = class else {
        interp.warning(format!("Class \"{}\" not found", String::from_utf8_lossy(&original)))?;
        return Ok(Value::Bool(false));
    };
    let lower = alias.strip_prefix(b"\\").unwrap_or(&alias).to_ascii_lowercase();
    if RESERVED_NAMES.contains(&lower.as_slice()) {
        return Err(interp.fatal(format!(
            "Cannot use \"{}\" as a class alias as it is reserved",
            String::from_utf8_lossy(&alias)
        )));
    }
    if let Some((word, since)) = crate::constants::retiring_word(&alias) {
        interp.deprecated(format!("Using \"{word}\" as a class alias is deprecated since {since}"))?;
    }
    if interp.find_class(&alias).is_some() {
        // PHP speaks of the class that was to get the name.
        let place = match class.internal {
            true => String::new(),
            false => format!(" (previously declared in {}:{})", String::from_utf8_lossy(&class.file), class.start_line),
        };
        interp.warning(format!(
            "Cannot redeclare {} {}{place}",
            class.kind_word(),
            String::from_utf8_lossy(&alias)
        ))?;
        return Ok(Value::Bool(false));
    }
    interp.class_names.borrow_mut().insert(lower, class.id);
    Ok(Value::Bool(true))
}

fn spl_object_id(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.object(0).map_or(Value::Null, |o| Value::Int(i64::from(o.id()))))
}

fn spl_object_hash(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.object(0).map_or(Value::Null, |o| Value::from(format!("{:016x}{:016x}", o.id(), 0))))
}

fn declared(interp: &Interp, wanted: &[ClassKind]) -> Result<Value> {
    let names = interp
        .class_names
        .borrow()
        .iter()
        .map(|(key, &id)| (key, interp.class(id)))
        .filter(|(_, c)| wanted.contains(&c.kind))
        // An alias is listed under its own name, in lower case.
        .map(|(key, c)| match c.name.eq_ignore_ascii_case(key) {
            true => Value::String(c.name.clone()),
            false => Value::str(key.clone()),
        })
        .collect::<Vec<_>>();
    Ok(Value::array(Array::from_values(names)))
}

fn get_declared_classes(interp: &Interp, _args: &mut Args) -> Result<Value> {
    declared(interp, &[ClassKind::Class, ClassKind::Enum])
}

fn get_declared_interfaces(interp: &Interp, _args: &mut Args) -> Result<Value> {
    declared(interp, &[ClassKind::Interface])
}

fn get_declared_traits(interp: &Interp, _args: &mut Args) -> Result<Value> {
    declared(interp, &[ClassKind::Trait])
}
