//! `gettype`, `is_*` and the conversion functions.

use crate::call::closure::{ClosureCode, ClosureData};
use crate::builtin::{Args, Table};
use crate::call::callable::Target;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, numeric, Array, Value};
use blitz_syntax::ast::CastKind;

pub fn register(table: &mut Table) {
    table.add("gettype", gettype);
    table.add("settype", settype);
    table.add("is_null", is_null);
    table.add("is_bool", is_bool);
    table.add("is_int", is_int);
    table.add("is_integer", is_int);
    table.add("is_long", is_int);
    table.add("is_float", is_float);
    table.add("is_double", is_float);
    table.add("is_string", is_string);
    table.add("is_array", is_array);
    table.add("is_object", is_object);
    table.add("is_resource", is_resource);
    table.add("is_scalar", is_scalar);
    table.add("is_numeric", is_numeric);
    table.add("is_callable", is_callable);
    table.add("is_iterable", is_iterable);
    table.add("is_countable", is_countable);
    table.add("intval", intval);
    table.add("floatval", floatval);
    table.add("doubleval", floatval);
    table.add("strval", strval);
    table.add("boolval", boolval);
    table.add("get_resource_type", get_resource_type);
    table.add("get_resource_id", get_resource_id);
}

fn gettype(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::from(args.get(0).gettype_name()))
}

fn settype(interp: &Interp, args: &mut Args) -> Result<Value> {
    let cell = args.cell(0);
    let value = cell.borrow().clone();
    let kind = match args.str(1).to_ascii_lowercase().as_slice() {
        b"int" | b"integer" => Some(CastKind::Int),
        b"float" | b"double" => Some(CastKind::Float),
        b"string" => Some(CastKind::String),
        b"bool" | b"boolean" => Some(CastKind::Bool),
        b"array" => Some(CastKind::Array),
        b"object" => Some(CastKind::Object),
        b"null" => None,
        b"resource" => return Err(interp.value_error("Cannot convert to resource type")),
        _ => return Err(interp.value_error("settype(): Argument #2 ($type) must be a valid type")),
    };
    let nan = matches!(value, Value::Float(f) if f.is_nan());
    let converted = match kind {
        // What holds a NaN takes what the variable has after the warning,
        // which an error handler may have changed.
        Some(CastKind::Array) if nan => {
            interp.check_nan(&value, "array")?;
            Value::array(Array::from_values([cell.borrow().clone()]))
        }
        Some(CastKind::Object) if nan => {
            interp.check_nan(&value, "object")?;
            let mut properties = Array::new();
            properties.set_str("scalar", cell.borrow().clone());
            Value::Object(interp.new_std_class(properties)?)
        }
        Some(kind) => {
            let object = matches!(value, Value::Object(_));
            match interp.cast(kind, value) {
                Ok(converted) => converted,
                Err(thrown) => {
                    // An object without a string form leaves the variable empty.
                    if object && matches!(kind, CastKind::String) {
                        drop(cell.replace(Value::str(Vec::new())));
                    }
                    return Err(thrown);
                }
            }
        }
        None => {
            interp.check_nan(&value, "null")?;
            Value::Null
        }
    };
    let old = cell.replace(converted);
    drop(old);
    Ok(Value::Bool(true))
}

macro_rules! type_test {
    ($name:ident, $pattern:pat) => {
        fn $name(_interp: &Interp, args: &mut Args) -> Result<Value> {
            Ok(Value::Bool(matches!(args.get(0), $pattern)))
        }
    };
}

type_test!(is_null, Value::Null);
type_test!(is_bool, Value::Bool(_));
type_test!(is_int, Value::Int(_));
type_test!(is_float, Value::Float(_));
type_test!(is_string, Value::String(_));
type_test!(is_array, Value::Array(_));
type_test!(is_object, Value::Object(_));
type_test!(is_scalar, Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::String(_));

fn is_resource(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(matches!(args.get(0), Value::Resource(r) if !r.is_closed())))
}

fn is_numeric(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(match args.get(0) {
        Value::Int(_) | Value::Float(_) => true,
        Value::String(s) => {
            // Trailing whitespace is allowed.
            numeric::parse(&s).is_some()
        }
        _ => false,
    }))
}

fn is_callable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let syntax_only = args.bool(1);
    let callable = if syntax_only {
        match &value {
            Value::String(_) | Value::Object(_) => interp.resolve_callable(&value)?.is_ok() || matches!(value, Value::String(_)),
            Value::Array(a) => {
                a.len() == 2
                    && matches!(a.get(&0.into()), Some(Value::String(_) | Value::Object(_)))
                    && matches!(a.get(&1.into()), Some(Value::String(_)))
            }
            _ => false,
        }
    } else {
        let callable = interp.resolve_callable(&value)?.is_ok();
        // A relative class is reported whether or not the method is there.
        interp.report_relative_callable(&value)?;
        callable
    };
    if args.len() > 2 {
        let name = match &value {
            Value::String(s) => s.to_vec(),
            // `zend_get_callable_name`: "Array" unless it is a pair.
            Value::Array(a) => {
                let class = match a.get(&0.into()) {
                    Some(Value::Object(o)) => Some(o.class_name().to_vec()),
                    Some(Value::String(s)) => Some(s.to_vec()),
                    _ => None,
                };
                match (class, a.get(&1.into())) {
                    (Some(class), Some(Value::String(method))) if a.len() == 2 => {
                        [class.as_slice(), b"::", &method].concat()
                    }
                    _ => b"Array".to_vec(),
                }
            }
            Value::Object(o) => match o.internal::<ClosureData>().as_deref().map(|closure| &closure.code) {
                Some(ClosureCode::Code(function)) => function.name.to_vec(),
                // A closure made of a callable has its function's name.
                Some(ClosureCode::Target(target)) if !matches!(**target, Target::Closure(_)) => {
                    interp.target_name(target).into_bytes()
                }
                _ => [o.class_name().as_slice(), b"::__invoke"].concat(),
            },
            other => interp.to_string(other)?.to_vec(),
        };
        let cell = args.cell(2);
        *cell.borrow_mut() = Value::str(name);
    }
    Ok(Value::Bool(callable))
}

fn is_iterable(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(match args.get(0) {
        Value::Array(_) => true,
        Value::Object(o) => interp.instance_of_name(o.class_id(), b"Traversable"),
        _ => false,
    }))
}

fn is_countable(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(match args.get(0) {
        Value::Array(_) => true,
        Value::Object(o) => interp.instance_of_name(o.class_id(), b"Countable"),
        _ => false,
    }))
}

fn intval(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let base = args.int_or(1, 10);
    let Value::String(s) = &value else {
        return interp.cast(CastKind::Int, value);
    };
    if base == 10 {
        return Ok(Value::Int(convert::to_int(&value)));
    }
    let mut digits = s.as_slice();
    while digits.first().is_some_and(|&b| numeric::is_space(b)) {
        digits = &digits[1..];
    }
    let negative = digits.first() == Some(&b'-');
    if matches!(digits.first(), Some(b'+' | b'-')) {
        digits = &digits[1..];
    }
    let mut base = base;
    let prefix = digits.get(..2).map(<[u8]>::to_ascii_lowercase);
    let prefixed = match prefix.as_deref() {
        Some(b"0x") if base == 0 || base == 16 => Some(16),
        Some(b"0b") if base == 0 || base == 2 => Some(2),
        Some(b"0o") if base == 0 || base == 8 => Some(8),
        _ => None,
    };
    if let Some(found) = prefixed {
        base = found;
        digits = &digits[2..];
    } else if base == 0 {
        base = if digits.first() == Some(&b'0') { 8 } else { 10 };
    }
    if !(2..=36).contains(&base) {
        return Ok(Value::Int(0));
    }
    let mut result: i64 = 0;
    for &b in digits {
        let Some(digit) = (b as char).to_digit(base as u32) else {
            break;
        };
        let digit = i64::from(digit);
        let next = result.checked_mul(base).and_then(|r| {
            if negative { r.checked_sub(digit) } else { r.checked_add(digit) }
        });
        match next {
            Some(next) => result = next,
            None => return Ok(Value::Int(if negative { i64::MIN } else { i64::MAX })),
        }
    }
    Ok(Value::Int(result))
}

fn floatval(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.cast(CastKind::Float, args.get(0))
}

fn strval(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.cast(CastKind::String, args.get(0))
}

fn boolval(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.cast(CastKind::Bool, args.get(0))
}

fn get_resource_type(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.resource(0).map_or(Value::Null, |r| Value::from(if r.is_closed() { "Unknown" } else { r.kind })))
}

fn get_resource_id(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.resource(0).map_or(Value::Null, |r| Value::Int(r.id)))
}
