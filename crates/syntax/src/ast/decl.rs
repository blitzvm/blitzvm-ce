//! Declarations: functions, classes and their members.

use std::rc::Rc;
use super::{Argument, Expr, Identifier, Name, Span, Stmt, Type};

/// `#[Name(arguments)]`
#[derive(Clone, Debug)]
pub struct Attribute {
    pub name: Name,
    /// `None` without parentheses.
    pub arguments: Option<Vec<Argument>>,
    /// Attributes written in the same `#[...]` share the number.
    pub group: usize,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

/// The modifiers as written. PHP's defaults (public) are not filled in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modifiers {
    /// `public`, `protected`, `private`, or `var` as public.
    pub visibility: Option<Visibility>,
    /// `private(set)` and friends.
    pub set_visibility: Option<Visibility>,
    pub is_static: bool,
    pub is_abstract: bool,
    pub is_final: bool,
    pub is_readonly: bool,
}

/// A function, method, closure, arrow function or property hook.
#[derive(Clone, Debug)]
pub struct FunctionDecl {
    /// Empty for closures and arrow functions.
    pub name: Identifier,
    /// The namespaced name of a function; otherwise the same as `name`.
    pub full_name: Vec<u8>,
    /// Methods and hooks only, but `is_static` is also set for `static fn`.
    pub modifiers: Modifiers,
    pub returns_ref: bool,
    pub parameters: Vec<Parameter>,
    /// A hook written with parentheses, which only a `set` hook may be.
    pub parameter_list: bool,
    /// The `use (...)` list of a closure.
    pub uses: Vec<ClosureUse>,
    pub return_type: Option<Type>,
    /// `None` for an abstract or interface method. The body of an arrow
    /// function or `=>` hook is a single `return` or expression statement.
    pub body: Option<Vec<Stmt>>,
    /// The body was written with `=>`.
    pub arrow_body: bool,
    pub attributes: Vec<Attribute>,
    pub doc_comment: Option<Vec<u8>>,
    /// The body contains `yield`.
    pub is_generator: bool,
    /// From the `function` or `fn` keyword to the closing brace.
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Parameter {
    /// Without the `$`.
    pub name: Identifier,
    pub type_: Option<Type>,
    pub by_ref: bool,
    pub variadic: bool,
    pub default: Option<Expr>,
    /// Constructor promotion: any modifier or hook makes a property.
    pub modifiers: Modifiers,
    pub hooks: Option<Vec<FunctionDecl>>,
    pub attributes: Vec<Attribute>,
    pub doc_comment: Option<Vec<u8>>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClosureUse {
    /// Without the `$`.
    pub name: Identifier,
    pub by_ref: bool,
}

/// `NAME = value` in `const` and `declare`.
#[derive(Clone, Debug)]
pub struct ConstElement {
    pub name: Identifier,
    /// The namespaced name, for `const` at the top level.
    pub full_name: Vec<u8>,
    pub value: Expr,
    pub doc_comment: Option<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassKind {
    Class,
    Interface,
    Trait,
    Enum,
}

#[derive(Clone, Debug)]
pub struct ClassDecl {
    pub kind: ClassKind,
    /// `None` for an anonymous class.
    pub name: Option<Identifier>,
    /// The namespaced name; empty for an anonymous class.
    pub full_name: Vec<u8>,
    pub modifiers: Modifiers,
    /// The parent class.
    pub extends: Option<Name>,
    /// `implements`, or the `extends` list of an interface.
    pub implements: Vec<Name>,
    /// The type after `:` of a backed enum.
    pub backing_type: Option<Type>,
    pub members: Vec<Member>,
    pub attributes: Vec<Attribute>,
    pub doc_comment: Option<Vec<u8>>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Member {
    Properties(PropertyGroup),
    Constants(ConstantGroup),
    Method(Rc<FunctionDecl>),
    TraitUse(TraitUse),
    EnumCase(EnumCase),
}

#[derive(Clone, Debug)]
pub struct PropertyGroup {
    pub modifiers: Modifiers,
    pub type_: Option<Type>,
    pub properties: Vec<Property>,
    pub attributes: Vec<Attribute>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Property {
    /// Without the `$`.
    pub name: Identifier,
    pub default: Option<Expr>,
    /// `Some` when written with `{ ... }`.
    pub hooks: Option<Vec<FunctionDecl>>,
    pub doc_comment: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct ConstantGroup {
    pub modifiers: Modifiers,
    pub type_: Option<Type>,
    pub constants: Vec<ConstElement>,
    pub attributes: Vec<Attribute>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TraitUse {
    pub traits: Vec<Name>,
    pub adaptations: Vec<TraitAdaptation>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TraitAdaptation {
    /// `A::method insteadof B, C;`
    Precedence {
        trait_name: Name,
        method: Identifier,
        instead_of: Vec<Name>,
    },
    /// `A::method as protected other;`, with the modifiers written.
    Alias {
        trait_name: Option<Name>,
        method: Identifier,
        modifiers: Modifiers,
        alias: Option<Identifier>,
    },
}

#[derive(Clone, Debug)]
pub struct EnumCase {
    pub name: Identifier,
    pub value: Option<Expr>,
    pub attributes: Vec<Attribute>,
    pub doc_comment: Option<Vec<u8>>,
    pub span: Span,
}
