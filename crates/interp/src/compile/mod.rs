//! What is found by looking at the tree before compiling it: PHP's
//! compile-time errors, and facts the interpreter needs.

pub(crate) mod attributes;
mod calls;
mod checks;
mod classes;
mod constexpr;
mod context;
mod directives;
mod expressions;
mod functions;
mod hooks;
mod imports;
mod jumps;
pub(crate) mod literal;
mod magic;
mod members;
mod names;
mod params;
mod statements;
mod types;
mod walk;
mod write;

pub use checks::{Checked, Diagnostic, Level, check};

use blitz_syntax::ast::{Expr, ExprKind, MemberName, Stmt};

/// Whether a hook's body reads or writes `$this->name`: then the property has
/// a stored value behind it.
pub fn uses_property(body: &[Stmt], name: &[u8]) -> bool {
    let mut used = false;
    walk::statements(body, &mut |expr: &Expr| {
        if let ExprKind::Property { object, name: MemberName::Identifier(member), .. } = &expr.kind
            && member.name == name
            && matches!(&object.kind, ExprKind::Variable(v) if v == b"this")
        {
            used = true;
        }
    });
    used
}
