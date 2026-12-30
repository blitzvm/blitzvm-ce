//! Compiled code: of files, and of functions when they are first called.

use crate::call::Function;
use crate::control::Result;
use crate::interp::Interp;
use blitz_compiler::bytecode;
use blitz_compiler::Unsupported;
use std::rc::Rc;

/// A compiled function and the file it came from.
#[derive(Clone)]
pub struct CompiledCode {
    pub function: Rc<bytecode::Function>,
    pub unit: Rc<bytecode::Unit>,
}

impl Interp {
    /// Makes the functions and methods of a unit known by their declarations.
    pub(super) fn register_unit(&self, unit: &Rc<bytecode::Unit>) {
        let mut compiled = self.compiled.borrow_mut();
        for function in unit.functions.iter().chain(&unit.methods) {
            if let Some(decl) = &function.decl {
                let code = CompiledCode { function: function.clone(), unit: unit.clone() };
                compiled.insert(Rc::as_ptr(decl) as usize, code);
            }
        }
    }

    /// The code of a function, method or closure. One that was not part of a
    /// compiled file is compiled now.
    pub(crate) fn code_of(&self, function: &Function) -> Result<CompiledCode> {
        let key = Rc::as_ptr(&function.decl) as usize;
        if let Some(code) = self.compiled.borrow().get(&key) {
            return Ok(code.clone());
        }
        let unit = blitz_compiler::compile_function(&function.decl, &function.namespace, function.strict)
            .map_err(|missing| self.not_compiled(missing))?;
        let unit = Rc::new(unit);
        self.register_unit(&unit);
        let code = CompiledCode { function: unit.functions[0].clone(), unit: unit.clone() };
        self.compiled.borrow_mut().insert(key, code.clone());
        Ok(code)
    }

    pub(crate) fn not_compiled(&self, missing: Unsupported) -> crate::control::Unwind {
        self.line.set(missing.line);
        self.fatal(format!("The machine cannot yet run {}", missing.what))
    }
}
