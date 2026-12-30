//! Reading, assigning and binding variables.

use super::frame::{Frame, Temporary, Variable, index};
use crate::control::Result;
use crate::interp::Interp;
use crate::place::{Place, Step};
use blitz_compiler::bytecode::Register;
use blitz_runtime::{Key, Slot, Value};
use blitz_syntax::ast::BinaryOp;
use std::rc::Rc;

impl Interp {
    pub(super) fn copy(&self, frame: &mut Frame, dst: Register, source: Register) -> Result<()> {
        let value = self.read(frame, source)?;
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn load_this(&self, frame: &mut Frame, dst: Register) -> Result<()> {
        let Some(this) = self.calling_scope().1 else {
            return Err(self.error("Using $this when not in object context"));
        };
        self.store(frame, dst, Value::Object(this));
        Ok(())
    }

    pub(super) fn quiet_this(&self, frame: &mut Frame, dst: Register) {
        let this = self.calling_scope().1;
        self.store(frame, dst, this.map_or(Value::Null, Value::Object));
    }

    pub(super) fn reference_this(&self, frame: &mut Frame, dst: Register) -> Result<()> {
        self.load_this(frame, dst)?;
        let value = self.read(frame, dst)?;
        self.hold(frame, dst, Temporary::Reference(value.cell()));
        Ok(())
    }

    pub(super) fn compound_assign_to(
        &self,
        frame: &mut Frame,
        operator: BinaryOp,
        target: Register,
        value: Register,
        dst: Option<Register>,
    ) -> Result<()> {
        let right = self.read(frame, value)?;
        self.refuse_string_offset(frame, target, "Cannot use assign-op operators with string offsets")?;
        let (current, place) = self.read_target(frame, target)?;
        if let (Value::Null, Some(place)) = (&current, &place) {
            self.check_assigned_holder(place)?;
        }
        let abandoned = place.as_ref().is_some_and(|place| place.abandoned);
        let result = match (operator, current, place) {
            (BinaryOp::Concat, Value::String(text), None) => self.append(frame, target, text, &right)?,
            (BinaryOp::Concat, Value::String(text), Some(place))
                if !abandoned && matches!(right, Value::String(_) | Value::Int(_)) =>
            {
                let result = self.append_to_place(&place, text, &right)?;
                self.write_place(&place, result.clone())?;
                result
            }
            (_, current, place) => {
                // `$a .= $a` turns the value into text once.
                let (current, right) = match operator == BinaryOp::Concat && target == value {
                    true => {
                        let text = Value::String(self.to_string(&current)?);
                        (text.clone(), text)
                    }
                    false => (current, right),
                };
                let result = self.arithmetic(operator, current, right)?;
                // An error handler may have unset the global: the variable
                // then lets go of its old storage before it is written.
                if frame.globals_seen != self.globals_changes.get() && self.is_global_scope(frame) {
                    self.take_up_globals(frame);
                }
                let result = match &place {
                    Some(place) => self.compound_result(place, result)?,
                    None => result,
                };
                // A typed property may convert what it is given, and the
                // operation is worth what it then holds.
                let mut stored = None;
                match place {
                    Some(place) => {
                        self.write_place(&place, result.clone())?;
                        if !place.abandoned && self.place_is_typed_property(&place)? {
                            stored = self.peek_place(&place)?;
                        }
                    }
                    None => self.write_back(frame, target, None, result.clone())?,
                }
                match target {
                    // A reference a typed property holds may have converted
                    // the value.
                    Register::Variable(i) => match &frame.variables[i as usize] {
                        Variable::Reference(cell) if self.is_typed_reference(cell) => cell.borrow().clone(),
                        _ => result,
                    },
                    Register::Temporary(_) if abandoned => Value::Null,
                    Register::Temporary(_) => stored.unwrap_or(result),
                }
            }
        };
        if let Some(dst) = dst {
            self.store(frame, dst, result);
        }
        Ok(())
    }

    /// Nothing is done in place to a byte of a string: the offset is looked
    /// at and then refused (`zend_binary_assign_op_dim_slow`).
    fn refuse_string_offset(&self, frame: &Frame, target: Register, message: &str) -> Result<()> {
        if let Register::Variable(_) = target {
            return Ok(());
        }
        let Temporary::Place(place) = &frame.temporaries[index(target)] else {
            return Ok(());
        };
        let Some((step @ (Step::Index(_) | Step::Append), before)) = place.steps.split_last() else {
            return Ok(());
        };
        // Only looked at: the read after gives the warnings of the keys.
        let mut container = place.root.borrow().clone();
        for step in before {
            let found = match (&container, step) {
                (Value::Array(array), Step::Index(Value::Int(key))) => array.get(&blitz_runtime::Key::Int(*key)),
                (Value::Array(array), Step::Index(Value::String(key))) => {
                    array.get(&blitz_runtime::Key::from_str_value(key))
                }
                _ => None,
            };
            let Some(found) = found else { return Ok(()) };
            container = found;
        }
        if !matches!(container, Value::String(_)) {
            return Ok(());
        }
        match step {
            Step::Index(key) => {
                self.string_offset(key)?;
                Err(self.error(message))
            }
            _ => Err(self.error("[] operator not supported for strings")),
        }
    }

    /// `$a->p op= value` needs an object, which is said before the operation
    /// is tried on what the read gave.
    fn check_assigned_holder(&self, place: &Place) -> Result<()> {
        let Some((Step::Property(name), before)) = place.steps.split_last() else {
            return Ok(());
        };
        match self.stored_value(place.root.borrow().clone(), before) {
            Some(Value::Object(_)) | None => Ok(()),
            Some(holder) => Err(self.error(format!(
                "Attempt to assign property \"{}\" on {}",
                String::from_utf8_lossy(name),
                holder.type_name()
            ))),
        }
    }

    /// `.=` on a string variable. The variable lets go of the string first, so
    /// that building a long one in a loop does not copy it each time.
    fn append(&self, frame: &mut Frame, target: Register, mut text: Rc<Vec<u8>>, tail: &Value) -> Result<Value> {
        let tail = self.to_string(tail)?;
        self.check_string_growth(tail.len())?;
        self.store(frame, target, Value::Null);
        Rc::make_mut(&mut text).extend_from_slice(&tail);
        let result = Value::String(text);
        self.store(frame, target, result.clone());
        Ok(result)
    }

    /// `.=` on an element or a property, which lets go of the string first
    /// for the same reason. Where it cannot (a hook, `ArrayAccess`), the
    /// string is copied.
    fn append_to_place(&self, place: &Place, mut text: Rc<Vec<u8>>, tail: &Value) -> Result<Value> {
        let tail = self.to_string(tail)?;
        self.check_string_growth(tail.len())?;
        if let Ok(mut root) = place.root.try_borrow_mut() {
            self.let_go_of_string(&mut root, &place.steps, &text);
        }
        Rc::make_mut(&mut text).extend_from_slice(&tail);
        Ok(Value::String(text))
    }

    /// Puts null where the steps from `value` end at `text` itself, stored
    /// plainly: nothing of the program runs on the way.
    fn let_go_of_string(&self, value: &mut Value, steps: &[Step], text: &Rc<Vec<u8>>) {
        let Some((step, rest)) = steps.split_first() else {
            if matches!(value, Value::String(held) if Rc::ptr_eq(held, text)) {
                *value = Value::Null;
            }
            return;
        };
        let inside = |slot: &mut Slot| match slot {
            Slot::Value(inner) => self.let_go_of_string(inner, rest, text),
            Slot::Ref(cell) => {
                if let Ok(mut inner) = cell.try_borrow_mut() {
                    self.let_go_of_string(&mut inner, rest, text);
                }
            }
        };
        match (value, step) {
            (Value::Array(array), Step::Index(key @ (Value::Int(_) | Value::String(_)))) => {
                let key = match key {
                    Value::String(name) => Key::from_str_value(name),
                    key => Key::Int(blitz_runtime::convert::to_int(key)),
                };
                if array.contains_key(&key)
                    && let Some(slot) = Rc::make_mut(array).get_slot_mut(&key)
                {
                    inside(slot);
                }
            }
            (Value::Object(object), Step::Property(name)) => {
                if let Some(key) = self.plainly_stored_property(object, name)
                    && let Some(slot) = object.props.borrow_mut().get_slot_mut(&key)
                {
                    inside(slot);
                }
            }
            _ => {}
        }
    }

    pub(super) fn step_target(
        &self,
        frame: &mut Frame,
        target: Register,
        up: bool,
        post: bool,
        dst: Option<Register>,
    ) -> Result<()> {
        if self.step_offset(frame, target, up, post, dst)? {
            return Ok(());
        }
        self.refuse_string_offset(frame, target, "Cannot increment/decrement string offsets")?;
        let (current, place) = self.read_target(frame, target)?;
        if let Some(place) = &place {
            self.check_stepped_holder(place)?;
        }
        let next = match self.stepped(current.clone(), up) {
            Ok(next) => next,
            Err(error) => {
                if let Some(place) = place {
                    self.after_failed_step(&place, current)?;
                }
                return Err(error);
            }
        };
        if matches!((&current, &next), (Value::Int(_), Value::Float(_)))
            && let Register::Variable(i) = target
            && let Variable::Reference(cell) = &frame.variables[i as usize]
        {
            self.check_step_past_int(cell, up)?;
        }
        if matches!((&current, &next), (Value::Int(_), Value::Float(_)))
            && let Some(place) = &place
        {
            self.check_property_step_past_int(place, up)?;
        }
        if let Some(dst) = dst {
            self.store(frame, dst, if post { current } else { next.clone() });
        }
        self.write_back(frame, target, place, next)
    }

    /// `global $name`
    pub(super) fn bind_global(&self, frame: &mut Frame, variable: Register) {
        let i = index(variable);
        self.referenced_globals.borrow_mut().insert(frame.code.variables[i].clone());
        let cell = self.global(&frame.code.variables[i]);
        if matches!(*cell.borrow(), Value::Uninit) {
            *cell.borrow_mut() = Value::Null;
        }
        self.bind_variable(frame, i, cell);
    }

    /// Binds a `static` variable that was initialised before and jumps past
    /// the initial value.
    pub(super) fn bind_static(&self, frame: &mut Frame, variable: Register, to: u32) {
        let i = index(variable);
        let cell = match &frame.function {
            Some(function) => function.statics.borrow().get(&frame.code.variables[i]).cloned(),
            None => frame.file_statics.iter().find(|(at, _)| *at == i).map(|(_, cell)| cell.clone()),
        };
        if let Some(cell) = cell {
            self.bind_variable(frame, i, cell);
            frame.position = to as usize;
        }
    }

    pub(super) fn init_static(&self, frame: &mut Frame, variable: Register, value: Register) -> Result<()> {
        let value = self.read(frame, value)?;
        let i = index(variable);
        let cell = match &frame.function {
            // The initializer may have called the function, which initialised
            // the variable first: that value stays.
            Some(function) => {
                let mut statics = function.statics.borrow_mut();
                statics.entry(frame.code.variables[i].clone()).or_insert_with(|| value.cell()).clone()
            }
            // In `eval`ed or included code the variable may be the caller's,
            // which holds on to its storage: that is where the value goes.
            None => {
                let held = frame.vars.borrow().get(&frame.code.variables[i]).cloned();
                let cell = match held {
                    Some(cell) => {
                        drop(cell.replace(value));
                        cell
                    }
                    None => {
                        let cell = value.cell();
                        frame.vars.borrow_mut().insert(frame.code.variables[i].clone(), cell.clone());
                        cell
                    }
                };
                frame.file_statics.push((i, cell.clone()));
                cell
            }
        };
        self.bind_variable(frame, i, cell);
        Ok(())
    }

    pub(super) fn unset_variable(&self, frame: &mut Frame, variable: Register) {
        let i = index(variable);
        if self.is_global_scope(frame) {
            self.bind_variable(frame, i, Value::Uninit.cell());
            // The script that included this file lets go of the old storage too.
            self.globals_changes.set(self.globals_changes.get() + 1);
            frame.globals_seen = self.globals_changes.get();
            return;
        }
        // Included code shares the table of the frame that included it, which
        // finds the empty storage when the file has run.
        if frame.included {
            let cell = Value::Uninit.cell();
            let entry = frame.vars.borrow_mut().insert(frame.code.variables[i].clone(), cell.clone());
            drop(entry);
            self.bind_variable(frame, i, cell);
            return;
        }
        let entry = frame.vars.borrow_mut().shift_remove(&frame.code.variables[i]);
        drop(entry);
        let old = std::mem::replace(&mut frame.variables[i], Variable::Value(Value::Uninit));
        drop(old);
    }

    pub(super) fn unset_global(&self, frame: &mut Frame, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        // The name keeps its place without a value, so that the script's own
        // variable of the name is still the global one when it is set again.
        let old = self.globals.borrow_mut().get_mut(&*name).map(|cell| std::mem::replace(cell, Value::Uninit.cell()));
        drop(old);
        self.globals_changes.set(self.globals_changes.get() + 1);
        if self.is_global_scope(frame) {
            self.take_up_globals(frame);
        }
        Ok(())
    }

    pub(super) fn isset_variable(&self, frame: &mut Frame, dst: Register, variable: Register) {
        let value = self.quietly(frame, index(variable));
        let set = !matches!(value, Value::Uninit | Value::Null);
        self.store(frame, dst, Value::Bool(set));
    }

    pub(super) fn quiet_variable_value(&self, frame: &mut Frame, dst: Register, variable: Register) {
        let value = match self.quietly(frame, index(variable)) {
            Value::Uninit => Value::Null,
            value => value,
        };
        self.store(frame, dst, value);
    }

    pub(super) fn fetch_global(&self, frame: &mut Frame, dst: Register, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        let value = self.global_value(&name);
        let value = match value {
            Some(value) => value,
            None => {
                self.warning(format!("Undefined global variable ${}", String::from_utf8_lossy(&name)))?;
                Value::Null
            }
        };
        self.store(frame, dst, value);
        Ok(())
    }

    pub(crate) fn global_value(&self, name: &[u8]) -> Option<Value> {
        let value = self.globals.borrow().get(name).map(|cell| cell.borrow().clone());
        value.filter(|v| !matches!(v, Value::Uninit))
    }

    pub(super) fn quiet_global(&self, frame: &mut Frame, dst: Register, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        let value = self.global_value(&name).unwrap_or_default();
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn fetch_globals(&self, frame: &mut Frame, dst: Register) {
        let value = self.globals_copy();
        self.store(frame, dst, value);
    }

    pub(super) fn fetch_constant(&self, frame: &mut Frame, dst: Register, name: u32) -> Result<()> {
        let value = self.read_constant(&frame.code.names[name as usize])?;
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn declare_constant_to(
        &self,
        frame: &mut Frame,
        name: u32,
        value: Register,
        attributes: Option<u32>,
    ) -> Result<()> {
        let value = self.read(frame, value)?;
        let Value::String(name) = frame.code.constants[name as usize].clone() else {
            return Ok(());
        };
        let code = frame.code.clone();
        let attributes = attributes.map_or(&[][..], |i| code.attribute_lists[i as usize].as_slice());
        self.define_user_constant(&name, value, attributes)
    }
}
