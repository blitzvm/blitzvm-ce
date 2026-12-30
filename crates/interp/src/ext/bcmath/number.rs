//! The class `BcMath\Number`: its methods, operators and comparisons.
//!
//! Follows `ext/bcmath/bcmath.c` of php-src 8.6, The PHP Group and Contributors;
//! BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::decimal::Decimal;
use super::operations::{self, PowerModulo};
use super::{
    checked_power, division_by_zero, exponent_of, memory_for, parse_scale, round_arguments, write_number,
};
use crate::builtin::{declared, Args, Builtin, Handler};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::numeric;
use blitz_runtime::object::Scalar;
use blitz_runtime::{Array, Key, Object, Str, Value};
use blitz_syntax::ast::BinaryOp;
use indexmap::IndexMap;
use std::cmp::Ordering;
use std::rc::Rc;

/// The most digits a scale may name, `INT_MAX`.
const MAX_SCALE: usize = i32::MAX as usize;

/// The digits a division, root or negative power adds to the scale when the
/// script gives none.
const EXPAND_SCALE: usize = 10;

/// What a `Number` object holds: the number and the digits it is written with
/// after the point, which are at least as many as it has.
struct Held {
    number: Decimal,
    scale: usize,
}

fn held(value: &Value) -> Option<Rc<Held>> {
    match value {
        Value::Object(object) => object.internal::<Held>(),
        _ => None,
    }
}

fn cast(object: &Object, wanted: Scalar) -> Option<Value> {
    let held = object.internal::<Held>()?;
    matches!(wanted, Scalar::Bool).then(|| Value::Bool(!held.number.is_zero()))
}

/// Puts a number into an object and its two properties.
fn fill(interp: &Interp, object: &Object, held: Held) -> Result<()> {
    let text = write_number(interp, &held.number, held.scale)?;
    let mut props = object.props.borrow_mut();
    props.set_str("value", text);
    props.set_str("scale", Value::Int(held.scale as i64));
    drop(props);
    object.set_internal(Rc::new(held));
    object.set_scalar(cast);
    Ok(())
}

/// The copy of a cloned number is a number too.
pub fn clone_state(original: &Object, copy: &Object) {
    if original.internal::<Held>().is_some() {
        copy.set_scalar(cast);
    }
}

fn create(interp: &Interp, held: Held) -> Result<Value> {
    let class = interp.require_class(b"BcMath\\Number")?;
    let object = interp.instantiate(&class)?;
    fill(interp, &object, held)?;
    Ok(Value::Object(object))
}

fn pair(interp: &Interp, first: Held, second: Held) -> Result<Value> {
    let mut pair = Array::new();
    pair.push(create(interp, first)?);
    pair.push(create(interp, second)?);
    Ok(Value::array(pair))
}

/// An operand of an operator or comparison, before a string is read.
enum Operand {
    Number(Rc<Held>),
    Text(Str),
    Int(i64),
}

impl Operand {
    /// What a value counts as beside a `Number`, or `None` for one that does
    /// not go with it. Under `strict_types` only objects, ints and strings do.
    fn of(interp: &Interp, value: &Value) -> Result<Option<Operand>> {
        let weak = !interp.current_file_is_strict();
        Ok(match value {
            Value::Object(_) => held(value).map(Operand::Number),
            Value::Int(i) => Some(Operand::Int(*i)),
            Value::String(text) => Some(Operand::Text(text.clone())),
            Value::Bool(b) if weak => Some(Operand::Int(i64::from(*b))),
            Value::Float(f) if weak && fits_int(*f) => Some(Operand::Int(interp.int_operand(value)?)),
            _ => None,
        })
    }

    /// The number, or `None` for a string that is not one.
    fn read(self) -> Option<Held> {
        Some(match self {
            Operand::Number(held) => Held { number: held.number.clone(), scale: held.scale },
            Operand::Text(text) => {
                let (number, scale) = Decimal::parse(&text)?;
                Held { number, scale }
            }
            Operand::Int(i) => Held { number: Decimal::whole(i), scale: 0 },
        })
    }
}

fn fits_int(f: f64) -> bool {
    f >= i64::MIN as f64 && f < i64::MAX as f64
}

/// The arithmetic operators, shared with the methods of the same work.
#[derive(Clone, Copy)]
enum Operation {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Power,
}

/// Applies an operation. Without a `scale` of the script's the result gets one
/// that depends on the operands. `method` has the arguments of the method
/// called, for its errors; an operator has none.
fn apply(
    interp: &Interp,
    operation: Operation,
    a: &Held,
    b: &Held,
    scale: Option<usize>,
    method: Option<&Args>,
) -> Result<Held> {
    let too_large = || interp.value_error("scale of the result is too large");
    let longer_scale = a.scale.max(b.scale);
    let (number, scale) = match operation {
        Operation::Add | Operation::Subtract => {
            let scale = scale.unwrap_or(longer_scale);
            let exact = match operation {
                Operation::Add => operations::add(&a.number, &b.number),
                _ => operations::subtract(&a.number, &b.number),
            };
            (exact.truncated(scale), scale)
        }
        Operation::Multiply => {
            let scale = match scale {
                Some(scale) => scale,
                None => Some(a.scale + b.scale).filter(|&s| s <= MAX_SCALE).ok_or_else(too_large)?,
            };
            (operations::multiply(&a.number, &b.number).truncated(scale), scale)
        }
        Operation::Divide => {
            let used = match scale {
                Some(scale) => scale,
                None => expanded(interp, a.scale)?,
            };
            if b.number.is_zero() {
                return Err(division_by_zero(interp, "Division by zero"));
            }
            memory_for(interp, used as u64)?;
            let quotient = operations::divide(&a.number, &b.number, used);
            let kept = if scale.is_none() { shortened(used, &quotient) } else { used };
            (quotient, kept)
        }
        Operation::Modulo => {
            let scale = scale.unwrap_or(longer_scale);
            if b.number.is_zero() {
                return Err(division_by_zero(interp, "Modulo by zero"));
            }
            let (_, remainder) = operations::divide_with_remainder(&a.number, &b.number);
            (remainder.truncated(scale), scale)
        }
        Operation::Power => return raise(interp, a, b, scale, method),
    };
    Ok(Held { number, scale })
}

fn raise(interp: &Interp, a: &Held, b: &Held, scale: Option<usize>, method: Option<&Args>) -> Result<Held> {
    let refuse = |text: &str| -> Unwind {
        match method {
            Some(args) => interp.argument_value_error(args, 0, text),
            None => interp.value_error(text),
        }
    };
    if b.number.scale != 0 {
        return Err(refuse("exponent cannot have a fractional part"));
    }
    let exponent = exponent_of(&b.number);
    let used = match (scale, exponent) {
        (Some(scale), _) => scale,
        (None, Some(exponent)) if exponent > 0 => usize::try_from(exponent)
            .ok()
            .and_then(|exponent| a.scale.checked_mul(exponent))
            .filter(|&s| s <= MAX_SCALE)
            .ok_or_else(|| interp.value_error("scale of the result is too large"))?,
        (None, Some(exponent)) if exponent < 0 => expanded(interp, a.scale)?,
        (None, _) => 0,
    };
    let Some(exponent) = exponent else { return Err(refuse("exponent is too large")) };
    let number = checked_power(interp, &a.number, exponent, used)?;
    let kept = if scale.is_none() && exponent < 0 { shortened(used, &number) } else { used };
    Ok(Held { number, scale: kept })
}

/// The scale to work at when a result may have more digits than its operand.
fn expanded(interp: &Interp, scale: usize) -> Result<usize> {
    Some(scale + EXPAND_SCALE)
        .filter(|&s| s <= MAX_SCALE)
        .ok_or_else(|| interp.value_error("scale of the result is too large"))
}

/// Takes back those of the added digits that the result does not use.
fn shortened(scale: usize, result: &Decimal) -> usize {
    scale - (scale - result.scale).min(EXPAND_SCALE)
}

/// An operator with a `Number` on a side; `None` leaves it to the operator's
/// own rules.
pub fn operate(interp: &Interp, op: BinaryOp, a: &Value, b: &Value) -> Result<Option<Value>> {
    if held(a).is_none() && held(b).is_none() {
        return Ok(None);
    }
    let operation = match op {
        BinaryOp::Add => Operation::Add,
        BinaryOp::Subtract => Operation::Subtract,
        BinaryOp::Multiply => Operation::Multiply,
        BinaryOp::Divide => Operation::Divide,
        BinaryOp::Modulo => Operation::Modulo,
        BinaryOp::Power => Operation::Power,
        _ => return Ok(None),
    };
    let Some(left) = Operand::of(interp, a)? else { return Ok(None) };
    let Some(right) = Operand::of(interp, b)? else { return Ok(None) };
    // `%` makes an int of a left operand that is no object before it turns to
    // the right one, with the diagnostics of doing so.
    if matches!(operation, Operation::Modulo) {
        if let Value::String(text) = a {
            let Some((_, used)) = numeric::number_prefix(text) else { return Ok(None) };
            if !text[used..].iter().all(|&byte| numeric::is_space(byte)) {
                interp.warning("A non-numeric value encountered")?;
            }
        }
        if matches!(a, Value::String(_) | Value::Float(_)) {
            interp.int_operand(a)?;
        }
    }
    let unreadable = |side: &str| {
        interp.value_error(format!("{side} string operand cannot be converted to BcMath\\Number"))
    };
    let left = left.read().ok_or_else(|| unreadable("Left"))?;
    let right = right.read().ok_or_else(|| unreadable("Right"))?;
    let result = apply(interp, operation, &left, &right, None, None)?;
    create(interp, result).map(Some)
}

/// `<=>` with a `Number` on a side. The outer `None` leaves it to the usual
/// rules, the inner one is "uncomparable".
pub fn compare(interp: &Interp, a: &Value, b: &Value) -> Result<Option<Option<Ordering>>> {
    if held(a).is_none() && held(b).is_none() {
        return Ok(None);
    }
    // A number, zero included, is greater than `null`.
    if a.is_null() {
        return Ok(Some(Some(Ordering::Less)));
    }
    if b.is_null() {
        return Ok(Some(Some(Ordering::Greater)));
    }
    // Against a boolean it is compared as any object is.
    if matches!(a, Value::Bool(_)) || matches!(b, Value::Bool(_)) {
        return Ok(None);
    }
    let Some(left) = Operand::of(interp, a)? else { return Ok(Some(None)) };
    let Some(right) = Operand::of(interp, b)? else { return Ok(Some(None)) };
    let order = left.read().zip(right.read()).map(|(x, y)| x.number.compare(&y.number));
    Ok(Some(order))
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let list: [(&str, Handler); 17] = [
        ("__construct", construct),
        ("add", |i, a| calculate(i, a, Operation::Add)),
        ("sub", |i, a| calculate(i, a, Operation::Subtract)),
        ("mul", |i, a| calculate(i, a, Operation::Multiply)),
        ("div", |i, a| calculate(i, a, Operation::Divide)),
        ("mod", |i, a| calculate(i, a, Operation::Modulo)),
        ("pow", |i, a| calculate(i, a, Operation::Power)),
        ("divmod", divmod),
        ("powmod", powmod),
        ("sqrt", sqrt),
        ("floor", |i, a| floor_or_ceil(i, a, true)),
        ("ceil", |i, a| floor_or_ceil(i, a, false)),
        ("round", round),
        ("compare", compare_method),
        ("__toString", value_text),
        ("__serialize", serialize),
        ("__unserialize", unserialize),
    ];
    for (method, handler) in list {
        let name = format!("BcMath\\Number::{method}");
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    }
}

fn this(interp: &Interp, args: &Args) -> Result<Object> {
    args.this.clone().ok_or_else(|| interp.error("Using $this when not in object context"))
}

/// The number of the object a method is called on.
fn own(interp: &Interp, args: &Args) -> Result<Rc<Held>> {
    let held = this(interp, args)?.internal::<Held>();
    Ok(held.unwrap_or_else(|| Rc::new(Held { number: Decimal::whole(0), scale: 0 })))
}

/// The argument at `index`, declared `mixed`, taken as PHP takes a parameter
/// of the types `types`: `string|int`, or those and `BcMath\Number`.
fn argument(interp: &Interp, args: &Args, index: usize, types: &str) -> Result<Held> {
    let value = args.get(index);
    let takes_numbers = types.starts_with("BcMath");
    if takes_numbers && let Some(held) = held(&value) {
        return Ok(Held { number: held.number.clone(), scale: held.scale });
    }
    let weak = !interp.current_file_is_strict();
    let operand = match &value {
        Value::Int(i) => Some(Operand::Int(*i)),
        Value::String(text) => Some(Operand::Text(text.clone())),
        Value::Object(object) if weak && interp.class_of(object).method(b"__tostring").is_some() => {
            Some(Operand::Text(interp.to_string(&value)?))
        }
        Value::Bool(b) if weak => Some(Operand::Int(i64::from(*b))),
        Value::Float(f) if weak && fits_int(*f) => Some(Operand::Int(interp.int_operand(&value)?)),
        // A float that no int holds is taken as a string.
        Value::Float(_) if weak => {
            interp.check_nan(&value, "string")?;
            let Value::Float(f) = value else { unreachable!() };
            Some(Operand::Text(Rc::new(interp.float_to_string(f).into_bytes())))
        }
        Value::Null if weak => {
            let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
            interp.deprecated(format!(
                "{}(): Passing null to parameter #{} (${parameter}) of type {types} is deprecated",
                args.function.name,
                index + 1
            ))?;
            Some(Operand::Int(0))
        }
        _ => None,
    };
    let Some(operand) = operand else {
        let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
        let given = match value {
            Value::Bool(b) => b.to_string(),
            _ => value.type_name(),
        };
        // A method's message names the types in another order than its
        // deprecation notice.
        let types = if takes_numbers { "int, string, or BcMath\\Number" } else { types };
        return Err(interp.type_error(format!(
            "{}(): Argument #{} (${parameter}) must be of type {types}, {given} given",
            args.function.name,
            index + 1
        )));
    };
    operand.read().ok_or_else(|| interp.argument_value_error(args, index, "is not well-formed"))
}

/// A method argument that may be another `Number`.
fn number_argument(interp: &Interp, args: &Args, index: usize) -> Result<Held> {
    argument(interp, args, index, "BcMath\\Number|string|int")
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    if object.internal::<Held>().is_some() {
        return Err(modified(interp));
    }
    let held = argument(interp, args, 0, "string|int")?;
    fill(interp, &object, held)?;
    Ok(Value::Null)
}

/// Building a number a second time.
fn modified(interp: &Interp) -> Unwind {
    interp.error("Cannot modify readonly property BcMath\\Number::$value")
}

/// `add`, `sub`, `mul`, `div`, `mod` and `pow`.
fn calculate(interp: &Interp, args: &mut Args, operation: Operation) -> Result<Value> {
    let other = number_argument(interp, args, 0)?;
    let scale = parse_scale(interp, args, 1)?;
    let own = own(interp, args)?;
    let result = apply(interp, operation, &own, &other, scale, Some(args))?;
    create(interp, result)
}

fn divmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let other = number_argument(interp, args, 0)?;
    let scale = parse_scale(interp, args, 1)?;
    let own = own(interp, args)?;
    let scale = scale.unwrap_or_else(|| own.scale.max(other.scale));
    if other.number.is_zero() {
        return Err(division_by_zero(interp, "Division by zero"));
    }
    let (quotient, remainder) = operations::divide_with_remainder(&own.number, &other.number);
    pair(interp, Held { number: quotient, scale: 0 }, Held { number: remainder.truncated(scale), scale })
}

fn powmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let exponent = number_argument(interp, args, 0)?;
    let modulus = number_argument(interp, args, 1)?;
    let scale = parse_scale(interp, args, 2)?.unwrap_or(0);
    let own = own(interp, args)?;
    let number = operations::power_modulo(&own.number, &exponent.number, &modulus.number).map_err(|why| {
        let (index, text) = match why {
            PowerModulo::BaseFraction => return interp.value_error("Base number cannot have a fractional part"),
            PowerModulo::ExponentFraction => (0, "cannot have a fractional part"),
            PowerModulo::ExponentNegative => (0, "must be greater than or equal to 0"),
            PowerModulo::ModulusFraction => (1, "cannot have a fractional part"),
            PowerModulo::ModulusZero => return division_by_zero(interp, "Modulo by zero"),
        };
        interp.argument_value_error(args, index, text)
    })?;
    create(interp, Held { number, scale })
}

fn sqrt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scale = parse_scale(interp, args, 0)?;
    let own = own(interp, args)?;
    let used = match scale {
        Some(scale) => scale,
        None => expanded(interp, own.scale)?,
    };
    if own.number.is_negative() {
        return Err(interp.value_error("Base number must be greater than or equal to 0"));
    }
    memory_for(interp, used as u64)?;
    let number = operations::square_root(&own.number, used);
    let kept = if scale.is_none() { shortened(used, &number) } else { used };
    create(interp, Held { number, scale: kept })
}

fn floor_or_ceil(interp: &Interp, args: &mut Args, floor: bool) -> Result<Value> {
    let own = own(interp, args)?;
    create(interp, Held { number: operations::floor_or_ceil(&own.number, floor), scale: 0 })
}

fn round(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (precision, mode) = round_arguments(interp, args, 0)?;
    let own = own(interp, args)?;
    memory_for(interp, operations::rounded_length(&own.number, precision, mode))?;
    let number = operations::round(&own.number, precision, mode);
    let scale = usize::try_from(precision).unwrap_or(0);
    create(interp, Held { number, scale })
}

fn compare_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let other = number_argument(interp, args, 0)?;
    let scale = parse_scale(interp, args, 1)?;
    let own = own(interp, args)?;
    let order = match scale {
        Some(scale) => own.number.truncated(scale).compare(&other.number.truncated(scale)),
        None => own.number.compare(&other.number),
    };
    Ok(Value::Int(order as i64))
}

/// What `__toString` returns: the text of the `value` property.
fn value_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let own = own(interp, args)?;
    write_number(interp, &own.number, own.scale)
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut data = Array::new();
    data.set_str("value", value_text(interp, args)?);
    Ok(Value::array(data))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let invalid = || interp.throw_new("Exception", "Invalid serialization data for BcMath\\Number object");
    let text = match args.array(0).get(&Key::from("value")) {
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        _ => return Err(invalid()),
    };
    if object.internal::<Held>().is_some() {
        return Err(modified(interp));
    }
    let (number, scale) = Decimal::parse(&text).filter(|(_, scale)| *scale <= MAX_SCALE).ok_or_else(invalid)?;
    fill(interp, &object, Held { number, scale })?;
    Ok(Value::Null)
}
