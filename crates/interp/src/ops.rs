//! The arithmetic, bit, string, logical and comparison operators.
//!
//! Follows `Zend/zend_operators.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use blitz_runtime::object::Scalar;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::Value;
use blitz_syntax::ast::{BinaryOp, UnaryOp};
use std::cmp::Ordering;
use std::rc::Rc;

impl Interp {
    /// Applies an operator to two values.
    pub fn arithmetic(&self, op: BinaryOp, a: Value, b: Value) -> Result<Value> {
        use BinaryOp::*;
        #[cfg(feature = "bcmath")]
        if (matches!(a, Value::Object(_)) || matches!(b, Value::Object(_)))
            && let Some(result) = crate::ext::bcmath::operate(self, op, &a, &b)?
        {
            return Ok(result);
        }
        #[cfg(feature = "gmp")]
        if (matches!(a, Value::Object(_)) || matches!(b, Value::Object(_)))
            && let Some(result) = crate::ext::gmp::operate(self, op, &a, &b)?
        {
            return Ok(result);
        }
        #[cfg(feature = "ffi")]
        if (matches!(a, Value::Object(_)) || matches!(b, Value::Object(_)))
            && let Some(result) = crate::ext::ffi::operate(self, op, &a, &b)?
        {
            return Ok(result);
        }
        Ok(match op {
            Add => match (&a, &b) {
                (Value::Int(x), Value::Int(y)) => {
                    x.checked_add(*y).map_or_else(|| Value::Float(*x as f64 + *y as f64), Value::Int)
                }
                // Union: keys of the left array win.
                (Value::Array(x), Value::Array(y)) => {
                    let mut out = (**x).clone();
                    for (key, slot) in y.iter() {
                        if !out.contains_key(key) {
                            out.set_slot(key.clone(), slot.clone());
                        }
                    }
                    Value::array(out)
                }
                _ => match self.numbers("+", &a, &b)? {
                    (Number::Int(x), Number::Int(y)) => {
                        x.checked_add(y).map_or_else(|| Value::Float(x as f64 + y as f64), Value::Int)
                    }
                    (x, y) => Value::Float(x.to_f64() + y.to_f64()),
                },
            },
            Subtract => match self.numbers("-", &a, &b)? {
                (Number::Int(x), Number::Int(y)) => {
                    x.checked_sub(y).map_or_else(|| Value::Float(x as f64 - y as f64), Value::Int)
                }
                (x, y) => Value::Float(x.to_f64() - y.to_f64()),
            },
            Multiply => match self.numbers("*", &a, &b)? {
                (Number::Int(x), Number::Int(y)) => {
                    x.checked_mul(y).map_or_else(|| Value::Float(x as f64 * y as f64), Value::Int)
                }
                (x, y) => Value::Float(x.to_f64() * y.to_f64()),
            },
            Divide => {
                let (x, y) = self.numbers("/", &a, &b)?;
                if y.to_f64() == 0.0 {
                    return Err(self.throw_new("DivisionByZeroError", "Division by zero"));
                }
                match (x, y) {
                    (Number::Int(x), Number::Int(y)) if x.checked_rem(y) == Some(0) => Value::Int(x / y),
                    _ => Value::Float(x.to_f64() / y.to_f64()),
                }
            }
            Modulo => {
                let (x, y) = self.integers("%", &a, &b)?;
                if y == 0 {
                    return Err(self.throw_new("DivisionByZeroError", "Modulo by zero"));
                }
                Value::Int(x.checked_rem(y).unwrap_or(0))
            }
            Power => {
                let (x, y) = self.numbers("**", &a, &b)?;
                self.power(x, y)?
            }
            Concat => {
                let mut head = self.to_string(&a)?;
                let tail = self.to_string(&b)?;
                self.check_concat(head.len() + tail.len())?;
                Rc::make_mut(&mut head).extend_from_slice(&tail);
                Value::String(head)
            }
            BitAnd | BitOr | BitXor => match (&a, &b) {
                // Two strings are combined byte by byte.
                (Value::String(x), Value::String(y)) => {
                    let mut out: Vec<u8> = x
                        .iter()
                        .zip(y.iter())
                        .map(|(&p, &q)| match op {
                            BitAnd => p & q,
                            BitOr => p | q,
                            _ => p ^ q,
                        })
                        .collect();
                    if op == BitOr {
                        let longer = if x.len() > y.len() { x } else { y };
                        out.extend_from_slice(&longer[out.len()..]);
                    }
                    Value::str(out)
                }
                _ => {
                    let symbol = match op {
                        BitAnd => "&",
                        BitOr => "|",
                        _ => "^",
                    };
                    let (x, y) = self.integers(symbol, &a, &b)?;
                    Value::Int(match op {
                        BitAnd => x & y,
                        BitOr => x | y,
                        _ => x ^ y,
                    })
                }
            },
            ShiftLeft | ShiftRight => {
                let (x, y) = self.integers(if op == ShiftLeft { "<<" } else { ">>" }, &a, &b)?;
                if y < 0 {
                    return Err(self.throw_new("ArithmeticError", "Bit shift by negative number"));
                }
                Value::Int(match op {
                    ShiftLeft if y >= 64 => 0,
                    ShiftLeft => x << y,
                    _ => x >> y.min(63),
                })
            }
            Xor => Value::Bool(self.truthy(&a)? != self.truthy(&b)?),
            And => Value::Bool(self.truthy(&a)? && self.truthy(&b)?),
            Or => Value::Bool(self.truthy(&a)? || self.truthy(&b)?),
            Coalesce => {
                if a.is_null() {
                    b
                } else {
                    a
                }
            }
            Equal => Value::Bool(self.loose_equals(&a, &b)?),
            NotEqual => Value::Bool(!self.loose_equals(&a, &b)?),
            Identical => Value::Bool(self.identical(&a, &b)?),
            NotIdentical => Value::Bool(!self.identical(&a, &b)?),
            Less => Value::Bool(self.compare(&a, &b)? == Some(Ordering::Less)),
            LessOrEqual => Value::Bool(matches!(self.compare(&a, &b)?, Some(Ordering::Less | Ordering::Equal))),
            // `>` is `<` with the operands swapped.
            Greater => Value::Bool(self.compare(&b, &a)? == Some(Ordering::Less)),
            GreaterOrEqual => Value::Bool(matches!(self.compare(&b, &a)?, Some(Ordering::Less | Ordering::Equal))),
            Spaceship => Value::Int(match self.compare(&a, &b)? {
                Some(Ordering::Less) => -1,
                Some(Ordering::Equal) => 0,
                _ => 1,
            }),
        })
    }

    /// The number an operand of arithmetic stands for, or `None` for a type
    /// that has none.
    fn number_operand(&self, value: &Value) -> Result<Option<Number>> {
        Ok(match value {
            Value::Uninit | Value::Null => Some(Number::Int(0)),
            Value::Bool(b) => Some(Number::Int(i64::from(*b))),
            Value::Int(i) => Some(Number::Int(*i)),
            Value::Float(f) => Some(Number::Float(*f)),
            Value::String(s) => match numeric::number_prefix(s) {
                Some((number, used)) => {
                    if !s[used..].iter().all(|&b| numeric::is_space(b)) {
                        self.warning("A non-numeric value encountered")?;
                    }
                    Some(number)
                }
                None => None,
            },
            Value::Object(o) => match o.as_scalar(Scalar::Text) {
                Some(text) => self.number_operand(&text)?,
                None => None,
            },
            Value::Array(_) | Value::Resource(_) => None,
        })
    }

    fn unsupported(&self, symbol: &str, a: &Value, b: &Value) -> crate::control::Unwind {
        // Unlike in argument messages, `true` and `false` are both "bool".
        let name = |v: &Value| match v {
            Value::Bool(_) => "bool".to_string(),
            _ => v.type_name(),
        };
        self.type_error(format!("Unsupported operand types: {} {symbol} {}", name(a), name(b)))
    }

    fn numbers(&self, symbol: &str, a: &Value, b: &Value) -> Result<(Number, Number)> {
        // The second is not looked at, so warns nothing, when the first is no
        // number.
        if let Some(x) = self.number_operand(a)?
            && let Some(y) = self.number_operand(b)?
        {
            return Ok((x, y));
        }
        Err(self.unsupported(symbol, a, b))
    }

    fn integers(&self, symbol: &str, a: &Value, b: &Value) -> Result<(i64, i64)> {
        // One operand after the other, each with its warnings.
        if let Some(x) = self.number_operand(a)? {
            let x = self.lossless_int(x, a)?;
            if let Some(y) = self.number_operand(b)? {
                return Ok((x, self.lossless_int(y, b)?));
            }
        }
        Err(self.unsupported(symbol, a, b))
    }

    fn lossless_int(&self, number: Number, written: &Value) -> Result<i64> {
        match number {
            Number::Int(i) => Ok(i),
            Number::Float(f) => match written {
                Value::String(_) => self.int_operand(written),
                _ => self.int_operand(&Value::Float(f)),
            },
        }
    }

    fn power(&self, base: Number, exponent: Number) -> Result<Value> {
        if let (Number::Int(b), Number::Int(e)) = (base, exponent)
            && e >= 0
        {
            return Ok(int_power(b, e));
        }
        if base.to_f64() == 0.0 && exponent.to_f64() < 0.0 {
            self.deprecated("Power of base 0 and negative exponent is deprecated")?;
        }
        Ok(Value::Float(base.to_f64().powf(exponent.to_f64())))
    }

    pub fn unary(&self, op: UnaryOp, value: Value) -> Result<Value> {
        #[cfg(feature = "gmp")]
        if matches!(op, UnaryOp::BitNot)
            && let Some(result) = crate::ext::gmp::complement(self, &value)?
        {
            return Ok(result);
        }
        Ok(match op {
            // PHP compiles these as multiplication by 1 and -1.
            UnaryOp::Plus => self.arithmetic(BinaryOp::Multiply, value, Value::Int(1))?,
            UnaryOp::Minus => self.arithmetic(BinaryOp::Multiply, value, Value::Int(-1))?,
            UnaryOp::Not => Value::Bool(!self.truthy(&value)?),
            UnaryOp::BitNot => match value {
                Value::Int(i) => Value::Int(!i),
                Value::Float(_) => Value::Int(!self.int_operand(&value)?),
                Value::String(s) => Value::str(s.iter().map(|b| !b).collect::<Vec<u8>>()),
                other => {
                    return Err(self.type_error(format!("Cannot perform bitwise not on {}", other.type_name())));
                }
            },
        })
    }

    /// The result of `++` (`up`) or `--`.
    pub fn stepped(&self, value: Value, up: bool) -> Result<Value> {
        let add = |n: Number| match n {
            Number::Int(i) => {
                let next = if up { i.checked_add(1) } else { i.checked_sub(1) };
                next.map_or_else(|| Value::Float(i as f64 + if up { 1.0 } else { -1.0 }), Value::Int)
            }
            Number::Float(f) => Value::Float(f + if up { 1.0 } else { -1.0 }),
        };
        let verb = if up { "Increment" } else { "Decrement" };
        #[cfg(feature = "bcmath")]
        if matches!(value, Value::Object(_)) {
            let op = if up { BinaryOp::Add } else { BinaryOp::Subtract };
            if let Some(result) = crate::ext::bcmath::operate(self, op, &value, &Value::Int(1))? {
                return Ok(result);
            }
        }
        #[cfg(feature = "gmp")]
        if matches!(value, Value::Object(_)) {
            let op = if up { BinaryOp::Add } else { BinaryOp::Subtract };
            if let Some(result) = crate::ext::gmp::operate(self, op, &value, &Value::Int(1))? {
                return Ok(result);
            }
        }
        #[cfg(feature = "ffi")]
        if matches!(value, Value::Object(_)) {
            let op = if up { BinaryOp::Add } else { BinaryOp::Subtract };
            if let Some(result) = crate::ext::ffi::operate(self, op, &value, &Value::Int(1))? {
                return Ok(result);
            }
        }
        Ok(match value {
            Value::Int(i) => add(Number::Int(i)),
            Value::Float(f) => add(Number::Float(f)),
            Value::Null | Value::Uninit => {
                if up {
                    Value::Int(1)
                } else {
                    self.warning("Decrement on type null has no effect, this will change in the next major version of PHP")?;
                    Value::Null
                }
            }
            Value::Bool(_) => {
                self.warning(format!(
                    "{verb} on type bool has no effect, this will change in the next major version of PHP"
                ))?;
                value
            }
            Value::String(ref s) => match numeric::parse(s) {
                Some(number) => add(number),
                None if s.is_empty() => {
                    if up {
                        self.deprecated("Increment on non-numeric string is deprecated, use str_increment() instead")?;
                        Value::from("1")
                    } else {
                        self.deprecated("Decrement on empty string is deprecated as non-numeric")?;
                        Value::Int(-1)
                    }
                }
                None if up => {
                    self.deprecated("Increment on non-numeric string is deprecated, use str_increment() instead")?;
                    Value::str(increment_string(s))
                }
                None => {
                    self.deprecated("Decrement on non-numeric string has no effect and is deprecated")?;
                    value
                }
            },
            Value::Array(_) | Value::Object(_) | Value::Resource(_) => {
                let word = if up { "increment" } else { "decrement" };
                return Err(self.type_error(format!("Cannot {word} {}", value.type_name())));
            }
        })
    }
}

/// `str_increment`: "a" becomes "b", "Az" becomes "Ba", "zz" becomes "aaa".
pub fn increment_string(s: &[u8]) -> Vec<u8> {
    let mut out = s.to_vec();
    let mut i = out.len();
    while i > 0 {
        i -= 1;
        let (wrapped, carry) = match out[i] {
            b'z' => (b'a', true),
            b'Z' => (b'A', true),
            b'9' => (b'0', true),
            b if b.is_ascii_alphanumeric() => (b + 1, false),
            b => (b, false),
        };
        out[i] = wrapped;
        if !carry {
            return out;
        }
    }
    let first = match s.first() {
        Some(b'a'..=b'z') => b'a',
        Some(b'A'..=b'Z') => b'A',
        _ => b'1',
    };
    out.insert(0, first);
    out
}

/// PHP's `pow_function_base` for two ints: by squaring, and from the step that
/// overflows on as floats, which decides the sign of an infinite result.
fn int_power(mut factor: i64, mut exponent: i64) -> Value {
    let mut result = 1i64;
    if exponent == 0 {
        return Value::Int(1);
    }
    if factor == 0 {
        return Value::Int(0);
    }
    while exponent >= 1 {
        if exponent % 2 != 0 {
            exponent -= 1;
            match result.checked_mul(factor) {
                Some(product) => result = product,
                None => {
                    let product = result as f64 * factor as f64;
                    return Value::Float(product * (factor as f64).powf(exponent as f64));
                }
            }
        } else {
            exponent /= 2;
            match factor.checked_mul(factor) {
                Some(square) => factor = square,
                None => {
                    let square = factor as f64 * factor as f64;
                    return Value::Float(result as f64 * square.powf(exponent as f64));
                }
            }
        }
    }
    Value::Int(result)
}
