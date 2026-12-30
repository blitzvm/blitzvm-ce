//! Array literals, and reading and testing elements.

use super::frame::Frame;
use crate::control::{Result, Unwind};
use crate::ext::simplexml;
use crate::interp::Interp;
use blitz_compiler::bytecode::Register;
use blitz_runtime::{Array, Key, Slot, Value, numeric};
use std::rc::Rc;

impl Interp {
    /// `...$values` inside an array literal: integer keys are renumbered.
    pub(crate) fn spread_into(&self, array: &mut Array, value: Value) -> Result<()> {
        let pairs = match value {
            Value::Array(source) => return self.spread_array(array, &source),
            Value::Object(o) if self.instance_of_name(o.class_id(), b"Traversable") => self.iterate_all(&o)?,
            other => {
                let message = format!("Only arrays and Traversables can be unpacked, {} given", other.type_name());
                return Err(self.error(message));
            }
        };
        for (key, value) in pairs {
            match key {
                // A numeric string is an int key, renumbered like the others.
                Value::String(ref s) if matches!(Key::from_str_value(s), Key::Str(_)) => {
                    array.set(Key::from_str_value(s), value)
                }
                Value::Int(_) | Value::String(_) => {
                    if !array.push(value) {
                        return Err(self.error("Cannot add element to the array as the next element is already occupied"));
                    }
                }
                _ => return Err(self.error("Keys must be of type int|string during array unpacking")),
            }
        }
        Ok(())
    }

    /// An element that is a reference something else still holds stays one.
    fn spread_array(&self, array: &mut Array, source: &Array) -> Result<()> {
        for (key, slot) in source.iter() {
            let slot = match slot {
                Slot::Ref(cell) if Rc::strong_count(cell) == 1 => Slot::Value(slot.get()),
                _ => slot.clone(),
            };
            match key {
                Key::Int(_) => {
                    if !array.push_slot(slot) {
                        return Err(self.error("Cannot add element to the array as the next element is already occupied"));
                    }
                }
                Key::Str(_) => array.set_slot(key.clone(), slot),
            }
        }
        Ok(())
    }

    pub(super) fn new_array(&self, frame: &mut Frame, dst: Register) {
        self.store(frame, dst, Value::array(Array::new()));
    }

    /// Changes the array an array literal is being built in.
    fn build_array<T>(&self, frame: &mut Frame, array: Register, change: impl FnOnce(&mut Array) -> Result<T>) -> Result<T> {
        let mut value = self.read(frame, array)?;
        let result = match &mut value {
            Value::Array(items) => change(Rc::make_mut(items)),
            _ => Err(self.error("Not an array")),
        };
        self.store(frame, array, value);
        result
    }

    fn full_array(&self) -> Unwind {
        self.error("Cannot add element to the array as the next element is already occupied")
    }

    pub(super) fn array_push(&self, frame: &mut Frame, array: Register, value: Register) -> Result<()> {
        let value = self.read(frame, value)?;
        self.build_array(frame, array, |items| match items.push(value) {
            true => Ok(()),
            false => Err(self.full_array()),
        })
    }

    pub(super) fn array_insert(&self, frame: &mut Frame, array: Register, key: Register, value: Register) -> Result<()> {
        let key = self.read(frame, key)?;
        let key = self.array_key(&key)?;
        let value = self.read(frame, value)?;
        self.build_array(frame, array, |items| {
            items.set(key, value);
            Ok(())
        })
    }

    pub(super) fn array_bind(
        &self,
        frame: &mut Frame,
        array: Register,
        key: Option<Register>,
        source: Register,
    ) -> Result<()> {
        let key = match key {
            Some(key) => {
                let key = self.read(frame, key)?;
                Some(self.array_key(&key)?)
            }
            None => None,
        };
        let reference = self.reference_of(frame, source)?;
        self.gc.note_reference(&reference);
        let slot = Slot::Ref(reference);
        self.build_array(frame, array, |items| match key {
            Some(key) => {
                items.set_slot(key, slot);
                Ok(())
            }
            None if items.push_slot(slot) => Ok(()),
            None => Err(self.full_array()),
        })
    }

    pub(super) fn array_spread(&self, frame: &mut Frame, array: Register, source: Register) -> Result<()> {
        let value = self.read(frame, source)?;
        self.build_array(frame, array, |items| self.spread_into(items, value))
    }

    pub(super) fn fetch_element(&self, frame: &mut Frame, dst: Register, base: Register, key: Register) -> Result<()> {
        let base = self.read(frame, base)?;
        let key = self.read(frame, key)?;
        let value = self.read_index(&base, &key)?;
        self.store(frame, dst, value);
        Ok(())
    }

    /// One entry of a list assignment: scalars give null without a word.
    pub(super) fn fetch_list_element(&self, frame: &mut Frame, dst: Register, base: Register, key: Register) -> Result<()> {
        let base = self.peek(frame, base)?;
        let key = self.read(frame, key)?;
        let value = match &base {
            Value::Array(_) => self.read_index(&base, &key)?,
            Value::Object(o) if self.has_offsets(o.class_id()) => self.read_index(&base, &key)?,
            Value::Object(o) => {
                return Err(self.error(format!(
                    "Cannot use object of type {} as array",
                    String::from_utf8_lossy(&o.class_name())
                )));
            }
            Value::Null | Value::Uninit => Value::Null,
            // Each element taken from a scalar warns.
            scalar => {
                let type_name = match scalar {
                    Value::Bool(_) => "bool",
                    Value::Int(_) => "int",
                    Value::Float(_) => "float",
                    Value::String(_) => "string",
                    _ => "resource",
                };
                self.warning(format!("Cannot use {type_name} as array"))?;
                Value::Null
            }
        };
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn quiet_element(&self, frame: &mut Frame, dst: Register, base: Register, key: Register) -> Result<()> {
        let base = self.read(frame, base)?;
        let key = self.read(frame, key)?;
        // A string has no element an array or an object could name, and unlike
        // `isset` and `empty` the fetch says so.
        if matches!(base, Value::String(_)) && matches!(key, Value::Array(_) | Value::Object(_)) {
            return Err(self.type_error(format!("Cannot access offset of type {} on string", key.type_name())));
        }
        let mut value = self.quiet_index(&base, &key, false)?.unwrap_or_default();
        // A number with something after it is an offset to `??`, which says
        // so, though `isset` takes it for none (`zend_fetch_dimension_const`).
        if let (Value::String(string), Value::String(offset)) = (&base, &key)
            && matches!(numeric::number_prefix(offset), Some((numeric::Number::Int(_), used))
                if !offset[used..].iter().all(|&b| numeric::is_space(b)))
        {
            let held = std::rc::Rc::strong_count(string);
            let offset = self.string_offset(&key)?;
            // The handler of the warning let go of the string.
            if std::rc::Rc::strong_count(string) == held {
                let at = if offset < 0 { offset + string.len() as i64 } else { offset };
                value = usize::try_from(at).ok().and_then(|i| string.get(i)).map_or(Value::Null, |&b| Value::str(vec![b]));
            }
        }
        self.store(frame, dst, value);
        Ok(())
    }

    /// `empty($base[$key])`
    pub(super) fn empty_element(&self, frame: &mut Frame, dst: Register, base: Register, key: Register) -> Result<()> {
        let base = self.read(frame, base)?;
        let key = self.read(frame, key)?;
        self.check_isset_offset(&base, &key)?;
        let empty = match &base {
            Value::Object(object) if simplexml::is_element(object) => {
                !simplexml::dimension_exists(self, object, &key, true)?
            }
            _ => {
                let fixed = match &base {
                    Value::Object(object) => self.fixed_array_empty(object, &key)?,
                    _ => None,
                };
                match fixed {
                    Some(empty) => empty,
                    None => !self.truthy(&self.quiet_index(&base, &key, false)?.unwrap_or_default())?,
                }
            }
        };
        self.store(frame, dst, Value::Bool(empty));
        Ok(())
    }

    /// `isset($base[$key])`. An object answers with `offsetExists` alone.
    pub(super) fn isset_element(&self, frame: &mut Frame, dst: Register, base: Register, key: Register) -> Result<()> {
        let base = self.read(frame, base)?;
        let key = self.read(frame, key)?;
        self.check_isset_offset(&base, &key)?;
        let found = self.quiet_index(&base, &key, true)?;
        let set = match base {
            Value::Object(ref object) => found.is_some() && self.offset_is_set(object, &key)?,
            _ => found.is_some_and(|v| !v.is_null()),
        };
        self.store(frame, dst, Value::Bool(set));
        Ok(())
    }
}
