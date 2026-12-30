//! Expressions, visited in the order PHP compiles them.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker, text};
use super::write::{Access, is_call, is_short_circuited, is_variable, is_writable_kind, strip};
use blitz_syntax::ast::*;

impl Checker {
    /// Compiles an expression whose value is read.
    pub fn expr(&mut self, e: &Expr) -> Check {
        self.at(e.span);
        use ExprKind::*;
        match &e.kind {
            Null | Bool(_) | Int(_) | Float(_) | String(_) | MagicConstant(_) | Constant(_) => Ok(()),
            Variable(name) => {
                if name == b"http_response_header" && !self.function.assigned_response_header {
                    self.deprecated(
                        "The predefined locally scoped $http_response_header variable is deprecated, call http_get_last_response_headers() instead",
                    );
                }
                Ok(())
            }
            Parenthesized(inner) => self.expr(inner),
            // A name already known reads that variable
            // (`zend_compile_simple_var_no_cv`).
            VariableVariable(a) => {
                let named = match &a.kind {
                    String(text) => Some(text.as_slice()),
                    MagicConstant(blitz_syntax::ast::MagicConstant::Function) => self.function.name.as_deref(),
                    _ => None,
                };
                if named == Some(b"http_response_header".as_slice()) && !self.function.assigned_response_header {
                    self.deprecated(
                        "The predefined locally scoped $http_response_header variable is deprecated, call http_get_last_response_headers() instead",
                    );
                }
                self.expr(a)
            }
            Silence(a) | Print(a) | Throw(a) | Eval(a) | Unary { operand: a, .. } => self.expr(a),
            Include { path, .. } => self.expr(path),
            Interpolated(parts) => self.interpolation(parts),
            ShellExec(parts) => {
                self.deprecated("The backtick (`) operator is deprecated, use shell_exec() instead");
                self.interpolation(parts)
            }
            Index { .. } => self.write(e, Access::Read),
            Property { object, name, .. } => {
                self.expr(object)?;
                self.member_name(name)
            }
            StaticProperty { class, property } => {
                self.class_ref(class)?;
                match &property.kind {
                    Variable(_) => Ok(()),
                    _ => self.expr(property),
                }
            }
            ClassConstant { class, name } => {
                self.class_ref(class)?;
                self.member_name(name)
            }
            ClassName(class) => self.class_name_of(class),
            Array { syntax, items } => self.array(*syntax, items),
            Assign { target, value } => self.assign(target, value),
            AssignRef { target, source } => self.assign_reference(target, source),
            CompoundAssign { op, target, value } => {
                if matches!(&strip(target).kind, Variable(v) if v == b"this") {
                    return self.fail("Cannot re-assign $this");
                }
                if *op == BinaryOp::Coalesce {
                    self.ensure_writable(target)?;
                    self.write(target, Access::Read)?;
                } else {
                    self.modify(target)?;
                }
                self.expr(value)
            }
            PreIncrement(a) | PreDecrement(a) | PostIncrement(a) | PostDecrement(a) => self.modify(a),
            Binary { op, left, right } => {
                // The left side of `??` is read as by `isset`.
                if *op == BinaryOp::Coalesce && matches!(strip(left).kind, Variable(_)) {
                    self.write_for_isset(left)?;
                } else {
                    self.expr(left)?;
                }
                if decided_by(*op, left) {
                    // PHP folds this away and never compiles the right side.
                    return Ok(());
                }
                self.expr(right)
            }
            Cast { kind, operand } => {
                if *kind == CastKind::Unset {
                    return self.fail("The (unset) cast is no longer supported");
                }
                self.expr(operand)
            }
            Instanceof { value, class } => {
                self.expr(value)?;
                self.class_ref(class)
            }
            Conditional { condition, then, otherwise } => self.conditional(condition, then.as_deref(), otherwise),
            Yield { key, value } => self.yield_expr(key.as_deref(), value.as_deref()),
            YieldFrom(inner) => {
                self.in_function_for_yield()?;
                if self.function.returns_ref {
                    return self.fail("Cannot use \"yield from\" inside a by-reference generator");
                }
                self.expr(inner)
            }
            Exit(arguments) => self.arguments(arguments.as_deref().unwrap_or_default()),
            Isset(list) => list.iter().try_for_each(|e| self.isset(e)),
            Empty(inner) => match is_variable(inner) {
                true => self.write_for_isset(inner),
                false => self.expr(inner),
            },
            Clone(arguments) => self.arguments(arguments),
            Call { callee, arguments } => self.call(callee, arguments),
            MethodCall { object, method, arguments, nullsafe } => {
                if (*nullsafe || is_short_circuited(object)) && is_partial(arguments) {
                    return self.fail("Cannot combine nullsafe operator with Closure creation");
                }
                self.expr(object)?;
                self.method_name(method)?;
                self.arguments(arguments)
            }
            StaticCall { class, method, arguments } => self.static_call(class, method, arguments),
            New { class, arguments } => {
                if is_partial(arguments) {
                    return self.fail("Cannot create Closure for new expression");
                }
                match class {
                    NewClass::Anonymous(decl) => self.class_declaration(decl)?,
                    NewClass::Ref(class) => self.class_ref(class)?,
                }
                self.arguments(arguments)
            }
            Pipe { input, callable } => {
                if matches!(callable.kind, ArrowFunction(_)) {
                    return self.fail("Arrow functions on the right hand side of |> must be parenthesized");
                }
                self.expr(input)?;
                self.expr(callable)
            }
            Closure(decl) | ArrowFunction(decl) => self.closure(decl),
            Match { subject, arms } => self.match_expr(subject, arms),
        }
    }

    pub fn member_name(&mut self, name: &MemberName) -> Check {
        match name {
            MemberName::Identifier(_) => Ok(()),
            MemberName::Expr(e) => self.expr(e),
        }
    }

    /// A class named before `::`, after `new` or `instanceof`.
    pub fn class_ref(&mut self, class: &ClassRef) -> Check {
        let name = match class {
            ClassRef::Expr(e) => {
                if is_constant_other_than_string(e) {
                    return self.fail("Illegal class name");
                }
                return self.expr(e);
            }
            ClassRef::Name(name) => name,
        };
        let lower = name.resolved.to_ascii_lowercase();
        if !matches!(lower.as_slice(), b"self" | b"parent" | b"static") {
            return Ok(());
        }
        let word = text(&lower);
        match name.kind {
            NameKind::FullyQualified => self.fail(format!("'\\{word}' is an invalid class name")),
            NameKind::Relative => self.fail(format!("'namespace\\{word}' is an invalid class name")),
            _ => self.valid_class_reference(&word),
        }
    }

    /// `X::class`.
    fn class_name_of(&mut self, class: &ClassRef) -> Check {
        match class {
            ClassRef::Expr(e) => {
                let e = strip(e);
                let type_name = match e.kind {
                    // As zend_try_compile_const_expr_resolve_class_name says
                    // of a number that is written out.
                    ExprKind::Int(_) | ExprKind::Float(_) => return self.fail("Illegal class name"),
                    ExprKind::Binary { .. } => match computed_type(e) {
                        Some(type_name) => type_name,
                        None => return self.expr(e),
                    },
                    ExprKind::String(_) => "string",
                    ExprKind::Array { .. } => "array",
                    ExprKind::Null => "null",
                    ExprKind::Bool(true) => "true",
                    ExprKind::Bool(false) => "false",
                    _ => return self.expr(e),
                };
                self.fail(format!("Cannot use \"::class\" on {type_name}"))
            }
            ClassRef::Name(_) => self.class_ref(class),
        }
    }

    fn interpolation(&mut self, parts: &[InterpolationPart]) -> Check {
        for part in parts {
            self.at(part.expr.span);
            match part.syntax {
                InterpolationSyntax::Plain => {}
                InterpolationSyntax::DollarBraceName => {
                    self.deprecated("Using ${var} in strings is deprecated, use {$var} instead");
                }
                InterpolationSyntax::DollarBraceExpression => self.deprecated(
                    "Using ${expr} (variable variables) in strings is deprecated, use {${expr}} instead",
                ),
            }
            self.expr(&part.expr)?;
        }
        Ok(())
    }

    fn array(&mut self, syntax: ArraySyntax, items: &[ArrayItem]) -> Check {
        if syntax == ArraySyntax::List {
            return self.fail("Cannot use list() as standalone expression");
        }
        for item in items {
            match item {
                ArrayItem::Hole(_) => return self.fail("Cannot use empty array elements in arrays"),
                ArrayItem::Spread(value) => {
                    self.expr(value)?;
                    self.spread_of_literal(value)?;
                }
                ArrayItem::Value { key, value, by_ref } => {
                    if let Some(key) = key {
                        self.expr(key)?;
                    }
                    if !by_ref {
                        self.expr(value)?;
                    } else if is_short_circuited(value) {
                        return self.fail("Cannot take reference of a nullsafe chain");
                    } else {
                        self.ensure_writable(value)?;
                        self.write(value, Access::Write)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn spread_of_literal(&self, value: &Expr) -> Check {
        let type_name = match value.kind {
            ExprKind::Int(_) => "int",
            ExprKind::Float(_) => "float",
            ExprKind::String(_) => "string",
            ExprKind::Null => "null",
            ExprKind::Bool(true) => "true",
            ExprKind::Bool(false) => "false",
            _ => return Ok(()),
        };
        self.fail(format!("Only arrays and Traversables can be unpacked, {type_name} given"))
    }

    /// Nested ternaries need parentheses.
    fn conditional(&mut self, condition: &Expr, then: Option<&Expr>, otherwise: &Expr) -> Check {
        if let ExprKind::Conditional { then: inner, .. } = &condition.kind {
            match (inner.is_some(), then.is_some()) {
                (true, true) => return self.fail(
                    "Unparenthesized `a ? b : c ? d : e` is not supported. Use either `(a ? b : c) ? d : e` or `a ? b : (c ? d : e)`",
                ),
                (true, false) => return self.fail(
                    "Unparenthesized `a ? b : c ?: d` is not supported. Use either `(a ? b : c) ?: d` or `a ? b : (c ?: d)`",
                ),
                (false, true) => return self.fail(
                    "Unparenthesized `a ?: b ? c : d` is not supported. Use either `(a ?: b) ? c : d` or `a ?: (b ? c : d)`",
                ),
                (false, false) => {}
            }
        }
        self.expr(condition)?;
        if let Some(then) = then {
            self.expr(then)?;
        }
        self.expr(otherwise)
    }

    fn in_function_for_yield(&self) -> Check {
        match self.function.name {
            None if !self.function.is_closure => self.fail("The \"yield\" expression can only be used inside a function"),
            _ => Ok(()),
        }
    }

    fn yield_expr(&mut self, key: Option<&Expr>, value: Option<&Expr>) -> Check {
        self.in_function_for_yield()?;
        if let Some(key) = key {
            self.expr(key)?;
        }
        match value {
            Some(value) if self.function.returns_ref && is_writable_kind(value) => {
                if is_short_circuited(value) {
                    return self.fail("Cannot take reference of a nullsafe chain");
                }
                // As in zend_compile_yield, where a call is no write.
                if is_call(value) { self.expr(value) } else { self.write(value, Access::Write) }
            }
            Some(value) => self.expr(value),
            None => Ok(()),
        }
    }

    fn isset(&mut self, e: &Expr) -> Check {
        if !is_variable(e) {
            return self.fail(
                "Cannot use isset() on the result of an expression (you can use \"null !== expression\" instead)",
            );
        }
        self.write_for_isset(e)
    }

    /// `isset` and `empty` read without complaining about what is missing.
    fn write_for_isset(&mut self, e: &Expr) -> Check {
        match &strip(e).kind {
            ExprKind::Variable(_) => Ok(()),
            ExprKind::Index { base, index: None } if matches!(&base.kind, ExprKind::Variable(v) if v == b"GLOBALS") => {
                self.fail("Cannot use [] for reading")
            }
            _ => self.expr(e),
        }
    }

    fn match_expr(&mut self, subject: &Expr, arms: &[MatchArm]) -> Check {
        self.expr(subject)?;
        for (i, arm) in arms.iter().enumerate() {
            if arm.conditions.is_none() && arms[..i].iter().any(|a| a.conditions.is_none()) {
                self.at(arm.span);
                return self.fail("Match expressions may only contain one default arm");
            }
        }
        for arm in arms {
            for condition in arm.conditions.iter().flatten() {
                self.expr(condition)?;
            }
        }
        arms.iter().try_for_each(|arm| self.expr(&arm.body))
    }
}

/// A class name written as a value PHP knows when compiling, and not a string:
/// `(0)::`, `(-1)::`, `[]::` (`zend_compile_class_ref`).
fn is_constant_other_than_string(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Null | ExprKind::Bool(_) => true,
        ExprKind::Array { .. } => true,
        ExprKind::Parenthesized(inner) | ExprKind::Unary { op: UnaryOp::Minus | UnaryOp::Plus, operand: inner } => {
            is_constant_other_than_string(inner)
        }
        _ => false,
    }
}

/// Whether a literal left side already decides `&&` or `||`.
fn decided_by(op: BinaryOp, left: &Expr) -> bool {
    let truth = match &left.kind {
        ExprKind::Bool(b) => *b,
        ExprKind::Int(n) => *n != 0,
        ExprKind::Null => false,
        _ => return false,
    };
    matches!((op, truth), (BinaryOp::And, false) | (BinaryOp::Or, true))
}

/// The type of arithmetic or concatenation on literals, which PHP has folded
/// to a value by the time it looks at it.
fn computed_type(e: &Expr) -> Option<&'static str> {
    match &e.kind {
        ExprKind::Int(_) => Some("int"),
        ExprKind::Float(_) => Some("float"),
        ExprKind::String(_) => Some("string"),
        ExprKind::Binary { op, left, right } => {
            let (left, right) = (computed_type(left)?, computed_type(right)?);
            match op {
                BinaryOp::Concat => Some("string"),
                BinaryOp::Add | BinaryOp::Subtract | BinaryOp::Multiply if left != "string" && right != "string" => {
                    Some(if left == "float" || right == "float" { "float" } else { "int" })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether a call leaves arguments open: `f(...)` or `f(?)`.
fn is_partial(arguments: &[Argument]) -> bool {
    arguments.iter().any(|a| {
        matches!(
            a.kind,
            ArgumentKind::Placeholder | ArgumentKind::NamedPlaceholder(_) | ArgumentKind::VariadicPlaceholder
        )
    })
}
