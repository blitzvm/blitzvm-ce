//! Type declarations: does a value satisfy one, and how PHP's weak typing
//! mode converts scalars so that it does.

use blitz_syntax::ast::ClassKind;
use crate::call::closure::ClosureData;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{convert, Value};
use blitz_syntax::ast::{Type, TypeKind};

/// The scalar types a declaration allows conversion to.
#[derive(Default)]
struct Scalars {
    int: bool,
    float: bool,
    string: bool,
    bool: bool,
}

impl Interp {
    /// Returns the value to use (converted if need be), or `Err` with the
    /// original value when the type does not accept it. `class` is `self`.
    pub fn coerce_to_type(
        &self,
        value: Value,
        type_: &Type,
        class: Option<usize>,
        static_class: Option<usize>,
        strict: bool,
    ) -> Result<std::result::Result<Value, Value>> {
        if self.matches_type(&value, type_, class, static_class)? {
            return Ok(Ok(value));
        }
        let mut scalars = Scalars::default();
        collect_scalars(type_, &mut scalars);
        // An int is accepted where a float is wanted, even in strict mode.
        if scalars.float
            && !scalars.int
            && let Value::Int(i) = value
        {
            return Ok(Ok(Value::Float(i as f64)));
        }
        if strict {
            return Ok(Err(value));
        }
        self.coerce_scalar(value, &scalars)
    }

    fn coerce_scalar(&self, value: Value, to: &Scalars) -> Result<std::result::Result<Value, Value>> {
        let converted = match &value {
            Value::Int(i) => {
                if to.float {
                    Some(Value::Float(*i as f64))
                } else if to.string {
                    Some(Value::from(i.to_string()))
                } else if to.bool {
                    Some(Value::Bool(*i != 0))
                } else {
                    None
                }
            }
            Value::Float(f) => {
                // An int is preferred to a string while nothing is out of
                // range (zend_verify_weak_scalar_type_no_sideeffect).
                if to.int && f.is_finite() && fits_int(*f) {
                    if f.fract() != 0.0 {
                        self.deprecated(format!(
                            "Implicit conversion from float {} to int loses precision",
                            blitz_runtime::float::format(*f, -1, false)
                        ))?;
                    }
                    Some(Value::Int(*f as i64))
                } else if to.string {
                    self.check_nan(&value, "string")?;
                    Some(Value::from(self.float_to_string(*f)))
                } else if to.bool {
                    self.check_nan(&value, "bool")?;
                    Some(Value::Bool(*f != 0.0))
                } else {
                    None
                }
            }
            Value::String(s) => {
                let number = numeric::parse(s);
                match number {
                    Some(Number::Int(i)) if to.int => Some(Value::Int(i)),
                    Some(Number::Float(f)) if to.float => Some(Value::Float(f)),
                    Some(n) if to.float => Some(Value::Float(n.to_f64())),
                    Some(Number::Float(f)) if to.int && f.is_finite() && fits_int(f) => {
                        if f.fract() != 0.0 {
                            self.deprecated(format!(
                                "Implicit conversion from float-string \"{}\" to int loses precision",
                                String::from_utf8_lossy(s)
                            ))?;
                        }
                        Some(Value::Int(f as i64))
                    }
                    _ if to.bool => Some(Value::Bool(convert::to_bool(&value))),
                    _ => None,
                }
            }
            Value::Bool(b) => {
                if to.int {
                    Some(Value::Int(i64::from(*b)))
                } else if to.float {
                    Some(Value::Float(f64::from(*b)))
                } else if to.string {
                    Some(Value::from(if *b { "1" } else { "" }))
                } else {
                    None
                }
            }
            Value::Object(object) if to.string && self.class_of(object).method(b"__tostring").is_some() => {
                Some(Value::String(self.to_string(&value)?))
            }
            _ => None,
        };
        Ok(converted.ok_or(value))
    }

    /// Whether the value is of the type as it is.
    pub fn matches_type(
        &self,
        value: &Value,
        type_: &Type,
        class: Option<usize>,
        static_class: Option<usize>,
    ) -> Result<bool> {
        Ok(match &type_.kind {
            TypeKind::Array => matches!(value, Value::Array(_)),
            TypeKind::Callable => {
                let callable = self.resolve_callable(value)?.is_ok();
                // Reported whether or not the method may be called.
                self.report_relative_callable(value)?;
                callable
            }
            TypeKind::Static => match (value, static_class.or(class)) {
                (Value::Object(o), Some(id)) => self.class_of(o).is_a(id),
                _ => false,
            },
            TypeKind::Nullable(inner) => value.is_null() || self.matches_type(value, inner, class, static_class)?,
            TypeKind::Union(members) => {
                for member in members {
                    if self.matches_type(value, member, class, static_class)? {
                        return Ok(true);
                    }
                }
                false
            }
            TypeKind::Intersection(members) => {
                for member in members {
                    if !self.matches_type(value, member, class, static_class)? {
                        return Ok(false);
                    }
                }
                true
            }
            TypeKind::Named(name) => match name.resolved.to_ascii_lowercase().as_slice() {
                b"int" => matches!(value, Value::Int(_)),
                b"float" => matches!(value, Value::Float(_)),
                b"string" => matches!(value, Value::String(_)),
                b"bool" => matches!(value, Value::Bool(_)),
                b"false" => matches!(value, Value::Bool(false)),
                b"true" => matches!(value, Value::Bool(true)),
                b"null" => value.is_null(),
                b"mixed" => true,
                b"void" | b"never" => false,
                b"object" => matches!(value, Value::Object(_)),
                b"resource" => matches!(value, Value::Resource(_)),
                b"array" => matches!(value, Value::Array(_)),
                b"iterable" => match value {
                    Value::Array(_) => true,
                    Value::Object(o) => self.instance_of_name(o.class_id(), b"Traversable"),
                    _ => false,
                },
                b"callable" => self.resolve_callable(value)?.is_ok(),
                lower => {
                    let Value::Object(object) = value else {
                        return Ok(false);
                    };
                    let id = object.class_id();
                    match lower {
                        b"self" => class.is_some_and(|c| self.class(id).is_a(c)),
                        b"parent" => class
                            .and_then(|c| self.class(c).parent.as_ref().map(|p| p.id))
                            .is_some_and(|p| self.class(id).is_a(p)),
                        b"closure" => object.internal::<ClosureData>().is_some(),
                        _ => self.instance_of_name(id, &name.resolved),
                    }
                }
            },
        })
    }

    /// Whether `$object[...]` works on objects of the class.
    pub fn has_offsets(&self, class_id: usize) -> bool {
        self.instance_of_name(class_id, b"ArrayAccess") || self.instance_of_name(class_id, b"PDORow")
    }

    pub fn instance_of_name(&self, class_id: usize, name: &[u8]) -> bool {
        self.find_class(name).is_some_and(|other| self.class(class_id).is_a(other.id))
    }

    /// A property's type as messages write it: an anonymous class has no name
    /// while it is compiled, so `self` and `parent` stay as written there.
    pub fn declared_type_display(&self, type_: &Type, class: usize) -> String {
        let anonymous = self.class(class).name.contains(&0);
        self.type_display(type_, (!anonymous).then_some(class))
    }

    /// The type as messages write it.
    pub fn type_display(&self, type_: &Type, class: Option<usize>) -> String {
        match &type_.kind {
            TypeKind::Array => "array".into(),
            TypeKind::Callable => "callable".into(),
            TypeKind::Static => "static".into(),
            TypeKind::Nullable(inner) => match self.type_display(inner, class) {
                // `?iterable` is a union of three, which has no short form.
                text if text.contains('|') => format!("{text}|null"),
                text => format!("?{text}"),
            },
            TypeKind::Named(name) => match (name.resolved.to_ascii_lowercase().as_slice(), class) {
                // In a trait no class is `self` yet.
                (b"self", Some(class)) if self.class(class).kind == ClassKind::Trait => "self".into(),
                // A name ends at an anonymous class's NUL.
                (b"self", Some(class)) => self.class(class).name_str().split('\0').next().unwrap_or_default().into(),
                (b"parent", Some(class)) => match &self.class(class).parent {
                    Some(parent) => parent.name_str(),
                    None => "parent".into(),
                },
                (b"iterable", _) => "Traversable|array".into(),
                _ => String::from_utf8_lossy(&name.resolved).into_owned(),
            },
            TypeKind::Union(_) => crate::ext::reflection::types::union_text(self, type_, class),
            TypeKind::Intersection(members) => {
                members.iter().map(|m| self.type_display(m, class)).collect::<Vec<_>>().join("&")
            }
        }
    }

    /// Checks what a function returns.
    pub fn check_return(
        &self,
        classes: (Option<usize>, Option<usize>),
        function: &crate::call::Function,
        type_: &Type,
        value: Value,
        returned: bool,
    ) -> Result<Value> {
        if let TypeKind::Named(name) = &type_.kind {
            match name.resolved.to_ascii_lowercase().as_slice() {
                b"void" => return Ok(value),
                b"never" => {
                    let name = self.function_display_name(function, classes.0);
                    let word = if classes.0.is_some() && !name.starts_with("{closure") { "method" } else { "function" };
                    return Err(self.type_error(format!("{name}(): never-returning {word} must not implicitly return")));
                }
                _ => {}
            }
        }
        let shown = match returned {
            false => "none".into(),
            true => match self.coerce_to_type(value, type_, classes.0, classes.1, function.strict)? {
                Ok(value) => return Ok(value),
                Err(value) => value.type_name(),
            },
        };
        let name = self.function_display_name(function, classes.0);
        let mut wanted = self.type_display(type_, classes.0);
        // `static` is named as the class it stands for here.
        if let Some(class) = classes.1 {
            let class = self.class(class).name_str();
            let parts = wanted.split_inclusive(['|', '?', '&', '(', ')']);
            wanted = parts
                .map(|part| match part.strip_prefix("static") {
                    Some(rest) => format!("{class}{rest}"),
                    None => part.to_string(),
                })
                .collect();
        }
        Err(self.type_error(format!("{name}(): Return value must be of type {wanted}, {shown} returned")))
    }
}

fn collect_scalars(type_: &Type, scalars: &mut Scalars) {
    match &type_.kind {
        TypeKind::Nullable(inner) => collect_scalars(inner, scalars),
        TypeKind::Union(members) => members.iter().for_each(|m| collect_scalars(m, scalars)),
        TypeKind::Named(name) => match name.resolved.to_ascii_lowercase().as_slice() {
            b"int" => scalars.int = true,
            b"float" => scalars.float = true,
            b"string" => scalars.string = true,
            b"bool" => scalars.bool = true,
            _ => {}
        },
        _ => {}
    }
}

/// Whether the integer part of a float is within an `int`'s range.
fn fits_int(f: f64) -> bool {
    // 2 to the 63rd, which is one past the largest.
    const BOUND: f64 = 9_223_372_036_854_775_808.0;
    (-BOUND..BOUND).contains(&f)
}
