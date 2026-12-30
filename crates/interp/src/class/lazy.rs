//! Lazy objects: an object whose initialization waits until one of its
//! properties is needed. A ghost is initialized in place; a proxy asks a
//! factory for a real instance and hands every property access on to it.
//!
//! Follows `Zend/zend_lazy_objects.c` and the lazy object parts of
//! `ext/reflection/php_reflection.c` in php-src (PHP 8.6). Authors: Arnaud Le
//! Blanc and others; Copyright © The PHP Group and Contributors. Licence:
//! Modified BSD License (BSD-3-Clause).

use super::property::restore_declared_order;
use super::{Class, PropertyInfo};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Lazy, LazyState, Object, Value};
use blitz_syntax::ast::ClassKind;
use std::rc::Rc;

/// `ReflectionClass::SKIP_INITIALIZATION_ON_SERIALIZE`
pub const SKIP_INITIALIZATION_ON_SERIALIZE: i64 = 8;
/// `ReflectionClass::SKIP_DESTRUCTOR`
pub const SKIP_DESTRUCTOR: i64 = 16;

/// What `newLazyGhost()` and its relatives are asked to do.
pub struct Request {
    pub proxy: bool,
    pub initializer: Value,
    pub closure: Value,
    pub options: i64,
}

impl Interp {
    /// Only user classes and `stdClass` can be lazy.
    fn check_can_be_lazy(&self, class: &Rc<Class>) -> Result<()> {
        let mut current = Some(class);
        while let Some(c) = current {
            if c.internal && c.name.as_slice() != b"stdClass" {
                let why = match c.id == class.id {
                    true => "is internal".to_string(),
                    false => format!("inherits internal class {}", c.name_str()),
                };
                return Err(self.error(format!(
                    "Cannot make instance of internal class lazy: {} {why}",
                    class.name_str()
                )));
            }
            current = c.parent.as_ref();
        }
        Ok(())
    }

    /// The value a property has before anything is written to it.
    fn default_value(&self, info: &PropertyInfo) -> Result<Value> {
        Ok(match &info.default {
            Some(default) => self.property_default_value(info, default)?,
            None if info.type_.is_some() => Value::Uninit,
            None => Value::Null,
        })
    }

    fn default_for(&self, class: &Class, key: &Key) -> Result<Value> {
        let info = class.layout.iter().find(|info| Key::from_str_value(&info.key) == *key);
        match info {
            Some(info) => self.default_value(info),
            None => Ok(Value::Null),
        }
    }

    /// A new lazy instance of `class`.
    pub fn new_lazy_object(&self, class: &Rc<Class>, request: Request) -> Result<Object> {
        self.check_can_be_lazy(class)?;
        if class.kind != ClassKind::Class || class.is_abstract {
            // The same refusal as `new`.
            self.instantiate(class)?;
        }
        let mut properties = Array::new();
        let mut waiting = Vec::new();
        for info in class.layout.iter().filter(|info| !info.is_virtual) {
            // A default that cannot be evaluated fails now.
            self.default_value(info)?;
            let key = Key::from_str_value(&info.key);
            properties.set(key.clone(), Value::Uninit);
            waiting.push(key);
        }
        let destructor = class.methods.contains_key(b"__destruct".as_slice());
        let object = Object::new(&self.objects, class.id, class.name.clone(), properties, destructor);
        if destructor {
            self.destructible.borrow_mut().push(object.downgrade());
        }
        make_wait(&object, request, waiting);
        Ok(object)
    }

    /// `resetAsLazyGhost()` and `resetAsLazyProxy()`: makes an existing object
    /// lazy again, as far as `class` declares its properties.
    pub fn reset_as_lazy(&self, object: &Object, class: &Rc<Class>, request: Request) -> Result<()> {
        self.check_can_be_lazy(class)?;
        if object.lazy_instance().is_some() {
            object.set_lazy(None);
            // The real instance goes while the proxy is an ordinary object.
            self.run_destructors()?;
        } else if object.lazy().is_some() {
            return Err(self.error("Can not reset an object while it is being initialized"));
        } else if request.options & SKIP_DESTRUCTOR == 0 && object.needs_destructor() {
            object.disable_destructor();
            self.destruct(object)?;
        }
        let own = self.class_of(object);
        if own.methods.contains_key(b"__destruct".as_slice()) {
            object.enable_destructor();
            self.destructible.borrow_mut().push(object.downgrade());
        }

        // The dynamic properties go.
        let declared: Vec<Key> = own.layout.iter().map(|info| Key::from_str_value(&info.key)).collect();
        let dynamic: Vec<Key> = {
            let properties = object.props.borrow();
            properties.iter().map(|(key, _)| key.clone()).filter(|key| !declared.contains(key)).collect()
        };
        for key in dynamic {
            let old = object.props.borrow_mut().remove(&key);
            drop(old);
        }

        let mut waiting = Vec::new();
        for info in class.layout.iter().filter(|info| !info.is_virtual) {
            let key = Key::from_str_value(&info.key);
            let current = object.props.borrow().get(&key);
            let written = current.is_some_and(|value| !matches!(value, Value::Uninit));
            // A readonly property that can never be written again stays.
            if written && info.is_readonly && (own.is_final || info.is_final) {
                continue;
            }
            let old = object.props.borrow_mut().remove(&key);
            drop(old);
            object.props.borrow_mut().set(key.clone(), Value::Uninit);
            waiting.push(key);
        }
        restore_declared_order(object, &own);
        make_wait(object, request, waiting);
        self.run_destructors()
    }

    /// The object to carry on with where the properties of `object` are
    /// needed: a lazy object is initialized first, and an initialized proxy
    /// stands for its real instance.
    pub fn lazy_target(&self, object: &Object) -> Result<Object> {
        let mut object = object.clone();
        loop {
            match object.lazy() {
                Some(lazy) => match lazy.state {
                    LazyState::Waiting if lazy.proxy => object = self.initialize_proxy(&object, lazy)?,
                    LazyState::Waiting => {
                        self.initialize_ghost(&object, lazy)?;
                        return Ok(object);
                    }
                    LazyState::Running => return Ok(object),
                    LazyState::Done(instance) => object = instance,
                },
                None => return Ok(object),
            }
        }
    }

    /// Runs the initializer of a ghost. If it fails the object is as before.
    fn initialize_ghost(&self, object: &Object, lazy: Lazy) -> Result<()> {
        let class = self.class_of(object);
        let before = object.props.borrow().clone();
        object.set_lazy(Some(Lazy { state: LazyState::Running, ..lazy.clone() }));
        let result = self.run_initializer(object, &class, &lazy);
        match result {
            Ok(()) => object.set_lazy(None),
            Err(_) => revert(object, before, lazy),
        }
        result
    }

    fn run_initializer(&self, object: &Object, class: &Class, lazy: &Lazy) -> Result<()> {
        for key in &lazy.properties {
            let value = self.default_for(class, key)?;
            object.props.borrow_mut().set(key.clone(), value);
        }
        let returned = self.call_value(&lazy.closure, vec![Value::Object(object.clone())])?;
        if !returned.is_null() {
            return Err(self.type_error("Lazy object initializer must return NULL or no value"));
        }
        Ok(())
    }

    /// Asks the factory of a proxy for the real instance.
    fn initialize_proxy(&self, object: &Object, lazy: Lazy) -> Result<Object> {
        let before = object.props.borrow().clone();
        object.set_lazy(Some(Lazy { state: LazyState::Running, ..lazy.clone() }));
        let instance = match self.run_factory(object, &lazy) {
            Ok(instance) => instance,
            Err(unwind) => {
                revert(object, before, lazy);
                return Err(unwind);
            }
        };
        // Every property is the instance's from now on.
        let class = self.class_of(&instance);
        let mut properties = Array::new();
        let mut waiting = Vec::new();
        for info in class.layout.iter().filter(|info| !info.is_virtual) {
            let key = Key::from_str_value(&info.key);
            properties.set(key.clone(), Value::Uninit);
            waiting.push(key);
        }
        object.set_lazy(Some(Lazy {
            state: LazyState::Done(instance.clone()),
            initializer: Value::Null,
            closure: Value::Null,
            properties: waiting,
            ..lazy
        }));
        let old = object.props.replace(properties);
        drop(old);
        drop(before);
        Ok(instance)
    }

    fn run_factory(&self, object: &Object, lazy: &Lazy) -> Result<Object> {
        let returned = self.call_value(&lazy.closure, vec![Value::Object(object.clone())])?;
        let class = self.class_of(object);
        let Value::Object(instance) = returned else {
            return Err(self.type_error(format!(
                "Lazy proxy factory must return an instance of a class compatible with {}, {} returned",
                class.name_str(),
                returned.type_name()
            )));
        };
        let real = self.class_of(&instance);
        if !stands_for(&class, &real) {
            return Err(self.type_error(format!(
                "The real instance class {} is not compatible with the proxy class {}. The proxy must be a instance \
                 of the same class as the real instance, or a sub-class with no additional properties, and no \
                 overrides of the __destructor or __clone methods.",
                real.name_str(),
                class.name_str()
            )));
        }
        if instance.ptr_eq(object) || instance.is_lazy() {
            return Err(self.error("Lazy proxy factory must return a non-lazy object"));
        }
        Ok(instance)
    }

    /// `markLazyObjectAsInitialized()`: the properties still waiting get their
    /// default values and the initializer is never run.
    pub fn mark_lazy_as_initialized(&self, object: &Object) -> Result<()> {
        let Some(lazy) = object.lazy() else {
            return Ok(());
        };
        if !matches!(lazy.state, LazyState::Waiting) {
            return Ok(());
        }
        let class = self.class_of(object);
        for key in &lazy.properties {
            let value = self.default_for(&class, key)?;
            object.props.borrow_mut().set(key.clone(), value);
        }
        object.set_lazy(None);
        Ok(())
    }

    /// `ReflectionProperty::skipLazyInitialization()`
    pub fn skip_lazy_initialization(&self, object: &Object, key: &Key) -> Result<()> {
        if !object.is_lazy_property(key) {
            return Ok(());
        }
        let class = self.class_of(object);
        let value = self.default_for(&class, key)?;
        object.props.borrow_mut().set(key.clone(), value);
        no_longer_waits(object, key);
        Ok(())
    }

    /// Runs `write`, which stores a property value, without initializing the
    /// object: what `setRawValueWithoutLazyInitialization()` does.
    pub fn write_without_initialization(
        &self,
        object: &Object,
        key: &Key,
        write: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let was_lazy = object.is_lazy_property(key);
        if was_lazy {
            let mut lazy = object.lazy().expect("has a lazy property");
            lazy.properties.retain(|waiting| waiting != key);
            object.set_lazy(Some(lazy));
        }
        let result = write();
        if was_lazy && let Some(mut lazy) = object.lazy() {
            let unwritten = matches!(object.props.borrow().get(key), Some(Value::Uninit));
            if result.is_err() && unwritten && object.is_uninitialized_lazy() {
                lazy.properties.push(key.clone());
                object.set_lazy(Some(lazy));
            } else if lazy.properties.is_empty() && object.is_uninitialized_lazy() {
                object.set_lazy(None);
            }
        }
        result
    }
}

/// Makes `object` wait for its initializer. An object with no property to wait
/// for is not lazy.
fn make_wait(object: &Object, request: Request, properties: Vec<Key>) {
    if properties.is_empty() {
        return;
    }
    object.set_lazy(Some(Lazy {
        proxy: request.proxy,
        state: LazyState::Waiting,
        initializer: request.initializer,
        closure: request.closure,
        skip_initialization_on_serialize: request.options & SKIP_INITIALIZATION_ON_SERIALIZE != 0,
        properties,
    }));
}

fn no_longer_waits(object: &Object, key: &Key) {
    if let Some(mut lazy) = object.lazy() {
        lazy.properties.retain(|waiting| waiting != key);
        let realized = lazy.properties.is_empty() && matches!(lazy.state, LazyState::Waiting);
        object.set_lazy((!realized).then_some(lazy));
    }
}

/// Takes back what a failed initializer did to the properties.
fn revert(object: &Object, before: Array, lazy: Lazy) {
    let old = object.props.replace(before);
    drop(old);
    object.set_lazy(Some(lazy));
}

/// Whether a proxy of class `proxy` can stand for an instance of `real`.
fn stands_for(proxy: &Class, real: &Class) -> bool {
    let same = |name: &[u8]| match (proxy.method(name), real.method(name)) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b) || a.class_id == b.class_id,
        (None, None) => true,
        _ => false,
    };
    proxy.id == real.id
        || proxy.is_a(real.id)
            && proxy.properties.len() == real.properties.len()
            && same(b"__destruct")
            && same(b"__clone")
}
