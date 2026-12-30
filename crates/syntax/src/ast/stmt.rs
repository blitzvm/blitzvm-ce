//! Statements.

use std::rc::Rc;
use super::{Attribute, ClassDecl, ConstElement, Expr, FunctionDecl, Identifier, Name, Span};

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Expression(Box<Expr>),
    Echo(Vec<Expr>),
    /// Text outside PHP tags.
    InlineHtml(Vec<u8>),
    /// `{ ... }`, or the statements of an alternative syntax body.
    Block(Vec<Stmt>),
    /// A lone `;`.
    Empty,
    /// The branches in order: `if`, each `elseif`, and `else`, which has no
    /// condition.
    If(Vec<IfBranch>),
    While {
        condition: Box<Expr>,
        body: Box<Stmt>,
    },
    DoWhile {
        body: Box<Stmt>,
        condition: Box<Expr>,
    },
    For {
        init: Vec<Expr>,
        condition: Vec<Expr>,
        step: Vec<Expr>,
        body: Box<Stmt>,
    },
    Foreach {
        subject: Box<Expr>,
        key: Option<Box<Expr>>,
        /// A variable or a `list()`/`[]` pattern.
        value: Box<Expr>,
        by_ref: bool,
        body: Box<Stmt>,
    },
    Switch {
        subject: Box<Expr>,
        cases: Vec<SwitchCase>,
    },
    Break(Option<Box<Expr>>),
    Continue(Option<Box<Expr>>),
    Return(Option<Box<Expr>>),
    Global(Vec<Expr>),
    Static(Vec<StaticVar>),
    Unset(Vec<Expr>),
    /// `body` is `None` for `declare(...);`.
    Declare {
        directives: Vec<ConstElement>,
        body: Option<Box<Stmt>>,
    },
    Try {
        body: Vec<Stmt>,
        catches: Vec<Catch>,
        finally: Option<Vec<Stmt>>,
    },
    Goto(Identifier),
    Label(Identifier),
    Function(Rc<FunctionDecl>),
    Class(Box<ClassDecl>),
    Const {
        constants: Vec<ConstElement>,
        attributes: Vec<Attribute>,
    },
    /// `body` is `None` for `namespace A;`, which covers what follows.
    Namespace {
        name: Option<Identifier>,
        body: Option<Vec<Stmt>>,
    },
    /// A `use` import. Its effect on names is already applied to the tree; it
    /// is kept for the checks on duplicate imports.
    Use(Vec<UseItem>),
    /// `__halt_compiler();` with the byte offset of the data after it.
    HaltCompiler(usize),
}

#[derive(Clone, Debug)]
pub struct IfBranch {
    pub condition: Option<Expr>,
    pub body: Stmt,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct SwitchCase {
    /// `None` for `default`.
    pub condition: Option<Expr>,
    pub body: Vec<Stmt>,
    /// Written `case x;`, which PHP deprecates.
    pub semicolon: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct StaticVar {
    /// Without the `$`.
    pub name: Identifier,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Catch {
    pub types: Vec<Name>,
    /// Without the `$`.
    pub variable: Option<Identifier>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UseKind {
    Class,
    Function,
    Constant,
}

#[derive(Clone, Debug)]
pub struct UseItem {
    pub kind: UseKind,
    /// The imported name in full, group prefix included, without a leading
    /// `\`.
    pub name: Vec<u8>,
    /// The name it is known by: the `as` name or the last part.
    pub alias: Identifier,
    pub span: Span,
}
