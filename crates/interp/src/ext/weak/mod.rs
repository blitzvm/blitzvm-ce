//! WeakReference and WeakMap. The classes are declared in `weak.php`; only
//! holding an object weakly needs Rust.

use crate::builtin::{method, Args, Builtin};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::WeakObject;
use blitz_runtime::{Key, Object, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("weak.php");

/// `WeakReference::create` gives the same instance for the same object as long
/// as that instance is alive. Keyed by the id of the referent.
#[derive(Default)]
struct Instances(RefCell<HashMap<u32, (WeakObject, WeakObject)>>);

/// The maps that hold an entry for an object, by the object's number.
#[derive(Default)]
struct Holders(RefCell<HashMap<u32, Vec<WeakObject>>>);

/// The keys of all the maps, by the object's number.
#[derive(Default)]
struct Keys(RefCell<HashMap<u32, WeakObject>>);

/// The state of one `WeakReference`.
struct Referent(WeakObject);

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    table.insert("WeakReference::create".into(), Rc::new(method("WeakReference::create", "object:object:", 1, create)));
    table.insert("WeakReference::get".into(), Rc::new(method("WeakReference::get", "", 0, get)));
    table.insert("WeakMap::watch".into(), Rc::new(method("WeakMap::watch", "object:object:", 1, watch)));
    table.insert("WeakMap::held".into(), Rc::new(method("WeakMap::held", "id:int:", 1, held)));
}

/// Notes that the map holds an entry for the object, to drop it when the
/// object goes.
fn watch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (Some(map), Some(object)) = (args.this.clone(), args.object(0)) else {
        return Ok(Value::Null);
    };
    object.watch();
    interp.state::<Keys>().0.borrow_mut().insert(object.id(), object.downgrade());
    let holders = interp.state::<Holders>();
    let mut holders = holders.0.borrow_mut();
    let maps = holders.entry(object.id()).or_default();
    if !maps.iter().any(|m| m.upgrade().is_some_and(|m| m.ptr_eq(&map))) {
        maps.push(map.downgrade());
    }
    Ok(Value::Null)
}

/// The living object with the number, if a map has held it.
fn held(interp: &Interp, args: &mut Args) -> Result<Value> {
    let keys = interp.state::<Keys>();
    let object = u32::try_from(args.int(0)).ok().and_then(|id| keys.0.borrow().get(&id)?.upgrade());
    Ok(object.map_or(Value::Null, Value::Object))
}

impl Interp {
    /// Drops the `WeakMap` entries of the objects that are gone, so that what
    /// their values hold goes with them.
    pub fn forget_weak_keys(&self) {
        let gone = self.objects.take_gone();
        if gone.is_empty() {
            return;
        }
        let holders = self.state::<Holders>();
        let instances = self.state::<Instances>();
        for id in gone {
            // A weak handle still holds the dead object's memory.
            let mut known = instances.0.borrow_mut();
            if known.get(&id).is_some_and(|(referent, _)| referent.upgrade().is_none()) {
                known.remove(&id);
            }
            if known.is_empty() {
                known.shrink_to_fit();
            }
            drop(known);
            let keys = self.state::<Keys>();
            let mut keys = keys.0.borrow_mut();
            if keys.get(&id).is_some_and(|key| key.upgrade().is_none()) {
                keys.remove(&id);
            }
            if keys.is_empty() {
                keys.shrink_to_fit();
            }
            drop(keys);
            let maps = holders.0.borrow_mut().remove(&id).unwrap_or_default();
            for map in maps.iter().filter_map(WeakObject::upgrade) {
                remove_entry(&map, id);
            }
        }
        let mut holders = holders.0.borrow_mut();
        if holders.is_empty() {
            holders.shrink_to_fit();
        }
    }
}

/// The properties of a `WeakMap`, as `weak.php` declares them.
const KEYS: &str = "\0WeakMap\0keys";
pub(crate) const VALUES: &str = "\0WeakMap\0values";

/// `$map[$key] =& $variable`: the entry, which is there, becomes the reference.
pub(crate) fn bind_entry(map: &Object, id: u32, cell: blitz_runtime::Cell) {
    let mut props = map.props.borrow_mut();
    let Some(slot) = props.get_slot_mut(&Key::from_bytes(VALUES.as_bytes())) else {
        return;
    };
    let value = slot.get();
    // The property is the array's only holder while it is changed.
    slot.set(Value::Null);
    match value {
        Value::Array(mut values) => {
            Rc::make_mut(&mut values).set_slot(Key::Int(i64::from(id)), blitz_runtime::Slot::Ref(cell));
            slot.set(Value::Array(values));
        }
        other => slot.set(other),
    }
}

/// Removes `keys[id]` and `values[id]` of a map.
pub(crate) fn remove_entry(map: &Object, id: u32) {
    let key = Key::Int(i64::from(id));
    for name in [KEYS, VALUES] {
        let removed = {
            let mut props = map.props.borrow_mut();
            let Some(slot) = props.get_slot_mut(&Key::from_bytes(name.as_bytes())) else {
                continue;
            };
            let value = slot.get();
            // The property is the array's only holder while it is changed.
            slot.set(Value::Null);
            match value {
                Value::Array(mut array) => {
                    let removed = Rc::make_mut(&mut array).remove(&key);
                    Rc::make_mut(&mut array).release_room();
                    slot.set(Value::Array(array));
                    removed
                }
                other => {
                    slot.set(other);
                    None
                }
            }
        };
        drop(removed);
    }
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(object) = args.object(0) else {
        return Ok(Value::Null);
    };
    let instances = interp.state::<Instances>();
    let existing = instances.0.borrow().get(&object.id()).and_then(|(referent, reference)| {
        let same = referent.upgrade().is_some_and(|alive| alive.ptr_eq(&object));
        if same { reference.upgrade() } else { None }
    });
    if let Some(reference) = existing {
        return Ok(Value::Object(reference));
    }
    object.watch();
    let reference = interp.new_internal_object(b"WeakReference")?;
    reference.set_internal(Rc::new(Referent(object.downgrade())));
    instances.0.borrow_mut().insert(object.id(), (object.downgrade(), reference.downgrade()));
    Ok(Value::Object(reference))
}

fn get(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let referent = args.this.as_ref().and_then(|this| this.internal::<Referent>());
    Ok(referent.and_then(|r| r.0.upgrade()).map_or(Value::Null, Value::Object))
}