//! Walking from a place's root to its target, to write, refer or unset.
//!
//! The value being changed is taken out of its cell while we work on it, so
//! that no borrow is held if PHP code runs (`offsetSet`, `__set`).

use super::{Place, Step};
use crate::control::Result;
use crate::ext::simplexml;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Object, Slot, Str, Value};
use std::rc::Rc;

enum Operation {
    Write(Value),
    /// Make the target an alias of this cell (`=&`).
    Bind(Cell),
    /// Return the target's cell, creating it.
    Reference,
    Unset,
}

impl Interp {
    pub(crate) fn place_is_in_string(&self, place: &Place) -> bool {
        place.steps.len() == 1 && matches!(&*place.root.borrow(), Value::String(_))
    }

    /// The value at a place, or `None` if there is nothing there. No warnings.
    pub(crate) fn peek_place(&self, place: &Place) -> Result<Option<Value>> {
        let mut value = place.root.borrow().clone();
        for step in &place.steps {
            let next = match step {
                Step::Index(key) => self.quiet_index(&value, key, false)?,
                Step::Property(name) => match &value {
                    Value::Object(object) => self.quiet_property(object, name)?,
                    _ => None,
                },
                Step::Append => None,
            };
            match next {
                Some(next) => value = next,
                None => return Ok(None),
            }
        }
        Ok(Some(value))
    }

    /// The value at a place, with the warnings of an ordinary read.
    pub(crate) fn read_place(&self, place: &Place) -> Result<Value> {
        let mut value = place.root.borrow().clone();
        for (i, step) in place.steps.iter().enumerate() {
            if let (Value::Object(object), Step::Property(name)) = (&value, step)
                && i + 1 == place.steps.len()
            {
                self.create_before_update(object, name)?;
            }
            value = match step {
                Step::Index(key) => match &value {
                    Value::Null => {
                        let key = self.array_key(key)?;
                        self.warning(self.undefined_key_message(&key))?;
                        Value::Null
                    }
                    // Nothing is inside a character of a string
                    // (`zend_wrong_string_offset_error`).
                    Value::String(_) if i + 1 < place.steps.len() => {
                        self.string_offset(key)?;
                        return Err(self.error(match place.steps[i + 1] {
                            Step::Property(_) => "Cannot use string offset as an object",
                            _ => "Cannot use string offset as an array",
                        }));
                    }
                    // The write refuses a scalar; the read says nothing of it.
                    Value::Bool(true) | Value::Int(_) | Value::Float(_) => Value::Null,
                    _ => self.read_index(&value, key)?,
                },
                Step::Property(name) => match &value {
                    Value::Object(object) => self.read_property(object, name)?,
                    _ => Value::Null,
                },
                // `$object[] op= value` reads `offsetGet(null)`.
                Step::Append => match &value {
                    Value::Object(_) => self.read_index(&value, &Value::Null)?,
                    _ => Value::Null,
                },
            };
        }
        Ok(value)
    }

    /// PHP writes a property back even when `++` or `--` failed on it. No
    /// PHP code runs with the error pending, but a refusal replaces it.
    pub(crate) fn after_failed_step(&self, place: &Place, value: Value) -> Result<()> {
        match self.property_of_place(place)? {
            Some((object, name)) => self.write_back_unchanged(&object, &name, value),
            None => Ok(()),
        }
    }

    /// The object and the property a place ends at, if it ends at one.
    fn property_of_place(&self, place: &Place) -> Result<Option<(Object, Str)>> {
        let Some((Step::Property(name), parents)) = place.steps.split_last() else {
            return Ok(None);
        };
        let mut base = place.root.borrow().clone();
        for step in parents {
            let next = match step {
                Step::Index(key) => self.quiet_index(&base, key, false)?,
                Step::Property(name) => match &base {
                    Value::Object(object) => self.quiet_property(object, name)?,
                    _ => None,
                },
                Step::Append => None,
            };
            let Some(next) = next else { return Ok(None) };
            base = next;
        }
        Ok(match base {
            Value::Object(object) => Some((object, name.clone())),
            _ => None,
        })
    }

    /// What a compound assignment may store: a property that is a typed
    /// reference refuses in the reference's words.
    pub(crate) fn compound_result(&self, place: &Place, value: Value) -> Result<Value> {
        if let Some((class, name)) = &place.static_property
            && place.steps.is_empty()
            && let Some(info) = self.class(*class).properties.get(name.as_slice()).cloned()
        {
            return self.typed_value(&info, value);
        }
        match self.property_of_place(place)? {
            Some((object, name)) => match self.stored_property_reference(&object, &name) {
                Some(cell) => self.typed_reference_value(&cell, value),
                None => Ok(value),
            },
            None => Ok(value),
        }
    }

    pub fn write_place(&self, place: &Place, value: Value) -> Result<()> {
        if place.abandoned {
            return Ok(());
        }
        if let Some((class, name)) = &place.static_property
            && !place.steps.is_empty()
            && matches!(*place.root.borrow(), Value::Null | Value::Uninit | Value::Bool(false))
        {
            self.check_static_auto_initialization(*class, name)?;
        }
        let value = match &place.static_property {
            Some((class, name)) if place.steps.is_empty() => {
                match self.class(*class).properties.get(name.as_slice()) {
                    Some(info) => self.typed_value(info, value)?,
                    None => value,
                }
            }
            _ => value,
        };
        self.walk_cell(&place.root, &place.steps, Operation::Write(value))?;
        Ok(())
    }

    pub fn make_reference(&self, place: &Place) -> Result<Cell> {
        if let Some((class, name)) = &place.static_property
            && place.steps.is_empty()
            && matches!(*place.root.borrow(), Value::Uninit)
        {
            let class = self.class(*class);
            if let Some(info) = class.properties.get(name.as_slice()) {
                if self.typed_value(info, Value::Null).is_err() {
                    return Err(self.error(format!(
                        "Cannot access uninitialized non-nullable property {}::${} by reference",
                        class.name_str(),
                        String::from_utf8_lossy(name)
                    )));
                }
                *place.root.borrow_mut() = Value::Null;
            }
        }
        let cell = self.walk_cell(&place.root, &place.steps, Operation::Reference)?;
        Ok(cell.unwrap_or_else(|| Value::Null.cell()))
    }

    /// `$place =& $source` for a place with at least one step; a plain
    /// variable is rebound by the caller.
    pub fn bind_place(&self, place: &Place, source: Cell) -> Result<()> {
        if let Some(name) = &place.global
            && place.steps.is_empty()
        {
            let old = self.globals.borrow_mut().insert(name.to_vec(), source);
            drop(old);
            self.globals_changes.set(self.globals_changes.get() + 1);
            return Ok(());
        }
        self.walk_cell(&place.root, &place.steps, Operation::Bind(source))?;
        Ok(())
    }

    pub fn unset_place(&self, place: &Place) -> Result<()> {
        self.walk_cell(&place.root, &place.steps, Operation::Unset)?;
        Ok(())
    }

    /// Makes sure a cell holding null, false or an array has an array of its
    /// own, before more is said about a write into it. The handle returned
    /// tells whether an error handler let go of the array meanwhile; `None`
    /// if it already has.
    pub(crate) fn make_array(&self, cell: &Cell) -> Result<Option<Rc<Array>>> {
        let was_false = matches!(*cell.borrow(), Value::Bool(false));
        if matches!(*cell.borrow(), Value::Null | Value::Uninit | Value::Bool(false)) {
            self.check_auto_initialization(cell)?;
            drop(cell.replace(Value::array(Array::new())));
        }
        let held = match &mut *cell.borrow_mut() {
            Value::Array(array) => {
                Rc::make_mut(array);
                array.clone()
            }
            _ => return Ok(None),
        };
        if was_false {
            self.deprecated("Automatic conversion of false to array is deprecated")?;
        }
        // Destroyed: only this handle is left.
        Ok((Rc::strong_count(&held) > 1).then_some(held))
    }

    fn walk_cell(&self, cell: &Cell, steps: &[Step], operation: Operation) -> Result<Option<Cell>> {
        if steps.is_empty() {
            return Ok(match operation {
                Operation::Write(value) => {
                    let value = self.typed_reference_value(cell, value)?;
                    let old = cell.replace(value);
                    drop(old);
                    None
                }
                Operation::Reference => Some(cell.clone()),
                // A variable is bound or unset by name, not through its cell.
                Operation::Bind(_) | Operation::Unset => None,
            });
        }
        let object = match &*cell.borrow() {
            Value::Object(object) => Some(object.clone()),
            _ => None,
        };
        if let Some(object) = object {
            return self.walk_object(&object, steps, operation);
        }
        if matches!(steps[0], Step::Index(_) | Step::Append)
            && !matches!(operation, Operation::Unset)
            && matches!(*cell.borrow(), Value::Null | Value::Uninit | Value::Bool(false))
        {
            self.check_auto_initialization(cell)?;
            // The array is there before the deprecation is said, so that the
            // error handler sees it (zend_false_to_array_convert).
            if matches!(*cell.borrow(), Value::Bool(false)) && self.make_array(cell)?.is_none() {
                return Ok(None);
            }
        }
        let mut value = std::mem::take(&mut *cell.borrow_mut());
        let result = self.walk_value(&mut value, steps, operation);
        *cell.borrow_mut() = value;
        result
    }

    /// Continues below a value we own for the moment. `steps` is not empty.
    fn walk_value(&self, value: &mut Value, steps: &[Step], operation: Operation) -> Result<Option<Cell>> {
        let step = &steps[0];
        if let Step::Property(name) = step {
            return match value {
                Value::Object(object) => {
                    let object = object.clone();
                    self.walk_object(&object, steps, operation)
                }
                _ if matches!(operation, Operation::Unset) => Ok(None),
                _ => {
                    // Only writing the property itself is an assignment.
                    let assigns = steps.len() == 1 && matches!(operation, Operation::Write(_));
                    let verb = if assigns { "assign" } else { "modify" };
                    Err(self.error(format!(
                        "Attempt to {verb} property \"{}\" on {}",
                        String::from_utf8_lossy(name),
                        value.type_name()
                    )))
                }
            };
        }
        match value {
            Value::Array(_) => {}
            Value::Object(object) => {
                let object = object.clone();
                return self.walk_object(&object, steps, operation);
            }
            Value::Null | Value::Uninit => {
                if matches!(operation, Operation::Unset) {
                    return Ok(None);
                }
                *value = Value::array(Array::new());
            }
            Value::Bool(false) => {
                if matches!(operation, Operation::Unset) {
                    self.deprecated("Automatic conversion of false to array is deprecated")?;
                    return Ok(None);
                }
                self.deprecated("Automatic conversion of false to array is deprecated")?;
                *value = Value::array(Array::new());
            }
            Value::String(string) => {
                // What cannot be done with an offset is said after what is
                // wrong with the offset (`zend_check_string_offset`).
                let direct = steps.len() == 1 && matches!(operation, Operation::Write(_));
                if let Step::Index(key) = step
                    && !direct
                    && !matches!(operation, Operation::Unset)
                {
                    self.string_offset(key)?;
                }
                return match (step, operation) {
                    (step, Operation::Unset)
                        if steps.len() == 1
                            || matches!(step, Step::Index(Value::String(k)) if blitz_runtime::numeric::parse(k).is_none()) =>
                    {
                        Err(self.error("Cannot unset string offsets"))
                    }
                    (Step::Index(key), Operation::Write(new)) if steps.len() == 1 => {
                        self.write_string_offset(Rc::make_mut(string), key, new)?;
                        Ok(None)
                    }
                    (Step::Append, _) => Err(self.error("[] operator not supported for strings")),
                    _ if matches!(steps.get(1), Some(Step::Property(_))) => {
                        Err(self.error("Cannot use string offset as an object"))
                    }
                    _ if steps.len() > 1 => Err(self.error("Cannot use string offset as an array")),
                    _ => Err(self.error("Cannot create references to/from string offsets")),
                };
            }
            _ => {
                return match operation {
                    Operation::Unset => Err(self.error("Cannot unset offset in a non-array variable")),
                    _ => Err(self.error("Cannot use a scalar value as an array")),
                };
            }
        }
        let key = match step {
            Step::Index(key @ (Value::Array(_) | Value::Object(_)))
                if matches!(operation, Operation::Unset) && steps.len() == 1 =>
            {
                return Err(self.type_error(format!("Cannot unset offset of type {} on array", key.type_name())));
            }
            // `unset` takes null for "" without saying so.
            Step::Index(Value::Null) if matches!(operation, Operation::Unset) && steps.len() == 1 => Some(blitz_runtime::Key::Str(Default::default())),
            Step::Index(key) => Some(self.array_key(key)?),
            _ => None,
        };
        let Value::Array(array) = value else {
            unreachable!("made an array above");
        };
        let occupied = "Cannot add element to the array as the next element is already occupied";
        if steps.len() == 1 {
            // Look before separating: unsetting a missing key copies nothing.
            if matches!(operation, Operation::Unset) && key.as_ref().is_some_and(|k| !array.contains_key(k)) {
                return Ok(None);
            }
            let array = Rc::make_mut(array);
            return match operation {
                Operation::Write(new) => {
                    match key {
                        Some(key) => {
                            let new = match array.get_slot(&key) {
                                Some(Slot::Ref(cell)) => self.typed_reference_value(cell, new)?,
                                _ => new,
                            };
                            array.set(key, new)
                        }
                        None => {
                            if !array.push(new) {
                                return Err(self.error(occupied));
                            }
                        }
                    }
                    Ok(None)
                }
                Operation::Bind(cell) => {
                    self.gc.note_reference(&cell);
                    match key {
                        Some(key) => array.set_slot(key, Slot::Ref(cell)),
                        None => {
                            if !array.push_slot(Slot::Ref(cell)) {
                                return Err(self.error(occupied));
                            }
                        }
                    }
                    Ok(None)
                }
                Operation::Reference => {
                    let key = match key {
                        Some(key) => key,
                        None => match array.next_key() {
                            Some(key) => key.into(),
                            None => return Err(self.error(occupied)),
                        },
                    };
                    let cell = array.slot_or_insert(key).make_ref();
                    self.gc.note_reference(&cell);
                    Ok(Some(cell))
                }
                Operation::Unset => {
                    let old = key.and_then(|k| array.remove(&k));
                    drop(old);
                    Ok(None)
                }
            };
        }
        if matches!(operation, Operation::Unset) && key.as_ref().is_some_and(|k| !array.contains_key(k)) {
            return Ok(None);
        }
        let array = Rc::make_mut(array);
        let key = match key {
            Some(key) => key,
            None => match array.next_key() {
                Some(key) => key.into(),
                None => return Err(self.error(occupied)),
            },
        };
        match array.slot_or_insert(key) {
            Slot::Value(inner) => self.walk_value(inner, &steps[1..], operation),
            Slot::Ref(cell) => {
                let cell = cell.clone();
                self.walk_cell(&cell, &steps[1..], operation)
            }
        }
    }

    fn walk_object(&self, object: &Object, steps: &[Step], operation: Operation) -> Result<Option<Cell>> {
        let rest = &steps[1..];
        let key = match &steps[0] {
            Step::Property(name) => {
                if rest.is_empty() {
                    return match operation {
                        Operation::Write(value) => {
                            self.write_property(object, name, value)?;
                            Ok(None)
                        }
                        Operation::Bind(cell) => {
                            self.bind_property(object, name, cell)?;
                            Ok(None)
                        }
                        Operation::Reference => Ok(Some(self.property_reference(object, name)?)),
                        Operation::Unset => {
                            self.unset_property(object, name)?;
                            Ok(None)
                        }
                    };
                }
                let unset = matches!(operation, Operation::Unset);
                if !self.check_change_inside(object, name, &rest[0], unset)? {
                    return Ok(None);
                }
                let was_value = self.stores_value(object, name);
                let cell = self.property_for_modification(object, name)?;
                let result = self.walk_cell(&cell, rest, operation);
                if was_value {
                    drop(cell);
                    self.release_reference(object, name);
                }
                return result;
            }
            Step::Index(key) => Some(key.clone()),
            Step::Append => None,
        };

        if simplexml::is_element(object) {
            let dimension = key.as_ref();
            return match operation {
                Operation::Write(value) if rest.is_empty() => {
                    simplexml::dimension_write(self, object, dimension, &value)?;
                    Ok(None)
                }
                Operation::Unset if rest.is_empty() => {
                    if let Some(key) = dimension {
                        simplexml::dimension_unset(self, object, key)?;
                    }
                    Ok(None)
                }
                Operation::Bind(_) if rest.is_empty() => {
                    Err(self.error("Cannot assign by reference to an array dimension of an object"))
                }
                operation => {
                    let element = simplexml::dimension_read(self, object, dimension, simplexml::Fetch::Write)?;
                    let cell = element.cell();
                    if rest.is_empty() {
                        return Ok(Some(cell));
                    }
                    self.walk_cell(&cell, rest, operation)
                }
            };
        }
        if key.is_none()
            && let Some(error) = crate::ext::dom::append_error(self, object)
        {
            return Err(error);
        }
        if key.is_none()
            && !rest.is_empty()
            && let Some(error) = crate::ext::dom::without_offset_error(self, object)
        {
            return Err(error);
        }
        // A node of a list can be changed through `$list[0]`.
        if !rest.is_empty()
            && let Some(key) = &key
            && let Some(node) = crate::ext::dom::read_dimension(self, object, key)?
        {
            return self.walk_cell(&node.cell(), rest, operation);
        }
        #[cfg(feature = "intl")]
        if key.is_none() && crate::ext::intl::has_dimensions(object) {
            let message = format!("Cannot apply [] to {} object", String::from_utf8_lossy(&object.class_name()));
            return Err(self.error(message));
        }
        // `$object[...]` goes through ArrayAccess.
        if !self.has_offsets(object.class_id()) {
            return Err(self.error(format!(
                "Cannot use object of type {} as array",
                String::from_utf8_lossy(&object.class_name())
            )));
        }
        let offset = key.clone().unwrap_or_default();
        if rest.is_empty() {
            match operation {
                Operation::Write(value) => {
                    self.offset_set(object, offset, value)?;
                    return Ok(None);
                }
                Operation::Unset => {
                    self.offset_unset(object, offset)?;
                    return Ok(None);
                }
                // A `WeakMap` alone can hold a reference in an element.
                Operation::Bind(cell) if object.class_name().as_slice() == b"WeakMap" => {
                    self.offset_set(object, offset.clone(), Value::Null)?;
                    if let Value::Object(key) = &offset {
                        crate::ext::weak::bind_entry(object, key.id(), cell);
                    }
                    return Ok(None);
                }
                // An ArrayObject hands out the element itself
                // (spl_array_get_dimension_ptr), which can be bound.
                Operation::Bind(cell) if key.is_some() && self.is_array_object_access(object) => {
                    let key = self.array_key(&offset)?;
                    let old = self.array_object_storage(object)?.change(|table| {
                        let old = table.get(&key);
                        table.set_slot(key, Slot::Ref(cell));
                        old
                    });
                    drop(old);
                    return Ok(None);
                }
                // Nothing is read for `[]` of an ArrayObject.
                Operation::Bind(_) if key.is_none() && self.is_array_object_access(object) => {
                    self.notice(format!(
                        "Indirect modification of overloaded element of {} has no effect",
                        String::from_utf8_lossy(&object.class_name())
                    ))?;
                    return Err(self.error("Cannot assign by reference to an array dimension of an object"));
                }
                // The element is fetched for writing before the assignment
                // is refused, as `ZEND_ASSIGN_REF` does.
                Operation::Bind(_) => {
                    let (element, reference) = self.offset_get_for_modification(object, offset, false)?;
                    if reference.is_none() && !matches!(element, Value::Object(_)) {
                        self.notice(format!(
                            "Indirect modification of overloaded element of {} has no effect",
                            String::from_utf8_lossy(&object.class_name())
                        ))?;
                    }
                    return Err(self.error("Cannot assign by reference to an array dimension of an object"));
                }
                Operation::Reference => {}
            }
        }
        // Modifying something inside an element: only an object, or a
        // reference returned by offsetGet, keeps the change.
        let offset = match key {
            Some(_) => self.written_offset(object, offset)?,
            None => offset,
        };
        let (element, reference) = self.offset_get_for_modification(object, offset, false)?;
        let keeps = reference.is_some() || matches!(element, Value::Object(_));
        if !keeps {
            self.notice(format!(
                "Indirect modification of overloaded element of {} has no effect",
                String::from_utf8_lossy(&object.class_name())
            ))?;
        }
        let cell = reference.unwrap_or_else(|| element.cell());
        self.walk_cell(&cell, rest, operation)
    }

    /// `$string[$offset] = $value`: replaces or appends one byte.
    fn write_string_offset(&self, string: &mut Vec<u8>, key: &Value, value: Value) -> Result<()> {
        let mut offset = self.string_offset(key)?;
        if offset < 0 {
            offset += string.len() as i64;
        }
        if offset < 0 {
            return self.warning(format!("Illegal string offset {}", offset - string.len() as i64));
        }
        let text = self.to_string(&value)?;
        if text.is_empty() {
            return Err(self.error("Cannot assign an empty string to a string offset"));
        }
        if text.len() > 1 {
            self.warning("Only the first byte will be assigned to the string offset")?;
        }
        let offset = offset as usize;
        if offset >= string.len() {
            if offset > 0x1000_0000 {
                return Err(self.fatal("Allowed memory size of 134217728 bytes exhausted"));
            }
            string.resize(offset + 1, b' ');
        }
        string[offset] = text[0];
        Ok(())
    }
}
