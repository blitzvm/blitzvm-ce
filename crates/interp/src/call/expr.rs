//! The call expressions: functions, methods, `new`, `clone` and closures.

use super::callable::Target;
use super::closure::{ClosureCode, ClosureData};
use super::{Function, Passed};
use crate::class::{Class, MethodBody};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Object, Str, Value};
use blitz_syntax::ast::*;
use std::rc::Rc;

impl Interp {
    pub(crate) fn named_function(&self, name: &Name) -> Result<Target> {
        let found = self
            .find_function(&name.resolved)
            .or_else(|| name.fallback.as_ref().and_then(|f| self.find_function(f)));
        match found {
            Some(target) => Ok(target),
            None => Err(self.error(format!(
                "Call to undefined function {}()",
                String::from_utf8_lossy(&name.resolved)
            ))),
        }
    }

    /// What `$object->name(...)` calls, seen from the frame's class.
    pub(crate) fn method_target(&self, scope: Option<usize>, object: Object, name: &Rc<Vec<u8>>) -> Result<Target> {
        let class = self.class_of(&object);
        let found = self.lookup_method(&class, name, scope);
        if let Some(method) = &found
            && self.method_visible(method, scope)
        {
            let static_class = class.id;
            return Ok(Target::Method { method: method.clone(), this: Some(object), static_class });
        }
        // A closure's `__invoke`.
        if object.internal::<ClosureData>().is_some() && name.eq_ignore_ascii_case(b"__invoke") {
            return Ok(Target::Closure(object));
        }
        if let Some(method) = crate::ext::pdo::driver_method(self, &object, name)? {
            return Ok(Target::Method { method, this: Some(object), static_class: class.id });
        }
        if let Some(handler) = class.method(b"__call") {
            return Ok(Target::Magic {
                method: handler.clone(),
                name: name.clone(),
                static_class: class.id,
                this: Some(object),
                variadic: false,
            });
        }
        self.refuse_incomplete(&object, "call a method")?;
        let shown = String::from_utf8_lossy(name);
        Err(match found {
            Some(method) => self.error(format!(
                "Call to {} method {}::{}() from {}",
                visibility_word(method.visibility),
                self.class(method.class_id).name_str(),
                shown,
                self.scope_words(scope)
            )),
            None => self.error(format!("Call to undefined method {}::{shown}()", class.name_str())),
        })
    }

    pub fn scope_words(&self, scope: Option<usize>) -> String {
        match scope {
            Some(scope) => format!("scope {}", self.class(scope).name_str()),
            None => "global scope".into(),
        }
    }

    /// The method `class::name` seen from a frame: its `self` and `static`
    /// classes and its `$this`.
    pub(crate) fn static_method(
        &self,
        (scope, called): (Option<usize>, Option<usize>),
        this: Option<Object>,
        class: Rc<Class>,
        forwards: bool,
        name: Rc<Vec<u8>>,
    ) -> Result<Target> {
        // `self::`, `parent::` and `static::` keep the called class.
        let static_class = match called {
            Some(called) if forwards => called,
            _ => class.id,
        };
        let this = this.filter(|this| self.class_of(this).is_a(class.id));
        // Unlike an instance call, a parent's private method does not take
        // over from one the class has.
        let found = class.method(&name).cloned();
        if let Some(method) = &found
            && self.method_visible(method, scope)
        {
            if method.is_abstract() {
                return Err(self.error(format!(
                    "Cannot call abstract method {}::{}()",
                    self.class(method.class_id).name_str(),
                    String::from_utf8_lossy(&method.name)
                )));
            }
            if method.is_static {
                if class.kind == blitz_syntax::ast::ClassKind::Trait {
                    self.deprecated(format!(
                        "Calling static trait method {}::{} is deprecated, it should only be called on a class using the trait",
                        class.name_str(),
                        String::from_utf8_lossy(&method.name)
                    ))?;
                }
                let this = this.filter(|_| method.takes_object());
                return Ok(Target::Method { method: method.clone(), this, static_class });
            }
            return match this {
                Some(this) => {
                    let static_class = this.class_id();
                    Ok(Target::Method { method: method.clone(), this: Some(this), static_class })
                }
                None => Err(self.error(format!(
                    "Non-static method {}::{}() cannot be called statically",
                    self.class(method.class_id).name_str(),
                    String::from_utf8_lossy(&method.name)
                ))),
            };
        }
        // The constructor is never answered by a magic method.
        if found.is_none() && name.eq_ignore_ascii_case(b"__construct") {
            return Err(self.error("Cannot call constructor"));
        }
        if let Some(this) = &this
            && let Some(handler) = self.class_of(this).method(b"__call").cloned()
        {
            let static_class = this.class_id();
            return Ok(Target::Magic { method: handler, name, this: Some(this.clone()), static_class, variadic: false });
        }
        if let Some(handler) = class.method(b"__callstatic") {
            // An interface's is only declared (`zend_get_call_trampoline_func`
            // gives the trampoline its abstract flag).
            if handler.is_abstract() {
                return Err(self.error(format!(
                    "Cannot call abstract method {}::{}()",
                    class.name_str(),
                    String::from_utf8_lossy(&name)
                )));
            }
            if class.kind == blitz_syntax::ast::ClassKind::Trait {
                self.deprecated(format!(
                    "Calling static trait method {}::{} is deprecated, it should only be called on a class using the trait",
                    class.name_str(),
                    String::from_utf8_lossy(&name)
                ))?;
            }
            return Ok(Target::Magic { method: handler.clone(), name, this: None, static_class, variadic: false });
        }
        let shown = String::from_utf8_lossy(&name);
        Err(match found {
            Some(method) if shown.eq_ignore_ascii_case("__construct") => self.error(format!(
                "Cannot call {} {}::__construct()",
                visibility_word(method.visibility),
                self.class(method.class_id).name_str()
            )),
            Some(method) => self.error(format!(
                "Call to {} method {}::{shown}() from {}",
                visibility_word(method.visibility),
                self.class(method.class_id).name_str(),
                self.scope_words(scope)
            )),
            None => self.error(format!("Call to undefined method {}::{shown}()", class.name_str())),
        })
    }

    /// A class written by name, with `self`, `parent` and `static`.
    pub fn named_class(&self, (scope, called): (Option<usize>, Option<usize>), name: &Name) -> Result<Rc<Class>> {
        if is_relative_class(&name.resolved) {
            let lower = name.resolved.to_ascii_lowercase();
            let Some(scope) = scope else {
                return Err(self.error(format!(
                    "Cannot access \"{}\" when no class scope is active",
                    String::from_utf8_lossy(&lower)
                )));
            };
            return match lower.as_slice() {
                b"self" => Ok(self.class(scope)),
                b"static" => Ok(self.class(called.unwrap_or(scope))),
                _ => match &self.class(scope).parent {
                    Some(parent) => Ok(parent.clone()),
                    None => Err(self.error("Cannot access \"parent\" when current class scope has no parent")),
                },
            };
        }
        self.require_class(&name.resolved)
    }

    /// The text of `X::class`: no class needs to exist.
    pub fn class_ref_name(&self, classes: (Option<usize>, Option<usize>), name: &Name) -> Result<Vec<u8>> {
        if is_relative_class(&name.resolved) {
            // `ZEND_FETCH_CLASS_NAME`
            let word = name.resolved.to_ascii_lowercase();
            let Some(scope) = classes.0 else {
                return Err(self.error(format!("Cannot use \"{}\" in the global scope", String::from_utf8_lossy(&word))));
            };
            if word == b"parent" && self.class(scope).parent.is_none() {
                return Err(self.error("Cannot use \"parent\" when current class scope has no parent"));
            }
            return Ok(self.named_class(classes, name)?.name.to_vec());
        }
        Ok(name.resolved.clone())
    }

    pub(crate) fn describe_target(&self, target: &Target) -> String {
        match target {
            Target::Function(f) => String::from_utf8_lossy(&f.name).into_owned(),
            Target::Builtin(b) => b.name.clone(),
            Target::Method { method, .. } | Target::Magic { method, .. } => {
                format!("{}::{}", self.class(method.class_id).name_str(), String::from_utf8_lossy(&method.name))
            }
            Target::Closure(object) => match object.internal::<ClosureData>().as_deref().map(|c| &c.code) {
                Some(ClosureCode::Code(f)) => String::from_utf8_lossy(&f.name).into_owned(),
                Some(ClosureCode::Target(t)) => self.describe_target(t),
                None => "{closure}".into(),
            },
        }
    }

    pub(crate) fn describe_parameter(&self, target: &Target, position: usize) -> String {
        // PHP does not name the variadic parameter.
        let from_function = |f: &Function| {
            f.decl
                .parameters
                .get(position)
                .filter(|p| !p.variadic)
                .map(|p| String::from_utf8_lossy(&p.name.name).into_owned())
        };
        match target {
            Target::Function(f) => from_function(f),
            Target::Builtin(b) => b.params.get(position).or_else(|| b.params.last()).map(|p| p.name.clone()),
            Target::Method { method, .. } => match &method.body {
                MethodBody::Code(f) | MethodBody::Abstract(f) => from_function(f),
                MethodBody::Native(b) => b.params.get(position).map(|p| p.name.clone()),
            },
            Target::Closure(o) => o.internal::<ClosureData>().and_then(|c| match &c.code {
                ClosureCode::Code(f) => from_function(f),
                ClosureCode::Target(t) => Some(self.describe_parameter(t, position)),
            }),
            Target::Magic { .. } => None,
        }
        .unwrap_or_default()
    }

    /// A first-class callable, `f(...)`.
    pub fn closure_from_target(&self, target: Target) -> Result<Value> {
        let (this, scope, static_class) = match &target {
            Target::Closure(object) => return Ok(Value::Object(object.clone())),
            Target::Method { method, this, static_class } => {
                (this.clone().filter(|_| !method.is_static), Some(method.class_id), Some(*static_class))
            }
            Target::Magic { method, this, static_class, .. } => {
                (this.clone(), Some(method.class_id), Some(*static_class))
            }
            Target::Function(_) | Target::Builtin(_) => (None, None, None),
        };
        self.make_closure(ClosureData {
            code: ClosureCode::Target(Box::new(target)),
            this,
            scope,
            static_class,
            bound: Vec::new(),
        })
    }

    /// `new $name(...)` from the interpreter or a built-in function.
    pub fn construct(&self, class: &Rc<Class>, args: Vec<Value>) -> Result<Object> {
        self.construct_passing(class, args.into_iter().map(Passed::value).collect())
    }

    /// The same with the arguments as a call passes them, names and all.
    pub fn construct_passing(&self, class: &Rc<Class>, args: Vec<Passed>) -> Result<Object> {
        let object = self.instantiate(class)?;
        if let Some(method) = class.method(b"__construct").cloned() {
            self.call_method(&method, Some(object.clone()), class.id, args)?;
        } else if let Some(name) = args.iter().find_map(|a| a.name.as_ref()) {
            return Err(self.error(format!("Unknown named parameter ${}", String::from_utf8_lossy(name))));
        }
        Ok(object)
    }

    /// What a closure's name says it was written in: a method, a function,
    /// another closure or the file.
    pub fn place_of_closure(&self, outer: Option<&Function>, class: Option<usize>, file: &[u8]) -> Vec<u8> {
        let Some(outer) = outer else {
            return file.to_vec();
        };
        if outer.name.starts_with(b"{closure") {
            return outer.name.to_vec();
        }
        // A trait's method is named after the trait.
        let class = outer.trait_name.clone().or_else(|| class.map(|id| self.class(id).name.clone()));
        let class = class.map(|name| [&name[..], b"::"].concat()).unwrap_or_default();
        [&class[..], &outer.name, b"()"].concat()
    }

    /// The function behind a closure expression written in `outer`.
    pub(crate) fn closure_function(
        &self,
        outer: Option<&Function>,
        class: Option<usize>,
        file: &Str,
        strict: bool,
        namespace: Str,
        decl: &Rc<FunctionDecl>,
    ) -> Function {
        // `{closure:where:line}`, where it was written.
        let mut name = b"{closure:".to_vec();
        name.extend(self.place_of_closure(outer, class, file));
        name.extend_from_slice(format!(":{}}}", decl.span.line).as_bytes());
        Function {
            name: Rc::new(name),
            decl: decl.clone(),
            file: file.clone(),
            strict,
            namespace,
            trait_name: outer.and_then(|f| f.trait_name.clone()),
            class,
            statics: Rc::default(),
        }
    }
}

/// Closure declarations by file and position.

pub fn is_relative_class(name: &[u8]) -> bool {
    name.eq_ignore_ascii_case(b"self") || name.eq_ignore_ascii_case(b"parent") || name.eq_ignore_ascii_case(b"static")
}

pub fn visibility_word(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public",
        Visibility::Protected => "protected",
        Visibility::Private => "private",
    }
}
