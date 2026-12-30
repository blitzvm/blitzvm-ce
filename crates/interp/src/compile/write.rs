//! Writable places: assignment, references, destructuring and the other ways
//! an expression can be written to.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker};
use blitz_syntax::ast::*;

/// How a variable expression is being fetched.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Unset,
    /// A call argument: whether it is read or written depends on the callee.
    Argument,
}

/// Looks through parentheses, which PHP does not keep in its tree.
pub fn strip(mut e: &Expr) -> &Expr {
    while let ExprKind::Parenthesized(inner) = &e.kind {
        e = inner;
    }
    e
}

/// A variable, element or property (`zend_is_variable`).
pub fn is_variable(e: &Expr) -> bool {
    matches!(
        strip(e).kind,
        ExprKind::Variable(_)
            | ExprKind::VariableVariable(_)
            | ExprKind::Index { .. }
            | ExprKind::Property { .. }
            | ExprKind::StaticProperty { .. }
    )
}

pub fn is_call(e: &Expr) -> bool {
    matches!(
        strip(e).kind,
        ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::StaticCall { .. } | ExprKind::Pipe { .. }
    )
}

/// A variable or a call, whose result may be a reference.
pub fn is_writable_kind(e: &Expr) -> bool {
    is_variable(e) || is_call(e)
}

/// Whether a `?->` in the chain can skip the whole expression.
pub fn is_short_circuited(e: &Expr) -> bool {
    match &strip(e).kind {
        ExprKind::Property { object, nullsafe, .. } | ExprKind::MethodCall { object, nullsafe, .. } => {
            *nullsafe || is_short_circuited(object)
        }
        ExprKind::Index { base, .. } => is_short_circuited(base),
        ExprKind::StaticProperty { class: ClassRef::Expr(class), .. }
        | ExprKind::StaticCall { class: ClassRef::Expr(class), .. } => is_short_circuited(class),
        _ => false,
    }
}

fn is_variable_named(e: &Expr, name: &[u8]) -> bool {
    matches!(&strip(e).kind, ExprKind::Variable(v) if v == name)
}

/// `zend_can_write_to_variable`: also `CONSTANT->property`.
fn can_write_to(e: &Expr) -> bool {
    let mut root = strip(e);
    let mut through_property = false;
    loop {
        match &root.kind {
            ExprKind::Index { base, .. } => root = strip(base),
            ExprKind::Property { object, nullsafe: false, .. } => {
                through_property = true;
                root = strip(object);
            }
            _ => break,
        }
    }
    let constant = matches!(root.kind, ExprKind::Constant(_) | ExprKind::ClassConstant { .. });
    (constant && through_property) || (is_writable_kind(root) && !is_short_circuited(root))
}

impl Checker {
    /// `zend_ensure_writable_variable`.
    pub fn ensure_writable(&self, e: &Expr) -> Check {
        match &strip(e).kind {
            ExprKind::Call { .. } | ExprKind::Pipe { .. } => self.fail("Can't use function return value in write context"),
            ExprKind::MethodCall { .. } | ExprKind::StaticCall { .. } => {
                self.fail("Can't use method return value in write context")
            }
            _ if is_short_circuited(e) => self.fail("Can't use nullsafe operator in write context"),
            ExprKind::Variable(name) if name == b"GLOBALS" => {
                self.fail("$GLOBALS can only be modified using the $GLOBALS[$name] = $value syntax")
            }
            _ => {
                // An element of a constant; a property of one is an object's.
                let mut root = strip(e);
                while let ExprKind::Index { base, .. } = &root.kind {
                    root = strip(base);
                }
                if matches!(e.kind, ExprKind::Index { .. })
                    && matches!(root.kind, ExprKind::Constant(_) | ExprKind::ClassConstant { .. })
                {
                    return self.fail("Cannot use temporary expression in write context");
                }
                Ok(())
            }
        }
    }

    /// Compiles an expression that is fetched for `access` (`zend_compile_var`).
    pub fn write(&mut self, e: &Expr, access: Access) -> Check {
        self.at(e.span);
        match &e.kind {
            ExprKind::Parenthesized(inner) => self.write(inner, access),
            ExprKind::Variable(name) => {
                if name == b"http_response_header" && !self.function.assigned_response_header {
                    match access {
                        Access::Read | Access::Argument => self.deprecated(
                            "The predefined locally scoped $http_response_header variable is deprecated, call http_get_last_response_headers() instead",
                        ),
                        Access::Write => self.function.assigned_response_header = true,
                        Access::Unset => {}
                    }
                }
                Ok(())
            }
            ExprKind::VariableVariable(inner) => match access {
                Access::Read | Access::Argument => self.expr(e),
                Access::Write | Access::Unset => self.expr(inner),
            },
            ExprKind::Index { base, index } => self.element(e, base, index.as_deref(), access),
            ExprKind::Property { object, name, .. } => {
                // `$this->x` needs no fetch of `$this`.
                if !is_variable_named(object, b"this") {
                    self.base(object, access)?;
                }
                self.member_name(name)
            }
            ExprKind::Call { callee: Callee::Name(name), arguments }
                if access == Access::Write && compiles_to_value(name, arguments) =>
            {
                self.fail("Cannot use result of built-in function in write context")
            }
            ExprKind::StaticProperty { .. }
            | ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::StaticCall { .. }
            | ExprKind::Pipe { .. }
            | ExprKind::Assign { .. }
            | ExprKind::AssignRef { .. } => self.expr(e),
            _ if matches!(access, Access::Write | Access::Unset) => {
                self.fail("Cannot use temporary expression in write context")
            }
            _ => self.expr(e),
        }
    }

    /// The array or object a written element or property belongs to.
    fn base(&mut self, base: &Expr, access: Access) -> Check {
        match &strip(base).kind {
            ExprKind::Constant(_) | ExprKind::ClassConstant { .. } => self.expr(base),
            _ => self.write(base, access),
        }
    }

    fn element(&mut self, e: &Expr, base: &Expr, index: Option<&Expr>, access: Access) -> Check {
        if is_variable_named(base, b"GLOBALS") {
            return match index {
                Some(index) => self.expr(index),
                None if access == Access::Unset => self.fail("Cannot use [] for unsetting"),
                None => self.fail("Cannot append to $GLOBALS"),
            };
        }
        match access {
            Access::Read => self.expr(base)?,
            _ => self.base(base, access)?,
        }
        match index {
            Some(index) => self.expr(index),
            None => {
                self.at(e.span);
                match access {
                    Access::Read => self.fail("Cannot use [] for reading"),
                    Access::Unset => self.fail("Cannot use [] for unsetting"),
                    Access::Write | Access::Argument => Ok(()),
                }
            }
        }
    }

    /// The left side of `=`, without the right side.
    pub fn assign_target(&mut self, target: &Expr) -> Check {
        match &target.kind {
            ExprKind::Array { syntax, items } => self.destructure(*syntax, items),
            _ if is_variable_named(target, b"this") => self.fail("Cannot re-assign $this"),
            _ => {
                self.ensure_writable(target)?;
                self.write(target, Access::Write)
            }
        }
    }

    pub fn assign(&mut self, target: &Expr, value: &Expr) -> Check {
        // The value of a list with references is looked at before the list
        // (`zend_compile_assign`).
        if let ExprKind::Array { items, .. } = &target.kind
            && has_references(items)
        {
            if !is_writable_kind(value) {
                return self.fail("Cannot assign reference to non referenceable value");
            }
            if is_short_circuited(value) {
                return self.fail("Cannot take reference of a nullsafe chain");
            }
        }
        self.assign_target(target)?;
        self.expr(value)
    }

    pub fn assign_reference(&mut self, target: &Expr, source: &Expr) -> Check {
        if is_variable_named(target, b"this") {
            return self.fail("Cannot re-assign $this");
        }
        self.ensure_writable(target)?;
        if is_short_circuited(source) {
            return self.fail("Cannot take reference of a nullsafe chain");
        }
        if is_variable_named(source, b"GLOBALS") {
            return self.fail("Cannot acquire reference to $GLOBALS");
        }
        self.write(target, Access::Write)?;
        self.write(source, Access::Write)
    }

    /// `op=` and `++`/`--` read the place before they write it.
    pub fn modify(&mut self, target: &Expr) -> Check {
        self.ensure_writable(target)?;
        self.write(target, Access::Write)
    }

    /// `[$a, $b] = ...` and `list(...)`.
    pub fn destructure(&mut self, syntax: ArraySyntax, items: &[ArrayItem]) -> Check {
        let keyed = items
            .iter()
            .find(|i| !matches!(i, ArrayItem::Hole(_)))
            .is_some_and(|i| matches!(i, ArrayItem::Value { key: Some(_), .. }));
        let mut empty = true;
        for item in items {
            let (key, value, by_ref) = match item {
                ArrayItem::Hole(_) if keyed => {
                    return self.fail("Cannot use empty array entries in keyed array assignment");
                }
                ArrayItem::Hole(_) => continue,
                ArrayItem::Spread(_) => return self.fail("Spread operator is not supported in assignments"),
                ArrayItem::Value { key, value, by_ref } => (key, value, *by_ref),
            };
            empty = false;
            if keyed != key.is_some() {
                return self.fail("Cannot mix keyed and unkeyed array entries in assignments");
            }
            if let Some(key) = key {
                self.expr(key)?;
            }
            match &value.kind {
                ExprKind::Array { syntax: ArraySyntax::Long, .. } => {
                    return self.fail("Cannot assign to array(), use [] instead");
                }
                ExprKind::Array { syntax: inner, items } => {
                    if *inner != syntax {
                        return self.fail("Cannot mix [] and list()");
                    }
                    self.destructure(*inner, items)?;
                }
                _ if !can_write_to(value) => return self.fail("Assignments can only happen to writable values"),
                _ if by_ref && is_variable_named(value, b"this") => return self.fail("Cannot re-assign $this"),
                _ => self.assign_target(value)?,
            }
        }
        if empty {
            return self.fail("Cannot use empty list");
        }
        Ok(())
    }
}

/// Whether PHP compiles this call to an instruction of its own, whose result
/// cannot be written to (`zend_try_compile_special_func`): a call that surely
/// reaches the built-in function, with the usual number of arguments.
fn compiles_to_value(name: &Name, arguments: &[Argument]) -> bool {
    const ONE: [&str; 24] = [
        "strlen", "is_null", "is_bool", "is_long", "is_int", "is_integer", "is_float", "is_double", "is_string",
        "is_array", "is_object", "is_resource", "is_scalar", "boolval", "intval", "floatval", "doubleval",
        "strval", "defined", "chr", "ord", "count", "sizeof", "gettype",
    ];
    name.fallback.is_none()
        && ONE.iter().any(|f| name.resolved.eq_ignore_ascii_case(f.as_bytes()))
        && matches!(arguments, [Argument { kind: ArgumentKind::Positional(_), .. }])
}

fn has_references(items: &[ArrayItem]) -> bool {
    items.iter().any(|item| match item {
        ArrayItem::Value { by_ref: true, .. } => true,
        ArrayItem::Value { value, .. } => {
            matches!(&value.kind, ExprKind::Array { items, .. } if has_references(items))
        }
        _ => false,
    })
}
