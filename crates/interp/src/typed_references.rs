//! Typed properties that are also reached through a reference: every write to
//! such a reference has to satisfy the types of the properties that hold it.

use crate::class::PropertyInfo;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use crate::place::{Place, Step};
use blitz_runtime::array::Slot;
use blitz_runtime::object::WeakObject;
use blitz_runtime::{Array, Cell, Key, Object, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

#[derive(Default)]
pub struct TypedReferences {
    /// By the address of the reference; the weak handle keeps it from being
    /// used again.
    map: RefCell<HashMap<usize, Entry>>,
    /// An assignment that failed where no error can be returned; thrown when
    /// the instruction is done.
    failed: RefCell<Option<Unwind>>,
}

struct Entry {
    cell: Weak<RefCell<Value>>,
    holders: Vec<Holder>,
}

struct Holder {
    info: Rc<PropertyInfo>,
    /// `None` for a static property.
    object: Option<WeakObject>,
}

impl Interp {
    /// Remembers that the typed property `info` of `object` holds `cell`.
    pub fn constrain_reference(&self, cell: &Cell, info: &Rc<PropertyInfo>, object: Option<&Object>) {
        if info.type_.is_none() {
            return;
        }
        let mut map = self.typed_references.map.borrow_mut();
        // Forget references that are gone, each time the table has doubled.
        if map.len().is_power_of_two() {
            map.retain(|_, entry| entry.cell.strong_count() > 0);
        }
        let entry = map
            .entry(Rc::as_ptr(cell) as usize)
            .or_insert_with(|| Entry { cell: Rc::downgrade(cell), holders: Vec::new() });
        let id = |o: &Option<WeakObject>| o.as_ref().and_then(WeakObject::upgrade).map(|o| o.id());
        let new = object.map(Object::downgrade);
        let known = entry.holders.iter().any(|h| {
            h.info.class_id == info.class_id && h.info.name == info.name && id(&h.object) == id(&new)
        });
        if !known {
            entry.holders.push(Holder { info: info.clone(), object: new });
        }
    }

    /// A static property bound to another reference lets go of this one.
    pub fn release_static_reference(&self, cell: &Cell, info: &PropertyInfo) {
        if let Some(entry) = self.typed_references.map.borrow_mut().get_mut(&(Rc::as_ptr(cell) as usize)) {
            entry.holders.retain(|h| h.object.is_some() || h.info.class_id != info.class_id || h.info.name != info.name);
        }
    }

    /// The typed properties that hold the reference now.
    fn holders_of(&self, cell: &Cell) -> Vec<Rc<PropertyInfo>> {
        let map = self.typed_references.map.borrow();
        if map.is_empty() {
            return Vec::new();
        }
        let Some(entry) = map.get(&(Rc::as_ptr(cell) as usize)) else {
            return Vec::new();
        };
        let held = |slot: Option<&Slot>| matches!(slot, Some(Slot::Ref(c)) if Rc::ptr_eq(c, cell));
        entry
            .holders
            .iter()
            .filter(|holder| match &holder.object {
                Some(object) => object.upgrade().is_some_and(|o| {
                    o.props.try_borrow().is_ok_and(|p| held(p.get_slot(&Key::from_str_value(&holder.info.key))))
                }),
                None => true,
            })
            .map(|holder| holder.info.clone())
            .collect()
    }

    pub fn has_typed_references(&self) -> bool {
        !self.typed_references.map.borrow().is_empty()
    }

    pub fn is_typed_reference(&self, cell: &Cell) -> bool {
        !self.holders_of(cell).is_empty()
    }

    /// A reference that other properties hold keeps its value: binding it to
    /// `info` must not have to convert it.
    pub fn check_still_compatible(&self, cell: &Cell, value: &Value, info: &PropertyInfo) -> Result<()> {
        let Some(holder) = self.holders_of(cell).into_iter().next() else {
            return Ok(());
        };
        Err(self.type_error(format!(
            "Reference with value of type {} held by property {} is not compatible with property {}",
            value.type_name(),
            self.typed_property_text(&holder),
            self.typed_property_text(info)
        )))
    }

    /// The value to write into the reference: converted as the properties
    /// that hold it want it, or a TypeError.
    pub fn typed_reference_value(&self, cell: &Cell, value: Value) -> Result<Value> {
        self.reference_value_as(cell, value, self.current_file_is_strict())
    }

    /// The same with the typing mode given: `catch` is strict in every file.
    pub fn reference_value_as(&self, cell: &Cell, value: Value, strict: bool) -> Result<Value> {
        let holders = self.holders_of(cell);
        let Some(first) = holders.first() else {
            return Ok(value);
        };
        let mut agreed: Option<Value> = None;
        for info in &holders {
            let type_ = info.type_.as_ref().expect("only typed properties are kept");
            let class = Some(info.class_id);
            match self.coerce_to_type(value.clone(), type_, class, class, strict)? {
                Ok(converted) => {
                    if let Some(other) = &agreed
                        && !(other.type_name() == converted.type_name())
                    {
                        return Err(self.type_error(format!(
                            "Cannot assign {} to reference held by property {} and property {}, as this would result in an inconsistent type conversion",
                            value.type_name(),
                            self.typed_property_text(first),
                            self.typed_property_text(info)
                        )));
                    }
                    agreed = Some(converted);
                }
                Err(value) => {
                    return Err(self.type_error(format!(
                        "Cannot assign {} to reference held by property {}",
                        value.type_name(),
                        self.typed_property_text(info)
                    )));
                }
            }
        }
        Ok(agreed.unwrap_or(value))
    }

    /// Before null behind the reference becomes an array.
    pub fn check_auto_initialization(&self, cell: &Cell) -> Result<()> {
        for info in self.holders_of(cell) {
            let type_ = info.type_.as_ref().expect("only typed properties are kept");
            let class = Some(info.class_id);
            if !self.matches_type(&Value::array(Array::new()), type_, class, None)? {
                return Err(self.type_error(format!(
                    "Cannot auto-initialize an array inside a reference held by property {}",
                    self.typed_property_text(&info)
                )));
            }
        }
        Ok(())
    }

    /// Before a typed static property that holds nothing becomes an array
    /// (ZEND_FETCH_STATIC_PROP_W with ZEND_FETCH_DIM_WRITE).
    pub(crate) fn check_static_auto_initialization(&self, class: usize, name: &[u8]) -> Result<()> {
        let Some(info) = self.class(class).properties.get(name).cloned() else { return Ok(()) };
        let Some(type_) = &info.type_ else { return Ok(()) };
        if !self.matches_type(&Value::array(Array::new()), type_, Some(info.class_id), None)? {
            return Err(self.type_error(format!(
                "Cannot auto-initialize an array inside property {}",
                self.typed_property_text(&info)
            )));
        }
        Ok(())
    }

    /// `++` or `--` that left the integers, on a reference held by an `int`.
    pub fn check_step_past_int(&self, cell: &Cell, up: bool) -> Result<()> {
        let strict = true;
        for info in self.holders_of(cell) {
            let type_ = info.type_.as_ref().expect("only typed properties are kept");
            let class = Some(info.class_id);
            if self.coerce_to_type(Value::Float(0.5), type_, class, class, strict)?.is_err() {
                let (word, end) = if up { ("increment", "maximal") } else { ("decrement", "minimal") };
                return Err(self.type_error(format!(
                    "Cannot {word} a reference held by property {} past its {end} value",
                    self.typed_property_text(&info)
                )));
            }
        }
        Ok(())
    }

    /// `++` and `--` of a property need an object that has it.
    pub(crate) fn check_stepped_holder(&self, place: &Place) -> Result<()> {
        let Some((Step::Property(name), before)) = place.steps.split_last() else {
            return Ok(());
        };
        let mut holder = Place::of(place.root.clone());
        // A property on the way there needs an object too.
        for step in before {
            if let Step::Property(on_the_way) = step {
                let value = self.read_place(&holder)?;
                if !matches!(value, Value::Object(_)) {
                    return Err(self.error(format!(
                        "Attempt to modify property \"{}\" on {}",
                        String::from_utf8_lossy(on_the_way),
                        value.type_name()
                    )));
                }
            }
            holder.steps.push(step.clone());
        }
        match self.read_place(&holder)? {
            Value::Object(_) => Ok(()),
            value => Err(self.error(format!(
                "Attempt to increment/decrement property \"{}\" on {}",
                String::from_utf8_lossy(name),
                value.type_name()
            ))),
        }
    }

    /// The same for a property written by name.
    pub(crate) fn check_property_step_past_int(&self, place: &Place, up: bool) -> Result<()> {
        let info = match (place.steps.split_last(), &place.static_property) {
            (None, Some((class, name))) => self.class(*class).properties.get(name.as_slice()).cloned(),
            (Some((Step::Property(name), before)), _) => {
                let mut holder = Place::of(place.root.clone());
                holder.steps = before.to_vec();
                match self.read_place(&holder)? {
                    Value::Object(object) => {
                        let class = self.class_of(&object);
                        let info = class.properties.get(name.as_slice()).cloned();
                        // A property others hold by reference is refused as one.
                        let shared = info.as_ref().and_then(|info| {
                            match object.props.borrow().get_slot(&Key::from_str_value(&info.key)) {
                                Some(Slot::Ref(cell)) if Rc::strong_count(cell) > 1 => Some(cell.clone()),
                                _ => None,
                            }
                        });
                        if let Some(cell) = shared {
                            return self.check_step_past_int(&cell, up);
                        }
                        info
                    }
                    _ => None,
                }
            }
            // An element of an array may be a property's reference.
            (Some((Step::Index(key), before)), _) if self.has_typed_references() => {
                let mut holder = Place::of(place.root.clone());
                holder.steps = before.to_vec();
                if let Some(Value::Array(array)) = self.peek_place(&holder)?
                    && let Some(Slot::Ref(cell)) = array.get_slot(&self.array_key(key)?)
                {
                    return self.check_step_past_int(cell, up);
                }
                None
            }
            _ => None,
        };
        let Some(info) = info else { return Ok(()) };
        let Some(type_) = &info.type_ else { return Ok(()) };
        let class = Some(info.class_id);
        if self.coerce_to_type(Value::Float(0.5), type_, class, class, true)?.is_err() {
            let (word, end) = if up { ("increment", "maximal") } else { ("decrement", "minimal") };
            return Err(self.type_error(format!(
                "Cannot {word} property {} past its {end} value",
                self.typed_property_text(&info)
            )));
        }
        Ok(())
    }

    /// `Class::$name of type int`
    fn typed_property_text(&self, info: &PropertyInfo) -> String {
        let owner = self.class(info.class_id);
        let type_ = info.type_.as_ref().map(|t| self.declared_type_display(t, info.class_id));
        format!("{} of type {}", self.property_text(&owner, &info.name), type_.unwrap_or_default())
    }

    /// Writes through a reference, where the writer can not fail: the error
    /// waits for the end of the instruction.
    pub fn write_reference(&self, cell: &Cell, value: Value) {
        match self.typed_reference_value(cell, value) {
            Ok(value) => {
                let old = cell.replace(value);
                drop(old);
            }
            Err(unwind) => *self.typed_references.failed.borrow_mut() = Some(unwind),
        }
    }

    pub fn failed_reference_write(&self) -> Result<()> {
        match self.typed_references.failed.borrow_mut().take() {
            Some(unwind) => Err(unwind),
            None => Ok(()),
        }
    }
}
