//! Constant expressions: defaults, constants, enum values and attribute
//! arguments allow only some operations.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker};
use super::write::strip;
use blitz_syntax::ast::*;

impl Checker {
    /// `dynamic` is for places evaluated each time, where `new` may stand.
    pub fn constant_expression(&mut self, e: &Expr, dynamic: bool) -> Check {
        use ExprKind::*;
        match &e.kind {
            Null | Bool(_) | Int(_) | Float(_) | String(_) | Constant(_) | MagicConstant(_) => Ok(()),
            Interpolated(parts) if parts.iter().all(|p| matches!(p.expr.kind, String(_))) => Ok(()),
            Parenthesized(a) | Unary { operand: a, .. } => self.constant_expression(a, dynamic),
            Binary { left, right, .. } => {
                self.constant_expression(left, dynamic)?;
                self.constant_expression(right, dynamic)
            }
            Cast { kind, operand } => {
                if *kind == CastKind::Unset {
                    return self.fail("The (unset) cast is no longer supported");
                }
                if *kind == CastKind::Void {
                    return self.invalid_constant();
                }
                if *kind == CastKind::Object && !dynamic {
                    return self.fail("Object casts are not supported in this context");
                }
                self.constant_expression(operand, dynamic)
            }
            Conditional { condition, then, otherwise } => {
                self.constant_expression(condition, dynamic)?;
                if let Some(then) = then {
                    self.constant_expression(then, dynamic)?;
                }
                self.constant_expression(otherwise, dynamic)
            }
            Index { base, index } => {
                self.constant_expression(base, dynamic)?;
                match index {
                    Some(index) => self.constant_expression(index, dynamic),
                    None => self.fail("Cannot use [] for reading"),
                }
            }
            Array { items, .. } => {
                for item in items {
                    match item {
                        ArrayItem::Value { key, value, by_ref } => {
                            if *by_ref {
                                return self.invalid_constant();
                            }
                            if let Some(key) = key {
                                self.constant_expression(key, dynamic)?;
                            }
                            self.constant_expression(value, dynamic)?;
                        }
                        ArrayItem::Spread(value) => self.constant_expression(value, dynamic)?,
                        ArrayItem::Hole(_) => return self.fail("Cannot use empty array elements in arrays"),
                    }
                }
                Ok(())
            }
            ClassConstant { class, name } => {
                if let ClassRef::Expr(e) = class
                    && matches!(strip(e).kind, Int(_) | Float(_) | Null | Bool(_) | Array { .. })
                {
                    return self.fail("Class name must be a valid object or a string");
                }
                let ClassRef::Name(class) = class else {
                    return self.fail("Dynamic class names are not allowed in compile-time class constant references");
                };
                if class.written.eq_ignore_ascii_case(b"static") {
                    return self.fail("\"static::\" is not allowed in compile-time constants");
                }
                match name {
                    MemberName::Identifier(_) => Ok(()),
                    MemberName::Expr(e) => self.constant_expression(e, dynamic),
                }
            }
            ClassName(class) => {
                let ClassRef::Name(name) = class else {
                    return self.fail("(expression)::class cannot be used in constant expressions");
                };
                if name.written.eq_ignore_ascii_case(b"static") {
                    return self.fail("static::class cannot be used for compile-time class name resolution");
                }
                self.class_ref(class)
            }
            Property { object, name, .. } => {
                self.constant_expression(object, dynamic)?;
                match name {
                    MemberName::Identifier(_) => Ok(()),
                    MemberName::Expr(e) => self.constant_expression(e, dynamic),
                }
            }
            New { class, arguments } => {
                if !dynamic {
                    return self.fail("New expressions are not supported in this context");
                }
                self.constant_class(class)?;
                self.constant_arguments(arguments, dynamic)
            }
            Closure(decl) | ArrowFunction(decl) => {
                if !decl.modifiers.is_static {
                    return self.fail("Closures in constant expressions must be static");
                }
                if !decl.uses.is_empty() {
                    return self.fail("Cannot use(...) variables in constant expression");
                }
                let line = self.line;
                self.closure(decl)?;
                self.line = line;
                Ok(())
            }
            // Only `f(...)` and partial applications may appear.
            Call { callee, arguments } => {
                self.require_placeholder(arguments)?;
                if let Callee::Expr(name) = callee {
                    if matches!(strip(name).kind, Int(_) | Float(_)) {
                        return self.fail("Illegal function name");
                    }
                    return self.fail("Cannot use dynamic function name in constant expression");
                }
                self.constant_arguments(arguments, dynamic)
            }
            StaticCall { class, method, arguments } => {
                self.require_placeholder(arguments)?;
                match class {
                    ClassRef::Name(name) => self.constant_class_name(name)?,
                    ClassRef::Expr(_) => {
                        return self.fail("Cannot use dynamic class name in constant expression");
                    }
                }
                if matches!(method, MemberName::Expr(_)) {
                    return self.fail("Cannot use dynamic method name in constant expression");
                }
                self.constant_arguments(arguments, dynamic)
            }
            _ => self.invalid_constant(),
        }
    }

    fn invalid_constant(&self) -> Check {
        self.fail("Constant expression contains invalid operations")
    }

    fn require_placeholder(&self, arguments: &[Argument]) -> Check {
        let partial = arguments.iter().any(|a| {
            matches!(
                a.kind,
                ArgumentKind::Placeholder | ArgumentKind::NamedPlaceholder(_) | ArgumentKind::VariadicPlaceholder
            )
        });
        if partial { Ok(()) } else { self.invalid_constant() }
    }

    fn constant_class(&mut self, class: &NewClass) -> Check {
        match class {
            NewClass::Anonymous(_) => self.fail("Cannot use anonymous class in constant expression"),
            NewClass::Ref(ClassRef::Expr(_)) => self.fail("Cannot use dynamic class name in constant expression"),
            NewClass::Ref(ClassRef::Name(name)) => self.constant_class_name(name),
        }
    }

    fn constant_class_name(&self, name: &Name) -> Check {
        if name.resolved.eq_ignore_ascii_case(b"static") {
            return self.fail("\"static\" is not allowed in compile-time constants");
        }
        Ok(())
    }

    fn constant_arguments(&mut self, arguments: &[Argument], dynamic: bool) -> Check {
        let (mut named, mut variadic) = (false, false);
        for argument in arguments {
            let is_variadic = matches!(argument.kind, ArgumentKind::VariadicPlaceholder);
            match &argument.kind {
                ArgumentKind::Unpack(_) => {
                    return self.fail("Argument unpacking in constant expressions is not supported");
                }
                ArgumentKind::Named { value, .. } => {
                    named = true;
                    if variadic {
                        return self.fail("Variadic placeholder must be last");
                    }
                    self.constant_expression(value, dynamic)?;
                }
                ArgumentKind::NamedPlaceholder(_) => named = true,
                kind => {
                    if named && !is_variadic {
                        return self.fail("Cannot use positional argument after named argument");
                    }
                    if variadic {
                        return self.fail(if is_variadic {
                            "Variadic placeholder may only appear once"
                        } else {
                            "Variadic placeholder must be last"
                        });
                    }
                    variadic |= is_variadic;
                    if let ArgumentKind::Positional(value) = kind {
                        self.constant_expression(value, dynamic)?;
                    }
                }
            }
        }
        Ok(())
    }
}
