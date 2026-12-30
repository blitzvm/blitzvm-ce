//! Classes: naming them, their declarations, properties and constants,
//! `instanceof` and `clone`. What a class is and does is in `class/`.

use super::frame::{Frame, Temporary};
use crate::call::is_relative_class;
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use crate::place::Place;
use blitz_compiler::bytecode::{ClassOperand, Register};
use blitz_runtime::Value;
use std::rc::Rc;

impl Interp {
    /// `self` and `static` of the running code.
    pub(crate) fn frame_classes(&self) -> (Option<usize>, Option<usize>) {
        let (scope, _, called) = self.calling_scope();
        (scope, called)
    }

    /// The class of `X::` or `new X`, and whether the reference forwards the
    /// called class (`self`, `parent`, `static`).
    pub(super) fn class_of_operand(&self, frame: &mut Frame, class: ClassOperand) -> Result<(Rc<Class>, bool)> {
        Ok(match class {
            ClassOperand::Name(name) => {
                let name = &frame.code.names[name as usize];
                (self.named_class(self.frame_classes(), name)?, is_relative_class(&name.resolved))
            }
            ClassOperand::Value(register) => match self.read(frame, register)? {
                Value::Object(o) => (self.class_of(&o), false),
                Value::String(s) => (self.require_class(&s)?, false),
                _ => return Err(self.error("Class name must be a valid object or a string")),
            },
            ClassOperand::Anonymous(index) => {
                let decl = frame.unit.classes[index as usize].clone();
                let file = self.file.borrow().clone();
                (self.anonymous_class(&decl, &file, frame.unit.strict_types)?, false)
            }
        })
    }

    pub(super) fn declare_compiled_class(&self, frame: &mut Frame, class: u32) -> Result<()> {
        if frame.declared.contains(&class) {
            return Ok(());
        }
        let decl = frame.unit.classes[class as usize].clone();
        let file = self.file.borrow().clone();
        self.declare_class(&decl, &file, frame.unit.strict_types)?;
        Ok(())
    }

    pub(super) fn fetch_property(&self, frame: &mut Frame, dst: Register, object: Register, member: Register) -> Result<()> {
        let object = self.read(frame, object)?;
        let name = self.read_name(frame, member)?;
        let value = match &object {
            Value::Object(object) => self.read_property(object, &name)?,
            other => {
                self.warning(format!(
                    "Attempt to read property \"{}\" on {}",
                    String::from_utf8_lossy(&name),
                    other.type_name()
                ))?;
                Value::Null
            }
        };
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn quiet_property_of(&self, frame: &mut Frame, dst: Register, object: Register, member: Register) -> Result<()> {
        let object = self.read(frame, object)?;
        let name = self.read_name(frame, member)?;
        let value = match &object {
            Value::Object(object) => self.quiet_property(object, &name)?.unwrap_or_default(),
            _ => Value::Null,
        };
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn isset_property(&self, frame: &mut Frame, dst: Register, object: Register, member: Register) -> Result<()> {
        let object = self.read(frame, object)?;
        let set = match &object {
            Value::Object(object) => {
                let name = self.read_name(frame, member)?;
                self.property_isset(object, &name)?
            }
            // The name is not made a string where there is nothing to ask.
            _ => {
                self.read(frame, member)?;
                false
            }
        };
        self.store(frame, dst, Value::Bool(set));
        Ok(())
    }

    pub(super) fn empty_property(&self, frame: &mut Frame, dst: Register, object: Register, member: Register) -> Result<()> {
        let object = self.read(frame, object)?;
        let empty = match &object {
            Value::Object(object) => {
                let name = self.read_name(frame, member)?;
                self.property_is_empty(object, &name)?
            }
            // The name is not made a string where there is nothing to ask.
            _ => {
                self.read(frame, member)?;
                true
            }
        };
        self.store(frame, dst, Value::Bool(empty));
        Ok(())
    }

    pub(super) fn fetch_static_property(
        &self,
        frame: &mut Frame,
        dst: Register,
        class: ClassOperand,
        member: Register,
    ) -> Result<()> {
        let (class, _) = self.class_of_operand(frame, class)?;
        let name = self.read_name(frame, member)?;
        let value = self.static_cell_of(&class, &name, self.frame_classes().0)?.borrow().clone();
        if matches!(value, Value::Uninit) {
            return Err(self.error(format!(
                "Typed static property {}::${} must not be accessed before initialization",
                class.name_str(),
                String::from_utf8_lossy(&name)
            )));
        }
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn place_static_property(
        &self,
        frame: &mut Frame,
        dst: Register,
        class: ClassOperand,
        member: Register,
        assigned: bool,
        unset: bool,
    ) -> Result<()> {
        let (class, _) = self.class_of_operand(frame, class)?;
        let name = self.read_name(frame, member)?;
        let scope = self.frame_classes().0;
        let cell = self.static_cell_of(&class, &name, scope)?;
        // Nothing to unset in an uninitialized property, and nothing to
        // refuse (`zend_fetch_static_property_address_ex`).
        let empty = unset && matches!(*cell.borrow(), Value::Uninit);
        let cell = match empty {
            true => Value::Null.cell(),
            false => self.static_write_cell(&class, &name, scope, assigned, cell)?,
        };
        let mut place = Place::of(cell);
        place.static_property = Some((class.id, Rc::new(name.to_vec())));
        self.hold(frame, dst, Temporary::Place(Box::new(place)));
        Ok(())
    }

    /// `X::$p =& $source`
    pub(super) fn bind_static_property_of(
        &self,
        frame: &mut Frame,
        class: ClassOperand,
        member: Register,
        source: Register,
        dst: Option<Register>,
    ) -> Result<()> {
        // What a function returns by value is assigned as by `=`.
        let returned = matches!(source, Register::Temporary(_))
            && matches!(frame.temporaries[super::frame::index(source)], Temporary::Value(_));
        if returned {
            let value = self.read(frame, source)?;
            self.notice("Only variables should be assigned by reference")?;
            let (class, _) = self.class_of_operand(frame, class)?;
            let name = self.read_name(frame, member)?;
            let cell = self.static_cell_of(&class, &name, self.frame_classes().0)?;
            self.check_static_bind(&class, &name, self.frame_classes().0)?;
            let written = self.typed_reference_value(&cell, value)?;
            let old = cell.replace(written.clone());
            drop(old);
            if let Some(dst) = dst {
                self.store(frame, dst, written);
            }
            return Ok(());
        }
        let cell = match source {
            Register::Variable(i) => self.reference(frame, i as usize),
            Register::Temporary(_) => self.reference_of(frame, source)?,
        };
        let (class, _) = self.class_of_operand(frame, class)?;
        let name = self.read_name(frame, member)?;
        self.static_cell_of(&class, &name, self.frame_classes().0)?;
        self.check_static_bind(&class, &name, self.frame_classes().0)?;
        if let Some(info) = class.properties.get(name.as_slice())
            && info.type_.is_some()
        {
            let value = cell.borrow().clone();
            let converted = self.typed_value(info, value.clone())?;
            // A reference that other properties hold keeps its value.
            if value.type_name() != converted.type_name() {
                self.check_still_compatible(&cell, &value, info)?;
            }
            *cell.borrow_mut() = converted;
            self.constrain_reference(&cell, info, None);
        }
        // Classes inheriting a static property share it, and are all bound anew.
        let old = class.statics.borrow().get(name.as_slice()).cloned();
        if let Some(old) = old {
            if let Some(info) = class.properties.get(name.as_slice())
                && !Rc::ptr_eq(&old, &cell)
            {
                self.release_static_reference(&old, info);
            }
            let classes = self.classes.borrow().clone();
            for other in classes {
                let shares = other.statics.borrow().get(name.as_slice()).is_some_and(|c| Rc::ptr_eq(c, &old));
                if shares {
                    other.statics.borrow_mut().insert(name.to_vec(), cell.clone());
                }
            }
        }
        // Read after the destructor of what was there before, which may
        // write through the new reference.
        if let Some(dst) = dst {
            self.run_destructors()?;
            let value = cell.borrow().clone();
            self.store(frame, dst, value);
        }
        Ok(())
    }

    /// For `??`, `isset` and `empty`: a missing or hidden property is null.
    pub(super) fn quiet_static_property(
        &self,
        frame: &mut Frame,
        dst: Register,
        class: ClassOperand,
        member: Register,
    ) -> Result<()> {
        let (class, _) = self.class_of_operand(frame, class)?;
        let name = self.read_name(frame, member)?;
        let value = match self.static_cell_of(&class, &name, self.frame_classes().0) {
            Ok(cell) => cell.borrow().clone(),
            // The Error for a property that cannot be read is dropped.
            Err(crate::control::Unwind::Throw(_)) => Value::Null,
            Err(other) => return Err(other),
        };
        let value = if matches!(value, Value::Uninit) { Value::Null } else { value };
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn fetch_class_constant(
        &self,
        frame: &mut Frame,
        dst: Register,
        class: ClassOperand,
        member: Register,
        constant: bool,
        computed: bool,
    ) -> Result<()> {
        let written = match class {
            ClassOperand::Name(name) if constant => Some(frame.code.names[name as usize].resolved.clone()),
            _ => None,
        };
        let (class, _) = self.class_of_operand(frame, class)?;
        // A name that is worked out has to be a string, and may turn out to be
        // `class` (`ZEND_FETCH_CLASS_CONSTANT`).
        let name = if !computed {
            self.read_name(frame, member)?
        } else {
            let name = match self.read(frame, member)? {
                Value::String(name) => name,
                other => {
                    let kind = if matches!(other, Value::Object(_)) { "object".into() } else { other.type_name() };
                    return Err(self.type_error(format!("Cannot use value of type {kind} as class constant name")));
                }
            };
            if name.eq_ignore_ascii_case(b"class") {
                self.store(frame, dst, Value::String(class.name.clone()));
                return Ok(());
            }
            name
        };
        // A constant expression that reaches a constant it is already
        // evaluating through another has no value.
        let referenced = class.constants.get(&*name).filter(|_| constant).cloned();
        if let Some(info) = &referenced
            && info.referenced.replace(true)
        {
            return Err(self.error(format!(
                "Cannot declare self-referencing constant {}::{}",
                written.clone().map_or_else(|| class.name_str().to_string(), |w| String::from_utf8_lossy(&w).into_owned()),
                String::from_utf8_lossy(&name)
            )));
        }
        // A constant expression's error names the class as it is written.
        let value = match &written {
            Some(written) if !class.constants.contains_key(&*name) => Err(self.error(format!(
                "Undefined constant {}::{}",
                String::from_utf8_lossy(written),
                String::from_utf8_lossy(&name)
            ))),
            _ => self.visible_class_constant(&class, &name, self.frame_classes().0),
        };
        if let Some(info) = &referenced {
            info.referenced.set(false);
        }
        let value = value?;
        self.store(frame, dst, value);
        Ok(())
    }

    /// `X::class`: a written name needs no class to exist.
    pub(super) fn fetch_class_name(&self, frame: &mut Frame, dst: Register, class: ClassOperand, constant: bool) -> Result<()> {
        let name = match class {
            ClassOperand::Name(name) if constant && self.frame_classes().0.is_none() && is_relative_class(&frame.code.names[name as usize].resolved) => {
                return Err(self.error("Cannot use \"self\" when no class scope is active"));
            }
            ClassOperand::Name(name) => {
                Value::str(self.class_ref_name(self.frame_classes(), &frame.code.names[name as usize])?)
            }
            ClassOperand::Value(register) => match self.read(frame, register)? {
                Value::Object(o) => Value::String(o.class_name()),
                other => return Err(self.type_error(format!("Cannot use \"::class\" on {}", other.type_name()))),
            },
            ClassOperand::Anonymous(_) => Value::Null,
        };
        self.store(frame, dst, name);
        Ok(())
    }

    /// `instanceof` does not load classes.
    pub(super) fn instance_of_operand(
        &self,
        frame: &mut Frame,
        dst: Register,
        value: Register,
        class: ClassOperand,
    ) -> Result<()> {
        let value = self.read(frame, value)?;
        let id = match class {
            ClassOperand::Name(name) => {
                let written = &frame.code.names[name as usize];
                let classes = self.frame_classes();
                let name = match is_relative_class(&written.resolved) {
                    true => self.named_class(classes, written)?.name.to_vec(),
                    false => written.resolved.clone(),
                };
                self.find_class(&name).map(|c| c.id)
            }
            ClassOperand::Value(register) => match self.read(frame, register)? {
                Value::Object(o) => Some(o.class_id()),
                Value::String(s) => self.find_class(&s).map(|c| c.id),
                _ => return Err(self.error("Class name must be a valid object or a string")),
            },
            ClassOperand::Anonymous(_) => None,
        };
        let result = match (&value, id) {
            (Value::Object(o), Some(id)) => self.class_of(o).is_a(id),
            _ => false,
        };
        self.store(frame, dst, Value::Bool(result));
        Ok(())
    }

    pub(super) fn clone_instruction(
        &self,
        frame: &mut Frame,
        dst: Register,
        object: Register,
        with: Option<Register>,
    ) -> Result<()> {
        let object = self.read(frame, object)?;
        let changes = match with {
            Some(with) => Some(self.read(frame, with)?),
            None => None,
        };
        let copy = self.clone_value(object, changes, self.frame_classes().0)?;
        self.store(frame, dst, copy);
        Ok(())
    }

}
