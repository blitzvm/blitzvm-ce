//! Everything PHP can call: resolving a value such as `'strlen'`,
//! `[$object, 'method']` or a closure, and calling the result.

use super::closure::{ClosureCode, ClosureData};
use super::{Context, Function, Passed, PassedValue};
use crate::builtin::Builtin;
use crate::class::{Class, Method, MethodBody};
use crate::control::Result;
use crate::interp::{Interp, PRELUDE_FILE};
use blitz_runtime::{Cell, Object, Str, Value};
use blitz_syntax::ast::Visibility;
use std::rc::Rc;

#[derive(Clone)]
pub enum Target {
    Function(Rc<Function>),
    Builtin(Rc<Builtin>),
    Method {
        method: Rc<Method>,
        this: Option<Object>,
        static_class: usize,
    },
    /// A missing or inaccessible method handled by `__call` or `__callStatic`.
    Magic {
        method: Rc<Method>,
        name: Str,
        this: Option<Object>,
        static_class: usize,
        /// Set in a closure written `$object->name(...)`, which takes any
        /// arguments; one from `Closure::fromCallable` names none.
        variadic: bool,
    },
    Closure(Object),
}

impl Target {
    /// Whether two closures made from callables are equal: the same function
    /// of the same object.
    pub fn is_same(&self, other: &Target) -> bool {
        let same_object = |a: &Option<Object>, b: &Option<Object>| match (a, b) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        };
        match (self, other) {
            (Target::Function(a), Target::Function(b)) => Rc::ptr_eq(a, b),
            (Target::Builtin(a), Target::Builtin(b)) => Rc::ptr_eq(a, b),
            (
                Target::Method { method: a, this: x, static_class: i },
                Target::Method { method: b, this: y, static_class: j },
            ) => Rc::ptr_eq(a, b) && same_object(x, y) && i == j,
            (
                Target::Magic { name: a, this: x, static_class: i, .. },
                Target::Magic { name: b, this: y, static_class: j, .. },
            ) => a == b && same_object(x, y) && i == j,
            (Target::Closure(a), Target::Closure(b)) => a.ptr_eq(b),
            _ => false,
        }
    }

    pub fn by_ref_parameter(&self, index: usize, name: Option<&[u8]>) -> bool {
        match self {
            Target::Function(f) => f.by_ref_parameter(index, name),
            Target::Builtin(b) => b.by_ref_parameter(index, name),
            Target::Method { method, .. } => match &method.body {
                MethodBody::Code(f) | MethodBody::Abstract(f) => f.by_ref_parameter(index, name),
                MethodBody::Native(b) => b.by_ref_parameter(index, name),
            },
            Target::Magic { .. } => false,
            Target::Closure(object) => object.internal::<ClosureData>().is_some_and(|c| match &c.code {
                ClosureCode::Code(f) => f.by_ref_parameter(index, name),
                ClosureCode::Target(t) => t.by_ref_parameter(index, name),
            }),
        }
    }

    /// Where the parameter a named argument fills stands.
    pub fn parameter_position(&self, name: &[u8]) -> Option<usize> {
        let of_code = |f: &Function| f.decl.parameters.iter().position(|p| p.name.name == name);
        let of_builtin = |b: &Builtin| b.params.iter().position(|p| p.name.as_bytes() == name);
        match self {
            Target::Function(f) => of_code(f),
            Target::Builtin(b) => of_builtin(b),
            Target::Method { method, .. } => match &method.body {
                MethodBody::Code(f) | MethodBody::Abstract(f) => of_code(f),
                MethodBody::Native(b) => of_builtin(b),
            },
            Target::Magic { .. } => None,
            Target::Closure(object) => object.internal::<ClosureData>().and_then(|c| match &c.code {
                ClosureCode::Code(f) => of_code(f),
                ClosureCode::Target(t) => t.parameter_position(name),
            }),
        }
    }

    pub fn returns_by_ref(&self) -> bool {
        match self {
            Target::Function(f) => f.decl.returns_ref,
            Target::Method { method, .. } => method.function().is_some_and(|f| f.decl.returns_ref),
            Target::Closure(object) => object.internal::<ClosureData>().is_some_and(|c| match &c.code {
                ClosureCode::Code(f) => f.decl.returns_ref,
                ClosureCode::Target(t) => t.returns_by_ref(),
            }),
            _ => false,
        }
    }
}

impl Interp {
    pub fn call_target(&self, target: &Target, args: Vec<Passed>) -> Result<Value> {
        Ok(self.call_target_by_ref(target, args)?.0)
    }

    /// Calls, also giving the returned storage of a `function &name()`.
    pub fn call_target_by_ref(&self, target: &Target, args: Vec<Passed>) -> Result<(Value, Option<Cell>)> {
        match target {
            Target::Function(function) => self.call_function_by_ref(function, Context::default(), args),
            Target::Builtin(builtin) => Ok((self.call_builtin(builtin, None, args)?, None)),
            Target::Method { method, this, static_class } => {
                self.call_method(method, this.clone(), *static_class, args)
            }
            Target::Magic { method, name, this, static_class, .. } => {
                let mut array = blitz_runtime::Array::new();
                for passed in args {
                    // A reference stays one in `$arguments`.
                    let slot = passed.slot();
                    match passed.name {
                        Some(name) => array.set_slot(blitz_runtime::Key::from_str_value(&name), slot),
                        None => {
                            array.push_slot(slot);
                        }
                    }
                }
                // As `zend_get_call_trampoline_func`: the name ends at a zero byte.
                let name = match name.iter().position(|&b| b == 0) {
                    Some(end) => Rc::new(name[..end].to_vec()),
                    None => name.clone(),
                };
                let args = vec![Passed::value(Value::String(name.clone())), Passed::value(Value::array(array))];
                // The trampoline is what is called, and reported as deprecated
                // under the name it was called by; `__call` itself is not.
                if let MethodBody::Code(function) = &method.body {
                    self.check_deprecated_call(function, Some(&name))?;
                    let context = self.method_context(method, function, this.clone(), *static_class);
                    return self.call_unchecked(function, context, args);
                }
                self.call_method(method, this.clone(), *static_class, args)
            }
            Target::Closure(object) => self.call_closure(object, args),
        }
    }

    /// What the code of a method called on `this` or `static_class` runs in.
    fn method_context(&self, method: &Method, function: &Function, this: Option<Object>, static_class: usize) -> Context {
        Context {
            this: this.filter(|_| !method.is_static || method.takes_object()),
            class: function.class.or(Some(method.class_id)),
            static_class: Some(static_class),
            bound: Vec::new(),
            closure: None,
        }
    }

    pub fn call_method(
        &self,
        method: &Rc<Method>,
        this: Option<Object>,
        static_class: usize,
        args: Vec<Passed>,
    ) -> Result<(Value, Option<Cell>)> {
        match &method.body {
            MethodBody::Code(function) => {
                let context = self.method_context(method, function, this, static_class);
                self.call_function_by_ref(function, context, args)
            }
            MethodBody::Native(builtin) => {
                let this = this.filter(|_| !method.is_static || method.takes_object());
                if method.is_static {
                    self.called_class.set(Some(static_class));
                }
                Ok((self.call_builtin(builtin, this, args)?, None))
            }
            MethodBody::Abstract(_) => {
                let class = self.class(method.class_id);
                Err(self.error(format!(
                    "Cannot call abstract method {}::{}()",
                    class.name_str(),
                    String::from_utf8_lossy(&method.name)
                )))
            }
        }
    }

    /// Calls a method of an object by name, without visibility checks (for the
    /// interpreter's own use: `__toString`, `offsetGet`, `current`, ...).
    pub fn call_named_method(&self, object: &Object, name: &str, args: Vec<Value>) -> Result<Value> {
        let class = self.class_of(object);
        let Some(method) = class.method(name.as_bytes()).cloned() else {
            return Err(self.error(format!("Call to undefined method {}::{name}()", class.name_str())));
        };
        let args = args.into_iter().map(Passed::value).collect();
        Ok(self.call_method(&method, Some(object.clone()), class.id, args)?.0)
    }

    /// Calls a callable value with plain values, as built-in functions do.
    pub fn call_value(&self, callable: &Value, args: Vec<Value>) -> Result<Value> {
        let target = self.require_callable(callable)?;
        self.call_with_values(&target, args.into_iter().map(Passed::value).collect())
    }

    /// Calls on behalf of a built-in function: a by-reference parameter that is
    /// given a plain value gets a temporary, with a warning.
    pub fn call_with_values(&self, target: &Target, mut args: Vec<Passed>) -> Result<Value> {
        for (index, passed) in args.iter_mut().enumerate() {
            if let PassedValue::Value(value) = &passed.value
                && target.by_ref_parameter(index, passed.name.as_ref().map(|n| n.as_slice()))
                && !matches!(target, Target::Builtin(builtin) if builtin.prefers_reference())
            {
                let name = self.target_name(target);
                let parameter = self.target_parameter_name(target, index);
                self.warning(format!(
                    "{name}(): Argument #{} (${parameter}) must be passed by reference, value given",
                    index + 1
                ))?;
                passed.value = PassedValue::Ref(value.clone().cell());
            }
        }
        self.call_target(target, args)
    }

    pub(crate) fn target_name(&self, target: &Target) -> String {
        match target {
            Target::Function(f) => String::from_utf8_lossy(&f.name).into_owned(),
            Target::Builtin(b) => b.name.to_string(),
            Target::Method { method, .. } | Target::Magic { method, .. } => {
                format!("{}::{}", self.class(method.class_id).name_str(), String::from_utf8_lossy(&method.name))
            }
            Target::Closure(object) => match object.internal::<ClosureData>().map(|c| c.code.clone()) {
                Some(ClosureCode::Code(f)) => String::from_utf8_lossy(&f.name).into_owned(),
                Some(ClosureCode::Target(t)) => self.target_name(&t),
                None => "{closure}".into(),
            },
        }
    }

    pub(crate) fn target_parameter_name(&self, target: &Target, index: usize) -> String {
        // A closure made of a callable has that callable's parameters.
        if let Target::Closure(object) = target
            && let Some(ClosureCode::Target(made_of)) = object.internal::<ClosureData>().map(|c| c.code.clone())
        {
            return self.target_parameter_name(&made_of, index);
        }
        let function = match target {
            Target::Builtin(builtin) => {
                return builtin.params.get(index).map(|p| p.name.to_string()).unwrap_or_default();
            }
            Target::Function(f) => Some(f.clone()),
            Target::Method { method, .. } => method.function().cloned(),
            Target::Closure(object) => object.internal::<ClosureData>().and_then(|c| match &c.code {
                ClosureCode::Code(f) => Some(f.clone()),
                ClosureCode::Target(_) => None,
            }),
            _ => None,
        };
        function
            .and_then(|f| f.decl.parameters.get(index).map(|p| String::from_utf8_lossy(&p.name.name).into_owned()))
            .unwrap_or_default()
    }

    /// The callable a value names, or an `Error` saying why it is none.
    pub fn require_callable(&self, value: &Value) -> Result<Target> {
        match self.resolve(value, true)? {
            Ok(target) => Ok(target),
            Err(reason) => Err(self.error(reason)),
        }
    }

    /// A callback kept for later: one naming a class that reaches a method of
    /// the current `$this` is turned into a pair with that object.
    pub fn bound_callable(&self, value: Value) -> Result<Value> {
        let written = match &value {
            Value::String(name) if name.windows(2).any(|w| w == b"::") => true,
            Value::Array(array) => matches!(array.get(&0.into()), Some(Value::String(_))),
            _ => false,
        };
        if written
            && let Ok(Target::Method { method, this: Some(this), .. }) = self.resolve_callable(&value)?
        {
            let name = [self.class(method.class_id).name.as_slice(), b"::", &method.name].concat();
            return Ok(Value::array(blitz_runtime::Array::from_values([Value::Object(this), Value::str(name)])));
        }
        Ok(value)
    }

    /// The callable a value names, seen from the class whose code is calling.
    /// The inner error is PHP's reason why it cannot be called.
    pub fn resolve_callable(&self, value: &Value) -> Result<std::result::Result<Target, String>> {
        self.resolve(value, false)
    }

    /// `call` is set for a value that is being called, which looks at
    /// visibility first; a check of a callback looks at `static` first.
    fn resolve(&self, value: &Value, call: bool) -> Result<std::result::Result<Target, String>> {
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let mut found = match value {
            Value::Object(object) => {
                if object.internal::<ClosureData>().is_some() {
                    Ok(Target::Closure(object.clone()))
                } else {
                    let class = self.class_of(object);
                    #[cfg(feature = "ffi")]
                    let invoke = class.method(b"__invoke").filter(|_| crate::ext::ffi::callable(object) != Some(false));
                    #[cfg(not(feature = "ffi"))]
                    let invoke = class.method(b"__invoke");
                    match invoke {
                        Some(method) => Ok(Target::Method {
                            method: method.clone(),
                            this: Some(object.clone()),
                            static_class: class.id,
                        }),
                        None => Err(format!("Object of type {} is not callable", class.name_str())),
                    }
                }
            }
            Value::String(name) => {
                if let Some(split) = name.windows(2).position(|w| w == b"::") {
                    let (class, method) = (&name[..split], &name[split + 2..]);
                    match self.callable_class(class)? {
                        Ok((class, this)) => self.resolve_method(&class, this, method, true, call)?,
                        Err(e) => Err(e),
                    }
                } else {
                    match self.find_listed_function(name) {
                        Some(target) => Ok(target),
                        None => Err(format!("Call to undefined function {}()", text(name))),
                    }
                }
            }
            Value::Array(array) => {
                let first = array.get(&0.into());
                let second = array.get(&1.into());
                match (first, second) {
                    (Some(first), Some(Value::String(method))) if array.len() == 2 => match first {
                        // A closure's `__invoke` is the closure itself.
                        Value::Object(object)
                            if object.internal::<ClosureData>().is_some() && method.eq_ignore_ascii_case(b"__invoke") =>
                        {
                            Ok(Target::Closure(object))
                        }
                        Value::Object(object) => {
                            let class = self.class_of(&object);
                            match self.qualified_method(class, &method)? {
                                Ok((class, method)) => {
                                    self.resolve_method(&class, Some(object), method, false, call)?
                                }
                                Err(e) => Err(e),
                            }
                        }
                        Value::String(name) => match self.callable_class(&name)? {
                            Ok((class, this)) => match self.qualified_method(class, &method)? {
                                Ok((class, method)) => self.resolve_method(&class, this, method, true, call)?,
                                Err(e) => Err(e),
                            },
                            Err(e) => Err(e),
                        },
                        _ => Err("First array member is not a valid class name or object".to_string()),
                    },
                    _ if array.len() != 2 => Err("Array callback must have exactly two elements".to_string()),
                    // The first member is looked at before the second.
                    (Some(first), Some(_)) if !matches!(first, Value::Object(_) | Value::String(_)) => {
                        Err("First array member is not a valid class name or object".to_string())
                    }
                    (Some(_), Some(_)) => Err("Second array member is not a valid method".to_string()),
                    _ => Err("Array callback has to contain indices 0 and 1".to_string()),
                }
            }
            other => Err(format!("Value of type {} is not callable", other.type_name())),
        };
        if let Ok(Target::Method { static_class, .. } | Target::Magic { static_class, .. }) = &mut found
            && relative_class(value).is_some()
            && let Some(called) = self.calling_scope().2
            && self.class(called).is_a(*static_class)
        {
            // `self::` and `parent::` keep the class that was called.
            *static_class = called;
        }
        Ok(found)
    }

    /// Where PHP checks that a value is callable, a class written as `self`,
    /// `parent` or `static` is reported.
    pub fn report_relative_callable(&self, value: &Value) -> Result<()> {
        if let Some(lower) = relative_class(value)
            && let Some(scope) = self.calling_scope().0
            && (lower != b"parent" || self.class(scope).parent.is_some())
        {
            self.deprecated(format!("Use of \"{}\" in callables is deprecated", String::from_utf8_lossy(&lower)))?;
        }
        if let Value::Array(array) = value
            && let (Some(first), Some(Value::String(method))) = (array.get(&0.into()), array.get(&1.into()))
            && method.windows(2).any(|w| w == b"::")
        {
            let (class, found) = match &first {
                Value::Object(object) => (object.class_name().to_vec(), Some(self.class_of(object))),
                other => {
                    let name = self.to_string(other)?;
                    (name.to_vec(), self.autoload_class(&name)?)
                }
            };
            // A class the pair's class does not descend from is only an error.
            let Some(found) = found else {
                return Ok(());
            };
            if self.qualified_method(found, &method)?.is_err() {
                return Ok(());
            }
            // Whether the class has the method, or may call it, is for the
            // call to say.
            self.deprecated(format!(
                "Callables of the form [\"{}\", \"{}\"] are deprecated",
                String::from_utf8_lossy(&class),
                String::from_utf8_lossy(&method)
            ))?;
        }
        Ok(())
    }

    /// The class named in a callable string, with `self`, `parent` and
    /// `static` understood, and `$this` when it is compatible.
    fn callable_class(&self, name: &[u8]) -> Result<std::result::Result<(Rc<Class>, Option<Object>), String>> {
        let (scope, this, static_class) = self.calling_scope();
        let lower = name.to_ascii_lowercase();
        let class = match (lower.as_slice(), scope) {
            (b"self", Some(scope)) => Some(self.class(scope)),
            (b"parent", Some(scope)) => self.class(scope).parent.clone(),
            (b"static", Some(scope)) => Some(self.class(static_class.unwrap_or(scope))),
            _ => self.autoload_class(name)?,
        };
        Ok(match class {
            Some(class) => {
                let this = this.filter(|this| self.class_of(this).is_a(class.id));
                Ok((class, this))
            }
            None if matches!(lower.as_slice(), b"self" | b"parent" | b"static") && scope.is_none() => {
                Err(format!("Cannot access \"{}\" when no class scope is active", String::from_utf8_lossy(&lower)))
            }
            None => Err(format!("Class \"{}\" not found", String::from_utf8_lossy(name))),
        })
    }

    /// The method of a pair like `[$object, 'parent::name']`: what stands
    /// before the `::` is the class to look in, seen from the pair's class.
    fn qualified_method<'a>(
        &self,
        class: Rc<Class>,
        method: &'a [u8],
    ) -> Result<std::result::Result<(Rc<Class>, &'a [u8]), String>> {
        let Some(split) = method.windows(2).position(|w| w == b"::") else {
            return Ok(Ok((class, method)));
        };
        let (name, method) = (&method[..split], &method[split + 2..]);
        let named = match name.to_ascii_lowercase().as_slice() {
            b"self" => Some(class.clone()),
            b"parent" => class.parent.clone(),
            b"static" => self.calling_scope().2.map(|id| self.class(id)),
            _ => self.autoload_class(name)?,
        };
        Ok(match named {
            Some(named) if class.is_a(named.id) => Ok((named, method)),
            Some(named) => Err(format!("Class {} is not a subclass of {}", class.name_str(), named.name_str())),
            None if name.eq_ignore_ascii_case(b"parent") => {
                Err("Cannot access \"parent\" when current class scope has no parent".to_string())
            }
            None => Err(format!("Class \"{}\" not found", String::from_utf8_lossy(name))),
        })
    }

    fn resolve_method(
        &self,
        class: &Rc<Class>,
        this: Option<Object>,
        name: &[u8],
        by_class_name: bool,
        call: bool,
    ) -> Result<std::result::Result<Target, String>> {
        let (scope, _, _) = self.calling_scope();
        let static_class = this.as_ref().map_or(class.id, |t| if by_class_name { class.id } else { t.class_id() });
        let found = if by_class_name { class.method(name).cloned() } else { self.lookup_method(class, name, scope) };
        if let Some(method) = &found
            && self.method_visible(method, scope)
        {
            if method.is_abstract() {
                let declaring = self.class(method.class_id);
                let name = String::from_utf8_lossy(&method.name);
                return Ok(Err(format!("Cannot call abstract method {}::{name}()", declaring.name_str())));
            }
            if !method.is_static && this.is_none() {
                return Ok(Err(format!(
                    "Non-static method {}::{}() cannot be called statically",
                    class.name_str(),
                    String::from_utf8_lossy(&method.name)
                )));
            }
            return Ok(Ok(Target::Method { method: method.clone(), this, static_class }));
        }
        let magic = if this.is_some() { &b"__call"[..] } else { b"__callstatic" };
        if let Some(handler) = class.method(magic) {            return Ok(Ok(Target::Magic {
                method: handler.clone(),
                name: Rc::new(name.to_vec()),
                this,
                static_class,
                variadic: false,
            }));
        }
        let name = String::from_utf8_lossy(name);
        if !call && this.is_none() && found.as_ref().is_some_and(|method| !method.is_static) {
            return Ok(Err(format!("Non-static method {}::{name}() cannot be called statically", class.name_str())));
        }
        Ok(Err(match found {
            Some(method) => format!(
                "Call to {} method {}::{name}() from {}",
                if method.visibility == Visibility::Private { "private" } else { "protected" },
                class.name_str(),
                match scope {
                    Some(scope) => format!("scope {}", self.class(scope).name_str()),
                    None => "global scope".into(),
                }
            ),
            None => format!("Call to undefined method {}::{name}()", class.name_str()),
        }))
    }

    /// The method a call from `scope` reaches: the scope's own private method
    /// wins over one a subclass declares.
    pub fn lookup_method(&self, class: &Rc<Class>, name: &[u8], scope: Option<usize>) -> Option<Rc<Method>> {
        if let Some(scope) = scope
            && scope != class.id
            && class.is_a(scope)
            && let Some(own) = self.class(scope).method(name)
            && own.visibility == Visibility::Private
            && own.class_id == scope
        {
            return Some(own.clone());
        }
        class.method(name).cloned()
    }

    pub fn method_visible(&self, method: &Method, scope: Option<usize>) -> bool {
        match method.visibility {
            Visibility::Public => true,
            Visibility::Private => scope == Some(method.class_id),
            Visibility::Protected => scope.is_some_and(|scope| self.related(scope, self.first_declaring_class(method))),
        }
    }

    /// The class at the top of the chain that declares the method: a
    /// protected method is visible to everything related to that one.
    fn first_declaring_class(&self, method: &Method) -> usize {
        let name = method.name.to_ascii_lowercase();
        let mut first = method.class_id;
        while let Some(parent) = &self.class(first).parent {
            match parent.method(&name) {
                // A constructor is bound to a parent's only if that one is abstract.
                Some(inherited) if inherited.visibility != Visibility::Private && (name != b"__construct" || inherited.is_abstract()) => {
                    first = inherited.class_id;
                }
                _ => break,
            }
        }
        first
    }

    /// Whether one of the two classes inherits from the other.
    pub fn related(&self, a: usize, b: usize) -> bool {
        a == b || self.class(a).is_a(b) || self.class(b).is_a(a)
    }

    /// A user or built-in function by name.
    pub fn find_function(&self, name: &[u8]) -> Option<Target> {
        let lower = name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase();
        if let Some(function) = self.functions.borrow().get(&lower) {
            return Some(Target::Function(function.clone()));
        }
        self.builtins.get(&lower).map(|b| Target::Builtin(b.clone()))
    }

    /// The function a script can find by `name`: not one that the built-in
    /// classes written in PHP call for themselves.
    pub fn find_listed_function(&self, name: &[u8]) -> Option<Target> {
        let target = self.find_function(name)?;
        let built_in = match &target {
            Target::Function(function) => function.file.as_slice() == PRELUDE_FILE,
            _ => true,
        };
        let lower = name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase();
        (!(built_in && is_helper_name(&lower))).then_some(target)
    }
}

/// Whether a built-in function's name, in lower case, marks it as a helper:
/// it begins with "__" or is in a namespace "Internal".
pub(crate) fn is_helper_name(lower: &[u8]) -> bool {
    lower.starts_with(b"__") || lower.windows(10).any(|part| part == b"\\internal\\")
}

/// `self`, `parent` or `static`, if a callable names its class so.
fn relative_class(value: &Value) -> Option<Vec<u8>> {
    let class = match value {
        Value::String(name) => name.windows(2).position(|w| w == b"::").map(|split| name[..split].to_vec()),
        Value::Array(array) => match array.get(&0.into()) {
            Some(Value::String(class)) => Some(class.to_vec()),
            _ => None,
        },
        _ => None,
    }?;
    let lower = class.to_ascii_lowercase();
    matches!(lower.as_slice(), b"self" | b"parent" | b"static").then_some(lower)
}
