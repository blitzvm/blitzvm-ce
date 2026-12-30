//! `include` and `eval`: the code gets a frame of its own, which shares the
//! variables of the frame it is in.

use super::Next;
use super::frame::{Frame, Variable};
use crate::control::Result;
use crate::frame::Vars;
use crate::include::Unit;
use crate::interp::{Interp, PRELUDE_FILE, StackEntry};
use blitz_compiler::bytecode::{self, Register};
use blitz_runtime::{Str, Value, Slot};
use blitz_syntax::ast::{Expr, ExprKind, IncludeKind, Program, Stmt, StmtKind};
use std::rc::Rc;

impl Interp {
    pub(super) fn include_instruction(
        &self,
        frame: &mut Frame,
        dst: Register,
        kind: IncludeKind,
        path: Register,
    ) -> Result<Next> {
        let path = self.read_name(frame, path)?;
        let file = self.file.borrow().clone();
        match self.included_unit(&file, kind, &path)? {
            Ok((word, full, unit)) => {
                let compiled = self.compiling(|| blitz_compiler::compile_file(&unit.program)).map_err(|m| self.not_compiled(m))?;
                let argument = Some(Value::str(full));
                self.enter_included(frame, dst, word, argument, unit.file, Rc::new(compiled))
            }
            Err(result) => {
                self.store(frame, dst, result);
                Ok(Next::Continue)
            }
        }
    }

    pub(super) fn eval_instruction(&self, frame: &mut Frame, dst: Register, code: Register) -> Result<Next> {
        let code = self.read_name(frame, code)?;
        let unit = self.eval_unit(&code)?;
        let compiled = self.compiling(|| blitz_compiler::compile_eval(&unit.program)).map_err(|m| self.not_compiled(m))?;
        self.enter_included(frame, dst, "eval", None, unit.file, Rc::new(compiled))
    }

    fn enter_included(
        &self,
        outer: &mut Frame,
        dst: Register,
        word: &str,
        argument: Option<Value>,
        file: Str,
        unit: Rc<bytecode::Unit>,
    ) -> Result<Next> {
        let vars = self.scope_table(outer);
        let (from, line) = self.location();
        // What a built-in method written in PHP includes, PHP's runs without a
        // call, as `Phar::webPhar` does: a trace does not show one.
        let from_prelude = self.file.borrow().as_slice() == PRELUDE_FILE;
        // PHP declares these as it compiles: a trace of the error when one
        // exists already has no `include` in it.
        let back = (self.file.replace(file.clone()), self.line.get());
        let declared = self.declare_hoisted(&unit, &file);
        let old = std::mem::replace(&mut *self.file.borrow_mut(), back.0.clone());
        self.line.set(back.1);
        declared?;
        self.stack.borrow_mut().push(StackEntry {
            function: Rc::new(word.as_bytes().to_vec()),
            class: None,
            object: None,
            args: argument.into_iter().map(Slot::Value).collect(),
            named_args: Vec::new(),
            sensitive: None,
            secret: 0,
            file: from,
            line,
            internal: false,
            inlined: from_prelude,
        });
        self.file.replace(old);
        let mut frame = match self.bound_frame(unit, vars) {
            Ok(frame) => frame,
            Err(unwind) => {
                self.stack.borrow_mut().pop();
                *self.file.borrow_mut() = back.0;
                self.line.set(back.1);
                return Err(unwind);
            }
        };
        frame.included = true;
        frame.outer = back;
        frame.outer_scope = self.calling_scope();
        frame.arguments = outer.arguments.clone();
        frame.destination = Some(dst);
        Ok(Next::Enter(Box::new(frame)))
    }

    /// Declares the functions that exist before the file runs.
    fn declare_hoisted(&self, unit: &bytecode::Unit, file: &Str) -> Result<()> {
        for &index in &unit.hoisted {
            let decl = unit.functions[index as usize].decl.clone().expect("a declared function");
            self.declare_function(&decl, file, unit.strict_types, true)?;
        }
        Ok(())
    }

    /// Declares what exists before the file runs and makes its frame.
    fn file_frame(&self, unit: Rc<bytecode::Unit>, vars: Vars) -> Result<Frame> {
        self.declare_hoisted(&unit, &self.file.borrow().clone())?;
        self.bound_frame(unit, vars)
    }

    /// Declares the classes that exist before the file runs and makes its
    /// frame, with the variables bound to those of the scope.
    fn bound_frame(&self, unit: Rc<bytecode::Unit>, vars: Vars) -> Result<Frame> {
        self.register_unit(&unit);
        let file = self.file.borrow().clone();
        self.note_preloaded_anonymous(&unit, &file);
        let mut frame = Frame::new(unit.main.clone(), unit.clone());
        self.hoist_classes(&unit, &file, |class| {
            frame.declared.insert(class);
        })?;
        for (i, name) in unit.main.variables.iter().enumerate() {
            let cell = vars.borrow_mut().entry(name.clone()).or_insert_with(|| Value::Uninit.cell()).clone();
            frame.variables[i] = Variable::Reference(cell);
        }
        frame.vars = vars;
        self.bind_superglobals(&mut frame);
        Ok(frame)
    }

    /// Declares the classes that can exist before the file runs.
    fn hoist_classes(&self, unit: &bytecode::Unit, file: &Str, mut declared: impl FnMut(u32)) -> Result<()> {
        self.hoisting.set(true);
        let hoisted = unit.top_classes.iter().try_for_each(|&class| {
            let decl = &unit.classes[class as usize];
            if self.can_hoist(decl) {
                self.declare_class(decl, file, unit.strict_types)?;
                declared(class);
            }
            Ok(())
        });
        self.hoisting.set(false);
        hoisted?;
        self.emit_delayed_diagnostics()
    }

    /// PHP declares functions and classes as it compiles a file, so those
    /// above a compile error are there for what still runs at shutdown
    /// (`zend_compile_top_stmt`).
    pub(crate) fn declare_above(&self, program: &Program, line: u32, file: &Str) -> Result<()> {
        let statements = declarations_above(&program.statements, line);
        let above = Program { statements, warnings: Vec::new() };
        // What does not compile without the rest of the file declares nothing.
        let Ok(unit) = self.compiling(|| blitz_compiler::compile_file(&above)) else {
            return Ok(());
        };
        let unit = Rc::new(unit);
        let back = self.file.replace(file.clone());
        let declared = self.declare_hoisted(&unit, file).and_then(|()| {
            self.register_unit(&unit);
            self.hoist_classes(&unit, file, |_| {})
        });
        self.file.replace(back);
        declared
    }

    /// Runs a piece of built-in PHP and returns its value.
    pub fn evaluate_source(&self, source: &[u8]) -> Result<Value> {
        let unit = self.compile(source, PRELUDE_FILE).map_err(|e| self.compile_error(e, PRELUDE_FILE))?;
        let compiled = self.compiling(|| blitz_compiler::compile_file(&unit.program)).map_err(|m| self.not_compiled(m))?;
        let back = (self.file.replace(unit.file.clone()), self.line.get());
        let result = self
            .file_frame(Rc::new(compiled), Vars::default())
            .and_then(|frame| self.run_frame(frame));
        *self.file.borrow_mut() = back.0;
        self.line.set(back.1);
        Ok(result?.0)
    }

    /// Compiles source under the name it is given and runs it, with variables
    /// of its own.
    #[cfg(feature = "zend_test")]
    pub(crate) fn run_source(&self, source: &[u8], name: &[u8]) -> Result<()> {
        let unit = self.compile(source, name).map_err(|e| self.compile_error(e, name))?;
        let compiled = self.compiling(|| blitz_compiler::compile_file(&unit.program)).map_err(|m| self.not_compiled(m))?;
        let back = (self.file.replace(unit.file.clone()), self.line.get());
        let result = self.file_frame(Rc::new(compiled), Vars::default()).and_then(|frame| self.run_frame(frame));
        *self.file.borrow_mut() = back.0;
        self.line.set(back.1);
        result.map(drop)
    }

    /// A constant expression (a default value or constant) of class `class`.
    pub fn evaluate_constant(&self, expr: &Expr, class: Option<usize>) -> Result<Value> {
        self.constant_in(expr, class, true)
    }

    /// One of an attribute's arguments, evaluated from the attribute's own
    /// place: a trace says nothing more of where it was needed.
    pub(crate) fn evaluate_unframed(&self, expr: &Expr, class: Option<usize>) -> Result<Value> {
        self.constant_in(expr, class, false)
    }

    fn constant_in(&self, expr: &Expr, class: Option<usize>, framed: bool) -> Result<Value> {
        // A value written out needs no code. Property defaults are asked for
        // by every new object.
        match &expr.kind {
            ExprKind::Null => return Ok(Value::Null),
            ExprKind::Bool(value) => return Ok(Value::Bool(*value)),
            ExprKind::Int(value) => return Ok(Value::Int(*value)),
            ExprKind::Float(value) => return Ok(Value::Float(*value)),
            ExprKind::String(value) => return Ok(Value::str(value.clone())),
            ExprKind::Array { items, .. } if items.is_empty() => return Ok(Value::Array(Default::default())),
            _ => {}
        }
        let namespace = class.map_or_else(Default::default, |c| crate::class::namespace_of(&self.class(c).name));
        let unit = blitz_compiler::compile_expression(expr, &namespace).map_err(|m| self.not_compiled(m))?;
        let unit = Rc::new(unit);
        self.register_unit(&unit);
        let file = match class {
            Some(class) => self.class(class).file.clone(),
            None => self.file.borrow().clone(),
        };
        let back = (self.file.replace(file), self.line.get());
        let outer_scope = self.scope.replace((class, None, class));
        // A trace made while a class's constant is evaluated in the class's
        // file also says where the script needed it
        // (`EG(filename_override)`, `zend_fetch_debug_backtrace`). A bare
        // constant name is looked up without that (`zval_update_constant_ex`).
        let constant_frame = b"[constant expression]";
        let elsewhere = framed
            && class.is_some()
            && !matches!(expr.kind, ExprKind::Constant(_))
            && (back.0 != *self.file.borrow() || back.1 != expr.span.line)
            && self.stack.borrow().last().is_none_or(|entry| entry.function.as_slice() != constant_frame);
        if elsewhere {
            self.stack.borrow_mut().push(StackEntry {
                function: Rc::new(constant_frame.to_vec()),
                class: None,
                object: None,
                args: Vec::new(),
                named_args: Vec::new(),
                sensitive: None,
                secret: 0,
                file: back.0.clone(),
                line: back.1,
                internal: false,
                inlined: false,
            });
        }
        let result = self.run_frame(Frame::new(unit.main.clone(), unit.clone()));
        if elsewhere {
            self.stack.borrow_mut().pop();
        }
        let inner = self.scope.replace(outer_scope);
        drop(inner);
        *self.file.borrow_mut() = back.0;
        // An error keeps the line it was thrown at.
        if result.is_ok() {
            self.line.set(back.1);
        }
        Ok(result?.0)
    }

    /// Runs the code of the script. Its variables are the global variables.
    pub fn run_script(&self, unit: &Unit) -> Result<()> {
        self.run_returning(unit).map(drop)
    }

    /// Runs a script and gives what it returns.
    pub(crate) fn run_returning(&self, unit: &Unit) -> Result<Value> {
        *self.file.borrow_mut() = unit.file.clone();
        let compiled = self.compiling(|| blitz_compiler::compile_file(&unit.program)).map_err(|m| self.not_compiled(m))?;
        let frame = self.file_frame(Rc::new(compiled), self.globals.clone())?;
        Ok(self.run_frame(frame)?.0)
    }
}

/// The functions and classes declared in whole above `line`, in their
/// namespaces, and the `declare` statements of the file.
fn declarations_above(statements: &[Stmt], line: u32) -> Vec<Stmt> {
    let above = |statement: &Stmt| match &statement.kind {
        StmtKind::Function(_) | StmtKind::Class(_) => (statement.span.end_line < line).then(|| statement.clone()),
        StmtKind::Declare { .. } => Some(statement.clone()),
        StmtKind::Namespace { name, body } => {
            let body = body.as_ref().map(|body| declarations_above(body, line));
            Some(Stmt { kind: StmtKind::Namespace { name: name.clone(), body }, ..statement.clone() })
        }
        _ => None,
    };
    statements.iter().filter_map(above).collect()
}
