//! Variables by name, for code that only knows the name when it runs: `$$x`,
//! `include`, `eval`, `compact` and `extract`. A frame's named variables
//! are its registers and, for the others, its table `vars`; in the script's
//! own scope that table is the global variables.

use super::frame::{Frame, Temporary, Variable};
use crate::control::Result;
use crate::frame::Vars;
use crate::interp::Interp;
use crate::place::Place;
use blitz_compiler::bytecode::Register;
use blitz_runtime::{Array, Cell, Key, Slot, Value};
use std::rc::Rc;

impl Interp {
    /// `$GLOBALS` read as a whole is a copy of the global variables.
    pub fn globals_copy(&self) -> Value {
        let mut array = Array::new();
        for (name, cell) in self.globals.borrow().iter() {
            if matches!(*cell.borrow(), Value::Uninit) {
                continue;
            }
            array.set_slot(Key::from_bytes(name), Slot::Value(cell.borrow().clone()));
        }
        Value::array(array)
    }

    pub(super) fn is_global_scope(&self, frame: &Frame) -> bool {
        Rc::ptr_eq(&frame.vars, &self.globals)
    }

    /// Makes the registers of the script's own code follow the global table
    /// after `$GLOBALS` bound or unset a name.
    pub(super) fn take_up_globals(&self, frame: &mut Frame) {
        frame.globals_seen = self.globals_changes.get();
        for (index, name) in frame.code.variables.iter().enumerate() {
            let cell = self.globals.borrow().get(name).cloned();
            let new = match (&frame.variables[index], cell) {
                (Variable::Reference(held), Some(cell)) if Rc::ptr_eq(held, &cell) => continue,
                (Variable::Value(_), None) => continue,
                (_, Some(cell)) => Variable::Reference(cell),
                (_, None) => Variable::Value(Value::Uninit),
            };
            let old = std::mem::replace(&mut frame.variables[index], new);
            drop(old);
        }
    }

    /// Makes the registers follow the table an included file shared, where
    /// the file unset a name and so left it new storage.
    pub(super) fn take_up_included(&self, frame: &mut Frame) {
        for (index, name) in frame.code.variables.iter().enumerate() {
            let Some(cell) = frame.vars.borrow().get(name).cloned() else { continue };
            if matches!(&frame.variables[index], Variable::Reference(held) if Rc::ptr_eq(held, &cell)) {
                continue;
            }
            let old = std::mem::replace(&mut frame.variables[index], Variable::Reference(cell));
            drop(old);
        }
    }

    /// `$_SERVER` and the like name the global variables in every scope.
    pub(super) fn bind_superglobals(&self, frame: &mut Frame) {
        const NAMES: [&[u8]; 8] =
            [b"_SERVER", b"_ENV", b"_GET", b"_POST", b"_COOKIE", b"_FILES", b"_REQUEST", b"_SESSION"];
        for (index, name) in frame.code.variables.iter().enumerate() {
            if NAMES.contains(&name.as_slice())
                && let Some(cell) = self.globals.borrow().get(name)
            {
                frame.variables[index] = Variable::Reference(cell.clone());
            }
        }
    }

    /// The storage of a variable register, which stays as unwritten as it was.
    fn share(&self, frame: &mut Frame, index: usize) -> Cell {
        if let Variable::Reference(cell) = &frame.variables[index] {
            return cell.clone();
        }
        let cell = self.quietly(frame, index).cell();
        frame.variables[index] = Variable::Reference(cell.clone());
        cell
    }

    /// The table with every variable of the scope in it.
    pub(super) fn scope_table(&self, frame: &mut Frame) -> Vars {
        for index in 0..frame.variables.len() {
            let name = &frame.code.variables[index];
            if !frame.vars.borrow().contains_key(name) {
                let name = name.clone();
                let cell = self.share(frame, index);
                frame.vars.borrow_mut().insert(name, cell);
            }
        }
        frame.vars.clone()
    }

    /// The storage of a variable, if the scope knows the name.
    fn named_cell(&self, frame: &mut Frame, name: &[u8]) -> Option<Cell> {
        match frame.code.variables.iter().position(|v| v == name) {
            Some(index) => Some(self.share(frame, index)),
            None => frame.vars.borrow().get(name).cloned(),
        }
    }

    fn named_cell_or_new(&self, frame: &mut Frame, name: &[u8]) -> Cell {
        let cell = match self.named_cell(frame, name) {
            Some(cell) => cell,
            None => {
                let cell = Value::Null.cell();
                frame.vars.borrow_mut().insert(name.to_vec(), cell.clone());
                cell
            }
        };
        if matches!(*cell.borrow(), Value::Uninit) {
            *cell.borrow_mut() = Value::Null;
        }
        cell
    }

    fn named_value(&self, frame: &mut Frame, name: &[u8]) -> Option<Value> {
        if name == b"this" {
            return self.calling_scope().1.map(Value::Object);
        }
        if name == b"GLOBALS" {
            return Some(self.globals_copy());
        }
        let value = self.named_cell(frame, name)?.borrow().clone();
        Some(value).filter(|v| !matches!(v, Value::Uninit))
    }

    /// `$$name`
    pub(super) fn fetch_variable(&self, frame: &mut Frame, dst: Register, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        let value = match self.named_value(frame, &name) {
            Some(value) => value,
            None => {
                self.warning(format!("Undefined variable ${}", String::from_utf8_lossy(&name)))?;
                Value::Null
            }
        };
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn quiet_named(&self, frame: &mut Frame, dst: Register, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        let value = self.named_value(frame, &name).unwrap_or_default();
        self.store(frame, dst, value);
        Ok(())
    }

    /// `updated` for a place that is read first (`BP_VAR_RW`), which warns of
    /// a variable that has no value.
    pub(super) fn place_variable(&self, frame: &mut Frame, dst: Register, name: Register, updated: bool) -> Result<()> {
        let name = self.read_name(frame, name)?;
        if name.as_slice() == b"this" {
            return Err(self.error("Cannot re-assign $this"));
        }
        if updated && self.named_cell(frame, &name).is_none_or(|cell| matches!(*cell.borrow(), Value::Uninit)) {
            self.warning(format!("Undefined variable ${}", String::from_utf8_lossy(&name)))?;
        }
        let cell = self.named_cell_or_new(frame, &name);
        self.hold(frame, dst, Temporary::Place(Box::new(Place::of(cell))));
        Ok(())
    }

    /// `global $$name`
    pub(super) fn bind_global_named(&self, frame: &mut Frame, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        match frame.code.variables.iter().position(|v| *v == *name) {
            Some(index) => self.bind_global(frame, Register::Variable(index as u32)),
            None => {
                self.referenced_globals.borrow_mut().insert(name.to_vec());
                let cell = self.global(&name);
                if matches!(*cell.borrow(), Value::Uninit) {
                    *cell.borrow_mut() = Value::Null;
                }
                let old = frame.vars.borrow_mut().insert(name.to_vec(), cell);
                drop(old);
            }
        }
        Ok(())
    }

    pub(super) fn unset_named(&self, frame: &mut Frame, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        match frame.code.variables.iter().position(|v| *v == *name) {
            Some(index) => self.unset_variable(frame, Register::Variable(index as u32)),
            None => {
                let old = frame.vars.borrow_mut().shift_remove(&*name);
                drop(old);
            }
        }
        Ok(())
    }
}
