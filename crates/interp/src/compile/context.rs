//! What the checks know about their surroundings while they walk a file, in the
//! order PHP compiles it, and how they report.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::imports::FileScope;
use super::types::CType;
use super::{Diagnostic, Level};
use blitz_syntax::ast::{ClassKind, Span};
use blitz_syntax::{ErrorKind, ParseError};

/// The result of a check: the first fatal error ends compilation.
pub type Check = Result<(), ParseError>;

/// The class whose body is being compiled.
pub struct ClassContext {
    /// The full name; `ParentName@anonymous` for an anonymous class.
    pub name: Vec<u8>,
    pub kind: ClassKind,
    pub is_abstract: bool,
    pub is_readonly: bool,
    pub anonymous: bool,
    pub parent: Option<Vec<u8>>,
    /// Lower-cased names of the methods seen so far.
    pub methods: Vec<Vec<u8>>,
    pub properties: Vec<Vec<u8>>,
    pub constants: Vec<Vec<u8>>,
    /// The first abstract members, for "contains N abstract methods".
    pub abstract_members: Vec<Vec<u8>>,
}

impl ClassContext {
    pub fn is_interface(&self) -> bool {
        self.kind == ClassKind::Interface
    }
}

/// A `while`, `for`, `foreach`, `do` or `switch` that `break` can leave.
#[derive(Clone, Copy)]
pub struct Loop {
    pub is_switch: bool,
    /// How many `finally` blocks surround the loop.
    pub finally_depth: usize,
}

/// The function being compiled; the top level of a file is one too.
#[derive(Default)]
pub struct FunctionContext {
    /// `None` at the top level.
    pub name: Option<Vec<u8>>,
    pub is_closure: bool,
    pub returns_ref: bool,
    pub is_generator: bool,
    pub return_type: Option<CType>,
    pub loops: Vec<Loop>,
    /// How many `finally` blocks surround the current statement.
    pub finally_depth: usize,
    pub statics: Vec<Vec<u8>>,
    pub parameters: Vec<Vec<u8>>,
    /// The property and hook (`get` or `set`) whose body this is.
    pub hook: Option<(Vec<u8>, &'static str)>,
    /// Whether `$http_response_header` has been written to; reading it before
    /// that is deprecated.
    pub assigned_response_header: bool,
}

#[derive(Default)]
pub struct Checker {
    pub warnings: Vec<Diagnostic>,
    /// The line PHP would report: that of the node being compiled.
    pub line: u32,
    pub class: Option<ClassContext>,
    pub function: FunctionContext,
    pub file: FileScope,
    /// The path of the file, for the names of its closures.
    pub file_name: String,
    /// Whether `zend.multibyte` is on, where `declare(encoding=...)` counts.
    pub multibyte: bool,
}

impl Checker {
    pub fn at(&mut self, span: Span) {
        self.line = span.line;
    }

    /// A fatal error at the current line.
    pub fn fail(&self, message: impl Into<String>) -> Check {
        Err(self.error(message))
    }

    pub fn error(&self, message: impl Into<String>) -> ParseError {
        ParseError { kind: ErrorKind::Compile, message: message.into().into_bytes(), line: self.line }
    }

    pub fn warn(&mut self, level: Level, message: impl Into<String>) {
        let message = message.into().into_bytes();
        self.warnings.push(Diagnostic { level, message, line: self.line });
    }

    pub fn deprecated(&mut self, message: impl Into<String>) {
        self.warn(Level::Deprecated, message);
    }

    /// The name of the class in scope, for messages.
    pub fn class_name(&self) -> String {
        self.class.as_ref().map_or_else(String::new, |c| text(&c.name))
    }

    /// Whether `self` and `parent` can be judged now: closures can be rebound,
    /// traits are copied, and a file may be included inside a class.
    pub fn scope_known(&self) -> bool {
        if self.function.is_closure {
            return false;
        }
        match &self.class {
            None => self.function.name.is_some(),
            Some(class) => class.kind != ClassKind::Trait,
        }
    }

    /// "method" or "function", as PHP words its return errors.
    pub fn function_word(&self) -> &'static str {
        if self.class.is_some() { "method" } else { "function" }
    }
}

/// A name as it goes into a message.
pub fn text(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}
