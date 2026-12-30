//! Partial function application (PHP 8.6): `f(?, 2)`, `g(x: ?, ...)`.
//!
//! As PHP does, we write a new closure: its parameters are the placeholders,
//! its captured variables are the given arguments, and its body calls the
//! original callable.
//!
//! Follows `Zend/zend_partial.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::callable::Target;
use super::closure::{ClosureCode, ClosureData};
use super::Function;
use crate::builtin::parse_type;
use crate::compile::attributes::has_attribute;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::Object;
use blitz_runtime::{Cell, Key, Slot, Str, Value};
use blitz_syntax::ast::*;
use std::rc::Rc;

/// One argument as written, evaluated.
pub enum PartialArgument {
    Positional(Value),
    /// A literal that goes into the closure's code, not into a variable.
    Constant(Value),
    NamedConstant(Vec<u8>, Value),
    /// A variable given to a by-reference parameter.
    Reference(Cell),
    Placeholder,
    Variadic,
    Named(Vec<u8>, Value),
    NamedReference(Vec<u8>, Cell),
    NamedPlaceholder(Vec<u8>),
    Unpack(Value),
}

/// Where the partial application is written.
pub struct Origin {
    pub file: Str,
    pub strict: bool,
    pub namespace: Str,
    /// The function or file, as closure names give it.
    pub place: Vec<u8>,
    /// The call is one of a method, which captures no closure.
    pub method: bool,
    /// The class the code that applies is in.
    pub class: Option<usize>,
}

/// The captured variable holding the original callable when it is no
/// closure of the script's; hidden from dumps.
const TARGET: &[u8] = b"\0target";

/// What was written for one parameter of the original.
#[derive(Clone)]
enum Given {
    Nothing,
    Value(Value),
    /// Written out in the closure's code.
    Constant(Value),
    Reference(Cell),
    Placeholder,
}

/// How many arguments `zend_dfa_pass` can mark as constant.
const CONSTANT_ARGUMENTS: usize = 32;

/// The original as `zend_partial.c` reads its function.
struct Original {
    /// The parameters before the variadic one.
    parameters: Vec<Parameter>,
    variadic: Option<Parameter>,
    required: usize,
    /// Parameters of a built-in function whose default is not known.
    unknown_defaults: Vec<usize>,
    return_type: Option<Type>,
}

impl Interp {
    /// With opcache on, its data flow pass (`zend_dfa_pass`) burns the
    /// literal arguments of a partial application into the closure.
    pub(crate) fn burns_constant_arguments(&self) -> bool {
        const DATA_FLOW: i64 = 1 << 5;
        self.ini.get_bool("opcache.enable")
            && self.ini.get_bool("opcache.enable_cli")
            && self.ini.get_int("opcache.optimization_level") & DATA_FLOW != 0
    }

    pub fn partial_application(
        &self,
        origin: Origin,
        target: Target,
        arguments: Vec<PartialArgument>,
        span: Span,
    ) -> Result<Value> {
        // `$closure->__invoke(...)` applies the method of `Closure`, whose
        // defaults are not known.
        let invoked = origin.method && matches!(target, Target::Closure(_));
        let mut original = self.original(&target);
        if invoked {
            original.unknown_defaults = (original.required..original.parameters.len()).collect();
        }
        let fixed = original.parameters.len();
        let name = match invoked {
            true => "Closure::__invoke".to_string(),
            false => self.describe_target(&target),
        };
        let builtin = match &target {
            Target::Builtin(builtin) => Some(builtin.name.clone()),
            _ => None,
        };
        if let Some(builtin) = &builtin {
            self.refuse_dynamic_call(builtin)?;
        }
        let mut given: Vec<Given> = Vec::new();
        let mut extra_named: Vec<(Vec<u8>, Value)> = Vec::new();
        // The parameters written as placeholders: positional ones in order,
        // then named ones as written.
        let mut positional_places: Vec<usize> = Vec::new();
        let mut named_places: Vec<usize> = Vec::new();
        let mut open_ended = false;
        let mut position = 0;
        let parameter_named = |name: &[u8]| original.parameters.iter().position(|p| p.name.name == name);
        for argument in arguments {
            match argument {
                PartialArgument::Positional(value) => {
                    self.give(&mut given, position, Given::Value(value), b"")?;
                    position += 1;
                }
                PartialArgument::Constant(value) => {
                    let what = if position < CONSTANT_ARGUMENTS { Given::Constant(value) } else { Given::Value(value) };
                    self.give(&mut given, position, what, b"")?;
                    position += 1;
                }
                PartialArgument::NamedConstant(parameter, value) => match parameter_named(&parameter) {
                    Some(at) => {
                        let what = if at < CONSTANT_ARGUMENTS { Given::Constant(value) } else { Given::Value(value) };
                        self.give(&mut given, at, what, &parameter)?;
                    }
                    None => extra_named.push((parameter, value)),
                },
                PartialArgument::Reference(cell) => {
                    self.give(&mut given, position, Given::Reference(cell), b"")?;
                    position += 1;
                }
                PartialArgument::NamedReference(parameter, cell) => match parameter_named(&parameter) {
                    Some(at) => self.give(&mut given, at, Given::Reference(cell), &parameter)?,
                    None => extra_named.push((parameter, cell.borrow().clone())),
                },
                PartialArgument::Placeholder => {
                    self.give(&mut given, position, Given::Placeholder, b"")?;
                    positional_places.push(position);
                    position += 1;
                }
                PartialArgument::Variadic => open_ended = true,
                PartialArgument::Named(parameter, value) => match parameter_named(&parameter) {
                    Some(at) => self.give(&mut given, at, Given::Value(value), &parameter)?,
                    None => extra_named.push((parameter, value)),
                },
                PartialArgument::NamedPlaceholder(parameter) => {
                    let Some(at) = parameter_named(&parameter) else {
                        return Err(self.error(format!(
                            "Cannot use named placeholder for unknown or variadic parameter ${}",
                            String::from_utf8_lossy(&parameter)
                        )));
                    };
                    self.give(&mut given, at, Given::Placeholder, &parameter)?;
                    named_places.push(at);
                }
                PartialArgument::Unpack(value) => {
                    for (_, value) in self.iterable_to_array(&value)?.pairs() {
                        self.give(&mut given, position, Given::Value(value), b"")?;
                        position += 1;
                    }
                }
            }
        }
        self.line.set(span.line);
        let passed = given.len();
        if passed < original.required && !open_ended {
            let how = if fixed <= original.required { "exactly" } else { "at least" };
            return Err(self.argument_count_error(format!(
                "Partial application of {name}() expects {how} {} arguments, {passed} given",
                original.required
            )));
        }
        if passed > fixed && original.variadic.is_none() {
            return Err(self.argument_count_error(format!(
                "Partial application of {name}() expects at most {fixed} arguments, {passed} given"
            )));
        }
        // The arguments given are checked now, in the mode of the file that
        // gives them.
        if self.target_function(&target).is_some() {
            let (_, scope, static_class) = self.target_binding(&target, origin.class);
            for (at, slot) in given.iter_mut().enumerate() {
                let (Given::Value(value) | Given::Constant(value)) = slot else { continue };
                let Some(parameter) = original.parameters.get(at).or(original.variadic.as_ref()) else { continue };
                let Some(type_) = &parameter.type_ else { continue };
                let null_default = value.is_null()
                    && parameter.default.as_ref().is_some_and(|d| matches!(d.kind, ExprKind::Null));
                if null_default {
                    continue;
                }
                match self.coerce_to_type(value.clone(), type_, scope, static_class, origin.strict)? {
                    Ok(coerced) => *value = coerced,
                    Err(refused) => {
                        return Err(self.type_error(format!(
                            "{name}(): Argument #{} (${}) must be of type {}, {} given",
                            at + 1,
                            String::from_utf8_lossy(&parameter.name.name),
                            self.type_display(type_, scope),
                            refused.type_name(),
                        )));
                    }
                }
            }
        }
        // `...` leaves every parameter not mentioned open as well.
        let explicit = positional_places.len() + named_places.len();
        let mut order: Vec<usize> = positional_places.into_iter().chain(named_places).collect();
        let mut required = explicit;
        if open_ended {
            given.resize(passed.max(fixed), Given::Nothing);
            for (at, slot) in given.iter_mut().enumerate() {
                if matches!(slot, Given::Nothing) {
                    *slot = Given::Placeholder;
                    if at >= fixed || at < original.required {
                        required = order.len() + 1;
                    }
                    order.push(at);
                }
            }
        }
        let names = self.partial_names(&original, &given, open_ended, &target, origin.method);
        let parameter_of = |at: usize| original.parameters.get(at).or(original.variadic.as_ref());

        let identifier = |name: &[u8]| Identifier { name: name.to_vec(), span };
        let variable = |name: &[u8]| Expr { kind: ExprKind::Variable(name.to_vec()), span };
        let argument = |value: Expr| Argument { kind: ArgumentKind::Positional(value), span };
        let unpack = |value: Expr| Argument { kind: ArgumentKind::Unpack(value), span };

        let mut new_parameters = Vec::new();
        for (param_at, &at) in order.iter().enumerate() {
            let source = parameter_of(at).expect("a placeholder has a parameter");
            let mut parameter = plain_parameter(&names.parameters[at], span);
            parameter.type_ = source.type_.clone();
            parameter.by_ref = source.by_ref;
            if has_attribute(&source.attributes, "SensitiveParameter") {
                parameter.attributes = only(&source.attributes, "SensitiveParameter");
            }
            if param_at >= required {
                if original.unknown_defaults.contains(&at) {
                    return Err(self.unknown_default(&name, at, &source.name.name));
                }
                parameter.default = source.default.clone();
            }
            new_parameters.push(parameter);
        }

        let callee = match &names.closure {
            Some(name) => name.clone(),
            None => TARGET.to_vec(),
        };
        let callable = self.closure_from_target(target.clone())?;
        let mut bound: Vec<(Vec<u8>, Slot)> = vec![(callee.clone(), Slot::Value(callable))];
        let mut call: Vec<Argument> = Vec::new();
        for (at, slot) in given.into_iter().enumerate() {
            match slot {
                Given::Nothing => {
                    let source = &original.parameters[at];
                    if at < original.required {
                        return Err(self.argument_count_error(format!(
                            "{name}(): Argument #{} (${}) not passed",
                            at + 1,
                            String::from_utf8_lossy(&source.name.name)
                        )));
                    }
                    match &source.default {
                        Some(default) if !original.unknown_defaults.contains(&at) => {
                            call.push(argument(default.clone()));
                        }
                        _ => return Err(self.unknown_default(&name, at, &source.name.name)),
                    }
                    continue;
                }
                Given::Value(value) => bound.push((names.parameters[at].clone(), Slot::Value(value))),
                Given::Reference(cell) => bound.push((names.parameters[at].clone(), Slot::Ref(cell))),
                Given::Constant(value) => {
                    call.push(argument(literal(&value, span)));
                    continue;
                }
                Given::Placeholder => {}
            }
            call.push(argument(variable(&names.parameters[at])));
        }
        if !extra_named.is_empty() {
            let mut array = blitz_runtime::Array::new();
            for (name, value) in extra_named {
                array.set(blitz_runtime::Key::from_bytes(&name), value);
            }
            bound.push((names.extra_named.clone(), Slot::Value(Value::array(array))));
            call.push(unpack(variable(&names.extra_named)));
        }
        if let (true, Some(variadic)) = (open_ended, &original.variadic) {
            call.push(unpack(variable(&names.variadic)));
            let mut parameter = plain_parameter(&names.variadic, span);
            parameter.type_ = variadic.type_.clone();
            parameter.by_ref = variadic.by_ref;
            parameter.variadic = true;
            if has_attribute(&variadic.attributes, "SensitiveParameter") {
                parameter.attributes = only(&variadic.attributes, "SensitiveParameter");
            }
            new_parameters.push(parameter);
        }

        let returns = original.return_type.as_ref().is_none_or(|t| match &t.kind {
            TypeKind::Named(name) => {
                !name.resolved.eq_ignore_ascii_case(b"void") && !name.resolved.eq_ignore_ascii_case(b"never")
            }
            _ => true,
        });
        let is_assert = builtin.as_deref() == Some("assert");
        // A method is called by name on `$this`, so that `Closure::call()`
        // can give it another object.
        let method_name = match &target {
            Target::Method { method, this: Some(_), .. } if !method.is_static => Some(identifier(&method.name)),
            _ => None,
        };
        let forward = |arguments: Vec<Argument>| {
            let (callee, arguments) = match is_assert {
                // Called by name, so that a failure shows no written code.
                true => {
                    let mut all = vec![argument(Expr { kind: ExprKind::String(b"assert".to_vec()), span })];
                    all.extend(arguments);
                    (global_function(b"call_user_func", span), all)
                }
                false => (Callee::Expr(Box::new(variable(&callee))), arguments),
            };
            let kind = match &method_name {
                Some(method) => ExprKind::MethodCall {
                    object: Box::new(variable(b"this")),
                    method: MemberName::Identifier(method.clone()),
                    arguments,
                    nullsafe: false,
                },
                None => ExprKind::Call { callee, arguments },
            };
            let call = Box::new(Expr { kind, span });
            let kind = if returns { StmtKind::Return(Some(call)) } else { StmtKind::Expression(call) };
            Stmt { kind, span }
        };
        // Arguments past the parameters reach a function that is not
        // variadic through `...` as well.
        let body = if open_ended && original.variadic.is_none() {
            let function_call = |name: &[u8], arguments: Vec<Argument>| Expr {
                kind: ExprKind::Call { callee: global_function(name, span), arguments },
                span,
            };
            let count = Expr { kind: ExprKind::Int(order.len() as i64), span };
            let mut with_more = call.clone();
            let superfluous = vec![argument(function_call(b"func_get_args", Vec::new())), argument(count.clone())];
            with_more.push(unpack(function_call(b"array_slice", superfluous)));
            let no_more = Expr {
                kind: ExprKind::Binary {
                    op: BinaryOp::LessOrEqual,
                    left: Box::new(function_call(b"func_num_args", Vec::new())),
                    right: Box::new(count),
                },
                span,
            };
            let branches = vec![
                IfBranch { condition: Some(no_more), body: forward(call), span },
                IfBranch { condition: None, body: forward(with_more), span },
            ];
            Stmt { kind: StmtKind::If(branches), span }
        } else {
            forward(call)
        };

        let by_ref = target.returns_by_ref();
        // The closure belongs to what the original belongs to.
        let (this, mut scope, mut static_class) = self.target_binding(&target, origin.class);
        if invoked {
            scope = self.find_class(b"Closure").map(|c| c.id);
            static_class = static_class.or(scope);
        }
        let trait_name = self.target_function(&target).and_then(|f| f.trait_name.clone());
        let attributes = self
            .target_function(&target)
            .filter(|f| has_attribute(&f.decl.attributes, "NoDiscard"))
            .map(|f| only(&f.decl.attributes, "NoDiscard"))
            .unwrap_or_default();
        let span = Span { end_line: span.line, ..span };
        let decl = FunctionDecl {
            name: identifier(b""),
            full_name: Vec::new(),
            modifiers: Modifiers { is_static: this.is_none() && !self.is_non_static_closure(&target), ..Modifiers::default() },
            returns_ref: by_ref,
            parameters: new_parameters,
            parameter_list: false,
            uses: Vec::new(),
            return_type: original.return_type,
            body: Some(vec![body]),
            arrow_body: false,
            attributes,
            doc_comment: None,
            is_generator: false,
            span,
        };
        let mut shown = b"{closure:pfa:".to_vec();
        shown.extend_from_slice(&origin.place);
        shown.extend_from_slice(format!(":{}}}", span.line).as_bytes());
        let function = Function {
            name: Rc::new(shown),
            decl: Rc::new(decl),
            file: origin.file,
            strict: origin.strict,
            namespace: origin.namespace,
            trait_name,
            class: scope,
            statics: Rc::default(),
        };
        self.make_closure(ClosureData {
            code: ClosureCode::Code(Rc::new(function)),
            this,
            scope,
            static_class,
            bound,
        })
    }

    fn unknown_default(&self, function: &str, at: usize, parameter: &[u8]) -> Unwind {
        self.argument_count_error(format!(
            "{function}(): Argument #{} (${}) must be passed explicitly, because the default value is not known",
            at + 1,
            String::from_utf8_lossy(parameter)
        ))
    }

    /// The variables of the new closure (`zp_assign_names`).
    fn partial_names(
        &self,
        original: &Original,
        given: &[Given],
        open_ended: bool,
        target: &Target,
        method: bool,
    ) -> Names {
        let fixed = original.parameters.len();
        let variadic_name = original.variadic.as_ref().map(|p| p.name.name.clone()).unwrap_or_default();
        let mut names = Names {
            parameters: vec![Vec::new(); given.len()],
            variadic: Vec::new(),
            extra_named: Vec::new(),
            closure: None,
        };
        for (at, slot) in given.iter().enumerate().take(fixed) {
            if matches!(slot, Given::Placeholder) {
                names.parameters[at] = original.parameters[at].name.name.clone();
            }
        }
        if open_ended {
            names.variadic = variadic_name.clone();
        }
        for at in fixed..given.len() {
            if matches!(given[at], Given::Placeholder) {
                names.parameters[at] = names.unused(&variadic_name, 0, true);
            }
        }
        for (at, slot) in given.iter().enumerate() {
            if matches!(slot, Given::Value(_) | Given::Reference(_)) {
                let written = original.parameters.get(at).map_or(&variadic_name, |p| &p.name.name);
                names.parameters[at] = names.unused(written, 2, false);
            }
        }
        names.extra_named = names.unused(b"extra_named_params", 2, false);
        if matches!(target, Target::Closure(_)) && !method {
            names.closure = Some(names.unused(b"fn", 2, false));
        }
        names
    }

    fn is_non_static_closure(&self, target: &Target) -> bool {
        let Target::Closure(object) = target else {
            return false;
        };
        object.internal::<ClosureData>().is_some_and(|closure| match &closure.code {
            ClosureCode::Code(function) => !function.decl.modifiers.is_static,
            ClosureCode::Target(_) => false,
        })
    }

    /// `$this`, the class scope and the called class of the original. A magic
    /// method's trampoline is in the scope of the code that applies it
    /// (`caller`), and in `Closure`'s when it has an object and no other
    /// (`zend_create_closure_ex`).
    fn target_binding(&self, target: &Target, caller: Option<usize>) -> (Option<Object>, Option<usize>, Option<usize>) {
        match target {
            Target::Function(function) => (None, function.class, function.class),
            Target::Builtin(_) => (None, None, None),
            Target::Method { method, this, static_class } => {
                let this = this.clone().filter(|_| !method.is_static);
                (this, Some(method.class_id), Some(*static_class))
            }
            Target::Magic { method, this, static_class, .. } => {
                let this = this.clone().filter(|_| !method.is_static);
                let closure = || this.as_ref().and_then(|_| self.find_class(b"Closure").map(|c| c.id));
                let scope = caller.or_else(closure);
                (this, scope, Some(*static_class))
            }
            Target::Closure(object) => object
                .internal::<ClosureData>()
                .map_or((None, None, None), |c| (c.this.clone(), c.scope, c.static_class)),
        }
    }

    fn give(&self, given: &mut Vec<Given>, at: usize, what: Given, name: &[u8]) -> Result<()> {
        if at >= given.len() {
            given.resize(at + 1, Given::Nothing);
        }
        if !matches!(given[at], Given::Nothing) {
            let earlier = if matches!(given[at], Given::Placeholder) { "placeholder" } else { "argument" };
            return Err(self.error(format!(
                "Named parameter ${} overwrites previous {earlier}",
                String::from_utf8_lossy(name)
            )));
        }
        given[at] = what;
        Ok(())
    }

    /// The function behind a callable, if it is written in PHP.
    fn target_function(&self, target: &Target) -> Option<Rc<Function>> {
        match target {
            Target::Function(f) => Some(f.clone()),
            Target::Method { method, .. } => method.function().cloned(),
            Target::Closure(object) => object.internal::<ClosureData>().and_then(|c| match &c.code {
                ClosureCode::Code(f) => Some(f.clone()),
                ClosureCode::Target(t) => self.target_function(t),
            }),
            Target::Builtin(_) | Target::Magic { .. } => None,
        }
    }

    fn original(&self, target: &Target) -> Original {
        let span = Span::default();
        if let Some(function) = self.target_function(target) {
            let mut parameters = function.decl.parameters.clone();
            let variadic = parameters.pop_if(|p| p.variadic);
            let required = parameters.iter().rposition(|p| p.default.is_none()).map_or(0, |i| i + 1);
            let return_type = function.decl.return_type.clone();
            return Original { parameters, variadic, required, unknown_defaults: Vec::new(), return_type };
        }
        let builtin = match target {
            Target::Builtin(b) => Some(b.clone()),
            Target::Closure(object) => object.internal::<ClosureData>().and_then(|c| match &c.code {
                ClosureCode::Target(t) => match &**t {
                    Target::Builtin(b) => Some(b.clone()),
                    _ => None,
                },
                ClosureCode::Code(_) => None,
            }),
            _ => None,
        };
        let Some(builtin) = builtin else {
            // `__call` takes anything.
            let mut rest = plain_parameter(b"arguments", span);
            rest.variadic = true;
            rest.type_ = parse_type("mixed");
            return Original {
                parameters: Vec::new(),
                variadic: Some(rest),
                required: 0,
                unknown_defaults: Vec::new(),
                return_type: None,
            };
        };
        let mut unknown_defaults = Vec::new();
        let mut parameters: Vec<Parameter> = builtin
            .params
            .iter()
            .enumerate()
            .map(|(index, p)| {
                let mut parameter = plain_parameter(p.name.as_bytes(), span);
                parameter.type_ = p.type_.clone();
                parameter.by_ref = p.by_ref;
                parameter.variadic = p.variadic;
                if index >= builtin.required && !p.variadic {
                    if p.default.is_empty() || p.default == "UNKNOWN" {
                        unknown_defaults.push(index);
                    }
                    parameter.default = self.builtin_default(&p.default).ok().map(|value| literal(&value, span));
                }
                parameter
            })
            .collect();
        let variadic = parameters.pop_if(|p| p.variadic);
        let return_type = parse_type(&builtin.return_type);
        Original { parameters, variadic, required: builtin.required, unknown_defaults, return_type }
    }
}

/// The variable names of a partial application.
struct Names {
    /// By the position of the argument.
    parameters: Vec<Vec<u8>>,
    variadic: Vec<u8>,
    extra_named: Vec<u8>,
    /// The original, when it is a closure.
    closure: Option<Vec<u8>>,
}

impl Names {
    /// `name`, or with the first number from `first` that makes it new.
    fn unused(&self, name: &[u8], first: u32, always_numbered: bool) -> Vec<u8> {
        let taken = |n: &[u8]| {
            self.parameters.iter().any(|p| p == n) || self.variadic == n || self.extra_named == n
        };
        if !always_numbered && !taken(name) {
            return name.to_vec();
        }
        let mut number = first;
        loop {
            let numbered = [name, number.to_string().as_bytes()].concat();
            if !taken(&numbered) {
                return numbered;
            }
            number += 1;
        }
    }
}

fn global_function(name: &[u8], span: Span) -> Callee {
    Callee::Name(Name {
        written: [b"\\", name].concat(),
        kind: NameKind::FullyQualified,
        resolved: name.to_vec(),
        fallback: None,
        span,
    })
}

fn plain_parameter(name: &[u8], span: Span) -> Parameter {
    Parameter {
        name: Identifier { name: name.to_vec(), span },
        type_: None,
        by_ref: false,
        variadic: false,
        default: None,
        modifiers: Modifiers::default(),
        hooks: None,
        attributes: Vec::new(),
        doc_comment: None,
        span,
    }
}

/// An expression giving a scalar value.
fn literal(value: &Value, span: Span) -> Expr {
    let kind = match value {
        Value::Bool(b) => ExprKind::Bool(*b),
        Value::Int(i) => ExprKind::Int(*i),
        Value::Float(f) => ExprKind::Float(*f),
        Value::String(s) => ExprKind::String(s.to_vec()),
        Value::Array(array) => {
            let items = array.pairs().into_iter().map(|(key, value)| {
                let key = match key {
                    Key::Int(i) => Value::Int(i),
                    Key::Str(s) => Value::String(s),
                };
                ArrayItem::Value { key: Some(literal(&key, span)), value: literal(&value, span), by_ref: false }
            });
            ExprKind::Array { syntax: ArraySyntax::Short, items: items.collect() }
        }
        _ => ExprKind::Null,
    };
    Expr { kind, span }
}

/// The attributes of this name alone: the others stay with the original.
fn only(attributes: &[Attribute], name: &str) -> Vec<Attribute> {
    attributes.iter().filter(|a| a.name.resolved.eq_ignore_ascii_case(name.as_bytes())).cloned().collect()
}
