//! Object handles. The class itself lives in the interpreter; an object only
//! knows its class number and name.
//!
//! Two of PHP's rules live here: object numbers (`spl_object_id`) are reused,
//! the most recently freed first, and a destructor runs when the last handle
//! goes away. Dropping that last handle cannot run PHP code, so the object is
//! put on a queue that the interpreter empties at the next safe point.

use crate::array::Array;
use crate::value::Str;
use std::any::Any;
use std::cell::{Cell as Flag, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

pub struct ObjectData {
    pub id: u32,
    pub class_id: usize,
    class_name: Str,
    /// Properties in declaration order, then in the order of creation.
    /// Private and protected ones use PHP's mangled names, see `mangle`.
    pub props: RefCell<Array>,
    /// State of built-in classes (closures, generators, ...).
    pub internal: RefCell<Option<Rc<dyn Any>>>,
    /// Set for a lazy object, see `lazy.rs`.
    pub(crate) lazy: RefCell<Option<Box<crate::lazy::Lazy>>>,
    /// How a built-in class orders two of its objects.
    order: Flag<Option<Order>>,
    /// What a built-in class makes of one of its objects as a scalar.
    scalar: Flag<Option<ScalarCast>>,
    /// Set while a destructor still has to run.
    needs_destruct: Flag<bool>,
    /// Set for a key of a `WeakMap`: its end is noted in the store.
    watched: Flag<bool>,
    released: Flag<bool>,
    store: Rc<ObjectStore>,
    /// Which object made by the store this is.
    sequence: usize,
}

pub struct Object(Rc<ObjectData>);

/// The order of two objects, or `None` to compare them as any others;
/// `Some(None)` is "uncomparable".
pub type Order = fn(&Object, &Object) -> Option<Option<std::cmp::Ordering>>;

/// What an object is asked to be.
#[derive(Clone, Copy)]
pub enum Scalar {
    /// A `Value::Bool`.
    Bool,
    /// A `Value::String`, from which numbers are read too.
    Text,
    /// A `Value::Int`, for the classes an int cast alone works on.
    Int,
}

pub type ScalarCast = fn(&Object, Scalar) -> Option<crate::Value>;

/// A handle that does not keep the object alive.
#[derive(Clone)]
pub struct WeakObject(std::rc::Weak<ObjectData>);

impl WeakObject {
    pub fn upgrade(&self) -> Option<Object> {
        self.0.upgrade().map(Object)
    }
}

/// What one interpreter keeps about all its objects: the numbers in use and
/// the objects whose destructor is due. Every object refers to its store.
#[derive(Default)]
pub struct ObjectStore {
    /// Every object that exists, in the order they were made, for the cycle
    /// collector.
    live: RefCell<BTreeMap<usize, std::rc::Weak<ObjectData>>>,
    /// Objects made so far.
    made: Flag<usize>,
    last: Flag<u32>,
    free: RefCell<Vec<u32>>,
    /// Set while the last destructors run: PHP then gives no number twice.
    no_reuse: Flag<bool>,
    /// Taken numbers to be freed after the destructors that are due.
    waiting: RefCell<Vec<u32>>,
    pending: RefCell<Vec<Object>>,
    /// Watched objects that are gone, by number.
    gone: RefCell<Vec<u32>>,
}

/// A number taken for something PHP counts among its objects and scripts do
/// not see; free again when this is dropped.
pub struct TakenNumber {
    id: u32,
    store: Rc<ObjectStore>,
}

impl Drop for TakenNumber {
    fn drop(&mut self) {
        // Its owner may have an object waiting for its destructor, which PHP
        // would have freed first.
        if self.store.pending.borrow().is_empty() {
            self.store.free.borrow_mut().push(self.id);
        } else {
            self.store.waiting.borrow_mut().push(self.id);
        }
    }
}

impl ObjectStore {
    /// Room for the objects' numbers, which as in PHP is there before the
    /// script starts and so is not part of what it uses.
    pub fn make_room(&self) {
        self.free.borrow_mut().reserve(1024);
        // The map keeps its first node when the last object has gone.
        let mut live = self.live.borrow_mut();
        live.insert(usize::MAX, std::rc::Weak::new());
        live.remove(&usize::MAX);
    }

    /// Frees the numbers that waited for destructors, now that those ran.
    pub fn free_waiting_numbers(&self) {
        self.free.borrow_mut().append(&mut self.waiting.borrow_mut());
    }

    pub fn take_number(self: &Rc<Self>) -> TakenNumber {
        TakenNumber { id: self.take_id(), store: self.clone() }
    }

    fn take_id(&self) -> u32 {
        let reused = if self.no_reuse.get() { None } else { self.free.borrow_mut().pop() };
        reused.unwrap_or_else(|| {
            self.last.set(self.last.get() + 1);
            self.last.get()
        })
    }

    /// Freed numbers are no longer given to new objects.
    pub fn stop_reusing_numbers(&self) {
        self.no_reuse.set(true);
    }

    /// The highest number any object has had.
    pub fn highest_number(&self) -> u32 {
        self.last.get()
    }

    /// A handle on every object that exists, the oldest first.
    pub fn live_objects(&self) -> Vec<Object> {
        self.live.borrow().values().filter_map(std::rc::Weak::upgrade).map(Object).collect()
    }

    /// Whether a handle on a living object was released since the last call,
    /// among the first `made` objects.
    pub fn take_released(&self, made: usize) -> bool {
        let live = self.live.borrow();
        let mut any = false;
        for (&sequence, object) in live.iter() {
            // No handle is made, which would count as released in turn.
            if let Some(data) = std::rc::Weak::upgrade(object) {
                any |= data.released.replace(false) && sequence < made;
            }
        }
        any
    }

    /// How many objects have been made so far.
    pub fn made(&self) -> usize {
        self.made.get()
    }

    /// Objects whose last handle went away and whose destructor is due.
    pub fn take_pending_destructors(&self) -> Vec<Object> {
        std::mem::take(&mut *self.pending.borrow_mut())
    }

    /// Whether a destructor is due or a watched object is gone.
    pub fn has_pending_destructors(&self) -> bool {
        !self.pending.borrow().is_empty() || !self.gone.borrow().is_empty()
    }

    /// The numbers of the watched objects that went since the last call.
    pub fn take_gone(&self) -> Vec<u32> {
        std::mem::take(&mut *self.gone.borrow_mut())
    }
}

impl Object {
    pub fn new(store: &Rc<ObjectStore>, class_id: usize, class_name: Str, props: Array, has_destructor: bool) -> Object {
        let object = Object(Rc::new(ObjectData {
            id: store.take_id(),
            store: store.clone(),
            sequence: store.made.get(),
            class_id,
            class_name,
            props: RefCell::new(props),
            internal: RefCell::new(None),
            lazy: RefCell::new(None),
            order: Flag::new(None),
            scalar: Flag::new(None),
            needs_destruct: Flag::new(has_destructor),
            watched: Flag::new(false),
            released: Flag::new(false),
        }));
        store.live.borrow_mut().insert(object.0.sequence, Rc::downgrade(&object.0));
        store.made.set(store.made.get() + 1);
        object
    }

    /// Lets go of everything the object holds. For the cycle collector, once
    /// nothing outside its cycle can reach the object.
    pub fn clear(&self) {
        let props = self.0.props.replace(Array::new());
        drop(props);
        let internal = self.0.internal.take();
        drop(internal);
        self.set_lazy(None);
    }

    /// The built-in state whatever its type.
    pub fn any_internal(&self) -> Option<Rc<dyn Any>> {
        self.0.internal.borrow().clone()
    }

    pub fn id(&self) -> u32 {
        self.0.id
    }

    pub fn class_id(&self) -> usize {
        self.0.class_id
    }

    pub fn class_name(&self) -> Str {
        self.0.class_name.clone()
    }

    pub fn ptr_eq(&self, other: &Object) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn downgrade(&self) -> WeakObject {
        WeakObject(Rc::downgrade(&self.0))
    }

    /// The store is to be told when this object goes.
    pub fn watch(&self) {
        self.0.watched.set(true);
    }

    pub fn needs_destructor(&self) -> bool {
        self.0.needs_destruct.get()
    }

    /// The destructor is to run (again) when the object goes.
    pub fn enable_destructor(&self) {
        self.0.needs_destruct.set(true);
    }

    /// Forget the pending destructor: the constructor threw, or `exit` was
    /// called from it.
    pub fn disable_destructor(&self) {
        self.0.needs_destruct.set(false);
    }

    pub fn set_internal(&self, value: Rc<dyn Any>) {
        let old = self.0.internal.replace(Some(value));
        drop(old);
    }

    pub fn order(&self) -> Option<Order> {
        self.0.order.get()
    }

    pub fn set_order(&self, order: Order) {
        self.0.order.set(Some(order));
    }

    /// The object as a scalar, for the classes that have a value of their own.
    pub fn as_scalar(&self, wanted: Scalar) -> Option<crate::Value> {
        self.0.scalar.get().and_then(|cast| cast(self, wanted))
    }

    pub fn set_scalar(&self, cast: ScalarCast) {
        self.0.scalar.set(Some(cast));
    }

    /// The built-in state of the object, if it is of type `T`.
    pub fn internal<T: 'static>(&self) -> Option<Rc<T>> {
        let internal = self.0.internal.borrow().clone()?;
        internal.downcast::<T>().ok()
    }

    pub fn handle_count(&self) -> usize {
        Rc::strong_count(&self.0)
    }
}

impl std::ops::Deref for Object {
    type Target = ObjectData;
    fn deref(&self) -> &ObjectData {
        &self.0
    }
}

impl Clone for Object {
    /// Copies the handle, not the object.
    fn clone(&self) -> Object {
        Object(self.0.clone())
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // Releasing one of several handles makes the object one that may now be
        // garbage, a possible root for PHP's collector.
        if Rc::strong_count(&self.0) > 1 {
            self.0.released.set(true);
        }
        if self.0.needs_destruct.get() && Rc::strong_count(&self.0) == 1 {
            self.0.needs_destruct.set(false);
            let survivor = self.clone();
            self.0.store.pending.borrow_mut().push(survivor);
        }
    }
}

impl Drop for ObjectData {
    fn drop(&mut self) {
        self.store.live.borrow_mut().remove(&self.sequence);
        if self.watched.get() {
            self.store.gone.borrow_mut().push(self.id);
        }
        // What the object holds goes first, so that its own number is the
        // next one to be reused.
        drop(self.props.replace(Array::new()));
        drop(self.internal.take());
        drop(self.lazy.take());
        self.store.free.borrow_mut().push(self.id);
    }
}

/// The key a property is stored under: `name` for public, `\0*\0name` for
/// protected and `\0Class\0name` for private, as `(array)$object` shows.
pub fn mangle(name: &[u8], class: Option<&[u8]>) -> Vec<u8> {
    let Some(class) = class else {
        return name.to_vec();
    };
    let mut key = vec![0];
    key.extend_from_slice(class);
    key.push(0);
    key.extend_from_slice(name);
    key
}

/// The class of a private property as dumps print it: to its first zero byte,
/// which is what an anonymous class has one of.
pub fn printed_class(class: &[u8]) -> &[u8] {
    class.split(|&b| b == 0).next().unwrap_or_default()
}

/// Splits a stored key into the class part (`*` for protected) and the name.
pub fn unmangle(key: &[u8]) -> (Option<&[u8]>, &[u8]) {
    if key.first() == Some(&0)
        && let Some(mut end) = key[1..].iter().position(|&b| b == 0)
    {
        // The name of an anonymous class has a zero byte of its own.
        if let Some(more) = key[end + 2..].iter().position(|&b| b == 0) {
            end += more + 1;
        }
        return (Some(&key[1..1 + end]), &key[end + 2..]);
    }
    (None, key)
}
