//! The cycle collector: frees objects that only each other refer to, which
//! reference counting alone never does.
//!
//! It walks everything reachable from the existing objects and counts, for
//! each object, array and reference, the handles held by the others. One with
//! more handles than that is in use from outside, and so is all it leads to.
//! What is left is garbage.

use crate::call::closure::ClosureData;
use crate::control::Result;
use crate::ext::spl::linked_list::LinkedList;
use crate::fiber::Fiber;
use crate::generator::Generator;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Key, LazyState, Object, Slot, Value};
use std::cell::{Cell as Flag, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

/// PHP's first threshold, counted here in new objects.
const STEP: usize = 10_000;
/// GC_THRESHOLD_TRIGGER.
const TOO_FEW: usize = 100;

pub struct Collector {
    running: Flag<bool>,
    pub runs: Flag<usize>,
    /// The objects made by the last run.
    seen: Flag<usize>,
    pub collected: Flag<usize>,
    pub threshold: Flag<usize>,
    /// The number of objects and references made at which to collect by itself.
    next: Flag<usize>,
    /// References noted so far.
    noted: Flag<usize>,
    /// The references that array elements have been made of, by address. Arrays
    /// that refer to each other without an object do so through one of these.
    references: RefCell<HashMap<usize, Weak<RefCell<Value>>>>,
    /// The number of references at which to forget the ones that are gone.
    prune_at: Flag<usize>,
}

impl Default for Collector {
    fn default() -> Collector {
        Collector {
            running: Flag::new(false),
            runs: Flag::new(0),
            seen: Flag::new(0),
            collected: Flag::new(0),
            threshold: Flag::new(STEP + 1),
            next: Flag::new(STEP),
            noted: Flag::new(0),
            references: RefCell::default(),
            prune_at: Flag::new(STEP),
        }
    }
}

impl Collector {
    /// Takes note of a reference that an array element now holds.
    pub fn note_reference(&self, cell: &Cell) {
        let mut references = self.references.borrow_mut();
        if references.insert(Rc::as_ptr(cell) as usize, Rc::downgrade(cell)).is_none() {
            self.noted.set(self.noted.get() + 1);
        }
        if references.len() >= self.prune_at.get() {
            references.retain(|_, reference| reference.strong_count() > 0);
            self.prune_at.set((2 * references.len()).max(STEP));
        }
    }

    /// The references noted that still exist and hold an array.
    pub(crate) fn array_references(&self) -> Vec<Cell> {
        let references = self.references.borrow();
        let alive = references.values().filter_map(Weak::upgrade);
        alive.filter(|cell| matches!(*cell.borrow(), Value::Array(_))).collect()
    }
}

enum Handle {
    Object(Object),
    Array(Rc<Array>),
    Reference(Cell),
}

impl Handle {
    fn address(&self) -> usize {
        match self {
            Handle::Object(object) => std::ptr::from_ref(&**object) as usize,
            Handle::Array(array) => Rc::as_ptr(array) as usize,
            Handle::Reference(cell) => Rc::as_ptr(cell) as usize,
        }
    }

    fn handle_count(&self) -> usize {
        match self {
            Handle::Object(object) => object.handle_count(),
            Handle::Array(array) => Rc::strong_count(array),
            Handle::Reference(cell) => Rc::strong_count(cell),
        }
    }

    fn of(value: &Value) -> Option<Handle> {
        match value {
            Value::Object(object) => Some(Handle::Object(object.clone())),
            Value::Array(array) => Some(Handle::Array(array.clone())),
            _ => None,
        }
    }

    fn of_slot(slot: &Slot) -> Option<Handle> {
        match slot {
            Slot::Value(value) => Handle::of(value),
            Slot::Ref(cell) => Some(Handle::Reference(cell.clone())),
        }
    }

    /// Calls `found` for every handle this one holds.
    fn children(&self, found: &mut dyn FnMut(Handle)) {
        match self {
            Handle::Object(object) => {
                object.props.borrow().iter().filter_map(|(_, slot)| Handle::of_slot(slot)).for_each(&mut *found);
                if let Some(lazy) = object.lazy() {
                    if let LazyState::Done(instance) = lazy.state {
                        found(Handle::Object(instance));
                    }
                    for value in [&lazy.initializer, &lazy.closure] {
                        Handle::of(value).into_iter().for_each(&mut *found);
                    }
                }
                if let Some(generator) = object.internal::<Generator>() {
                    generator.held_slots().iter().filter_map(Handle::of_slot).for_each(&mut *found);
                }
                if let Some(fiber) = object.internal::<Fiber>() {
                    fiber.held_values().iter().filter_map(Handle::of).for_each(&mut *found);
                }
                if let Some(list) = object.internal::<LinkedList>() {
                    list.values().iter().filter_map(Handle::of).for_each(&mut *found);
                }
                // Other built-in state is not looked into: what it holds then
                // counts as in use.
                if let Some(closure) = object.internal::<ClosureData>() {
                    if let Some(this) = &closure.this {
                        found(Handle::Object(this.clone()));
                    }
                    // The state is shared by nothing but this object.
                    closure.bound.iter().filter_map(|(_, slot)| Handle::of_slot(slot)).for_each(&mut *found);
                }
            }
            Handle::Array(array) => array.iter().filter_map(|(_, slot)| Handle::of_slot(slot)).for_each(found),
            Handle::Reference(cell) => {
                if let Some(child) = Handle::of(&cell.borrow()) {
                    found(child);
                }
            }
        }
    }
}

struct Node {
    handle: Handle,
    incoming: usize,
    children: Vec<usize>,
    in_use: bool,
}

/// An entry of a WeakMap: the map keeps the value only while something else
/// keeps the key, so these are not among any node's children.
struct WeakEntry {
    map: usize,
    key: u32,
    value: usize,
}

/// The array in which a WeakMap holds its values.
fn weak_values(handle: &Handle) -> Option<Rc<Array>> {
    let Handle::Object(object) = handle else {
        return None;
    };
    if object.class_name().as_slice() != b"WeakMap" {
        return None;
    }
    match object.props.borrow().get_str(crate::ext::weak::VALUES) {
        Some(Value::Array(values)) => Some(values),
        _ => None,
    }
}

/// Marks everything reachable from `used`.
fn mark(nodes: &mut [Node], mut used: Vec<usize>) {
    while let Some(id) = used.pop() {
        if !nodes[id].in_use {
            nodes[id].in_use = true;
            used.extend_from_slice(&nodes[id].children);
        }
    }
}

/// What nothing outside its own cycles refers to.
struct Garbage {
    objects: Vec<Object>,
    references: Vec<Cell>,
    /// How many objects and arrays that is.
    count: usize,
    /// The WeakMap entries whose key is among the objects.
    entries: Vec<(Object, u32)>,
}

fn garbage(objects: Vec<Object>, references: Vec<Cell>) -> Garbage {
    let mut nodes: Vec<Node> = Vec::new();
    let mut index = HashMap::new();
    let starts = objects.into_iter().map(Handle::Object).chain(references.into_iter().map(Handle::Reference));
    for handle in starts {
        index.insert(handle.address(), nodes.len());
        nodes.push(Node { handle, incoming: 0, children: Vec::new(), in_use: false });
    }
    // The values arrays of the WeakMaps, by their node: the map's node.
    let mut weak_arrays = HashMap::new();
    let mut weak_entries: Vec<WeakEntry> = Vec::new();
    let mut at = 0;
    while at < nodes.len() {
        let mut held = Vec::new();
        nodes[at].handle.children(&mut |child| held.push(child));
        let values = weak_values(&nodes[at].handle);
        let map = weak_arrays.get(&at).copied();
        let keys: Vec<u32> = match (&nodes[at].handle, map) {
            // In step with children(), which leaves out what holds no handle.
            (Handle::Array(array), Some(_)) => array
                .iter()
                .filter(|(_, slot)| Handle::of_slot(slot).is_some())
                .map(|(key, _)| match key {
                    Key::Int(id) => *id as u32,
                    Key::Str(_) => 0,
                })
                .collect(),
            _ => Vec::new(),
        };
        for (position, child) in held.into_iter().enumerate() {
            let is_values = matches!((&child, &values), (Handle::Array(a), Some(v)) if Rc::ptr_eq(a, v));
            let address = child.address();
            let id = match index.get(&address) {
                Some(&id) => id,
                None => {
                    index.insert(address, nodes.len());
                    nodes.push(Node { handle: child, incoming: 0, children: Vec::new(), in_use: false });
                    nodes.len() - 1
                }
            };
            nodes[id].incoming += 1;
            if is_values {
                weak_arrays.insert(id, at);
            }
            match map {
                Some(map) => weak_entries.push(WeakEntry { map, key: keys[position], value: id }),
                None => nodes[at].children.push(id),
            }
        }
        drop(values);
        at += 1;
    }
    // One handle of each is the node's own.
    let used: Vec<usize> =
        (0..nodes.len()).filter(|&i| nodes[i].handle.handle_count() > nodes[i].incoming + 1).collect();
    mark(&mut nodes, used);
    let objects_by_id: HashMap<u32, usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, node)| match &node.handle {
            Handle::Object(object) => Some((object.id(), i)),
            _ => None,
        })
        .collect();
    let kept = |nodes: &[Node], key: u32| objects_by_id.get(&key).is_none_or(|&i| nodes[i].in_use);
    loop {
        let more: Vec<usize> = weak_entries
            .iter()
            .filter(|entry| nodes[entry.map].in_use && !nodes[entry.value].in_use && kept(&nodes, entry.key))
            .map(|entry| entry.value)
            .collect();
        if more.is_empty() {
            break;
        }
        mark(&mut nodes, more);
    }
    let entries = weak_entries
        .iter()
        .filter(|entry| !kept(&nodes, entry.key))
        .filter_map(|entry| match &nodes[entry.map].handle {
            Handle::Object(map) => Some((map.clone(), entry.key)),
            _ => None,
        })
        .collect();
    let mut found = Garbage { objects: Vec::new(), references: Vec::new(), count: 0, entries };
    for node in nodes {
        if node.in_use {
            continue;
        }
        match node.handle {
            Handle::Object(object) => {
                found.count += 1;
                found.objects.push(object);
            }
            Handle::Array(_) => found.count += 1,
            Handle::Reference(cell) => found.references.push(cell),
        }
    }
    found
}

impl Interp {
    /// Whether enough has been made that could be part of a cycle to collect
    /// without being asked.
    pub fn collection_due(&self) -> bool {
        self.objects.made() + self.gc.noted.get() >= self.gc.next.get() && self.ini.get_bool("zend.enable_gc")
    }

    /// `gc_collect_cycles()`: gives the number of objects and arrays freed.
    pub fn collect_cycles(&self) -> Result<usize> {
        // A destructor may ask again.
        if self.gc.running.replace(true) {
            return Ok(0);
        }
        let result = self.collect();
        self.gc.running.set(false);
        result
    }

    fn collect(&self) -> Result<usize> {
        // PHP counts a run only when it had possible roots to look at. The
        // handles the interpreter holds for a moment make a new object look
        // like one, so only those that were there at the last run are asked.
        // This is an approximation: objects made since the last run are not
        // counted as possible roots.
        let mut rooted = self.objects.take_released(self.gc.seen.get());
        let search = || garbage(self.objects.live_objects(), self.gc.array_references());
        let mut found = search();
        // Every destructor runs; what they throw travels on afterwards.
        let mut thrown = Ok(());
        if found.objects.iter().any(Object::needs_destructor) {
            // PHP counts the second look as a run of its own.
            self.gc.runs.set(self.gc.runs.get() + 1);
            for object in &found.objects {
                if object.needs_destructor() {
                    object.disable_destructor();
                    let next = self.destruct(object);
                    thrown = match thrown {
                        Ok(()) => next,
                        Err(earlier) => Err(self.thrown_on_the_way(earlier, next)),
                    };
                }
            }
            // A destructor may have brought some of them back.
            drop(found);
            found = search();
        }
        // Forgets what the search itself released. What the garbage lets go of
        // from here on is kept for the next run.
        self.objects.take_released(0);
        self.gc.seen.set(self.objects.made());
        for (map, key) in &found.entries {
            crate::ext::weak::remove_entry(map, *key);
        }
        for object in &found.objects {
            object.clear();
        }
        for reference in &found.references {
            // The array goes after the borrow has ended.
            let value = reference.replace(Value::Null);
            drop(value);
        }
        let count = found.count;
        drop(found);
        self.run_destructors()?;
        rooted |= count > 0;
        if rooted {
            self.gc.runs.set(self.gc.runs.get() + 1);
            self.gc.collected.set(self.gc.collected.get() + count);
        }
        // As `gc_adjust_threshold`: wait longer when there was almost nothing
        // to do, and come back step by step when there was.
        let threshold = self.gc.threshold.get();
        if count < TOO_FEW {
            self.gc.threshold.set(threshold + STEP);
        } else if threshold > STEP + 1 {
            self.gc.threshold.set(threshold - STEP);
        }
        self.gc.next.set(self.objects.made() + self.gc.noted.get() + self.gc.threshold.get() - 1);
        thrown.map(|()| count)
    }
}
