//! What a lazy object still has to do, and what may be asked of an object
//! about it. The rules are in the interpreter's `class/lazy.rs`.

use crate::array::Key;
use crate::object::Object;
use crate::value::Value;

#[derive(Clone)]
pub enum LazyState {
    /// The initializer has not run.
    Waiting,
    /// The initializer is running; the object behaves as an ordinary one.
    Running,
    /// A proxy whose factory has given the real instance.
    Done(Object),
}

#[derive(Clone)]
pub struct Lazy {
    pub proxy: bool,
    pub state: LazyState,
    /// The callable as the program gave it.
    pub initializer: Value,
    /// The same as a closure, which keeps the scope it was given from.
    pub closure: Value,
    pub skip_initialization_on_serialize: bool,
    /// The declared properties that initialization provides.
    pub properties: Vec<Key>,
}

impl Object {
    pub fn lazy(&self) -> Option<Lazy> {
        self.lazy.borrow().as_deref().cloned()
    }

    pub fn set_lazy(&self, lazy: Option<Lazy>) {
        let old = self.lazy.replace(lazy.map(Box::new));
        // What it held goes after the borrow has ended.
        drop(old);
    }

    /// Whether the object is lazy and not yet initialized, or a proxy.
    pub fn is_lazy(&self) -> bool {
        self.lazy.borrow().as_ref().is_some_and(|lazy| !matches!(lazy.state, LazyState::Running))
    }

    pub fn is_lazy_proxy(&self) -> bool {
        self.lazy.borrow().as_ref().is_some_and(|lazy| lazy.proxy && !matches!(lazy.state, LazyState::Running))
    }

    pub fn is_uninitialized_lazy(&self) -> bool {
        self.lazy.borrow().as_ref().is_some_and(|lazy| matches!(lazy.state, LazyState::Waiting))
    }

    /// Whether the value of this property is one initialization provides.
    pub fn is_lazy_property(&self, key: &Key) -> bool {
        self.lazy
            .borrow()
            .as_ref()
            .is_some_and(|lazy| !matches!(lazy.state, LazyState::Running) && lazy.properties.contains(key))
    }

    /// The real instance of an initialized proxy.
    pub fn lazy_instance(&self) -> Option<Object> {
        match self.lazy.borrow().as_ref().map(|lazy| &lazy.state) {
            Some(LazyState::Done(instance)) => Some(instance.clone()),
            _ => None,
        }
    }

    /// The object that holds the properties, without initializing anything.
    pub fn holder(&self) -> Object {
        let mut object = self.clone();
        while let Some(instance) = object.lazy_instance() {
            object = instance;
        }
        object
    }
}
