//! Argument lists and the calls PHP treats specially while compiling.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker, text};
use super::write::{Access, is_call, is_short_circuited, is_variable};
use blitz_syntax::ast::*;

impl Checker {
    /// The order of positional, named, unpacked and placeholder arguments.
    pub fn arguments(&mut self, arguments: &[Argument]) -> Check {
        let (mut unpacked, mut named, mut variadic) = (false, false, false);
        let partial = arguments.iter().any(|a| {
            matches!(
                a.kind,
                ArgumentKind::Placeholder | ArgumentKind::NamedPlaceholder(_) | ArgumentKind::VariadicPlaceholder
            )
        });
        for argument in arguments {
            self.at(argument.span);
            let value = match &argument.kind {
                ArgumentKind::Unpack(value) => {
                    if named {
                        return self.fail("Cannot use argument unpacking after named arguments");
                    }
                    if partial {
                        return self.fail("Cannot combine partial application and unpacking");
                    }
                    unpacked = true;
                    self.expr(value)?;
                    continue;
                }
                ArgumentKind::Named { value, .. } => {
                    named = true;
                    if variadic {
                        return self.fail("Variadic placeholder must be last");
                    }
                    Some(value)
                }
                ArgumentKind::NamedPlaceholder(_) => {
                    named = true;
                    if variadic {
                        return self.fail("Variadic placeholder must be last");
                    }
                    None
                }
                kind => {
                    if unpacked {
                        return self.fail("Cannot use positional argument after argument unpacking");
                    }
                    let is_variadic = matches!(kind, ArgumentKind::VariadicPlaceholder);
                    if named && !is_variadic {
                        return self.fail("Cannot use positional argument after named argument");
                    }
                    if variadic && is_variadic {
                        return self.fail("Variadic placeholder may only appear once");
                    }
                    if variadic {
                        return self.fail("Variadic placeholder must be last");
                    }
                    variadic |= is_variadic;
                    match kind {
                        ArgumentKind::Positional(value) => Some(value),
                        _ => None,
                    }
                }
            };
            let Some(value) = value else {
                continue;
            };
            if !is_call(value) && is_variable(value) && !is_short_circuited(value) {
                self.write(value, Access::Argument)?;
            } else {
                self.expr(value)?;
            }
        }
        Ok(())
    }

    pub fn call(&mut self, callee: &Callee, arguments: &[Argument]) -> Check {
        if let Callee::Expr(callee) = callee {
            self.expr(callee)?;
        }
        self.arguments(arguments)
    }

    pub fn method_name(&mut self, method: &MemberName) -> Check {
        if let MemberName::Expr(e) = method {
            if matches!(e.kind, ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Null | ExprKind::Bool(_)) {
                return self.fail("Method name must be a string");
            }
            self.expr(e)?;
        }
        Ok(())
    }

    pub fn static_call(&mut self, class: &ClassRef, method: &MemberName, arguments: &[Argument]) -> Check {
        if let Some((property, hook)) = parent_hook_call(class, method) {
            return self.parent_hook_call(&property, hook, arguments);
        }
        self.class_ref(class)?;
        self.method_name(method)?;
        self.arguments(arguments)
    }

    /// `parent::$name::get()` is only for the same hook of the same property.
    fn parent_hook_call(&mut self, property: &[u8], hook: &str, arguments: &[Argument]) -> Check {
        if self.class.is_none() {
            return self.fail("Cannot use \"parent\" when no class scope is active");
        }
        let applied = arguments.iter().any(|a| {
            matches!(a.kind, ArgumentKind::VariadicPlaceholder | ArgumentKind::Placeholder | ArgumentKind::NamedPlaceholder(_))
        });
        if applied {
            return self.fail("Cannot create Closure for parent property hook call");
        }
        let used = format!("parent::${}::{hook}()", text(property));
        match &self.function.hook {
            None => return self.fail(format!("Must not use {used} outside a property hook")),
            Some((own, _)) if own != property => {
                return self.fail(format!("Must not use {used} in a different property (${})", text(own)));
            }
            Some((_, own_hook)) if *own_hook != hook => {
                return self.fail(format!("Must not use {used} in a different property hook ({own_hook})"));
            }
            Some(_) => {}
        }
        self.arguments(arguments)
    }
}

/// The property and hook of a `parent::$property::get()` call.
fn parent_hook_call(class: &ClassRef, method: &MemberName) -> Option<(Vec<u8>, &'static str)> {
    let (ClassRef::Expr(e), MemberName::Identifier(method)) = (class, method) else {
        return None;
    };
    let ExprKind::StaticProperty { class: ClassRef::Name(parent), property } = &e.kind else {
        return None;
    };
    let ExprKind::Variable(property) = &property.kind else {
        return None;
    };
    let hook = ["get", "set"].into_iter().find(|h| method.name.eq_ignore_ascii_case(h.as_bytes()))?;
    parent.written.eq_ignore_ascii_case(b"parent").then(|| (property.clone(), hook))
}
