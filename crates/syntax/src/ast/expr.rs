//! Expressions.

use std::rc::Rc;
use super::{ClassDecl, FunctionDecl, Identifier, Name, Span};

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// A string without interpolation, with escapes already applied.
    String(Vec<u8>),
    /// `"a $b"` or an interpolating heredoc.
    Interpolated(Vec<InterpolationPart>),
    /// `` `...` ``, with the same parts.
    ShellExec(Vec<InterpolationPart>),
    MagicConstant(MagicConstant),
    /// `$name`, without the `$`.
    Variable(Vec<u8>),
    /// `$$a` or `${expr}`.
    VariableVariable(Box<Expr>),
    /// `base[index]`; no index for `base[]`.
    Index {
        base: Box<Expr>,
        index: Option<Box<Expr>>,
    },
    Property {
        object: Box<Expr>,
        name: MemberName,
        nullsafe: bool,
    },
    StaticProperty {
        class: ClassRef,
        /// A `Variable` or `VariableVariable` expression.
        property: Box<Expr>,
    },
    Constant(Name),
    ClassConstant {
        class: ClassRef,
        name: MemberName,
    },
    /// `X::class`
    ClassName(ClassRef),
    Array {
        syntax: ArraySyntax,
        items: Vec<ArrayItem>,
    },
    Assign {
        target: Box<Expr>,
        value: Box<Expr>,
    },
    AssignRef {
        target: Box<Expr>,
        source: Box<Expr>,
    },
    /// `+=` and friends, and `??=` with `BinaryOp::Coalesce`.
    CompoundAssign {
        op: BinaryOp,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    PreIncrement(Box<Expr>),
    PreDecrement(Box<Expr>),
    PostIncrement(Box<Expr>),
    PostDecrement(Box<Expr>),
    Cast {
        kind: CastKind,
        operand: Box<Expr>,
    },
    Instanceof {
        value: Box<Expr>,
        class: ClassRef,
    },
    /// `then` is `None` for `?:`.
    Conditional {
        condition: Box<Expr>,
        then: Option<Box<Expr>>,
        otherwise: Box<Expr>,
    },
    /// An expression in parentheses. PHP's checks on nested ternaries and on
    /// arrow functions in pipes need to know.
    Parenthesized(Box<Expr>),
    /// `@expr`
    Silence(Box<Expr>),
    Print(Box<Expr>),
    Yield {
        key: Option<Box<Expr>>,
        value: Option<Box<Expr>>,
    },
    YieldFrom(Box<Expr>),
    Throw(Box<Expr>),
    Include {
        kind: IncludeKind,
        path: Box<Expr>,
    },
    Eval(Box<Expr>),
    /// `exit` and `die`; `None` without parentheses.
    Exit(Option<Vec<Argument>>),
    Isset(Vec<Expr>),
    Empty(Box<Expr>),
    Clone(Vec<Argument>),
    Call {
        callee: Callee,
        arguments: Vec<Argument>,
    },
    MethodCall {
        object: Box<Expr>,
        method: MemberName,
        arguments: Vec<Argument>,
        nullsafe: bool,
    },
    StaticCall {
        class: ClassRef,
        method: MemberName,
        arguments: Vec<Argument>,
    },
    New {
        class: NewClass,
        arguments: Vec<Argument>,
    },
    /// `|>`
    Pipe {
        input: Box<Expr>,
        callable: Box<Expr>,
    },
    Closure(Rc<FunctionDecl>),
    ArrowFunction(Rc<FunctionDecl>),
    Match {
        subject: Box<Expr>,
        arms: Vec<MatchArm>,
    },
}

#[derive(Clone, Debug)]
pub struct InterpolationPart {
    pub expr: Expr,
    pub syntax: InterpolationSyntax,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InterpolationSyntax {
    /// Literal text, `$a`, `$a[0]`, `$a->b` or `{$...}`.
    Plain,
    /// `${name}` or `${name[0]}`, deprecated.
    DollarBraceName,
    /// `${expr}`, deprecated.
    DollarBraceExpression,
}

/// The name after `->` or `::`.
#[derive(Clone, Debug)]
pub enum MemberName {
    Identifier(Identifier),
    /// `->$name` or `->{expr}`
    Expr(Box<Expr>),
}

/// The class in `X::`, `new X` and `instanceof X`.
#[derive(Clone, Debug)]
pub enum ClassRef {
    Name(Name),
    Expr(Box<Expr>),
}

#[derive(Clone, Debug)]
pub enum Callee {
    Name(Name),
    Expr(Box<Expr>),
}

#[derive(Clone, Debug)]
pub enum NewClass {
    Ref(ClassRef),
    Anonymous(Box<ClassDecl>),
}

#[derive(Clone, Debug)]
pub struct Argument {
    pub kind: ArgumentKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ArgumentKind {
    Positional(Expr),
    Named {
        name: Identifier,
        value: Expr,
    },
    /// `...$args`
    Unpack(Expr),
    /// `?` in a partial application.
    Placeholder,
    /// `name: ?`
    NamedPlaceholder(Identifier),
    /// `...` in a partial application or first-class callable.
    VariadicPlaceholder,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArraySyntax {
    /// `[...]`
    Short,
    /// `array(...)`
    Long,
    /// `list(...)`
    List,
}

#[derive(Clone, Debug)]
pub enum ArrayItem {
    Value {
        key: Option<Expr>,
        value: Expr,
        by_ref: bool,
    },
    Spread(Expr),
    /// An empty slot, as in `[, $b]`.
    Hole(Span),
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    /// `None` for `default`.
    pub conditions: Option<Vec<Expr>>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Power,
    Concat,
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ShiftRight,
    /// `&&` and `and`
    And,
    /// `||` and `or`
    Or,
    /// `xor`
    Xor,
    Coalesce,
    Equal,
    NotEqual,
    Identical,
    NotIdentical,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Spaceship,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
    BitNot,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CastKind {
    Int,
    Float,
    String,
    Array,
    Object,
    Bool,
    Unset,
    /// `(void)`, only valid as a statement or in `for`.
    Void,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IncludeKind {
    Include,
    IncludeOnce,
    Require,
    RequireOnce,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MagicConstant {
    Line,
    File,
    Dir,
    Class,
    Trait,
    Function,
    Method,
    Property,
    Namespace,
}
