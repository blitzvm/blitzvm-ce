//! Functions, methods and closures: their parameters, captured variables and
//! return type.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::Level;
use super::attributes::{Target, has_attribute};
use super::context::{Check, Checker, FunctionContext, text};
use super::params::Signature;
use super::types::{self, CType};
use blitz_syntax::ast::*;
use blitz_syntax::ParseError;

impl Checker {
    /// `function name() {}` as a statement.
    pub fn function_declaration(&mut self, decl: &FunctionDecl) -> Check {
        let short = &decl.name.name;
        if !self.declare_symbol(UseKind::Function, short, &decl.full_name) {
            return self.fail(format!(
                "Cannot redeclare function {}() (previously declared as local import)",
                text(&decl.full_name)
            ));
        }
        if decl.full_name.eq_ignore_ascii_case(b"__autoload") {
            return self.fail("__autoload() is no longer supported, use spl_autoload_register() instead");
        }
        if [&b"readonly"[..], b"let", b"is"].iter().any(|w| short.eq_ignore_ascii_case(w)) {
            self.deprecated(format!("Calling a function \"{}\" is deprecated since 8.6", text(short)));
        }
        if short.eq_ignore_ascii_case(b"assert") {
            return self.fail(
                "Defining a custom assert() function is not allowed, as the function has special semantics",
            );
        }
        // A free function does not see the class it is declared in.
        let class = self.class.take();
        let context = FunctionContext { name: Some(decl.full_name.clone()), ..FunctionContext::default() };
        let result = self.function_body(decl, context, Target::Function, None);
        self.class = class;
        result.map(|_| ())
    }

    /// A closure or arrow function.
    pub fn closure(&mut self, decl: &FunctionDecl) -> Check {
        let line = decl.span.line;
        let name = match &self.function.name {
            Some(parent) if self.function.is_closure => format!("{{closure:{}:{line}}}", text(parent)),
            Some(parent) => {
                let class = self.class.as_ref().map(|c| format!("{}::", text(&c.name))).unwrap_or_default();
                format!("{{closure:{class}{}():{line}}}", text(parent))
            }
            None => format!("{{closure:{}:{line}}}", self.file_name),
        };
        self.closure_uses(decl)?;
        let context = FunctionContext {
            name: Some(name.into_bytes()),
            is_closure: true,
            // An arrow function may read what its parent may.
            assigned_response_header: self.function.assigned_response_header,
            ..FunctionContext::default()
        };
        self.function_body(decl, context, Target::Function, None).map(|_| ())
    }

    /// The `use (...)` list, seen by the surrounding function.
    fn closure_uses(&mut self, decl: &FunctionDecl) -> Check {
        for (i, used) in decl.uses.iter().enumerate() {
            let name = &used.name.name;
            self.at(used.name.span);
            if name == b"this" {
                return self.fail("Cannot use $this as lexical variable");
            }
            if is_auto_global(name) {
                return self.fail("Cannot use auto-global as lexical variable");
            }
            if decl.uses[..i].iter().any(|u| u.name.name == *name) {
                return self.fail(format!("Cannot use variable ${} twice", text(name)));
            }
        }
        Ok(())
    }

    /// Compiles a function in its own context. `fallback` is the return type
    /// PHP assumes for `__toString`.
    pub fn function_body(
        &mut self,
        decl: &FunctionDecl,
        context: FunctionContext,
        target: Target,
        fallback: Option<CType>,
    ) -> Result<Signature, ParseError> {
        let outer = std::mem::replace(&mut self.function, context);
        let result = self.compile_function(decl, target, fallback);
        self.function = outer;
        result
    }

    fn compile_function(
        &mut self,
        decl: &FunctionDecl,
        target: Target,
        fallback: Option<CType>,
    ) -> Result<Signature, ParseError> {
        self.function.returns_ref = decl.returns_ref;
        self.function.is_generator = decl.is_generator;
        self.at(decl.span);
        self.attributes(&decl.attributes, target)?;
        self.at(decl.span);

        let return_type = match &decl.return_type {
            Some(written) => {
                self.line = written.span.line;
                Some(self.type_decl(written, false)?.0)
            }
            None => fallback,
        };
        if let Some(return_type) = &return_type
            && return_type.has(types::VOID)
            && decl.returns_ref
        {
            let shown = self.function_display();
            self.deprecated(format!("{shown}(): Returning by reference from a void function is deprecated"));
        }
        self.function.return_type = return_type.clone();
        let parameters = self.parameters(decl)?;

        self.at(decl.span);
        if decl.is_generator {
            self.generator(return_type.as_ref())?;
        }
        for used in &decl.uses {
            if self.function.parameters.contains(&used.name.name) {
                return Err(self.error(format!(
                    "Cannot use lexical variable ${} as a parameter name",
                    text(&used.name.name)
                )));
            }
            self.function.statics.push(used.name.name.clone());
        }
        if let Some(class) = &self.class
            && !self.function.is_closure
            && has_attribute(&decl.attributes, "NoDiscard")
            && let Some(name) = self.function.name.as_deref()
            && [&b"__construct"[..], b"__clone"].iter().any(|magic| name.eq_ignore_ascii_case(magic))
        {
            let shown = format!("{}::{}", text(&class.name), text(name));
            return Err(self.error(format!("Method {shown} cannot be #[\\NoDiscard]")));
        }
        // On a hook the attribute was already refused, or its refusal put off.
        if has_attribute(&decl.attributes, "NoDiscard")
            && self.function.hook.is_none()
            && let Some(return_type) = &return_type
        {
            let word = self.function_word();
            if return_type.has(types::VOID) {
                return Err(self.error(format!(
                    "A void {word} does not return a value, but #[\\NoDiscard] requires a return value"
                )));
            }
            if return_type.has(types::NEVER) {
                return Err(self.error(format!(
                    "A never returning {word} does not return a value, but #[\\NoDiscard] requires a return value"
                )));
            }
        }
        if let Some(body) = &decl.body {
            self.function_statements(decl, body, return_type.as_ref())?;
        }
        Ok(Signature { parameters, return_type: decl.return_type.as_ref().and(return_type) })
    }

    fn function_statements(&mut self, decl: &FunctionDecl, body: &[Stmt], return_type: Option<&CType>) -> Check {
        // `fn() => expr` returns the value unless the function never returns.
        let never = return_type.is_some_and(|t| t.has(types::NEVER));
        if decl.arrow_body
            && never
            && let [Stmt { kind: StmtKind::Return(Some(value)), .. }] = body
        {
            return self.expr(value);
        }
        self.statements(&[], body)?;
        self.check_gotos(body)
    }

    fn generator(&mut self, return_type: Option<&CType>) -> Check {
        if self.class.is_some() && !self.function.is_closure {
            let name = self.function.name.as_deref().unwrap_or_default();
            if name.eq_ignore_ascii_case(b"__construct") {
                self.warn(Level::Deprecated, "Making a constructor a Generator is deprecated");
            } else if name.eq_ignore_ascii_case(b"__destruct") {
                self.warn(Level::Deprecated, "Making a destructor a Generator is deprecated");
            }
        }
        let Some(declared) = return_type else {
            return Ok(());
        };
        let supertype = declared.has(types::OBJECT)
            || declared.classes.iter().any(|names| {
                names.len() == 1
                    && [&b"Traversable"[..], b"Iterator", b"Generator"]
                        .iter()
                        .any(|g| names[0].eq_ignore_ascii_case(g))
            });
        if supertype {
            return Ok(());
        }
        self.fail(format!("Generator return type must be a supertype of Generator, {} given", declared.to_text()))
    }

    /// `Class::method` or the function's name.
    pub fn function_display(&self) -> String {
        let name = text(self.function.name.as_deref().unwrap_or_default());
        match &self.class {
            Some(class) if !self.function.is_closure => format!("{}::{name}", text(&class.name)),
            _ => name,
        }
    }
}

pub fn is_auto_global(name: &[u8]) -> bool {
    matches!(
        name,
        b"GLOBALS" | b"_GET" | b"_POST" | b"_COOKIE" | b"_SERVER" | b"_ENV" | b"_FILES" | b"_REQUEST" | b"_SESSION"
    )
}
