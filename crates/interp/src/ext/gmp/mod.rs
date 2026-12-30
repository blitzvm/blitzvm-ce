//! The gmp extension, on `num-bigint`: whole numbers of any length as objects
//! of the class `GMP`, which the operators work on too.
//!
//! Argument rules and messages follow php-src `ext/gmp/gmp.c` (BSD-3-Clause,
//! see THIRD_PARTY_NOTICES.md). Nothing of libgmp is used.

mod functions;
mod numbers;

use crate::builtin::{declared, Args, Builtin, Handler};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::object::Scalar;
use blitz_runtime::{Array, Key, Object, Value};
use blitz_syntax::ast::BinaryOp;
use indexmap::IndexMap;
use num_bigint::{BigInt, Sign};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "gmp",
    listed: true,
    functions: functions::register,
    methods,
    prelude: include_str!("gmp.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("gmp_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// The number a `GMP` object holds.
struct Held(RefCell<BigInt>);

fn held(value: &Value) -> Option<Rc<Held>> {
    match value {
        Value::Object(object) => object.internal::<Held>(),
        _ => None,
    }
}

fn cast(object: &Object, wanted: Scalar) -> Option<Value> {
    let held = object.internal::<Held>()?;
    let value = held.0.borrow();
    Some(match wanted {
        Scalar::Bool => Value::Bool(value.sign() != Sign::NoSign),
        Scalar::Text => Value::str(numbers::write(&value, 10)),
        Scalar::Int => Value::Int(numbers::low_int(&value)),
    })
}

fn fill(object: &Object, value: BigInt) {
    object.set_internal(Rc::new(Held(RefCell::new(value))));
    object.set_scalar(cast);
}

/// Gives a new object the number written in base 10; `false` if `text` is
/// none.
pub fn restore(object: &Object, text: &[u8]) -> bool {
    let number = parse(text, 10);
    let found = number.is_some();
    if let Some(number) = number {
        fill(object, number);
    }
    found
}

/// A `GMP` object of `value`.
fn create(interp: &Interp, value: BigInt) -> Result<Value> {
    interp.check_allocation(value.bits() as usize / 8)?;
    let class = interp.require_class(b"GMP")?;
    let object = interp.instantiate(&class)?;
    fill(&object, value);
    Ok(Value::Object(object))
}

/// The int or float a `GMP` object counts as for `array_sum`.
pub fn number(value: &Value) -> Option<Value> {
    let held = held(value)?;
    let value = held.0.borrow();
    Some(match i64::try_from(&*value) {
        Ok(int) => Value::Int(int),
        Err(_) => Value::Float(value.to_string().parse().unwrap_or(f64::INFINITY)),
    })
}

/// The copy of a cloned object gets a number of its own.
pub fn clone_state(original: &Object, copy: &Object) {
    if let Some(held) = original.internal::<Held>() {
        fill(copy, held.0.borrow().clone());
    }
}

/// Reads a number written with one of the prefixes PHP knows.
fn parse(text: &[u8], mut base: u32) -> Option<BigInt> {
    let mut text = text;
    if text.contains(&0) {
        return None;
    }
    while text.first().is_some_and(|b| b.is_ascii_whitespace() || *b == 0x0b) {
        text = &text[1..];
    }
    if let [b'0', letter, rest @ ..] = text {
        let named = match letter {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if named != 0 && (base == 0 || base == named) {
            (base, text) = (named, rest);
        }
    }
    numbers::parse(text, base)
}

/// The number a value stands for as an operand of an operator or a comparison.
fn operand(interp: &Interp, value: &Value) -> Result<BigInt> {
    if let Some(held) = held(value) {
        return Ok(held.0.borrow().clone());
    }
    match value {
        Value::Int(i) => Ok(BigInt::from(*i)),
        Value::Bool(b) => Ok(BigInt::from(i64::from(*b))),
        Value::Float(_) => Ok(BigInt::from(interp.int_operand(value)?)),
        Value::String(text) => {
            parse(text, 0).ok_or_else(|| interp.value_error("Number is not an integer string"))
        }
        _ => Err(interp.type_error(format!("Number must be of type GMP|string|int, {} given", value.type_name()))),
    }
}

fn by_zero(interp: &Interp, message: &str) -> Unwind {
    interp.throw_new("DivisionByZeroError", message)
}

/// The count of a shift or the exponent of a power.
fn count(interp: &Interp, op: BinaryOp, a: &Value, b: &Value) -> Result<u64> {
    let (word, sigil) = match op {
        BinaryOp::Power => ("Exponent", "**"),
        BinaryOp::ShiftLeft => ("Shift", "<<"),
        _ => ("Shift", ">>"),
    };
    let unsupported = || {
        interp.type_error(format!("Unsupported operand types: {} {sigil} {}", a.type_name(), b.type_name()))
    };
    let out_of_range = || interp.value_error(format!("{word} must be between 0 and {}", u64::MAX));
    let count = if let Some(held) = held(b) {
        u64::try_from(&*held.0.borrow()).ok()
    } else {
        let count = match b {
            Value::Int(i) => *i,
            Value::Float(_) => interp.int_operand(b)?,
            Value::String(text) => match blitz_runtime::numeric::parse(text) {
                Some(blitz_runtime::numeric::Number::Int(i)) => i,
                _ => return Err(interp.value_error("Number is not an integer string")),
            },
            _ => return Err(unsupported()),
        };
        u64::try_from(count).ok()
    };
    // The count is judged before the number it applies to.
    let count = count.ok_or_else(out_of_range)?;
    if held(a).is_none() && !matches!(a, Value::Int(_) | Value::String(_) | Value::Bool(_) | Value::Float(_)) {
        return Err(unsupported());
    }
    Ok(count)
}

/// `base` to the power `exponent`, if it fits in memory.
fn power(interp: &Interp, base: &BigInt, exponent: u64) -> Result<BigInt> {
    if exponent == 0 {
        return Ok(BigInt::from(1));
    }
    if base.bits() <= 1 {
        let odd = base.sign() == Sign::Minus && exponent % 2 == 1;
        return Ok(if odd || base.sign() != Sign::Minus { base.clone() } else { -base });
    }
    interp.check_allocation(usize::try_from(base.bits().saturating_mul(exponent) / 8).unwrap_or(usize::MAX))?;
    Ok(base.pow(u32::try_from(exponent).unwrap_or(u32::MAX)))
}

fn shift_left(interp: &Interp, value: &BigInt, by: u64) -> Result<BigInt> {
    if value.sign() == Sign::NoSign {
        return Ok(value.clone());
    }
    interp.check_allocation(usize::try_from(by / 8).unwrap_or(usize::MAX))?;
    Ok(value << by)
}

/// An operator with a `GMP` object on a side; `None` leaves it to the
/// operator's own rules.
pub fn operate(interp: &Interp, op: BinaryOp, a: &Value, b: &Value) -> Result<Option<Value>> {
    use BinaryOp::*;
    if held(a).is_none() && held(b).is_none()
        || !matches!(op, Add | Subtract | Multiply | Divide | Modulo | Power | BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight)
    {
        return Ok(None);
    }
    let result = if matches!(op, Power | ShiftLeft | ShiftRight) {
        let by = count(interp, op, a, b)?;
        let value = operand(interp, a)?;
        match op {
            Power => power(interp, &value, by)?,
            ShiftLeft => shift_left(interp, &value, by)?,
            _ => value >> by,
        }
    } else {
        let x = operand(interp, a)?;
        let y = operand(interp, b)?;
        match op {
            Add => x + y,
            Subtract => x - y,
            Multiply => x * y,
            Divide if y.sign() == Sign::NoSign => return Err(by_zero(interp, "Division by zero")),
            Divide => x / y,
            Modulo if y.sign() == Sign::NoSign => return Err(by_zero(interp, "Modulo by zero")),
            Modulo => numbers::modulo(&x, &y),
            BitAnd => x & y,
            BitOr => x | y,
            _ => x ^ y,
        }
    };
    create(interp, result).map(Some)
}

/// `~` of a `GMP` object.
pub fn complement(interp: &Interp, value: &Value) -> Result<Option<Value>> {
    let Some(held) = held(value) else { return Ok(None) };
    let result = -held.0.borrow().clone() - 1;
    create(interp, result).map(Some)
}

/// `<=>` with a `GMP` object on a side.
pub fn compare(interp: &Interp, a: &Value, b: &Value) -> Result<Option<Ordering>> {
    // Against `null` an object is compared as any object is.
    if held(a).is_none() && held(b).is_none() || matches!(a, Value::Null) || matches!(b, Value::Null) {
        return Ok(None);
    }
    Ok(Some(operand(interp, a)?.cmp(&operand(interp, b)?)))
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let list: [(&str, Handler); 5] = [
        ("__construct", construct),
        ("__serialize", serialize),
        ("__unserialize", unserialize),
        ("__debugInfo", debug_info),
        ("__toString", to_string),
    ];
    for (method, handler) in list {
        let name = format!("GMP::{method}");
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    }
}

fn this(interp: &Interp, args: &Args) -> Result<Object> {
    args.this.clone().ok_or_else(|| interp.error("Using $this when not in object context"))
}

/// The number of an object; one that was never constructed holds zero.
fn value_of(object: &Object) -> BigInt {
    object.internal::<Held>().map_or_else(|| BigInt::from(0), |held| held.0.borrow().clone())
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let base = if args.len() < 2 { 0 } else { args.int(1) };
    let base = functions::check_base(interp, base, "GMP::__construct")?;
    let number = if args.len() == 0 { Value::Int(0) } else { args.get(0) };
    let value = functions::initial(interp, &number, base, "GMP::__construct")?;
    fill(&object, value);
    Ok(Value::Null)
}

fn to_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(numbers::write(&value_of(&this(interp, args)?), 10)))
}

fn debug_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let mut shown = object.props.borrow().clone();
    shown.set_str("num", Value::str(numbers::write(&value_of(&object), 10)));
    Ok(Value::array(shown))
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let mut data = Array::new();
    data.push(Value::str(numbers::write(&value_of(&object), 16)));
    let props = object.props.borrow().clone();
    if !props.is_empty() {
        data.push(Value::array(props));
    }
    Ok(Value::array(data))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let Value::Array(data) = args.get(0) else { return Ok(Value::Null) };
    let number = match data.get(&Key::Int(0)) {
        Some(Value::String(text)) => parse(&text, 16),
        _ => None,
    };
    let Some(number) = number else {
        return Err(interp.throw_new("Exception", "Could not unserialize number"));
    };
    fill(&object, number);
    match data.get(&Key::Int(1)) {
        Some(Value::Array(props)) => {
            for (key, slot) in props.iter() {
                let name = match key {
                    Key::Int(i) => i.to_string(),
                    Key::Str(name) => String::from_utf8_lossy(name).into_owned(),
                };
                interp.deprecated(format!("Creation of dynamic property GMP::${name} is deprecated"))?;
                let key = Key::Str(std::rc::Rc::new(name.into_bytes()));
                object.props.borrow_mut().set_slot(key, slot.clone());
            }
        }
        Some(_) => return Err(interp.throw_new("Exception", "Could not unserialize properties")),
        None => {}
    }
    Ok(Value::Null)
}
