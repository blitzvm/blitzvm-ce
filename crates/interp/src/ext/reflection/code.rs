//! The only file of Reflection that knows how functions are stored and run:
//! what a reference points to, the facts of a function or closure, and the
//! callables to invoke. Everything else works with the types declared here.

use super::export::{is_constant_expression, is_literal};
use crate::builtin::{method, Args, Builtin};
use crate::call::callable::Target;
use crate::call::closure::{ClosureCode, ClosureData};
use crate::call::Function;
use crate::class::{Class, Method, MethodBody};
use crate::control::Result;
use crate::generator::Generator;
use crate::interp::{Interp, PRELUDE_FILE};
use blitz_runtime::{Object, Slot, Str, Value};
use blitz_syntax::ast::{Span, Attribute, Expr, Modifiers, Name, NameKind, Stmt, StmtKind, StaticVar, Type, TypeKind};
use std::rc::Rc;

/// What a declaration in PHP source says about a function.
pub(super) struct Facts {
    pub name: Str,
    pub file: Str,
    /// The class `self` means.
    pub class: Option<usize>,
    /// Declared by the interpreter's own PHP source.
    pub internal: bool,
    pub start_line: u32,
    pub end_line: u32,
    pub doc_comment: Option<Vec<u8>>,
    pub attributes: Vec<Attribute>,
    pub parameters: Vec<ParameterFacts>,
    pub return_type: Option<Type>,
    pub returns_ref: bool,
    pub is_static: bool,
    pub is_final: bool,
    pub is_generator: bool,
    /// Written in a trait, where `self` is not known while compiling.
    pub of_trait: bool,
}

pub(super) struct ParameterFacts {
    pub name: Vec<u8>,
    pub type_: Option<Type>,
    pub by_ref: bool,
    pub variadic: bool,
    pub default: Option<Expr>,
    /// Declared a property of the class from the constructor.
    pub promoted: bool,
    pub doc_comment: Option<Vec<u8>>,
    pub attributes: Vec<Attribute>,
}

fn void_type(span: Span) -> Type {
    let name = Name {
        written: b"void".to_vec(),
        kind: NameKind::Unqualified,
        resolved: b"void".to_vec(),
        fallback: None,
        span,
    };
    Type { kind: TypeKind::Named(name), span }
}

pub(super) fn facts(function: &Function) -> Facts {
    let decl = &function.decl;
    Facts {
        name: function.name.clone(),
        file: function.file.clone(),
        class: function.class,
        internal: function.file.as_slice() == PRELUDE_FILE,
        start_line: decl.span.line,
        end_line: decl.span.end_line,
        doc_comment: decl.doc_comment.clone(),
        attributes: decl.attributes.clone(),
        parameters: decl
            .parameters
            .iter()
            .map(|p| ParameterFacts {
                name: p.name.name.clone(),
                type_: p.type_.clone(),
                by_ref: p.by_ref,
                variadic: p.variadic,
                default: p.default.clone(),
                promoted: p.modifiers != Modifiers::default() || p.hooks.is_some(),
                doc_comment: p.doc_comment.clone(),
                attributes: p.attributes.clone(),
            })
            .collect(),
        // A `set` hook is compiled to return nothing, and says so.
        return_type: decl.return_type.clone().or_else(|| {
            let set_hook = function.name.starts_with(b"$") && function.name.ends_with(b"::set");
            set_hook.then(|| void_type(decl.span))
        }),
        returns_ref: decl.returns_ref,
        is_static: decl.modifiers.is_static,
        is_final: decl.modifiers.is_final,
        is_generator: decl.is_generator,
        of_trait: function.trait_name.is_some(),
    }
}

/// What a reference points to. PHP code names a function by its name, a
/// method by `[class, method]`, a property hook by `[class, property, kind]`,
/// and a closure by the object itself.
#[derive(Default)]
pub(super) struct Found {
    pub user: Option<Rc<Function>>,
    pub builtin: Option<Rc<Builtin>>,
    pub method: Option<Rc<Method>>,
    /// The class the method was looked up in.
    pub scope: Option<Rc<Class>>,
    pub closure: Option<Closure>,
}

/// What a closure is bound to.
pub(super) struct Closure {
    pub this: Option<Object>,
    pub scope: Option<usize>,
    pub static_class: Option<usize>,
    /// The `use` variables.
    pub used: Vec<(Vec<u8>, Slot)>,
}

impl Found {
    fn of_target(interp: &Interp, target: &Target) -> Found {
        match target {
            Target::Function(f) => Found { user: Some(f.clone()), ..Found::default() },
            Target::Builtin(b) => Found { builtin: Some(b.clone()), ..Found::default() },
            Target::Method { method, static_class, .. } => {
                Found::of_method(method, interp.class(*static_class))
            }
            // What `__call` answers reflects as a function of the name called.
            Target::Magic { name, static_class, variadic, method: magic, .. } => {
                let parameters = if *variadic { "arguments:mixed:v" } else { "" };
                let name = String::from_utf8_lossy(name);
                Found {
                    // Its attributes are those of the magic method.
                    user: magic.function().cloned(),
                    builtin: Some(Rc::new(method(&name, parameters, 0, not_called))),
                    scope: Some(interp.class(*static_class)),
                    ..Found::default()
                }
            }
            Target::Closure(object) => Found::of_closure(interp, object),
        }
    }

    fn of_method(method: &Rc<Method>, scope: Rc<Class>) -> Found {
        let builtin = match &method.body {
            MethodBody::Native(builtin) => Some(builtin.clone()),
            _ => None,
        };
        Found { user: method.function().cloned(), builtin, method: Some(method.clone()), scope: Some(scope), closure: None }
    }

    /// A closure reflects the code it was made from.
    fn of_closure(interp: &Interp, object: &Object) -> Found {
        let Some(data) = object.internal::<ClosureData>() else {
            return Found::default();
        };
        let mut found = match &data.code {
            ClosureCode::Code(f) => Found { user: Some(f.clone()), ..Found::default() },
            ClosureCode::Target(target) => Found::of_target(interp, target),
        };
        found.closure = Some(Closure {
            this: data.this.clone(),
            scope: data.scope,
            static_class: data.static_class,
            // The original of a partial application is not shown.
            used: data.bound.iter().filter(|(name, _)| !name.starts_with(b"\0")).cloned().collect(),
        });
        found
    }
}

pub(super) fn find(interp: &Interp, reference: &Value) -> Result<Option<Found>> {
    Ok(match reference {
        Value::Object(object) => Some(Found::of_closure(interp, object)),
        Value::String(name) => interp.find_listed_function(name).map(|t| Found::of_target(interp, &t)),
        Value::Array(parts) => {
            let class = match parts.get(&0.into()) {
                Some(Value::Object(object)) => Some(interp.class_of(&object)),
                Some(Value::String(name)) => interp.autoload_class(&name)?,
                _ => None,
            };
            let (Some(class), Some(Value::String(name))) = (class, parts.get(&1.into())) else {
                return Ok(None);
            };
            let method = match parts.get(&2.into()) {
                Some(Value::String(kind)) => hook_method(&class, &name, &kind),
                _ => class.method(&name).cloned(),
            };
            method.map(|method| Found::of_method(&method, class))
        }
        _ => None,
    })
}

/// A property hook seen as a method.
fn hook_method(class: &Class, property: &[u8], kind: &[u8]) -> Option<Rc<Method>> {
    let info = class.properties.get(property)?;
    let function = if kind == b"get" { info.get_hook.as_ref()? } else { info.set_hook.as_ref()? };
    Some(Rc::new(Method {
        name: function.name.clone(),
        body: MethodBody::Code(function.clone()),
        visibility: info.visibility,
        is_static: false,
        is_final: function.decl.modifiers.is_final,
        class_id: info.class_id,
        declared: None,
    }))
}

/// A closure that calls the referenced code without visibility checks, on
/// `object` if it is a method. PHP code invokes by calling it.
pub(super) fn callable(interp: &Interp, reference: &Value, object: Option<Object>) -> Result<Value> {
    let target = match reference {
        Value::Object(_) => return Ok(reference.clone()),
        Value::String(name) => interp.find_function(name),
        _ => find(interp, reference)?.and_then(|found| {
            let method = found.method?;
            let this = object.filter(|_| !method.is_static);
            let static_class = match &this {
                Some(this) => this.class_id(),
                None => found.scope.map_or(method.class_id, |c| c.id),
            };
            Some(Target::Method { method, this, static_class })
        }),
    };
    match target {
        Some(target) => interp.closure_from_target(target),
        None => Ok(Value::Null),
    }
}

/// Whether two closures run the same function, as `Closure::__invoke` of one
/// may then be invoked on the other.
pub(super) fn same_function(first: &Object, second: &Object) -> bool {
    let (Some(first), Some(second)) = (first.internal::<ClosureData>(), second.internal::<ClosureData>()) else {
        return false;
    };
    match (&first.code, &second.code) {
        (ClosureCode::Code(a), ClosureCode::Code(b)) => Rc::ptr_eq(&a.decl, &b.decl),
        (ClosureCode::Target(a), ClosureCode::Target(b)) => match (&**a, &**b) {
            (Target::Function(a), Target::Function(b)) => Rc::ptr_eq(&a.decl, &b.decl),
            (Target::Builtin(a), Target::Builtin(b)) => Rc::ptr_eq(a, b),
            (Target::Method { method: a, .. }, Target::Method { method: b, .. }) => Rc::ptr_eq(a, b),
            _ => false,
        },
        _ => false,
    }
}

/// The `static $x` declarations of a body, in source order.
fn static_declarations<'a>(statements: &'a [Stmt], out: &mut Vec<&'a StaticVar>) {
    for statement in statements {
        match &statement.kind {
            StmtKind::Static(variables) => out.extend(variables),
            StmtKind::Block(body) => static_declarations(body, out),
            StmtKind::If(branches) => {
                for branch in branches {
                    static_declarations(std::slice::from_ref(&branch.body), out);
                }
            }
            StmtKind::While { body, .. }
            | StmtKind::DoWhile { body, .. }
            | StmtKind::For { body, .. }
            | StmtKind::Foreach { body, .. } => static_declarations(std::slice::from_ref(&**body), out),
            StmtKind::Switch { cases, .. } => cases.iter().for_each(|c| static_declarations(&c.body, out)),
            StmtKind::Try { body, catches, finally } => {
                static_declarations(body, out);
                catches.iter().for_each(|c| static_declarations(&c.body, out));
                if let Some(finally) = finally {
                    static_declarations(finally, out);
                }
            }
            _ => {}
        }
    }
}

/// The static variables of a function with their current values. One that has
/// not run yet has its initial value if that is a constant expression, and null otherwise.
/// Without `evaluate`, as for a closure's dump, only a literal is shown.
pub(crate) fn static_variables(interp: &Interp, function: &Function, evaluate: bool) -> Result<Vec<(Vec<u8>, Value)>> {
    let mut declarations = Vec::new();
    if let Some(body) = &function.decl.body {
        static_declarations(body, &mut declarations);
    }
    let mut variables = Vec::new();
    for declaration in declarations {
        let name = declaration.name.name.clone();
        let current = function.statics.borrow().get(&name).map(|cell| cell.borrow().clone());
        let value = match (current, &declaration.default) {
            (Some(value), _) => value,
            (None, Some(default)) if is_literal(default) || evaluate && is_constant_expression(default) => {
                interp.evaluate_constant(default, function.class)?
            }
            _ => Value::Null,
        };
        variables.push((name, value));
    }
    Ok(variables)
}

/// Where a generator is.
pub(super) struct GeneratorFacts {
    pub function: Facts,
    /// How to reflect its function: a name, `[class, method]` or a closure.
    pub reference: Value,
    pub line: u32,
    pub this: Option<Object>,
    pub finished: bool,
}

pub(super) fn generator(interp: &Interp, object: &Object) -> Result<Option<GeneratorFacts>> {
    let Some(generator) = object.internal::<Generator>() else {
        return Ok(None);
    };
    let (function, _, this) = generator.declaration();
    let finished = generator.state.borrow().finished;
    let reference = if function.name.starts_with(b"{closure") {
        interp.make_closure(ClosureData {
            code: ClosureCode::Code(function.clone()),
            this: this.clone(),
            scope: function.class,
            static_class: function.class,
            bound: Vec::new(),
        })?
    } else {
        match function.class {
            Some(class) => super::list([
                Value::String(interp.class(class).name.clone()),
                Value::String(function.name.clone()),
            ]),
            None => Value::String(function.name.clone()),
        }
    };
    Ok(Some(GeneratorFacts { function: facts(function), reference, line: generator.line.get(), this, finished }))
}

/// The unfinished generator a suspended one takes its values from.
pub(super) fn delegate(object: &Object) -> Option<Object> {
    let generator = object.internal::<Generator>()?;
    let state = generator.state.borrow();
    let inner = state.suspended_frame().and_then(|frame| frame.delegate_generator())?;
    let finished = inner.internal::<Generator>()?.state.borrow().finished;
    (!finished).then_some(inner)
}

/// Stands in the description of a magic method, which is called through its
/// closure.
fn not_called(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Null)
}
