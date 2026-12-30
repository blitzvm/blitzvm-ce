//! Errors, warnings and deprecations PHP reports when it compiles a file,
//! before any of it runs.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker, text};
use blitz_syntax::ast::{Program, Stmt, StmtKind};
use blitz_syntax::ParseError;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// `E_WARNING`
    Warning,
    /// `E_COMPILE_WARNING`
    CompileWarning,
    /// `E_DEPRECATED`
    Deprecated,
}

/// A message that does not stop compilation.
pub struct Diagnostic {
    pub level: Level,
    pub message: Vec<u8>,
    pub line: u32,
}

/// What compiling a file reports: what PHP prints before the script runs, and
/// the fatal error if it cannot run at all.
pub struct Checked {
    pub warnings: Vec<Diagnostic>,
    pub error: Option<ParseError>,
}

/// Checks a parsed file. `multibyte` is the `zend.multibyte` setting.
pub fn check(program: &Program, file: &[u8], multibyte: bool) -> Checked {
    let mut checker = Checker { file_name: text(file), multibyte, ..Checker::default() };
    // Those of PHP's scanner come first.
    for warning in &program.warnings {
        let level = if warning.message.starts_with(b"Octal") { Level::CompileWarning } else { Level::Deprecated };
        checker.warnings.push(Diagnostic { level, message: warning.message.clone(), line: warning.line });
    }
    let error = checker.compile_file(&program.statements).err();
    Checked { warnings: checker.warnings, error }
}

impl Checker {
    fn compile_file(&mut self, file: &[Stmt]) -> Check {
        for statement in file {
            self.top_statement(file, statement)?;
            // Nothing after `__halt_compiler()` is code.
            if matches!(statement.kind, StmtKind::HaltCompiler(_)) {
                break;
            }
        }
        // `goto` can be used outside functions too.
        self.check_gotos(file)
    }
}
