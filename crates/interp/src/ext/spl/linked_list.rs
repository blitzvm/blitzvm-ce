//! The elements of an `SplDoublyLinkedList` and the places that walk them
//! (ext/spl/spl_dllist.c). The class itself is in `lists.php`.
//!
//! As in PHP, a walk stands on an element, not on a number: an element taken
//! out of the list keeps no value and no neighbours, so a walk standing on it
//! reads null and ends with its next step.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{Array, Object, Value};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// SPL_DLLIST_IT_DELETE and SPL_DLLIST_IT_LIFO.
const DELETE: i64 = 1;
const LIFO: i64 = 2;

struct Node {
    /// None once the element has been taken out of the list.
    value: RefCell<Option<Value>>,
    previous: RefCell<Weak<Node>>,
    next: RefCell<Option<Rc<Node>>>,
}

impl Node {
    fn new(value: Value) -> Rc<Node> {
        Rc::new(Node { value: RefCell::new(Some(value)), previous: RefCell::default(), next: RefCell::default() })
    }

    fn previous(&self) -> Option<Rc<Node>> {
        self.previous.borrow().upgrade()
    }

    fn next(&self) -> Option<Rc<Node>> {
        self.next.borrow().clone()
    }
}

/// Where a walk stands, and the number it gives as the key.
#[derive(Default)]
struct Walk {
    node: Option<Rc<Node>>,
    position: i64,
}

#[derive(Default)]
struct Elements {
    head: Option<Rc<Node>>,
    tail: Option<Rc<Node>>,
    count: usize,
    /// The first is the object's own, which `rewind()` and `next()` move; the
    /// others belong to the loops now running over the list.
    walks: Vec<Option<Walk>>,
}

impl Elements {
    /// Puts a value in front of `before`, or at the end.
    fn insert(&mut self, before: Option<Rc<Node>>, value: Value) {
        let node = Node::new(value);
        let previous = match &before {
            Some(next) => next.previous(),
            None => self.tail.clone(),
        };
        if let Some(previous) = &previous {
            *node.previous.borrow_mut() = Rc::downgrade(previous);
            *previous.next.borrow_mut() = Some(node.clone());
        } else {
            self.head = Some(node.clone());
        }
        if let Some(next) = &before {
            *next.previous.borrow_mut() = Rc::downgrade(&node);
        } else {
            self.tail = Some(node.clone());
        }
        *node.next.borrow_mut() = before;
        self.count += 1;
    }

    fn remove(&mut self, node: &Rc<Node>) -> Value {
        let previous = node.previous.take().upgrade();
        let next = node.next.take();
        match &previous {
            Some(previous) => *previous.next.borrow_mut() = next.clone(),
            None => self.head = next.clone(),
        }
        match &next {
            Some(next) => *next.previous.borrow_mut() = previous.as_ref().map(Rc::downgrade).unwrap_or_default(),
            None => self.tail = previous,
        }
        self.count -= 1;
        node.value.take().unwrap_or(Value::Null)
    }

    fn pop(&mut self, front: bool) -> Option<Value> {
        let end = if front { self.head.clone() } else { self.tail.clone() };
        end.map(|node| self.remove(&node))
    }

    /// The element `index` steps from the head, or from the tail.
    fn at(&self, index: i64, from_tail: bool) -> Option<Rc<Node>> {
        let mut node = if from_tail { self.tail.clone() } else { self.head.clone() };
        for _ in 0..index {
            node = node.and_then(|node| if from_tail { node.previous() } else { node.next() });
        }
        node
    }

    fn values(&self) -> impl Iterator<Item = Value> {
        std::iter::successors(self.head.clone(), |node| node.next()).filter_map(|node| node.value.borrow().clone())
    }

    fn walk(&mut self, walk: usize) -> &mut Walk {
        self.walks[walk].as_mut().expect("a walk that was started")
    }

    fn rewind(&mut self, walk: usize, flags: i64) {
        let (node, position) = match flags & LIFO != 0 {
            true => (self.tail.clone(), self.count as i64 - 1),
            false => (self.head.clone(), 0),
        };
        *self.walk(walk) = Walk { node, position };
    }

    /// `spl_dllist_it_helper_move_forward`. In delete mode the element removed
    /// is the one at the end the walk started from.
    fn advance(&mut self, walk: usize, flags: i64) -> Option<Value> {
        let lifo = flags & LIFO != 0;
        let delete = flags & DELETE != 0;
        let walk = self.walk(walk);
        let old = walk.node.take()?;
        walk.node = if lifo { old.previous() } else { old.next() };
        if lifo {
            walk.position -= 1;
        } else if !delete {
            walk.position += 1;
        }
        if delete { self.pop(!lifo) } else { None }
    }
}

/// The built-in state of a list object.
pub(crate) struct LinkedList(RefCell<Elements>);

impl LinkedList {
    fn new(values: impl IntoIterator<Item = Value>) -> LinkedList {
        let mut elements = Elements::default();
        for value in values {
            elements.insert(None, value);
        }
        // A new list, or a copy, stands on its first element.
        let own = Walk { node: elements.head.clone(), position: 0 };
        elements.walks.push(Some(own));
        LinkedList(RefCell::new(elements))
    }

    /// What the cycle collector has to see.
    pub(crate) fn values(&self) -> Vec<Value> {
        self.0.borrow().values().collect()
    }
}

/// As `spl_dllist_object_free_storage`: from the last element to the first,
/// which is the order their destructors run in. This also keeps a long list
/// from being dropped by recursion.
impl Drop for LinkedList {
    fn drop(&mut self) {
        let elements = self.0.get_mut();
        while elements.pop(false).is_some() {}
    }
}

/// A clone has a list of its own (`spl_ptr_llist_copy`).
pub(crate) fn clone_state(original: &Object, copy: &Object) {
    if let Some(list) = original.internal::<LinkedList>() {
        copy.set_internal(Rc::new(LinkedList::new(list.values())));
    }
}

/// The list of the object given first, made when first asked for.
fn list(args: &Args) -> Rc<LinkedList> {
    let object = args.object(0).expect("the list object");
    object.internal::<LinkedList>().unwrap_or_else(|| {
        let list = Rc::new(LinkedList::new([]));
        object.set_internal(list.clone());
        list
    })
}

pub(super) fn register(table: &mut Table) {
    table.add_helper("__spl_dll_count", "object:object:", count);
    table.add_helper("__spl_dll_values", "object:object:", values);
    table.add_helper("__spl_dll_push", "object:object:;value:mixed:;front:bool:", push);
    table.add_helper("__spl_dll_pop", "object:object:;front:bool:", pop);
    table.add_helper("__spl_dll_end", "object:object:;front:bool:", end);
    table.add_helper("__spl_dll_index", "index:mixed:;method:string:;type:string:", index);
    table.add_helper("__spl_dll_get", "object:object:;index:int:;flags:int:", get);
    table.add_helper("__spl_dll_set", "object:object:;index:int:;flags:int:;value:mixed:", set);
    table.add_helper("__spl_dll_add", "object:object:;index:int:;flags:int:;value:mixed:", add);
    table.add_helper("__spl_dll_unset", "object:object:;index:int:;flags:int:", unset);
    table.add_helper("__spl_dll_walk", "object:object:", start_walk);
    table.add_helper("__spl_dll_done", "object:object:;walk:int:", end_walk);
    table.add_helper("__spl_dll_rewind", "object:object:;walk:int:;flags:int:", rewind);
    table.add_helper("__spl_dll_move", "object:object:;walk:int:;flags:int:", advance);
    table.add_helper("__spl_dll_valid", "object:object:;walk:int:", valid);
    table.add_helper("__spl_dll_linked", "object:object:;walk:int:", linked);
    table.add_helper("__spl_dll_current", "object:object:;walk:int:", current);
    table.add_helper("__spl_dll_key", "object:object:;walk:int:", key);
}

fn count(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(list(args).0.borrow().count as i64))
}

fn values(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::array(Array::from_values(list(args).values())))
}

fn push(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let mut elements = list.0.borrow_mut();
    let before = if args.bool(2) { elements.head.clone() } else { None };
    elements.insert(before, args.get(1));
    Ok(Value::Null)
}

/// Null for an empty list; the class refuses that beforehand.
fn pop(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = list(args).0.borrow_mut().pop(args.bool(1));
    Ok(value.unwrap_or(Value::Null))
}

/// The first or the last value.
fn end(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let node = list.0.borrow().at(0, !args.bool(1));
    Ok(node.and_then(|node| node.value.borrow().clone()).unwrap_or(Value::Null))
}

/// An offset as `Z_PARAM_LONG` reads it, for the methods whose parameter has
/// no declared type. `type` is what the refusal asks for.
fn index(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = args.get(0);
    let method = String::from_utf8_lossy(&args.str(1)).into_owned();
    let fits = |f: f64| f.is_finite() && f >= i64::MIN as f64 && f < i64::MAX as f64;
    let lossy = |f: f64, what: String| match f.fract() != 0.0 {
        true => interp.deprecated(format!("Implicit conversion from {what} to int loses precision")),
        false => Ok(()),
    };
    let float = |f: f64| lossy(f, format!("float {}", blitz_runtime::float::format(f, -1, false))).map(|()| f as i64);
    let index = match &given {
        Value::Int(i) => Some(*i),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Float(f) if fits(*f) => Some(float(*f)?),
        Value::String(text) => match numeric::parse(text) {
            Some(Number::Int(i)) => Some(i),
            Some(Number::Float(f)) if fits(f) => {
                lossy(f, format!("float-string \"{}\"", String::from_utf8_lossy(text)))?;
                Some(f as i64)
            }
            _ => None,
        },
        Value::Null => {
            interp.deprecated(format!(
                "SplDoublyLinkedList::{method}(): Passing null to parameter #1 ($index) of type int is deprecated"
            ))?;
            Some(0)
        }
        _ => None,
    };
    index.map(Value::Int).ok_or_else(|| {
        interp.type_error(format!(
            "SplDoublyLinkedList::{method}(): Argument #1 ($index) must be of type {}, {} given",
            String::from_utf8_lossy(&args.str(2)),
            given.type_name()
        ))
    })
}

// The class has checked that the offset is in range.

fn get(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let node = list.0.borrow().at(args.int(1), args.int(2) & LIFO != 0);
    Ok(node.and_then(|node| node.value.borrow().clone()).unwrap_or(Value::Null))
}

fn set(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let node = list.0.borrow().at(args.int(1), args.int(2) & LIFO != 0);
    let old = node.and_then(|node| node.value.replace(Some(args.get(3))));
    drop(old);
    Ok(Value::Null)
}

/// At the offset one past the last this appends, whatever the direction.
fn add(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let mut elements = list.0.borrow_mut();
    let index = args.int(1);
    let before = match index == elements.count as i64 {
        true => None,
        false => elements.at(index, args.int(2) & LIFO != 0),
    };
    elements.insert(before, args.get(3));
    Ok(Value::Null)
}

fn unset(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let mut elements = list.0.borrow_mut();
    let Some(node) = elements.at(args.int(1), args.int(2) & LIFO != 0) else {
        return Ok(Value::Null);
    };
    // The object's own walk does not stay on a removed element; loops do.
    let own = elements.walk(0);
    if own.node.as_ref().is_some_and(|at| Rc::ptr_eq(at, &node)) {
        own.node = None;
    }
    let removed = elements.remove(&node);
    drop(elements);
    drop(removed);
    Ok(Value::Null)
}

fn start_walk(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let walks = &mut list.0.borrow_mut().walks;
    let free = walks.iter().position(Option::is_none).unwrap_or(walks.len());
    if free == walks.len() {
        walks.push(None);
    }
    walks[free] = Some(Walk::default());
    Ok(Value::Int(free as i64))
}

fn end_walk(_interp: &Interp, args: &mut Args) -> Result<Value> {
    // The cycle collector may have emptied the object already.
    if let Some(slot) = list(args).0.borrow_mut().walks.get_mut(args.int(1) as usize) {
        *slot = None;
    }
    Ok(Value::Null)
}

fn rewind(_interp: &Interp, args: &mut Args) -> Result<Value> {
    list(args).0.borrow_mut().rewind(args.int(1) as usize, args.int(2));
    Ok(Value::Null)
}

fn advance(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let removed = list.0.borrow_mut().advance(args.int(1) as usize, args.int(2));
    drop(removed);
    Ok(Value::Null)
}

/// Whether the walk stands on an element, in the list or taken out of it.
fn valid(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(list(args).0.borrow_mut().walk(args.int(1) as usize).node.is_some()))
}

/// Whether the walk stands on an element that is still in the list.
fn linked(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let mut elements = list.0.borrow_mut();
    let node = &elements.walk(args.int(1) as usize).node;
    Ok(Value::Bool(node.as_ref().is_some_and(|node| node.value.borrow().is_some())))
}

fn current(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list(args);
    let mut elements = list.0.borrow_mut();
    let node = &elements.walk(args.int(1) as usize).node;
    Ok(node.as_ref().and_then(|node| node.value.borrow().clone()).unwrap_or(Value::Null))
}

fn key(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(list(args).0.borrow_mut().walk(args.int(1) as usize).position))
}
