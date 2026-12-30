//! The type of a default value that is known while compiling. Anything that
//! mentions a constant is only known later.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::types::{self, CType};
use blitz_syntax::ast::*;

pub struct Literal {
    pub bit: u32,
    /// As PHP names the type in its messages.
    pub name: &'static str,
}

impl Literal {
    /// Whether a declaration accepts it; an `int` also initialises a `float`.
    pub fn fits(&self, declared: &CType) -> bool {
        declared.has(self.bit) || (self.bit == types::INT && declared.has(types::FLOAT))
    }
}

pub fn literal_type(e: &Expr) -> Option<Literal> {
    let (bit, name) = match &e.kind {
        ExprKind::Null => (types::NULL, "null"),
        ExprKind::Bool(true) => (types::TRUE, "bool"),
        ExprKind::Bool(false) => (types::FALSE, "bool"),
        ExprKind::Int(_) => (types::INT, "int"),
        ExprKind::Float(_) => (types::FLOAT, "float"),
        ExprKind::String(_) => (types::STRING, "string"),
        ExprKind::Array { items, .. } if items.iter().all(is_literal_item) => (types::ARRAY, "array"),
        ExprKind::Parenthesized(inner) => return literal_type(inner),
        ExprKind::Unary { op: UnaryOp::Minus | UnaryOp::Plus, operand } => {
            return literal_type(operand).filter(|l| l.bit == types::INT || l.bit == types::FLOAT);
        }
        _ => return None,
    };
    Some(Literal { bit, name })
}

fn is_literal_item(item: &ArrayItem) -> bool {
    match item {
        ArrayItem::Value { key, value, .. } => {
            key.as_ref().is_none_or(|k| literal_type(k).is_some()) && literal_type(value).is_some()
        }
        _ => false,
    }
}
