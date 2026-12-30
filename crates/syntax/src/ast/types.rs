//! Type declarations.

use super::{Name, Span};

#[derive(Clone, Debug)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    /// A class name, or a built-in name such as `int` or `mixed`.
    Named(Name),
    Array,
    Callable,
    Static,
    /// `?T`
    Nullable(Box<Type>),
    /// `A|B`; a member may be an intersection.
    Union(Vec<Type>),
    /// `A&B`
    Intersection(Vec<Type>),
}
