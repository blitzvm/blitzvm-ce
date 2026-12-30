//! Conversions that can warn, throw or call `__toString`, and reading
//! elements out of values.

use crate::ext::simplexml;
use blitz_runtime::object::Scalar;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{compare, convert, float, Array, Key, Str, Value};
use blitz_syntax::ast::CastKind;
use std::cmp::Ordering;
use std::rc::Rc;

impl Interp {
    /// A float as string conversion writes it (`precision` setting).
    pub fn float_to_string(&self, f: f64) -> String {
        float::format(f, self.ini.get_int("precision"), false)
    }

    pub fn to_string(&self, value: &Value) -> Result<Str> {
        Ok(match value {
            Value::String(s) => s.clone(),
            Value::Uninit | Value::Null | Value::Bool(false) => Str::default(),
            Value::Bool(true) => Rc::new(b"1".to_vec()),
            Value::Int(i) => Rc::new(i.to_string().into_bytes()),
            Value::Float(f) => {
                self.check_nan(value, "string")?;
                Rc::new(self.float_to_string(*f).into_bytes())
            }
            Value::Array(_) => {
                self.warning("Array to string conversion")?;
                Rc::new(b"Array".to_vec())
            }
            Value::Object(object) => {
                let class = self.class_of(object);
                if class.method(b"__tostring").is_none() {
                    return Err(self.error(format!(
                        "Object of class {} could not be converted to string",
                        class.name_str()
                    )));
                }
                match self.call_named_method(object, "__toString", Vec::new())? {
                    Value::String(s) => s,
                    other => self.to_string(&other)?,
                }
            }
            Value::Resource(r) => Rc::new(format!("Resource id #{}", r.id).into_bytes()),
        })
    }

    /// A scalar as `var_export` writes it, for messages.
    pub fn export_scalar(&self, value: &Value) -> Vec<u8> {
        match value {
            Value::Uninit | Value::Null => b"NULL".to_vec(),
            Value::Bool(b) => b.to_string().into_bytes(),
            Value::Int(i) => i.to_string().into_bytes(),
            Value::Float(f) => float::format(*f, self.ini.get_int("serialize_precision"), true).into_bytes(),
            Value::String(s) => {
                let mut out = vec![b'\''];
                for &b in s.iter() {
                    if b == b'\'' || b == b'\\' {
                        out.push(b'\\');
                    }
                    out.push(b);
                }
                out.push(b'\'');
                out
            }
            _ => value.type_name().into_bytes(),
        }
    }

    /// An int for a place that needs one: fractions are reported as lost.
    pub fn int_operand(&self, value: &Value) -> Result<i64> {
        // A float that no int holds warns; one that loses something and is
        // in range, or is NaN, is deprecated, and so is such a string.
        let in_range = |f: f64| !(f >= i64::MAX as f64 || f < i64::MIN as f64);
        let lost = match value {
            Value::Float(f) => {
                self.check_int_range(*f)?;
                (convert::float_to_int(*f) as f64 != *f && in_range(*f))
                    .then(|| format!("float {}", String::from(float::format(*f, -1, false))))
            }
            Value::String(s) => match numeric::number_prefix(s).map(|(number, _)| number) {
                // Capped as `strtol` would, which loses as much as a
                // fraction does (`zendi_try_get_long`).
                Some(Number::Float(f)) if !in_range(f) || f.fract() != 0.0 => {
                    Some(format!("float-string \"{}\"", String::from_utf8_lossy(s)))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(what) = lost {
            self.deprecated(format!("Implicit conversion from {what} to int loses precision"))?;
        }
        Ok(convert::to_int(value))
    }

    /// PHP warns when a float that is no int is made into one.
    pub fn check_int_range(&self, f: f64) -> Result<()> {
        if f.is_nan() || f >= i64::MAX as f64 || f < i64::MIN as f64 {
            // All its digits, whatever `precision` says.
            let shown = String::from_utf8_lossy(&blitz_runtime::float::format(f, -1, false).into_bytes()).into_owned();
            self.warning(format!("The float {shown} is not representable as an int, cast occurred"))?;
        }
        Ok(())
    }

    /// PHP warns when NaN is made into another type.
    pub fn check_nan(&self, value: &Value, wanted: &str) -> Result<()> {
        if matches!(value, Value::Float(f) if f.is_nan()) {
            self.warning(format!("unexpected NAN value was coerced to {wanted}"))?;
        }
        Ok(())
    }

    /// A value as a condition.
    pub fn truthy(&self, value: &Value) -> Result<bool> {
        self.check_nan(value, "bool")?;
        if let Value::Object(object) = value {
            simplexml::check_initialized(self, object)?;
        }
        Ok(convert::to_bool(value))
    }

    /// The array key a value stands for.
    pub fn array_key(&self, value: &Value) -> Result<Key> {
        Ok(match value {
            Value::Int(i) => Key::Int(*i),
            Value::String(s) => Key::from_str_value(s),
            Value::Float(_) => Key::Int(self.int_operand(value)?),
            Value::Bool(b) => Key::Int(i64::from(*b)),
            Value::Null | Value::Uninit => {
                self.deprecated("Using null as an array offset is deprecated, use an empty string instead")?;
                Key::Str(Str::default())
            }
            Value::Resource(r) => {
                self.warning(format!("Resource ID#{0} used as offset, casting to integer ({0})", r.id))?;
                Key::Int(r.id)
            }
            Value::Array(_) | Value::Object(_) => {
                return Err(self.type_error(format!("Cannot access offset of type {} on array", value.type_name())));
            }
        })
    }

    /// The offset into a string.
    pub fn string_offset(&self, key: &Value) -> Result<i64> {
        match key {
            Value::Int(i) => Ok(*i),
            Value::String(s) => match numeric::number_prefix(s) {
                Some((Number::Int(i), used)) => {
                    // Trailing whitespace is part of a numeric string.
                    if !s[used..].iter().all(|&b| numeric::is_space(b)) {
                        self.warning(format!("Illegal string offset \"{}\"", String::from_utf8_lossy(s)))?;
                    }
                    Ok(i)
                }
                _ => Err(self.type_error("Cannot access offset of type string on string")),
            },
            Value::Array(_) | Value::Object(_) | Value::Resource(_) => {
                Err(self.type_error(format!("Cannot access offset of type {} on string", key.type_name())))
            }
            _ => {
                self.warning("String offset cast occurred")?;
                Ok(convert::to_int(key))
            }
        }
    }

    pub fn undefined_key_message(&self, key: &Key) -> Vec<u8> {
        match key {
            Key::Int(i) => format!("Undefined array key {i}").into_bytes(),
            Key::Str(s) => {
                let mut message = b"Undefined array key \"".to_vec();
                message.extend_from_slice(s);
                message.push(b'"');
                message
            }
        }
    }

    /// `$base[$key]`
    pub fn read_index(&self, base: &Value, key: &Value) -> Result<Value> {
        Ok(match base {
            Value::Array(array) => {
                let key = self.array_key(key)?;
                match array.get(&key) {
                    Some(value) => value,
                    None => {
                        self.warning(self.undefined_key_message(&key))?;
                        Value::Null
                    }
                }
            }
            Value::String(s) => {
                let offset = self.string_offset(key)?;
                let at = if offset < 0 { offset + s.len() as i64 } else { offset };
                match usize::try_from(at).ok().and_then(|i| s.get(i)) {
                    Some(&b) => Value::str(vec![b]),
                    None => {
                        self.warning(format!("Uninitialized string offset {offset}"))?;
                        Value::from("")
                    }
                }
            }
            Value::Object(object) => {
                if simplexml::is_element(object) {
                    return simplexml::dimension_read(self, object, Some(key), simplexml::Fetch::Read);
                }
                if let Some(value) = crate::ext::dom::read_dimension(self, object, key)? {
                    return Ok(value);
                }
                #[cfg(feature = "intl")]
                if let Some(value) = crate::ext::intl::read_dimension(self, object, key)? {
                    return Ok(value);
                }
                if !self.has_offsets(object.class_id()) {
                    return Err(self.error(format!(
                        "Cannot use object of type {} as array",
                        String::from_utf8_lossy(&object.class_name())
                    )));
                }
                self.offset_get(object, key.clone())?
            }
            other => {
                let name = match other {
                    Value::Bool(b) => b.to_string(),
                    _ => other.type_name(),
                };
                self.warning(format!("Trying to access array offset on {name}"))?;
                Value::Null
            }
        })
    }

    /// `isset` and `empty` themselves name what they are doing when the offset
    /// cannot be one.
    pub fn check_isset_offset(&self, base: &Value, key: &Value) -> Result<()> {
        if matches!(base, Value::Array(_)) && matches!(key, Value::Array(_) | Value::Object(_)) {
            let message = format!("Cannot access offset of type {} in isset or empty", key.type_name());
            return Err(self.type_error(message));
        }
        if matches!(base, Value::String(_))
            && let Value::Float(f) = key
            && f.fract() != 0.0
        {
            self.deprecated(format!(
                "Implicit conversion from float {} to int loses precision",
                blitz_runtime::float::format(*f, -1, false)
            ))?;
        }
        Ok(())
    }

    /// The element if it is there, for `isset`, `empty` and `??`. For an
    /// object, `only_exists` asks `offsetExists` without fetching.
    pub fn quiet_index(&self, base: &Value, key: &Value, only_exists: bool) -> Result<Option<Value>> {
        Ok(match base {
            Value::Array(array) => match key {
                Value::Array(_) | Value::Object(_) => {
                    return Err(self.type_error(format!(
                        "Cannot access offset of type {} on array",
                        key.type_name()
                    )));
                }
                _ => array.get(&self.array_key(key)?),
            },
            Value::String(s) => {
                let offset = match key {
                    Value::Int(i) => Some(*i),
                    Value::String(k) => match numeric::parse(k) {
                        Some(Number::Int(i)) => Some(i),
                        _ => None,
                    },
                    // Only the types below a string are offsets here
                    // (zend_isset_dim_slow).
                    Value::Array(_) | Value::Object(_) | Value::Resource(_) => None,
                    other => Some(convert::to_int(other)),
                };
                offset
                    .and_then(|o| usize::try_from(if o < 0 { o + s.len() as i64 } else { o }).ok())
                    .and_then(|i| s.get(i))
                    .map(|&b| Value::str(vec![b]))
            }
            Value::Object(object) if simplexml::is_element(object) => {
                if only_exists {
                    simplexml::dimension_exists(self, object, key, false)?.then_some(Value::Bool(true))
                } else {
                    let value = simplexml::dimension_read(self, object, Some(key), simplexml::Fetch::Quiet)?;
                    Some(value).filter(|v| !v.is_null())
                }
            }
            Value::Object(object) if crate::ext::dom::has_dimensions(object) => {
                crate::ext::dom::check_offset(self, object, key, true)?;
                crate::ext::dom::read_dimension(self, object, key)?.filter(|v| !v.is_null())
            }
            #[cfg(feature = "intl")]
            Value::Object(object) if !only_exists && crate::ext::intl::has_dimensions(object) => {
                crate::ext::intl::read_dimension(self, object, key)?.filter(|v| !v.is_null())
            }
            Value::Object(object) if self.has_offsets(object.class_id()) => {
                if !convert::to_bool(&self.offset_exists(object, key.clone())?) {
                    None
                } else if only_exists {
                    Some(Value::Bool(true))
                } else {
                    // spl_array_read_dimension turns the offset into a key
                    // once: offsetExists has said what a null one says.
                    let key = match key {
                        Value::Null if self.is_array_object_access(object) => Value::from(""),
                        _ => key.clone(),
                    };
                    Some(self.offset_get(object, key)?)
                }
            }
            Value::Object(object) => {
                return Err(self.error(format!(
                    "Cannot use object of type {} as array",
                    String::from_utf8_lossy(&object.class_name())
                )));
            }
            _ => None,
        })
    }

    pub fn cast(&self, kind: CastKind, value: Value) -> Result<Value> {
        match kind {
            CastKind::Array => self.check_nan(&value, "array")?,
            CastKind::Object => self.check_nan(&value, "object")?,
            _ => {}
        }
        Ok(match kind {
            // The number of the object, as the resource's was before
            // (`curl_cast_object`).
            #[cfg(feature = "curl")]
            CastKind::Int if matches!(&value, Value::Object(o) if crate::ext::curl::is_handle(o)) => match &value {
                Value::Object(o) => Value::Int(i64::from(o.id())),
                _ => Value::Null,
            },
            CastKind::Int => Value::Int(match &value {
                Value::Object(o) if o.as_scalar(Scalar::Int).is_none() && o.as_scalar(Scalar::Text).is_none() => {
                    self.warning(format!(
                        "Object of class {} could not be converted to int",
                        String::from_utf8_lossy(&o.class_name())
                    ))?;
                    1
                }
                other => {
                    if let Value::Float(f) = other {
                        self.check_int_range(*f)?;
                    }
                    convert::to_int(other)
                }
            }),
            CastKind::Float => Value::Float(match &value {
                Value::Object(o) if o.as_scalar(Scalar::Text).is_none() => {
                    self.warning(format!(
                        "Object of class {} could not be converted to float",
                        String::from_utf8_lossy(&o.class_name())
                    ))?;
                    1.0
                }
                other => convert::to_float(other),
            }),
            CastKind::String => Value::String(self.to_string(&value)?),
            CastKind::Bool => Value::Bool(self.truthy(&value)?),
            CastKind::Array => match value {
                Value::Array(_) => value,
                Value::Null => Value::array(Array::new()),
                // A closure is kept whole, as a scalar is (ZEND_CAST).
                Value::Object(object) if object.internal::<crate::call::closure::ClosureData>().is_none() => {
                    simplexml::check_initialized(self, &object)?;
                    Value::array(self.object_to_array(&object))
                }
                other => Value::array(Array::from_values([other])),
            },
            CastKind::Object => match value {
                Value::Object(_) => value,
                other => {
                    let mut properties = Array::new();
                    match other {
                        Value::Array(a) => {
                            // A property named as a number is kept under
                            // the number, as access by name looks for it.
                            for (key, slot) in a.iter() {
                                properties.set_slot(key.clone(), slot.clone());
                            }
                        }
                        Value::Null => {}
                        scalar => properties.set_str("scalar", scalar),
                    }
                    Value::Object(self.new_std_class(properties)?)
                }
            },
            CastKind::Unset => Value::Null,
            CastKind::Void => Value::Null,
        })
    }

    /// `==`
    pub fn loose_equals(&self, a: &Value, b: &Value) -> Result<bool> {
        Ok(self.compare(a, b)? == Some(Ordering::Equal))
    }

    pub fn identical(&self, a: &Value, b: &Value) -> Result<bool> {
        compare::identical(a, b).or_else(|_| Err(self.error("Nesting level too deep - recursive dependency?")))
    }

    /// `<=>`, with objects converted by `__toString` when compared with a
    /// string.
    pub fn compare(&self, a: &Value, b: &Value) -> Result<Option<Ordering>> {
        #[cfg(feature = "bcmath")]
        if let Some(order) = crate::ext::bcmath::compare(self, a, b)? {
            return Ok(order);
        }
        #[cfg(feature = "gmp")]
        if let Some(order) = crate::ext::gmp::compare(self, a, b)? {
            return Ok(Some(order));
        }
        let converted;
        let (a, b) = match (a, b) {
            (Value::Object(o), Value::String(_)) if self.class_of(o).method(b"__tostring").is_some() => {
                converted = Value::String(self.to_string(a)?);
                (&converted, b)
            }
            (Value::String(_), Value::Object(o)) if self.class_of(o).method(b"__tostring").is_some() => {
                converted = Value::String(self.to_string(b)?);
                (a, &converted)
            }
            // A float that meets a string which is no number is written as
            // `precision` says.
            (Value::Float(f), Value::String(s)) if !f.is_nan() && blitz_runtime::numeric::parse(s).is_none() => {
                converted = Value::String(self.to_string(a)?);
                (&converted, b)
            }
            (Value::String(s), Value::Float(f)) if !f.is_nan() && blitz_runtime::numeric::parse(s).is_none() => {
                converted = Value::String(self.to_string(b)?);
                (a, &converted)
            }
            _ => (a, b),
        };
        // Two cases of an enum are uncomparable.
        if let (Value::Object(x), Value::Object(y)) = (a, b)
            && !x.ptr_eq(y)
            && self.class_of(x).kind == blitz_syntax::ast::ClassKind::Enum
        {
            return Ok(None);
        }
        // Two closures are equal when made from the same callable, else
        // uncomparable (zend_closure_compare).
        if let (Value::Object(x), Value::Object(y)) = (a, b)
            && let (Some(first), Some(second)) = (
                x.internal::<crate::call::closure::ClosureData>(),
                y.internal::<crate::call::closure::ClosureData>(),
            )
        {
            use crate::call::closure::ClosureCode::Target;
            let same = x.ptr_eq(y)
                || matches!((&first.code, &second.code), (Target(f), Target(g)) if f.is_same(g))
                    && first.this.as_ref().map(|o| o.id()) == second.this.as_ref().map(|o| o.id())
                    && (first.scope, first.static_class) == (second.scope, second.static_class);
            return Ok(same.then_some(Ordering::Equal));
        }
        if let (Value::Object(x), Value::Object(y)) = (a, b)
            && let Some(order) = crate::ext::date::compare(self, x, y)?
        {
            return Ok(order);
        }
        #[cfg(feature = "intl")]
        if let (Value::Object(x), Value::Object(y)) = (a, b)
            && let Some(order) = crate::ext::intl::compare(self, x, y)?
        {
            return Ok(order);
        }
        // Comparing two objects of one class needs their properties.
        if let (Value::Object(x), Value::Object(y)) = (a, b)
            && x.class_id() == y.class_id()
            && !x.ptr_eq(y)
            && (x.is_lazy() || y.is_lazy())
        {
            let a = Value::Object(self.lazy_target(x)?);
            let b = Value::Object(self.lazy_target(y)?);
            return self.compare(&a, &b);
        }
        // Objects of one class of which only one has a value in some declared
        // property are uncomparable (zend_std_compare_objects).
        if let (Value::Object(x), Value::Object(y)) = (a, b)
            && x.class_id() == y.class_id()
            && !x.ptr_eq(y)
        {
            let (first, second) = (x.props.borrow(), y.props.borrow());
            let has = |props: &blitz_runtime::Array, key: &[u8]| {
                props.get(&blitz_runtime::Key::from_bytes(key)).is_some_and(|v| !matches!(v, Value::Uninit))
            };
            if self.class_of(x).layout.iter().any(|p| has(&first, &p.key) != has(&second, &p.key)) {
                return Ok(None);
            }
        }
        // Enums are comparable with no number, string or array, without a
        // notice.
        if let (Value::Object(object), Value::Int(_) | Value::Float(_) | Value::String(_) | Value::Array(_))
        | (Value::Int(_) | Value::Float(_) | Value::String(_) | Value::Array(_), Value::Object(object)) = (a, b)
            && self.class_of(object).kind == blitz_syntax::ast::ClassKind::Enum
        {
            return Ok(None);
        }
        if let (Value::Object(object), number @ (Value::Int(_) | Value::Float(_)))
        | (number @ (Value::Int(_) | Value::Float(_)), Value::Object(object)) = (a, b)
            && object.as_scalar(Scalar::Text).is_none()
        {
            let class = self.class_of(object).name_str();
            let wanted = if matches!(number, Value::Int(_)) { "int" } else { "float" };
            self.notice(format!("Object of class {class} could not be converted to {wanted}"))?;
        }
        let mut failed = None;
        let order = compare::compare_casting(a, b, &mut |object| {
            if failed.is_some() || self.class_of(object).method(b"__tostring").is_none() {
                return None;
            }
            let made = self.to_string(&Value::Object(object.clone()));
            made.map_err(|unwind| failed = Some(unwind)).ok().map(Value::String)
        });
        if let Some(unwind) = failed {
            return Err(unwind);
        }
        order.or_else(|_| Err(self.error("Nesting level too deep - recursive dependency?")))
    }
}
