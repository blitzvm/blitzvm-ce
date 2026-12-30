//! `X::$property` and `X::CONSTANT`.

use super::{Class, ConstantState, PropertyInfo};
use blitz_syntax::ast::Expr;
use crate::call::visibility_word;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Cell, Value};
use blitz_syntax::ast::Visibility;
use std::rc::Rc;

impl Interp {
    pub fn static_cell_of(&self, class: &Rc<Class>, name: &[u8], scope: Option<usize>) -> Result<Cell> {
        let undeclared = || {
            self.error(format!(
                "Access to undeclared static property {}::${}",
                class.name_str(),
                String::from_utf8_lossy(name)
            ))
        };
        let Some(info) = class.properties.get(name) else {
            return Err(undeclared());
        };
        let visible = match info.visibility {
            Visibility::Public => true,
            Visibility::Private => scope == Some(info.class_id),
            Visibility::Protected => scope.is_some_and(|s| self.related(s, self.prototype_class(info))),
        };
        if !visible {
            return Err(self.error(format!(
                "Cannot access {} property {}::${}",
                visibility_word(info.visibility),
                class.name_str(),
                String::from_utf8_lossy(name)
            )));
        }
        // Who may not see it is told that first, static or not
        // (zend_std_get_static_property_with_info).
        if !info.is_static {
            return Err(undeclared());
        }
        if class.kind == blitz_syntax::ast::ClassKind::Trait {
            self.deprecated(format!(
                "Accessing static trait property {}::${} is deprecated, it should only be accessed on a class using the trait",
                class.name_str(),
                String::from_utf8_lossy(name)
            ))?;
        }
        if !class.constants_evaluated.get() && !class.internal {
            self.update_static_constants(class)?;
        }
        let cell = self.static_storage(class, name, info)?;
        self.constrain_reference(&cell, info, None);
        Ok(cell)
    }

    /// The storage of a static property, its default evaluated the first
    /// time, in the declaring class's table so that subclasses share it.
    fn static_storage(&self, class: &Rc<Class>, name: &[u8], info: &PropertyInfo) -> Result<Cell> {
        let existing = class.statics.borrow().get(name).cloned();
        if let Some(cell) = existing {
            return Ok(cell);
        }
        let owner = self.class(info.class_id);
        let shared = owner.statics.borrow().get(name).cloned();
        let cell = match shared {
            Some(cell) => cell,
            None => {
                let value = match &info.default {
                    Some(default) => self.property_default_value(info, default)?,
                    None => Value::Null,
                };
                let cell = value.cell();
                owner.statics.borrow_mut().insert(name.to_vec(), cell.clone());
                cell
            }
        };
        class.statics.borrow_mut().insert(name.to_vec(), cell.clone());
        Ok(cell)
    }

    /// The first use of a static property evaluates everything the class
    /// declares with an expression (zend_update_class_constants).
    fn update_static_constants(&self, class: &Rc<Class>) -> Result<()> {
        for info in class.properties.values().filter(|info| !info.is_static) {
            if let Some(default) = &info.default
                && !self.class(info.class_id).internal
            {
                self.property_default_value(info, default)?;
            }
        }
        self.evaluate_class_constants(class)
    }

    /// Whether a constant or a property default the class has, its own or
    /// inherited, is more than a value written out.
    fn needs_evaluating(&self, class: &Class) -> bool {
        let written = |e: &Expr| crate::ext::reflection::export::is_literal(e);
        class.constants.values().any(|info| {
            matches!(&*info.state.borrow(), ConstantState::Pending(e) if !written(e)) && !self.class(info.class_id).internal
        }) || class.properties.values().any(|info| {
            info.default.as_ref().is_some_and(|e| !written(e)) && !self.class(info.class_id).internal
        })
    }

    /// The constants and static defaults of a class, parents first.
    pub(super) fn evaluate_class_constants(&self, class: &Rc<Class>) -> Result<()> {
        if class.constants_evaluated.get() {
            return Ok(());
        }
        // A class with nothing left to work out leaves its parents alone,
        // though one of them may name something missing.
        if !self.needs_evaluating(class) {
            class.constants_evaluated.set(true);
            return Ok(());
        }
        if let Some(parent) = &class.parent {
            self.evaluate_class_constants(parent)?;
        }
        for (name, info) in &class.constants {
            // Those of built-in classes are ready, and deprecated ones must
            // not be read unasked.
            if matches!(*info.state.borrow(), ConstantState::Pending(_)) && !self.class(info.class_id).internal {
                self.class_constant(class, name)?;
            }
        }
        for (name, info) in &class.properties {
            if info.is_static && !self.class(info.class_id).internal {
                self.static_storage(class, name, info)?;
            }
        }
        class.constants_evaluated.set(true);
        Ok(())
    }

    /// `private(set)` and `protected(set)` also hold for static properties.
    /// Gives the storage a write to the property in `cell` goes to;
    /// `assigned` when `=` writes the property itself
    /// (`zend_fetch_static_property_address`).
    pub(crate) fn static_write_cell(
        &self,
        class: &Rc<Class>,
        name: &[u8],
        scope: Option<usize>,
        assigned: bool,
        cell: Cell,
    ) -> Result<Cell> {
        let Some(info) = class.properties.get(name) else { return Ok(cell) };
        if info.set_visibility == info.visibility || self.may_set(info, scope) {
            return Ok(cell);
        }
        if assigned {
            self.check_set_visibility(info, name, scope)?;
        }
        // The object a property holds can still be changed: it is given by
        // value, away from the property.
        let held = cell.borrow().clone();
        if let Value::Object(object) = held {
            return Ok(Value::Object(object).cell());
        }
        self.check_indirect_set(info, name, scope)?;
        Ok(cell)
    }

    /// `class::$name = &...` changes the property indirectly.
    pub(crate) fn check_static_bind(&self, class: &Rc<Class>, name: &[u8], scope: Option<usize>) -> Result<()> {
        match class.properties.get(name) {
            Some(info) if info.set_visibility != info.visibility => self.check_indirect_set(info, name, scope),
            _ => Ok(()),
        }
    }

    /// `class::name` as code in the class `scope` may read it.
    pub(crate) fn visible_class_constant(&self, class: &Rc<Class>, name: &[u8], scope: Option<usize>) -> Result<Value> {
        if let Some(info) = class.constants.get(name)
            && !self.constant_visible(info, scope)
        {
            return Err(self.error(format!(
                "Cannot access {} constant {}::{}",
                visibility_word(info.visibility),
                class.name_str(),
                String::from_utf8_lossy(name)
            )));
        }
        if class.kind == blitz_syntax::ast::ClassKind::Trait {
            return Err(self.error(format!(
                "Cannot access trait constant {}::{} directly",
                class.name_str(),
                String::from_utf8_lossy(name)
            )));
        }
        if let Some(info) = class.constants.get(name) {
            self.check_deprecated_class_constant(info)?;
        }
        self.class_constant(class, name)
    }
}
