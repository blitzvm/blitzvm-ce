//! Names of classes, functions and constants.

use super::Span;

/// How a name was written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameKind {
    /// `Foo`
    Unqualified,
    /// `Foo\Bar`
    Qualified,
    /// `\Foo\Bar`
    FullyQualified,
    /// `namespace\Foo`
    Relative,
}

/// A reference to a class, function or constant.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Name {
    /// As written, including a leading `\` or `namespace\`.
    pub written: Vec<u8>,
    pub kind: NameKind,
    /// The full name after namespace and `use` rules, without a leading
    /// `\`. `self`, `parent`, `static` and built-in type names stay as
    /// written.
    pub resolved: Vec<u8>,
    /// The global name to try when `resolved` does not exist. PHP does this
    /// for unqualified, not imported functions and constants in a namespace.
    pub fallback: Option<Vec<u8>>,
    pub span: Span,
}

/// A plain identifier: a label, a member name, a parameter of a named
/// argument, or the name in a declaration.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Identifier {
    pub name: Vec<u8>,
    pub span: Span,
}
