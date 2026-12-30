//! What `ArrayObject` and `ArrayIterator` hold, after ext/spl/spl_array.c.
//!
//! The classes are PHP source (`array.php`); their private `storage` is an
//! array, an object whose property table is then the elements, or another
//! ArrayObject or ArrayIterator whose storage is used. The functions here work
//! on whichever table that comes to.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::unmangle;
use blitz_runtime::{Array, Cell, Key, Object, Slot, Value};
use std::rc::Rc;

/// `ArrayObject::STD_PROP_LIST`.
const STD_PROP_LIST: i64 = 1;
/// `ArrayObject::ARRAY_AS_PROPS`.
const ARRAY_AS_PROPS: i64 = 2;

pub fn register(table: &mut Table) {
    table.add_helper("__spl_ao_get", "object:object:;key:mixed:", get);
    table.add_helper("__spl_ao_set", "object:object:;key:mixed:;value:mixed:", set);
    table.add_helper("__spl_ao_unset", "object:object:;key:mixed:", unset);
    table.add_helper("__spl_ao_table", "object:object:", all);
    table.add_helper("__spl_ao_replace", "object:object:;table:array:", replace);
    table.add_helper("__spl_ao_count", "object:object:", count);
    table.add_helper("__spl_ao_entry", "object:object:;position:int:;key:mixed:", entry);
    table.add_helper("__spl_ao_flags", "object:object:", flags);
    table.add_helper("__spl_ao_is_object", "object:object:", is_object);
    table.add_helper("__spl_load_properties", "object:object:;members:array:", load_properties);
}

/// The members of serialized data, put into the object as
/// `object_properties_load` does: a mangled name says whose property it is,
/// whatever class is restoring, and a typed property takes only its type.
fn load_properties(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(object) = args.object(0) else { return Ok(Value::Null) };
    let class = interp.class_of(&object);
    let members = args.array(1);
    for (key, slot) in members.iter() {
        let name = match key {
            Key::Str(name) => name.to_vec(),
            Key::Int(number) => number.to_string().into_bytes(),
        };
        let (marker, plain) = unmangle(&name);
        let declared = class.layout.iter().find(|p| p.key.as_slice() == name.as_slice()).or_else(|| {
            let ours = marker.is_none_or(|m| m == b"*" || m.eq_ignore_ascii_case(&class.name));
            class.properties.get(plain).filter(|p| ours && !p.is_static)
        });
        let Some(info) = declared else {
            let property = format!("{}::${}", class.name_str(), String::from_utf8_lossy(plain));
            if class.is_readonly {
                return Err(interp.error(format!("Cannot create dynamic property {property}")));
            }
            if !class.allow_dynamic {
                interp.deprecated(format!("Creation of dynamic property {property} is deprecated"))?;
            }
            let old = object.props.borrow().get(&Key::from_bytes(&name));
            object.props.borrow_mut().set_slot(Key::from_bytes(&name), slot.clone());
            drop(old);
            continue;
        };
        if info.is_virtual {
            return Err(interp.error(format!(
                "Cannot unserialize value for virtual property {}::${}",
                class.name_str(),
                String::from_utf8_lossy(plain)
            )));
        }
        let mut stored = slot.clone();
        if let Some(type_) = &info.type_ {
            let checked = interp.coerce_to_type(slot.get(), type_, Some(info.class_id), Some(class.id), true)?;
            let converted = match checked {
                Ok(converted) => converted,
                Err(refused) => {
                    return Err(interp.type_error(format!(
                        "Cannot assign {} to property {}::${} of type {}",
                        refused.type_name(),
                        interp.class(info.class_id).name_str(),
                        String::from_utf8_lossy(&info.name),
                        interp.declared_type_display(type_, info.class_id)
                    )));
                }
            };
            match &stored {
                Slot::Ref(cell) => {
                    let held = cell.borrow().clone();
                    if converted.type_name() != held.type_name() {
                        interp.check_still_compatible(cell, &held, info)?;
                    }
                    cell.replace(converted);
                    interp.constrain_reference(cell, info, Some(&object));
                }
                Slot::Value(_) => stored = Slot::Value(converted),
            }
        }
        let key = Key::Str(info.key.clone());
        let old = object.props.borrow().get(&key);
        object.props.borrow_mut().set_slot(key, stored);
        drop(old);
    }
    Ok(Value::Null)
}

/// Where the elements are: an array in a property of `owner`, or all of
/// `owner`'s properties.
pub(crate) struct Storage {
    owner: Object,
    key: Option<Key>,
}

fn property(class: &str, name: &str) -> Key {
    Key::from_bytes(format!("\0{class}\0{name}").as_bytes())
}

impl Storage {
    pub(crate) fn is_object(&self) -> bool {
        self.key.is_none()
    }

    /// The array as a place of its own, for a loop that changes it; or the
    /// object whose properties are the elements.
    pub(crate) fn shared_array(&self) -> std::result::Result<Cell, Object> {
        let Some(key) = &self.key else { return Err(self.owner.clone()) };
        Ok(self.owner.props.borrow_mut().slot_or_insert(key.clone()).make_ref())
    }

    /// The elements as they are now. In an object's table, protected and
    /// private properties have mangled names.
    pub(crate) fn table(&self) -> Rc<Array> {
        match &self.key {
            // Shared, not copied: an iterator asks for it at every step.
            Some(key) => match self.owner.props.borrow().get(key) {
                Some(Value::Array(array)) => array.clone(),
                _ => Rc::new(Array::new()),
            },
            None => {
                let mut table = Array::new();
                for (key, slot) in self.owner.props.borrow().iter() {
                    if !super::is_state(key) && !matches!(slot.get(), Value::Uninit) {
                        table.set_slot(key.clone(), slot.clone());
                    }
                }
                Rc::new(table)
            }
        }
    }

    /// Looks at the table without building one: an object's is its own
    /// properties, state and all (see `is_element`).
    fn look<T>(&self, look: impl FnOnce(&Array) -> T) -> T {
        match self.key {
            Some(_) => look(&self.table()),
            None => look(&self.owner.props.borrow()),
        }
    }

    /// Whether this entry of the table looked at is an element.
    fn is_element(&self, key: &Key, slot: &Slot) -> bool {
        if self.key.is_some() {
            return true;
        }
        // In an object's table, protected and private properties have
        // mangled names.
        let hidden = matches!(key, Key::Str(name) if name.first() == Some(&0));
        !hidden && !super::is_state(key) && !matches!(slot.get(), Value::Uninit)
    }

    pub(crate) fn element(&self, key: &Key) -> Option<Value> {
        let value = match &self.key {
            Some(storage) => match self.owner.props.borrow().get(storage) {
                Some(Value::Array(array)) => array.get(key),
                _ => None,
            },
            None => self.owner.props.borrow().get(key),
        };
        value.filter(|value| !matches!(value, Value::Uninit))
    }

    /// Changes the table in place. What `change` takes out of it is given
    /// back, to be dropped when nothing is borrowed.
    pub(crate) fn change<T>(&self, change: impl FnOnce(&mut Array) -> T) -> T {
        let mut properties = self.owner.props.borrow_mut();
        let Some(key) = &self.key else { return change(&mut properties) };
        if !matches!(properties.get(key), Some(Value::Array(_))) {
            // A constructor that was never called left no array.
            properties.set(key.clone(), Value::array(Array::new()));
        }
        let slot = properties.get_slot_mut(key).expect("the storage was just looked at");
        let mut array = slot.get();
        // Let the property's own copy go, so the array is not copied.
        slot.set(Value::Null);
        let Value::Array(elements) = &mut array else { unreachable!("checked above") };
        let result = change(Rc::make_mut(elements));
        slot.set(array);
        result
    }
}

impl Interp {
    /// The class whose private properties `object` keeps its state in, if it
    /// is an ArrayObject or ArrayIterator.
    pub(crate) fn array_object_class(&self, object: &Object) -> Option<&'static str> {
        ["ArrayObject", "ArrayIterator"].into_iter().find(|class| self.instance_of_name(object.class_id(), class.as_bytes()))
    }

    pub(crate) fn array_object_storage(&self, object: &Object) -> Result<Storage> {
        let mut owner = object.clone();
        let mut seen = vec![owner.id()];
        loop {
            let class = self.array_object_class(&owner).unwrap_or("ArrayObject");
            let key = property(class, "storage");
            let held = owner.props.borrow().get(&key);
            match held {
                Some(Value::Object(other)) if other.id() == owner.id() => return Ok(Storage { owner, key: None }),
                Some(Value::Object(other)) if self.array_object_class(&other).is_some() && !seen.contains(&other.id()) => {
                    seen.push(other.id());
                    owner = other;
                }
                Some(Value::Object(other)) => return Ok(Storage { owner: self.lazy_target(&other)?, key: None }),
                _ => return Ok(Storage { owner, key: Some(key) }),
            }
        }
    }

    /// What `(array)`, `var_export` and `json_encode` see in place of the
    /// properties, unless STD_PROP_LIST asks for those
    /// (spl_array_get_properties_for).
    pub(crate) fn array_object_elements(&self, object: &Object) -> Option<Storage> {
        self.array_object_class(object)?;
        if self.array_object_flags(object) & STD_PROP_LIST != 0 {
            return None;
        }
        self.array_object_storage(object).ok()
    }

    /// Whether `object` is an ArrayObject whose elements are its properties.
    pub(crate) fn array_object_as_props(&self, object: &Object) -> bool {
        self.instance_of_name(object.class_id(), b"ArrayObject") && self.array_object_flags(object) & ARRAY_AS_PROPS != 0
    }

    /// Whether ARRAY_AS_PROPS makes `name` a property that is there
    /// (spl_array_has_property).
    pub(crate) fn array_object_has_property(&self, object: &Object, name: &[u8]) -> Result<bool> {
        if self.array_object_class(object).is_none() || self.array_object_flags(object) & ARRAY_AS_PROPS == 0 {
            return Ok(false);
        }
        Ok(self.array_object_storage(object)?.element(&Key::from_bytes(name)).is_some())
    }

    fn array_object_flags(&self, object: &Object) -> i64 {
        let class = self.array_object_class(object).unwrap_or("ArrayObject");
        object.props.borrow().get(&property(class, "flags")).map_or(0, |v| blitz_runtime::convert::to_int(&v))
    }
}

/// The flags of another ArrayObject or ArrayIterator, past any method of its
/// class.
fn flags(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(args.object(0).map_or(0, |object| interp.array_object_flags(&object))))
}

fn storage(interp: &Interp, args: &Args) -> Result<Storage> {
    let object = args.object(0).ok_or_else(|| interp.error("not an ArrayObject".to_string()))?;
    interp.array_object_storage(&object)
}

/// `[value]`, or null if there is no such element.
fn get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let storage = storage(interp, args)?;
    let key = interp.array_key(&args.get(1))?;
    Ok(match storage.element(&key) {
        Some(value) => Value::array(Array::from_values([value])),
        None => Value::Null,
    })
}

/// A null key appends.
fn set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let storage = storage(interp, args)?;
    let value = args.get(2);
    let old = match args.get(1) {
        // PHP says nothing when the next key is taken.
        Value::Null => {
            storage.change(|table| table.push(value));
            None
        }
        key => {
            let key = interp.array_key(&key)?;
            storage.change(|table| {
                let old = table.get(&key);
                table.set_slot(key, Slot::Value(value));
                old
            })
        }
    };
    drop(old);
    Ok(Value::Null)
}

fn unset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let storage = storage(interp, args)?;
    let key = interp.array_key(&args.get(1))?;
    let old = storage.change(|table| table.remove(&key));
    drop(old);
    Ok(Value::Null)
}

fn all(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Array(storage(interp, args)?.table()))
}

/// The table after sorting.
fn replace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let storage = storage(interp, args)?;
    let sorted = args.array(1);
    let object = storage.is_object();
    let old = storage.change(|table| {
        let mut replaced = Array::new();
        if object {
            for (key, slot) in table.iter().filter(|(key, _)| super::is_state(key)) {
                replaced.set_slot(key.clone(), slot.clone());
            }
        }
        for (key, slot) in sorted.iter() {
            replaced.set_slot(key.clone(), slot.clone());
        }
        std::mem::replace(table, replaced)
    });
    drop(old);
    Ok(Value::Null)
}

fn count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let storage = storage(interp, args)?;
    Ok(Value::Int(storage.look(|table| match storage.is_object() {
        false => table.len(),
        true => table.iter().filter(|(key, slot)| storage.is_element(key, slot)).count(),
    }) as i64))
}

fn is_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(storage(interp, args)?.is_object()))
}

/// The element an iterator at `$position`, last seen on `$key`, is at:
/// `[position, key, value]`, or `[position]` past the end. The key is looked
/// for first, so that changes before it do not move the iterator; if it is
/// gone, the element that took its place is next.
fn entry(interp: &Interp, args: &mut Args) -> Result<Value> {
    let storage = storage(interp, args)?;
    let mut position = usize::try_from(args.int(1)).unwrap_or(0);
    let key = match args.get(2) {
        Value::Null => None,
        key => Some(interp.array_key(&key)?),
    };
    Ok(storage.look(|table| {
        if let Some(found) = key.and_then(|key| table.position_of(&key)) {
            position = found;
        }
        loop {
            let Some((found, key, slot)) = table.entry_from(position) else {
                return Value::array(Array::from_values([Value::Int(table.slot_count() as i64)]));
            };
            if !storage.is_element(key, slot) {
                position = found + 1;
                continue;
            }
            return Value::array(Array::from_values([Value::Int(found as i64), key.to_value(), slot.get()]));
        }
    }))
}
