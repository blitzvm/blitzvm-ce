//! The functions that hand back what they are given, after the argument is
//! read as its declared type (the `Z_PARAM_*` macros of php-src).

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    for name in [
        "zend_bool",
        "zend_bool_or_null",
        "zend_bool_slow_zpp",
        "zend_bool_or_null_slow_zpp",
        "zend_int",
        "zend_int_or_null",
        "zend_int_slow_zpp",
        "zend_int_or_null_slow_zpp",
        "zend_float",
        "zend_float_or_null",
        "zend_float_slow_zpp",
        "zend_float_or_null_slow_zpp",
        "zend_number",
        "zend_number_or_null",
        "zend_number_slow_zpp",
        "zend_number_or_null_slow_zpp",
        "zend_object",
        "zend_object_or_null",
        "zend_object_slow_zpp",
        "zend_object_or_null_slow_zpp",
        "zend_object_sdtClass",
        "zend_object_sdtClass_or_null",
        "zend_object_sdtClass_slow_zpp",
        "zend_object_sdtClass_or_null_slow_zpp",
        "zend_obj",
        "zend_obj_or_null",
        "zend_obj_sdtClass",
        "zend_obj_sdtClass_or_null",
        "zend_string_or_object",
        "zend_string_or_object_or_null",
        "zend_number_or_string",
        "zend_number_or_string_or_null",
    ] {
        table.add(name, |_, args| Ok(args.get(0)));
    }
    table.add("zend_iterable", |_, _| Ok(Value::Null));
    for name in ["zend_resource", "zend_resource_slow_zpp"] {
        table.add(name, |interp, args| match args.get(0) {
            value @ Value::Resource(_) => Ok(value),
            value => Err(wrong(interp, args, "be of type resource", &value)),
        });
    }
    for name in ["zend_resource_or_null", "zend_resource_or_null_slow_zpp"] {
        table.add(name, |interp, args| match args.get(0) {
            value @ (Value::Resource(_) | Value::Null) => Ok(value),
            value => Err(wrong(interp, args, "be of type resource or null", &value)),
        });
    }
    for name in ["zend_obj_or_class_name", "zend_obj_or_class_name_or_null"] {
        table.add(name, object_or_class_name);
    }
    for name in ["zend_class_name", "zend_class_name_slow_zpp", "zend_class_name_or_null", "zend_class_name_or_null_slow_zpp"] {
        table.add(name, class_name);
    }
    // Their errors name other types than the stubs declare, so they read their
    // argument themselves.
    table.add_helper("zend_obj_stdclass_or_string", "param::", |i, a| class_or_scalar(i, a, "string", false));
    table.add_helper("zend_obj_stdclass_or_string_or_null", "param::", |i, a| class_or_scalar(i, a, "string", true));
    table.add_helper("zend_obj_stdclass_or_int", "param::", |i, a| class_or_scalar(i, a, "int", false));
    table.add_helper("zend_obj_stdclass_or_int_or_null", "param::", |i, a| class_or_scalar(i, a, "int", true));
}

fn wrong(interp: &Interp, args: &Args, must: &str, given: &Value) -> Unwind {
    interp.type_error(format!("{}(): Argument #1 ($param) must {must}, {} given", args.function.name, given.type_name()))
}

/// A string is quoted in the messages about class names.
fn refused_name(interp: &Interp, args: &Args, expected: &str, given: &Value) -> Unwind {
    let shown = match given {
        Value::String(text) => format!("\"{}\"", String::from_utf8_lossy(text)),
        other => other.type_name().to_string(),
    };
    interp.type_error(format!("{}(): Argument #1 ($param) must be {expected}, {shown} given", args.function.name))
}

fn object_or_class_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let or_null = args.function.name.ends_with("_or_null");
    let value = args.get(0);
    match &value {
        Value::Null if or_null => return Ok(Value::Null),
        Value::Object(object) => return Ok(Value::str(interp.class_of(object).name_str().into_bytes())),
        Value::String(name) => {
            if let Some(class) = interp.autoload_class(name)? {
                return Ok(Value::str(class.name_str().into_bytes()));
            }
        }
        _ => {}
    }
    let expected = if or_null { "an object, a valid class name, or null" } else { "an object or a valid class name" };
    Err(refused_name(interp, args, expected, &value))
}

/// `Z_PARAM_CLASS`; the stubs declare a string, which has been read.
fn class_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let or_null = args.function.name.contains("_or_null");
    let value = args.get(0);
    if let Value::String(name) = &value
        && let Some(class) = interp.autoload_class(name)?
    {
        return Ok(Value::str(class.name_str().into_bytes()));
    }
    if value.is_null() && or_null {
        return Ok(Value::Null);
    }
    let expected = if or_null { "a valid class name or null" } else { "a valid class name" };
    Err(refused_name(interp, args, expected, &value))
}

/// `Z_PARAM_OBJ_OF_CLASS_OR_STR` and `Z_PARAM_OBJ_OF_CLASS_OR_LONG`, of
/// stdClass.
fn class_or_scalar(interp: &Interp, args: &mut Args, scalar: &str, or_null: bool) -> Result<Value> {
    let value = args.get(0);
    let full = format!("stdClass|{scalar}{}", if or_null { "|null" } else { "" });
    let strict = interp.current_file_is_strict();
    match &value {
        Value::Object(object) if interp.class_of(object).name_str() == "stdClass" => return Ok(value),
        Value::Null if or_null => return Ok(Value::Null),
        Value::Null if !strict => {
            interp.deprecated(format!(
                "{}(): Passing null to parameter #1 ($param) of type stdClass|{scalar}|null is deprecated",
                args.function.name
            ))?;
            return Ok(if scalar == "int" { Value::Int(0) } else { Value::str(Vec::new()) });
        }
        Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::String(_) => {
            let type_ = crate::builtin::parse_type(scalar).expect("a scalar type");
            if let Ok(read) = interp.coerce_to_type(value.clone(), &type_, None, None, strict)? {
                return Ok(read);
            }
        }
        _ => {}
    }
    Err(wrong(interp, args, &format!("be of type {full}"), &value))
}
