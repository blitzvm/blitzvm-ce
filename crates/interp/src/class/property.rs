//! Reading and writing `$object->name`: declared and dynamic properties,
//! visibility, types, readonly, hooks and the magic methods.
//!
//! Follows `Zend/zend_object_handlers.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::{Class, PropertyInfo};
use crate::call::{visibility_word, Context, Passed};
use crate::control::{Result, Unwind};
use crate::ext::simplexml;
#[cfg(feature = "xmlreader")]
use crate::ext::xmlreader;
use crate::interp::Interp;
use blitz_runtime::object::unmangle;
use crate::place::Step;
use blitz_runtime::{Array, Cell, Key, Object, Slot, Str, Value};
use blitz_syntax::ast::Visibility;
use std::rc::Rc;

const GUARD_GET: u8 = 1;
const GUARD_SET: u8 = 2;
const GUARD_ISSET: u8 = 3;
const GUARD_UNSET: u8 = 4;
const GUARD_HOOK: u8 = 5;

/// Why the storage of a property is asked for.
#[derive(Clone, Copy, PartialEq)]
enum ReferenceFor {
    /// A reference the program holds on to, as `&$object->name`.
    Keeping,
    /// To change something inside the value.
    Changing,
    /// To put another reference in its place.
    Binding,
}

/// What a property name means for one object, seen from one class.
struct Access {
    /// The declaration, if the class declares the name.
    info: Option<Rc<PropertyInfo>>,
    /// Where the value is stored in the object.
    key: Key,
    /// The code may not see the declared property.
    hidden: bool,
}

impl Interp {
    fn access(&self, class: &Rc<Class>, name: &[u8], scope: Option<usize>) -> Access {
        // A private property of the code's own class wins, even over a
        // property of the same name in a subclass.
        if let Some(scope) = scope
            && scope != class.id
            && class.is_a(scope)
            && let Some(own) = self.class(scope).properties.get(name)
            && own.visibility == Visibility::Private
            && own.class_id == scope
            && (!own.is_static || class.properties.get(name).is_some_and(|info| info.is_static))
        {
            // Two statics: the code's own is found, which is no property of
            // the object either.
            return match own.is_static {
                true => Access { info: None, key: Key::from_bytes(name), hidden: false },
                false => Access { info: Some(own.clone()), key: Key::Str(own.key.clone()), hidden: false },
            };
        }
        let dynamic = || Key::from_bytes(name);
        match class.properties.get(name) {
            // Visibility is looked at before a property is found to be static.
            Some(info) => {
                let hidden = match info.visibility {
                    Visibility::Public => false,
                    Visibility::Private => scope != Some(info.class_id),
                    Visibility::Protected => !scope.is_some_and(|s| self.related(s, self.prototype_class(info))),
                };
                // An inherited private property does not exist for others.
                if hidden && info.visibility == Visibility::Private && info.class_id != class.id {
                    return Access { info: None, key: dynamic(), hidden: false };
                }
                if info.is_static && !hidden {
                    return Access { info: None, key: dynamic(), hidden: false };
                }
                Access { info: Some(info.clone()), key: Key::Str(info.key.clone()), hidden }
            }
            None => Access { info: None, key: dynamic(), hidden: false },
        }
    }

    /// `->name` of a static property looks for a property of the object, which
    /// PHP remarks on unless the class has the magic method that could answer.
    fn notice_static_use(
        &self,
        class: &Rc<Class>,
        access: &Access,
        magic: &[u8],
        name: &[u8],
        scope: Option<usize>,
    ) -> Result<()> {
        // A parent's code also finds its own private property from an object
        // of a child class (`zend_get_property_offset`).
        let own_private = || {
            scope.is_some_and(|s| {
                class.is_a(s)
                    && self.class(s).properties.get(name).is_some_and(|own| {
                        own.is_static && own.class_id == s && matches!(own.visibility, Visibility::Private)
                    })
            })
        };
        if access.info.is_none()
            && class.method(magic).is_none()
            && let Some(info) = class.properties.get(name)
            && info.is_static
            && (own_private()
                || match info.visibility {
                    Visibility::Public => true,
                    Visibility::Private => scope == Some(info.class_id),
                    Visibility::Protected => scope.is_some_and(|s| self.related(s, self.prototype_class(info))),
                })
        {
            let property = self.property_text(class, name);
            self.notice(&format!("Accessing static property {property} as non static"))?;
        }
        Ok(())
    }

    /// Runs `action` with the guard of a magic method or hook set. `None` if
    /// it is already set: we are inside that very method.
    fn guarded<T>(
        &self,
        object: &Object,
        name: &[u8],
        kind: u8,
        action: impl FnOnce() -> Result<T>,
    ) -> Result<Option<T>> {
        let key = (object.id(), name.to_vec(), kind);
        if !self.property_guards.borrow_mut().insert(key.clone()) {
            return Ok(None);
        }
        let result = action();
        self.property_guards.borrow_mut().remove(&key);
        result.map(Some)
    }

    /// Sets the guard of a hook for a body that runs apart from the call that
    /// made it. False if it is set already.
    pub(crate) fn enter_hook(&self, object: &Object, name: &[u8]) -> bool {
        self.property_guards.borrow_mut().insert((object.id(), name.to_vec(), GUARD_HOOK))
    }

    pub(crate) fn leave_hook(&self, object: &Object, name: &[u8]) {
        self.property_guards.borrow_mut().remove(&(object.id(), name.to_vec(), GUARD_HOOK));
    }

    fn guard_is_set(&self, object: &Object, name: &[u8], kind: u8) -> bool {
        self.property_guards.borrow().contains(&(object.id(), name.to_vec(), kind))
    }

    /// Calls `__get`, `__set`, `__isset` or `__unset` if the class has it and
    /// is not already in it for this property.
    fn magic(
        &self,
        object: &Object,
        class: &Rc<Class>,
        method: &[u8],
        kind: u8,
        name: &Str,
        value: Option<Value>,
    ) -> Result<Option<(Value, Option<Cell>)>> {
        // An ArrayObject with ARRAY_AS_PROPS answers for a property it does
        // not have itself, whatever magic methods a subclass declares.
        let element = self.array_object_as_props(object)
            && class.properties.get(name.as_slice()).is_none()
            && !object.props.borrow().contains_key(&Key::from_str_value(name));
        let declaring = if element { self.find_class(b"ArrayObject") } else { None };
        let Some(method) = declaring.as_ref().unwrap_or(class).method(method).cloned() else {
            return Ok(None);
        };
        self.guarded(object, name, kind, || {
            let mut args = vec![Passed::value(Value::String(name.clone()))];
            args.extend(value.map(Passed::value));
            self.call_method(&method, Some(object.clone()), class.id, args)
        })
    }

    /// What `__get` gave for a declared property that the code may see (one
    /// that was unset) has to suit its type.
    fn unset_property_value(&self, class: &Rc<Class>, access: &Access, value: Value) -> Result<Value> {
        let Some(info) = access.info.as_ref().filter(|_| !access.hidden) else {
            return Ok(value);
        };
        let Some(type_) = &info.type_ else {
            return Ok(value);
        };
        let strict = class.method(b"__get").and_then(|method| method.function()).is_some_and(|f| f.strict);
        match self.coerce_to_type(value, type_, Some(info.class_id), Some(info.class_id), strict)? {
            Ok(value) => Ok(value),
            Err(value) => {
                let owner = self.class(info.class_id);
                Err(self.type_error(format!(
                    "Value of type {} returned from {}::__get() must be compatible with unset property {} of type {}",
                    value.type_name(),
                    owner.name_str(),
                    self.property_text(&owner, &info.name),
                    self.declared_type_display(type_, info.class_id)
                )))
            }
        }
    }

    /// Runs `action` on the object that holds the properties of the lazy
    /// `object`, initializing it first. Inside a magic method or hook of
    /// this property, the real instance of a proxy is inside it too.
    fn through_lazy<T>(
        &self,
        object: &Object,
        name: &[u8],
        kind: u8,
        action: impl FnOnce(&Object) -> Result<T>,
    ) -> Result<T> {
        let target = self.lazy_target(object)?;
        let mut added = Vec::new();
        if !target.ptr_eq(object) {
            for kind in [kind, GUARD_HOOK] {
                let guard = (target.id(), name.to_vec(), kind);
                if self.guard_is_set(object, name, kind) && self.property_guards.borrow_mut().insert(guard.clone()) {
                    added.push(guard);
                }
            }
        }
        let result = action(&target);
        for guard in added {
            self.property_guards.borrow_mut().remove(&guard);
        }
        result
    }

    /// The real instance of a proxy, when it is already inside its own magic
    /// method for this property: the access then goes to it directly.
    fn instance_in_magic(&self, object: &Object, name: &[u8], kind: u8) -> Option<Object> {
        object.lazy_instance().filter(|instance| self.guard_is_set(instance, name, kind))
    }

    pub(crate) fn property_value(&self, object: &Object, key: &Key) -> Option<Value> {
        object.props.borrow().get(key)
    }

    pub(crate) fn property_text(&self, class: &Rc<Class>, name: &[u8]) -> String {
        format!("{}::${}", class.name_str(), String::from_utf8_lossy(name))
    }

    fn inaccessible(&self, class: &Rc<Class>, info: &PropertyInfo, name: &[u8]) -> Unwind {
        self.error(format!(
            "Cannot access {} property {}",
            visibility_word(info.visibility),
            self.property_text(class, name)
        ))
    }

    fn uninitialized(&self, info: &PropertyInfo, name: &[u8]) -> Unwind {
        let owner = self.class(info.class_id);
        self.error(format!(
            "Typed property {} must not be accessed before initialization",
            self.property_text(&owner, name)
        ))
    }

    /// The hook that applies: none while the hook of this property is running.
    fn active_hook<'a>(&self, object: &Object, info: &'a PropertyInfo) -> Option<&'a PropertyInfo> {
        (info.has_hooks() && !self.guard_is_set(object, &info.name, GUARD_HOOK)).then_some(info)
    }

    fn run_hook(&self, object: &Object, info: &PropertyInfo, set: Option<Value>) -> Result<(Value, Option<Cell>)> {
        let hook = if set.is_some() { &info.set_hook } else { &info.get_hook };
        let function = hook.clone().expect("checked by the caller");
        // `self` in a hook is the class that wrote it; a trait's hook belongs
        // to the class using the trait.
        let written_in = function.class.filter(|&id| self.class(id).kind != blitz_syntax::ast::ClassKind::Trait);
        let context = Context {
            this: Some(object.clone()),
            class: Some(written_in.unwrap_or(info.class_id)),
            static_class: Some(object.class_id()),
            bound: Vec::new(),
            closure: None,
        };
        let args = set.into_iter().map(Passed::value).collect();
        let result = self.guarded(object, &info.name, GUARD_HOOK, || {
            self.call_function_by_ref(&function, context, args)
        })?;
        let result = result.unwrap_or_default();
        if function.decl.is_generator
            && let Value::Object(made) = &result.0
            && let Some(generator) = made.internal::<crate::generator::Generator>()
        {
            let _ = generator.hook_of.set(info.name.to_vec());
        }
        Ok(result)
    }

    pub fn read_property(&self, object: &Object, name: &Str) -> Result<Value> {
        if self.warns_incomplete(object)? {
            return Ok(Value::Null);
        }
        if simplexml::is_element(object) {
            return simplexml::property_read(self, object, name, simplexml::Fetch::Read);
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        #[cfg(feature = "xmlreader")]
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(value) = xmlreader::property(self, object, info.class_id, name)
        {
            return value;
        }
        self.notice_static_use(&class, &access, b"__get", name, scope)?;
        if let Some(info) = &access.info
            && !access.hidden
            && crate::ext::mysqli::access::owns(&self.class(info.class_id).name)
            && let Some(refusal) = crate::ext::mysqli::access::refusal(object, &self.class(info.class_id).name, name)
        {
            return Err(self.error(refusal));
        }
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(info) = self.active_hook(object, info)
        {
            if info.get_hook.is_some() {
                return Ok(self.run_hook(object, info, None)?.0);
            }
            if info.is_virtual {
                let property = self.property_text(&class, name);
                return Err(self.error(format!("Cannot read from set-only virtual property {property}")));
            }
        }
        if !access.hidden {
            match self.property_value(object, &access.key) {
                Some(Value::Uninit) if object.is_lazy_property(&access.key) => {
                    return self.through_lazy(object, name, GUARD_GET, |target| self.read_property(target, name));
                }
                Some(Value::Uninit) => {
                    let info = access.info.as_deref().expect("only declared properties are uninitialized");
                    return Err(self.uninitialized(info, name));
                }
                Some(value) => return Ok(value),
                None => {}
            }
        }
        if let Some(instance) = self.instance_in_magic(object, name, GUARD_GET) {
            return self.read_property(&instance, name);
        }
        if let Some((value, _)) = self.magic(object, &class, b"__get", GUARD_GET, name, None)? {
            return self.unset_property_value(&class, &access, value);
        }
        if access.info.is_none() && object.is_lazy() {
            return self.through_lazy(object, name, GUARD_GET, |target| self.read_property(target, name));
        }
        if access.info.is_none() {
            self.refuse_nul_name(name)?;
        }
        match &access.info {
            Some(info) if access.hidden => Err(self.inaccessible(&class, info, name)),
            Some(info) if info.type_.is_some() => Err(self.uninitialized(info, name)),
            _ => {
                self.warning(format!("Undefined property: {}", self.property_text(&class, name)))?;
                Ok(Value::Null)
            }
        }
    }

    pub fn write_property(&self, object: &Object, name: &Str, value: Value) -> Result<()> {
        self.refuse_incomplete(object, "modify a property")?;
        let value = crate::ext::date::interval::field_value(object, name, value);
        if simplexml::is_element(object) {
            return simplexml::property_write(self, object, name, &value);
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        #[cfg(feature = "xmlreader")]
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(error) = xmlreader::refuse_change(self, object, info.class_id, name, "modify readonly property")
        {
            return Err(error);
        }
        self.notice_static_use(&class, &access, b"__set", name, scope)?;
        // The `name` and `class` of a reflector only look writable.
        if let Some(info) = &access.info
            && matches!(name.as_slice(), b"name" | b"class")
            // The Reflection classes themselves fill them in.
            && !scope.is_some_and(|scope| self.class(scope).internal)
            && self.is_reflector(&self.class(info.class_id))
        {
            let property = format!("{}::${}", class.name_str(), String::from_utf8_lossy(name));
            return Err(self.throw_new("ReflectionException", format!("Cannot set read-only property {property}")));
        }
        // Only `report_mode` of the driver is written by scripts.
        if let Some(info) = &access.info
            && !access.hidden
            && name.as_slice() != b"report_mode"
            && !scope.is_some_and(|scope| self.class(scope).internal)
            && crate::ext::mysqli::access::owns(&self.class(info.class_id).name)
        {
            let property = format!("{}::${}", class.name_str(), String::from_utf8_lossy(name));
            return Err(self.error(format!("Cannot write read-only property {property}")));
        }
        #[cfg(feature = "zip")]
        if let Some(info) = &access.info
            && crate::ext::zip::READ_ONLY.contains(&name.as_slice())
            && self.class(info.class_id).name.as_slice() == b"ZipArchive"
        {
            let property = format!("{}::${}", class.name_str(), String::from_utf8_lossy(name));
            return Err(self.error(format!("Cannot write read-only property {property}")));
        }
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(info) = self.active_hook(object, info)
        {
            if info.set_hook.is_some() {
                self.check_set_visibility(info, name, scope)?;
                // The hook's parameter checks the type. A built-in virtual
                // property is refused as a property.
                let value = if info.is_virtual && self.class(info.class_id).internal {
                    self.typed_value(info, value)?
                } else {
                    value
                };
                let (stored, _) = self.run_hook(object, info, Some(value))?;
                // `set => expr` stores what the expression gave.
                if info.set_hook.as_ref().is_some_and(|f| f.decl.arrow_body) {
                    self.store_backing(object, &access.key, stored)?;
                }
                return Ok(());
            }
            if info.is_virtual {
                self.check_set_visibility(info, name, scope)?;
                let property = self.property_text(&class, name);
                return Err(self.error(format!("Cannot write to get-only virtual property {property}")));
            }
        }
        let current = self.property_value(object, &access.key);
        if !access.hidden && object.is_lazy_property(&access.key) {
            return self.through_lazy(object, name, GUARD_SET, |target| self.write_property(target, name, value));
        }
        if !access.hidden
            && current.is_none()
            && let Some(instance) = self.instance_in_magic(object, name, GUARD_SET)
        {
            return self.write_property(&instance, name, value);
        }
        match &access.info {
            Some(info) if !access.hidden => {
                if current.is_none() {
                    // Unset earlier: `__set` gets a say.
                    if self.magic(object, &class, b"__set", GUARD_SET, name, Some(value.clone()))?.is_some() {
                        return Ok(());
                    }
                    if object.is_lazy() {
                        return self.through_lazy(object, name, GUARD_SET, |target| {
                            self.write_property(target, name, value)
                        });
                    }
                }
                self.check_readonly(object, info, name, current.as_ref(), scope)?;
                self.check_set_visibility(info, name, scope)?;
                let value = self.typed_value(info, value).inspect_err(|_| {
                    // A refused value leaves `__clone` its one write.
                    for (id, written) in self.cloning.borrow_mut().iter_mut() {
                        if *id == object.id() && info.is_readonly {
                            written.retain(|n| n.as_slice() != name.as_slice());
                        }
                    }
                })?;
                let unset = current.is_none();
                self.store_property(object, access.key, value);
                if unset {
                    restore_declared_order(object, &class);
                }
            }
            Some(info) => {
                if self.magic(object, &class, b"__set", GUARD_SET, name, Some(value.clone()))?.is_none() {
                    return Err(self.inaccessible(&class, info, name));
                }
            }
            None => {
                if current.is_none() {
                    if self.magic(object, &class, b"__set", GUARD_SET, name, Some(value.clone()))?.is_some() {
                        return Ok(());
                    }
                    if object.is_lazy() {
                        return self.through_lazy(object, name, GUARD_SET, |target| {
                            self.write_property(target, name, value)
                        });
                    }
                    self.check_dynamic_property(&class, name)?;
                }
                self.store_property(object, access.key, value);
            }
        }
        Ok(())
    }

    /// Whether the object holds a value under what `name` means here.
    pub(crate) fn stores_property(&self, object: &Object, name: &[u8]) -> bool {
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&self.class_of(object), name, scope);
        !access.hidden && self.property_value(object, &access.key).is_some_and(|v| !matches!(v, Value::Uninit))
    }

    /// The reference a property the code may write is stored as, if it is one.
    pub(crate) fn stored_property_reference(&self, object: &Object, name: &Str) -> Option<Cell> {
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        if access.hidden || access.info.as_ref().is_some_and(|i| i.has_hooks() || !self.may_set(i, scope)) {
            return None;
        }
        match object.props.borrow_mut().get_slot_mut(&access.key) {
            Some(Slot::Ref(cell)) => Some(cell.clone()),
            _ => None,
        }
    }

    /// The key of a property that writing here just stores: no hooks, not
    /// readonly, not a built-in class's, and open to the code that asks.
    pub(crate) fn plainly_stored_property(&self, object: &Object, name: &Str) -> Option<Key> {
        if object.is_lazy() {
            return None;
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        let plain = access.info.as_ref().is_none_or(|info| {
            !info.has_hooks() && !info.is_readonly && self.may_set(info, scope) && !self.class(info.class_id).internal
        });
        (!access.hidden && plain).then_some(access.key)
    }

    /// Whether the property is stored, and not as a reference.
    pub(crate) fn stores_value(&self, object: &Object, name: &Str) -> bool {
        let (scope, _, _) = self.calling_scope();
        let key = self.access(&self.class_of(object), name, scope).key;
        matches!(object.props.borrow_mut().get_slot_mut(&key), Some(Slot::Value(_)))
    }

    /// A change inside a property went through a reference that only the
    /// walk needed: unless something took hold of it, it is a value again.
    pub(crate) fn release_reference(&self, object: &Object, name: &Str) {
        let (scope, _, _) = self.calling_scope();
        let key = self.access(&self.class_of(object), name, scope).key;
        if let Some(slot) = object.props.borrow_mut().get_slot_mut(&key) {
            slot.unref();
        }
    }

    /// What writing `value`, just read from the property, does when no PHP
    /// code may run.
    pub(crate) fn write_back_unchanged(&self, object: &Object, name: &Str, value: Value) -> Result<()> {
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        if object.is_lazy() {
            return Ok(());
        }
        let current = if access.hidden { None } else { self.property_value(object, &access.key) };
        match &access.info {
            Some(info) if !access.hidden => {
                if !info.has_hooks() {
                    self.check_readonly(object, info, name, current.as_ref(), scope)?;
                }
                self.check_set_visibility(info, name, scope)?;
            }
            Some(info) if class.method(b"__set").is_none() => return Err(self.inaccessible(&class, info, name)),
            _ => {}
        }
        if current.is_none() && !access.hidden && class.method(b"__set").is_none() {
            self.store_property(object, access.key, value);
        }
        Ok(())
    }

    /// Stores a value in the backing store of a hooked property.
    pub(crate) fn store_backing(&self, object: &Object, key: &Key, value: Value) -> Result<()> {
        let object = match object.is_lazy_property(key) {
            true => self.lazy_target(object)?,
            false => object.clone(),
        };
        let old = object.props.borrow_mut().remove(key);
        drop(old);
        object.props.borrow_mut().set(key.clone(), value);
        Ok(())
    }

    fn store_property(&self, object: &Object, key: Key, value: Value) {
        let mut properties = object.props.borrow_mut();
        match properties.get_slot_mut(&key) {
            Some(Slot::Ref(cell)) => {
                let cell = cell.clone();
                drop(properties);
                self.write_reference(&cell, value);
            }
            Some(Slot::Value(stored)) => {
                // The old value is dropped after the borrow ends.
                let old = std::mem::replace(stored, value);
                drop(properties);
                drop(old);
            }
            None => properties.set(key, value),
        }
    }

    /// A name starting with a zero byte is how private and protected
    /// properties are stored (`zend_bad_property_name`).
    fn refuse_nul_name(&self, name: &[u8]) -> Result<()> {
        match name.first() {
            Some(0) => Err(self.error("Cannot access property starting with \"\\0\"")),
            _ => Ok(()),
        }
    }

    fn check_dynamic_property(&self, class: &Rc<Class>, name: &[u8]) -> Result<()> {
        self.refuse_nul_name(name)?;
        // Neither do the classes of ext/random.
        let strict = [
            b"Closure".as_slice(),
            b"Generator",
            b"Fiber",
            b"WeakReference",
            b"WeakMap",
            b"EnchantBroker",
            b"EnchantDictionary",
            b"Attribute",
            b"AllowDynamicProperties",
            b"ReturnTypeWillChange",
            b"Override",
            b"SensitiveParameter",
            b"SensitiveParameterValue",
            b"Deprecated",
            b"NoDiscard",
        ];
        if class.is_readonly
            || class.is_enum()
            || class.internal && (class.name.starts_with(b"Random\\") || strict.contains(&class.name.as_slice()))
        {
            return Err(self.error(format!("Cannot create dynamic property {}", self.property_text(class, name))));
        }
        if !class.allow_dynamic {
            self.deprecated(format!(
                "Creation of dynamic property {} is deprecated",
                self.property_text(class, name)
            ))?;
        }
        Ok(())
    }

    /// PHP names the called class of the running code here, which may be a
    /// child of the class the code is in.
    fn setter_scope_words(&self, scope: Option<usize>) -> String {
        let (class, _, called) = self.calling_scope();
        match class == scope && class.is_some() {
            true => self.scope_words(called.or(scope)),
            false => self.scope_words(scope),
        }
    }

    pub(super) fn may_set(&self, info: &PropertyInfo, scope: Option<usize>) -> bool {
        match info.set_visibility {
            Visibility::Public => true,
            Visibility::Private => scope == Some(info.class_id),
            Visibility::Protected => scope.is_some_and(|s| self.related(s, self.prototype_class(info))),
        }
    }

    /// The first class that declared a property its children redeclare:
    /// `protected` is about that class.
    pub(crate) fn prototype_class(&self, info: &PropertyInfo) -> usize {
        let mut prototype = info.class_id;
        while let Some(parent) = self.class(prototype).parent.clone() {
            match parent.properties.get(&info.name[..]) {
                Some(above) if above.visibility != Visibility::Private => prototype = above.class_id,
                _ => break,
            }
        }
        prototype
    }

    pub(super) fn check_set_visibility(
        &self,
        info: &PropertyInfo,
        name: &[u8],
        scope: Option<usize>,
    ) -> Result<()> {
        if self.may_set(info, scope) {
            return Ok(());
        }
        Err(self.error(format!(
            "Cannot modify {}(set){} property {} from {}",
            visibility_word(info.set_visibility),
            readonly_word(info),
            self.property_text(&self.class(info.class_id), name),
            self.setter_scope_words(scope)
        )))
    }

    /// For a change through a reference or inside the value.
    pub(super) fn check_indirect_set(
        &self,
        info: &PropertyInfo,
        name: &[u8],
        scope: Option<usize>,
    ) -> Result<()> {
        if self.may_set(info, scope) {
            return Ok(());
        }
        Err(self.error(format!(
            "Cannot indirectly modify {}(set){} property {} from {}",
            visibility_word(info.set_visibility),
            readonly_word(info),
            self.property_text(&self.class(info.class_id), name),
            self.setter_scope_words(scope)
        )))
    }

    /// A readonly property is written once. `__clone` may write it once more.
    fn check_readonly(
        &self,
        object: &Object,
        info: &PropertyInfo,
        name: &[u8],
        current: Option<&Value>,
        scope: Option<usize>,
    ) -> Result<()> {
        if !info.is_readonly {
            return Ok(());
        }
        if matches!(current, None | Some(Value::Uninit)) {
            // A first write during a clone also uses up the one more.
            for (id, written) in self.cloning.borrow_mut().iter_mut().rev() {
                if *id == object.id() {
                    written.push(name.to_vec());
                    break;
                }
            }
            return Ok(());
        }
        let owner = self.class(info.class_id);
        // The objects of these two have handlers that refuse every write.
        let sealed = owner.internal && matches!(owner.name_str().as_str(), "DatePeriod" | "Time\\Duration");
        let cloning = self.cloning.borrow().iter().any(|(id, _)| *id == object.id());
        if cloning && owner.name_str() != "DatePeriod" {
            // Who may not write it at all is told so.
            self.check_set_visibility(info, name, scope)?;
            if sealed && scope != Some(info.class_id) {
                return Err(self.error(format!(
                    "Cannot modify protected(set) readonly property {} from {}",
                    self.property_text(&owner, name),
                    self.setter_scope_words(scope)
                )));
            }
        }
        for (id, written) in self.cloning.borrow_mut().iter_mut().rev() {
            if *id == object.id() && !sealed && !written.iter().any(|n| n == name) {
                written.push(name.to_vec());
                return Ok(());
            }
        }
        Err(self.error(format!("Cannot modify readonly property {}", self.property_text(&owner, name))))
    }

    /// Whether `__clone` of `object` is running and has not yet written `name`.
    pub fn may_reinitialize(&self, object: &Object, name: &[u8]) -> bool {
        let cloning = self.cloning.borrow();
        cloning.iter().any(|(id, written)| *id == object.id() && !written.iter().any(|n| n == name))
    }

    /// Applies the property's declared type, in the writing file's mode.
    pub fn typed_value(&self, info: &PropertyInfo, value: Value) -> Result<Value> {
        let Some(type_) = &info.type_ else {
            return Ok(value);
        };
        let strict = self.current_file_is_strict();
        match self.coerce_to_type(value, type_, Some(info.class_id), Some(info.class_id), strict)? {
            Ok(value) => Ok(value),
            Err(value) => {
                let owner = self.class(info.class_id);
                Err(self.type_error(format!(
                    "Cannot assign {} to property {} of type {}",
                    value.type_name(),
                    self.property_text(&owner, &info.name),
                    self.declared_type_display(type_, info.class_id)
                )))
            }
        }
    }

    /// A reference handed out to the stored property `key` keeps its type.
    pub fn constrain_property_reference(&self, object: &Object, key: &Key, cell: &Cell) {
        let class = self.class_of(object);
        if let Some(info) = class.layout.iter().find(|info| Key::from_str_value(&info.key) == *key) {
            self.constrain_reference(cell, info, Some(object));
        }
    }

    /// The property as a reference, for `&$object->name`.
    pub fn property_reference(&self, object: &Object, name: &Str) -> Result<Cell> {
        self.refuse_incomplete(object, "modify a property")?;
        if simplexml::is_element(object) {
            return Ok(simplexml::modify_property(self, object, name)?.cell());
        }
        self.reference_to_property(object, name, ReferenceFor::Keeping)
    }

    fn reference_to_property(&self, object: &Object, name: &Str, use_: ReferenceFor) -> Result<Cell> {
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        #[cfg(feature = "xmlreader")]
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(error) = xmlreader::refuse_change(self, object, info.class_id, name, "modify readonly property")
        {
            return Err(error);
        }
        self.notice_static_use(&class, &access, b"__get", name, scope)?;
        let current = if access.hidden { None } else { self.property_value(object, &access.key) };
        if let Some(info) = &access.info
            && !access.hidden
            && self.active_hook(object, info).is_some()
        {
            let by_ref = info.get_hook.as_ref().is_some_and(|f| f.decl.returns_ref);
            if info.get_hook.is_some() && !by_ref {
                // An object can be changed through the handle the hook gives.
                // Built-in classes, which PHP does not implement with hooks,
                // never refuse.
                let (value, _) = self.run_hook(object, info, None)?;
                if matches!(value, Value::Object(_)) || self.class(info.class_id).internal {
                    return Ok(value.cell());
                }
                return Err(self.error(format!(
                    "Indirect modification of {} is not allowed",
                    self.property_text(&class, name)
                )));
            }
            if by_ref {
                let (value, cell) = self.run_hook(object, info, None)?;
                return Ok(cell.unwrap_or_else(|| value.cell()));
            }
            // Only a `set` hook: the stored value cannot be changed in place.
            if info.get_hook.is_none() && !object.is_lazy_property(&access.key) {
                return match current {
                    Some(value @ Value::Object(_)) => Ok(value.cell()),
                    Some(Value::Uninit) | None => Err(self.error(format!(
                        "Typed property {} must not be accessed before initialization",
                        self.property_text(&self.class(info.class_id), name)
                    ))),
                    Some(_) => Err(self.error(format!(
                        "Indirect modification of {} is not allowed",
                        self.property_text(&class, name)
                    ))),
                };
            }
        }
        if !access.hidden && object.is_lazy_property(&access.key) {
            return self.through_lazy(object, name, GUARD_GET, |target| self.property_reference(target, name));
        }
        if current.is_none()
            && let Some(instance) = self.instance_in_magic(object, name, GUARD_GET)
        {
            return Ok(self.read_property(&instance, name)?.cell());
        }
        // Who may read but not write it is told so, unset or not.
        if current.is_none()
            && let Some(info) = &access.info
            && !access.hidden
            && !info.is_readonly
        {
            self.check_indirect_set(info, name, scope)?;
        }
        if current.is_none()
            && let Some((value, cell)) = self.magic(object, &class, b"__get", GUARD_GET, name, None)?
        {
            if cell.is_none() && !matches!(value, Value::Object(_)) {
                self.notice(format!(
                    "Indirect modification of overloaded property {} has no effect",
                    self.property_text(&class, name)
                ))?;
            }
            let fitted = self.unset_property_value(&class, &access, value)?;
            return Ok(match cell {
                Some(cell) => {
                    drop(cell.replace(fitted));
                    cell
                }
                None => fitted.cell(),
            });
        }
        if current.is_none() && access.info.is_none() && object.is_lazy() {
            return self.through_lazy(object, name, GUARD_GET, |target| self.property_reference(target, name));
        }
        if let Some(info) = &access.info {
            if access.hidden {
                return Err(self.inaccessible(&class, info, name));
            }
            // An object held where no reference may reach is given as a copy
            // of the handle, which leaves the property as it is.
            // DatePeriod has handlers of its own, which say less and refuse
            // this too, as date_period_get_property_ptr_ptr does.
            let period = self.class(info.class_id).internal && self.class(info.class_id).name_str() == "DatePeriod";
            if (info.is_readonly || !self.may_set(info, scope))
                && !period
                && let Some(value @ Value::Object(_)) = &current
            {
                return Ok(value.clone().cell());
            }
            if info.is_readonly {
                let owner = self.class(info.class_id);
                // BcMath\Number's properties are virtual
                // (bcmath_number_get_property_ptr_ptr gives none): a
                // reference gets a copy of the value.
                if owner.internal
                    && owner.name_str() == "BcMath\\Number"
                    && let Some(value) = &current
                {
                    return Ok(value.clone().cell());
                }
                let how = if period { "" } else { "indirectly " };
                return Err(self.error(format!(
                    "Cannot {how}modify readonly property {}",
                    self.property_text(&owner, name)
                )));
            }
            self.check_indirect_set(info, name, scope)?;
        } else if current.is_none() {
            self.check_dynamic_property(&class, name)?;
        }
        if use_ == ReferenceFor::Keeping
            && let Some(info) = &access.info
            && matches!(current, None | Some(Value::Uninit))
            && let Some(type_) = &info.type_
            && !self.matches_type(&Value::Null, type_, Some(info.class_id), None)?
        {
            let owner = self.class(info.class_id);
            return Err(self.error(format!(
                "Cannot access uninitialized non-nullable property {} by reference",
                self.property_text(&owner, name)
            )));
        }
        let unset = current.is_none() && access.info.is_some();
        let mut properties = object.props.borrow_mut();
        let slot = properties.slot_or_insert(access.key);
        let cell = slot.make_ref();
        drop(properties);
        if let Some(info) = &access.info {
            self.constrain_reference(&cell, info, Some(object));
        }
        if use_ != ReferenceFor::Binding && matches!(&*cell.borrow(), Value::Uninit) {
            *cell.borrow_mut() = Value::Null;
        }
        if unset {
            restore_declared_order(object, &class);
        }
        Ok(cell)
    }

    /// Before `+=`, `.=` or `++` on a property that is not there: without a
    /// `__get` PHP creates it and never calls `__set`.
    pub fn create_before_update(&self, object: &Object, name: &Str) -> Result<()> {
        self.refuse_incomplete(object, "modify a property")?;
        if simplexml::is_element(object) {
            return Ok(());
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        let reads_and_writes = access.hidden
            || object.is_lazy()
            || self.property_value(object, &access.key).is_some()
            || access
                .info
                .as_ref()
                .is_some_and(|i| i.type_.is_some() || i.is_readonly || self.active_hook(object, i).is_some())
            || class.method(b"__get").is_some() && !self.guard_is_set(object, name, GUARD_GET);
        if reads_and_writes {
            return Ok(());
        }
        if access.info.is_none() {
            self.check_dynamic_property(&class, name)?;
        }
        self.warning(format!("Undefined property: {}", self.property_text(&class, name)))?;
        // An error handler may have set it.
        if self.property_value(object, &access.key).is_none() {
            object.props.borrow_mut().slot_or_insert(access.key);
            if access.info.is_some() {
                restore_declared_order(object, &class);
            }
        }
        Ok(())
    }

    /// Before something inside a property is changed: what an unwritten one
    /// or the declared type does not allow. False if there is nothing to do.
    pub fn check_change_inside(&self, object: &Object, name: &Str, next: &Step, unset: bool) -> Result<bool> {
        self.refuse_incomplete(object, "modify a property")?;
        if simplexml::is_element(object) {
            return Ok(true);
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        let hooked = access.info.as_ref().is_some_and(|i| self.active_hook(object, i).is_some());
        if hooked || access.hidden || object.is_lazy() {
            return Ok(true);
        }
        let current = self.property_value(object, &access.key);
        if unset {
            // One never written stays so.
            // An untyped one that was unset is back as null.
            let typed = access.info.as_ref().is_some_and(|info| info.type_.is_some());
            let nothing = matches!(current, Some(Value::Uninit))
                || current.is_none() && typed && class.method(b"__get").is_none();
            return Ok(access.info.is_none() || !nothing);
        }
        let Some(info) = &access.info else {
            return Ok(true);
        };
        // Who may not write it is told so first.
        if info.is_readonly || !self.may_set(info, scope) {
            return Ok(true);
        }
        let Some(type_) = &info.type_ else {
            return Ok(true);
        };
        if let Step::Property(member) = next {
            if matches!(current, Some(Value::Uninit)) {
                let member = String::from_utf8_lossy(member);
                return Err(self.error(format!("Attempt to assign property \"{member}\" on null")));
            }
            return Ok(true);
        }
        // With `__get`, one that was unset is asked for first.
        let empty = matches!(current, Some(Value::Uninit | Value::Null | Value::Bool(false)))
            || current.is_none() && class.method(b"__get").is_none();
        if empty && !self.matches_type(&Value::array(Array::new()), type_, Some(info.class_id), None)? {
            let owner = self.class(info.class_id);
            return Err(self.type_error(format!(
                "Cannot auto-initialize an array inside property {} of type {}",
                self.property_text(&owner, name),
                self.declared_type_display(type_, info.class_id)
            )));
        }
        Ok(true)
    }

    /// The storage to change something inside a property, as in
    /// `$object->list[] = 1`. A temporary if the change cannot be kept.
    pub fn property_for_modification(&self, object: &Object, name: &Str) -> Result<Cell> {
        self.refuse_incomplete(object, "modify a property")?;
        if simplexml::is_element(object) {
            return Ok(simplexml::modify_property(self, object, name)?.cell());
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        if !access.hidden && object.is_lazy_property(&access.key) {
            return self.through_lazy(object, name, GUARD_GET, |target| self.property_for_modification(target, name));
        }
        // An object inside a readonly property can be changed: only the
        // handle is read.
        if !access.hidden
            && let Some(value @ Value::Object(_)) = self.property_value(object, &access.key)
            && access.info.as_ref().is_none_or(|i| !i.has_hooks())
        {
            return Ok(value.cell());
        }
        self.reference_to_property(object, name, ReferenceFor::Changing)
    }

    pub fn bind_property(&self, object: &Object, name: &Str, source: Cell) -> Result<()> {
        self.refuse_incomplete(object, "modify a property")?;
        if simplexml::is_element(object) {
            return Err(self.error("Cannot assign by reference to overloaded object"));
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        if let Some(info) = &access.info
            && !access.hidden
            && self.active_hook(object, info).is_some()
        {
            // The property is read first, which may fail in its own way.
            let mut refused = None;
            match &info.get_hook {
                Some(get) => {
                    let (value, _) = self.run_hook(object, info, None)?;
                    // A value of its own could not be changed either, which
                    // PHP finds first.
                    if !get.decl.returns_ref && !matches!(value, Value::Object(_)) {
                        refused = Some(self.error(format!(
                            "Indirect modification of {} is not allowed",
                            self.property_text(&class, name)
                        )));
                    }
                }
                None => drop(self.reference_to_property(object, name, ReferenceFor::Binding)?),
            }
            let error = self.error("Cannot assign by reference to overloaded object");
            if let (Unwind::Throw(new), Some(Unwind::Throw(previous))) = (&error, refused) {
                self.chain_previous(new, previous);
            }
            return Err(error);
        }
        // A reference cannot be bound to what `__get` gives.
        let overloaded = (access.hidden
            || access.info.is_none() && self.property_value(object, &access.key).is_none())
            && class.method(b"__get").is_some()
            && !self.guard_is_set(object, name, GUARD_GET);
        if !overloaded && (object.is_lazy_property(&access.key) || access.info.is_none() && object.is_lazy()) {
            let target = self.lazy_target(object)?;
            if !target.ptr_eq(object) {
                return self.through_lazy(object, name, GUARD_GET, |target| self.bind_property(target, name, source));
            }
        }
        let was_value = !matches!(object.props.borrow_mut().get_slot_mut(&access.key), Some(Slot::Ref(_)));
        self.reference_to_property(object, name, ReferenceFor::Binding)?;
        if overloaded {
            return Err(self.error("Cannot assign by reference to overloaded object"));
        }
        let access = self.access(&class, name, scope);
        if let Some(info) = &access.info {
            let value = source.borrow().clone();
            // A binding that fails leaves the property as it was.
            let converted = self.typed_value(info, value.clone()).inspect_err(|_| {
                if was_value && let Some(slot) = object.props.borrow_mut().get_slot_mut(&access.key) {
                    *slot = Slot::Value(slot.get());
                }
            })?;
            // A reference that other properties hold keeps its value.
            if value.type_name() != converted.type_name() {
                self.check_still_compatible(&source, &value, info)?;
            }
            *source.borrow_mut() = converted;
            self.constrain_reference(&source, info, Some(object));
        }
        // The property keeps its place among the others.
        let old = {
            let mut properties = object.props.borrow_mut();
            match properties.get_slot_mut(&access.key) {
                Some(slot) => Some(std::mem::replace(slot, Slot::Ref(source))),
                None => {
                    properties.set_slot(access.key, Slot::Ref(source));
                    None
                }
            }
        };
        drop(old);
        Ok(())
    }

    pub fn unset_property(&self, object: &Object, name: &Str) -> Result<()> {
        self.refuse_incomplete(object, "modify a property")?;
        if simplexml::is_element(object) {
            return simplexml::property_unset(self, object, name);
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        self.notice_static_use(&class, &access, b"__unset", name, scope)?;
        #[cfg(feature = "xmlreader")]
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(error) = xmlreader::refuse_change(self, object, info.class_id, name, "unset")
        {
            return Err(error);
        }
        if let Some(info) = &access.info
            && !access.hidden
            && info.has_hooks()
        {
            let property = self.property_text(&class, name);
            let hooked = if self.class(info.class_id).internal { "" } else { "hooked property " };
            return Err(self.error(format!("Cannot unset {hooked}{property}")));
        }
        let current = if access.hidden { None } else { self.property_value(object, &access.key) };
        if !access.hidden && object.is_lazy_property(&access.key) {
            return self.through_lazy(object, name, GUARD_UNSET, |target| self.unset_property(target, name));
        }
        if current.is_some() {
            if let Some(info) = &access.info {
                // `__clone` may unset what it may still write once.
                if info.is_readonly && !matches!(current, Some(Value::Uninit)) && !self.may_reinitialize(object, name) {
                    let owner = self.class(info.class_id);
                    if owner.internal && owner.name_str() == "DatePeriod" {
                        return Err(self.error(format!("Cannot unset {}", self.property_text(&class, name))));
                    }
                    return Err(self.error(format!(
                        "Cannot unset readonly property {}",
                        self.property_text(&owner, name)
                    )));
                }
                if !self.may_set(info, scope) {
                    return Err(self.error(format!(
                        "Cannot unset {}(set){} property {} from {}",
                        visibility_word(info.set_visibility),
                        readonly_word(info),
                        self.property_text(&self.class(info.class_id), name),
                        self.setter_scope_words(scope)
                    )));
                }
            }
            let old = object.props.borrow_mut().remove(&access.key);
            drop(old);
            return Ok(());
        }
        if let Some(instance) = self.instance_in_magic(object, name, GUARD_UNSET) {
            return self.unset_property(&instance, name);
        }
        if self.magic(object, &class, b"__unset", GUARD_UNSET, name, None)?.is_some() {
            return Ok(());
        }
        if access.info.is_none() {
            self.refuse_nul_name(name)?;
        }
        // Who may not write it may not unset it, with or without a value.
        if let Some(info) = &access.info
            && !access.hidden
            && !self.may_set(info, scope)
        {
            return Err(self.error(format!(
                "Cannot unset {}(set){} property {} from {}",
                visibility_word(info.set_visibility),
                readonly_word(info),
                self.property_text(&self.class(info.class_id), name),
                self.setter_scope_words(scope)
            )));
        }
        if let Some(info) = &access.info
            && access.hidden
        {
            return Err(self.inaccessible(&class, info, name));
        }
        if object.is_lazy() {
            return self.through_lazy(object, name, GUARD_UNSET, |target| self.unset_property(target, name));
        }
        Ok(())
    }

    /// The value for `??` and friends: `None` if there is none, silently.
    pub fn quiet_property(&self, object: &Object, name: &Str) -> Result<Option<Value>> {
        if self.warns_incomplete(object)? {
            return Ok(None);
        }
        if simplexml::is_element(object) {
            let value = simplexml::property_read(self, object, name, simplexml::Fetch::Quiet)?;
            return Ok(Some(value).filter(|v| !v.is_null()));
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        #[cfg(feature = "xmlreader")]
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(value) = xmlreader::property(self, object, info.class_id, name)
        {
            return Ok(Some(value?));
        }
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(info) = self.active_hook(object, info)
        {
            return Ok(match info.get_hook {
                Some(_) => Some(self.run_hook(object, info, None)?.0),
                None if object.is_lazy_property(&access.key) => {
                    return self.through_lazy(object, name, GUARD_ISSET, |target| self.quiet_property(target, name));
                }
                None => self.property_value(object, &access.key),
            });
        }
        if !access.hidden {
            match self.property_value(object, &access.key) {
                Some(Value::Uninit) if object.is_lazy_property(&access.key) => {
                    return self.through_lazy(object, name, GUARD_ISSET, |target| self.quiet_property(target, name));
                }
                Some(Value::Uninit) => return Ok(None),
                Some(value) => return Ok(Some(value)),
                None => {}
            }
        }
        if let Some(instance) = self.instance_in_magic(object, name, GUARD_ISSET) {
            return self.quiet_property(&instance, name);
        }
        // `__isset` may say no; without it, or inside it, `__get` is asked.
        let has = self.magic(object, &class, b"__isset", GUARD_ISSET, name, None)?;
        if let Some((answer, _)) = has {
            if !blitz_runtime::convert::to_bool(&answer) {
                return Ok(None);
            }
            // `__isset` may have made the property: it is then read as it is.
            if !access.hidden
                && let Some(value) = self.property_value(object, &access.key)
                && !matches!(value, Value::Uninit)
            {
                return Ok(Some(value));
            }
        }
        if let Some((value, _)) = self.magic(object, &class, b"__get", GUARD_GET, name, None)? {
            return Ok(Some(self.unset_property_value(&class, &access, value)?));
        }
        if (access.info.is_none() || access.hidden) && object.is_lazy() {
            return self.through_lazy(object, name, GUARD_ISSET, |target| self.quiet_property(target, name));
        }
        Ok(None)
    }

    /// `empty($object->name)`. Unlike `??`, it asks `__get` only after
    /// `__isset` said yes.
    pub fn property_is_empty(&self, object: &Object, name: &Str) -> Result<bool> {
        if self.warns_incomplete(object)? {
            return Ok(true);
        }
        if simplexml::is_element(object) {
            return Ok(!simplexml::property_exists(self, object, name, true)?);
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        #[cfg(feature = "xmlreader")]
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(value) = xmlreader::property(self, object, info.class_id, name)
        {
            return Ok(!blitz_runtime::convert::to_bool(&value?));
        }
        let hooked =
            !access.hidden && access.info.as_ref().is_some_and(|i| self.active_hook(object, i).is_some());
        if !hooked && (access.hidden || !object.props.borrow().contains_key(&access.key)) {
            if let Some(instance) = self.instance_in_magic(object, name, GUARD_ISSET) {
                return self.property_is_empty(&instance, name);
            }
            let answer = self.magic(object, &class, b"__isset", GUARD_ISSET, name, None)?;
            if answer.is_none() && (access.info.is_none() || access.hidden) && object.is_lazy() {
                return self.through_lazy(object, name, GUARD_ISSET, |target| self.property_is_empty(target, name));
            }
            if !answer.is_some_and(|(v, _)| blitz_runtime::convert::to_bool(&v)) {
                return Ok(true);
            }
            if !access.hidden
                && let Some(value) = self.property_value(object, &access.key)
                && !matches!(value, Value::Uninit)
            {
                return Ok(!blitz_runtime::convert::to_bool(&value));
            }
            let Some((value, _)) = self.magic(object, &class, b"__get", GUARD_GET, name, None)? else {
                return Ok(true);
            };
            return Ok(!blitz_runtime::convert::to_bool(&self.unset_property_value(&class, &access, value)?));
        }
        Ok(!self.quiet_property(object, name)?.is_some_and(|v| blitz_runtime::convert::to_bool(&v)))
    }

    pub fn property_isset(&self, object: &Object, name: &Str) -> Result<bool> {
        if self.warns_incomplete(object)? {
            return Ok(false);
        }
        if simplexml::is_element(object) {
            return simplexml::property_exists(self, object, name, false);
        }
        let class = self.class_of(object);
        let (scope, _, _) = self.calling_scope();
        let access = self.access(&class, name, scope);
        #[cfg(feature = "xmlreader")]
        if let Some(info) = &access.info
            && !access.hidden
            && let Some(value) = xmlreader::property(self, object, info.class_id, name)
        {
            return Ok(!value?.is_null());
        }
        let hooked =
            !access.hidden && access.info.as_ref().is_some_and(|i| self.active_hook(object, i).is_some());
        if !hooked && (access.hidden || !object.props.borrow().contains_key(&access.key)) {
            // `__isset` alone answers `isset`.
            if let Some(instance) = self.instance_in_magic(object, name, GUARD_ISSET) {
                return self.property_isset(&instance, name);
            }
            let answer = self.magic(object, &class, b"__isset", GUARD_ISSET, name, None)?;
            if answer.is_none() && (access.info.is_none() || access.hidden) && object.is_lazy() {
                return self.through_lazy(object, name, GUARD_ISSET, |target| self.property_isset(target, name));
            }
            return Ok(answer.is_some_and(|(v, _)| blitz_runtime::convert::to_bool(&v)));
        }
        if hooked && access.info.as_ref().is_some_and(|info| info.is_virtual && info.get_hook.is_none()) {
            let property = self.property_text(&class, name);
            return Err(self.error(format!("Cannot read from set-only virtual property {property}")));
        }
        Ok(self.quiet_property(object, name)?.is_some_and(|v| !v.is_null()))
    }

    /// The next property from `position` that code of `scope` can see: its
    /// position, name and value (`None` for a hooked one, which must be read).
    pub fn next_visible_property(
        &self,
        object: &Object,
        mut position: usize,
        scope: Option<usize>,
        unwritten_as_null: bool,
    ) -> Result<Option<(usize, Str, Option<Value>)>> {
        let class = self.class_of(object);
        // Virtual properties have no storage: with one to show, the positions
        // count the declarations first, then the other stored properties.
        let hooks = reads_through_hooks(&class);
        let listed = (hooks && class.layout.iter().any(|p| p.is_virtual && p.get_hook.is_some())).then(|| {
            let declared: Vec<Key> = class.layout.iter().map(|p| Key::from_str_value(&p.key)).collect();
            let properties = object.props.borrow();
            let others = properties.iter().map(|(key, _)| key).filter(|key| !declared.contains(key)).cloned();
            let mut keys = declared.clone();
            keys.extend(others);
            keys
        });
        loop {
            let found = {
                let properties = object.props.borrow();
                match &listed {
                    None => properties.entry_from(position).map(|(at, key, slot)| (at, key.clone(), slot.get())),
                    Some(keys) => keys.iter().enumerate().skip(position).find_map(|(at, key)| {
                        // A built-in class's virtual properties are not listed.
                        let virtual_ = class.layout.get(at).is_some_and(|p| {
                            p.is_virtual && p.get_hook.is_some() && !self.class(p.class_id).internal
                        });
                        let value = properties.get(key).or_else(|| virtual_.then_some(Value::Null))?;
                        Some((at, key.clone(), value))
                    }),
                }
            };
            let Some((at, key, value)) = found else {
                return Ok(None);
            };
            position = at + 1;
            if crate::ext::spl::is_state(&key) {
                continue;
            }
            let stored = match &key {
                Key::Int(i) => Rc::new(i.to_string().into_bytes()),
                Key::Str(s) => s.clone(),
            };
            let (marker, name) = unmangle(&stored);
            // A dynamic property whose name only looks like a private or
            // protected one, as a cast from an array leaves it, is for all.
            if marker.is_some() && !class.layout.iter().any(|p| Key::from_str_value(&p.key) == key) {
                // `foreach` shows the name alone.
                let shown = if unwritten_as_null { stored.clone() } else { Rc::new(name.to_vec()) };
                return Ok(Some((at, shown, Some(value))));
            }
            let name = Rc::new(name.to_vec());
            let access = self.access(&class, &name, scope);
            // Skip a property that this name does not mean from here.
            if access.hidden || access.key != key && (marker.is_some() || access.info.is_some()) {
                continue;
            }
            if access.info.as_ref().is_some_and(|i| crate::ext::mysqli::access::unlisted(&self.class(i.class_id).name, &name)) {
                continue;
            }
            let hooked = hooks && access.info.as_ref().is_some_and(|i| i.get_hook.is_some());
            // A hook is asked even before its property is written.
            if matches!(value, Value::Uninit) && !hooked {
                // `get_object_vars` lists a property with only a `set` hook
                // as null; `foreach` leaves it out.
                if unwritten_as_null && access.info.as_ref().is_some_and(|i| i.has_hooks()) {
                    return Ok(Some((at, name, Some(Value::Null))));
                }
                continue;
            }
            return Ok(Some((at, name, (!hooked).then_some(value))));
        }
    }

    /// The reference a property is stored as, when others hold it too.
    fn listed_reference(&self, object: &Object, name: &Str, scope: Option<usize>) -> Option<Cell> {
        let key = self.access(&self.class_of(object), name, scope).key;
        let mut properties = object.props.borrow_mut();
        properties.get_slot_mut(&key)?.shared_cell().cloned()
    }

    fn hooked_slot(&self, object: &Object, name: &Str, scope: Option<usize>) -> Result<Slot> {
        let access = self.access(&self.class_of(object), name, scope);
        if let Some(info) = &access.info
            && info.get_hook.as_ref().is_some_and(|hook| hook.decl.returns_ref)
            && self.active_hook(object, info).is_some()
        {
            let (value, cell) = self.run_hook(object, info, None)?;
            return Ok(cell.map_or(Slot::Value(value), Slot::Ref));
        }
        Ok(Slot::Value(self.read_property(object, name)?))
    }

    /// Every property visible from `scope`, as `get_object_vars` lists them.
    /// What a `&get` hook returns is listed as the reference it is.
    pub fn visible_properties(&self, object: &Object, scope: Option<usize>) -> Result<Vec<(Str, Slot)>> {
        let object = &self.lazy_target(object)?;
        let mut position = 0;
        let mut found = Vec::new();
        while let Some((at, name, value)) = self.next_visible_property(object, position, scope, true)? {
            position = at + 1;
            let slot = match value {
                Some(value) => match self.listed_reference(object, &name, scope) {
                    Some(cell) => Slot::Ref(cell),
                    None => Slot::Value(value),
                },
                None => self.hooked_slot(object, &name, scope)?,
            };
            found.push((name, slot));
        }
        Ok(found)
    }

    /// All properties of an object with hooks, whatever their visibility, as
    /// `var_export` and `json_encode` see them: the declared ones, the hooked
    /// ones read through `get`, then the dynamic ones.
    pub fn properties_through_hooks(&self, object: &Object, public_only: bool) -> Result<Array> {
        let class = self.class_of(object);
        let is_wanted = |key: &Key| !public_only || !matches!(key, Key::Str(s) if s.first() == Some(&0));
        let mut list = Array::new();
        let mut declared = Vec::new();
        for info in &class.layout {
            let key = Key::Str(info.key.clone());
            declared.push(key.clone());
            let unlisted = info.is_virtual && (info.get_hook.is_none() || self.class(info.class_id).internal)
                || crate::ext::mysqli::access::unlisted(&self.class(info.class_id).name, &info.key);
            if !is_wanted(&key) || unlisted {
                continue;
            }
            let value = if info.get_hook.is_some() && self.active_hook(object, info).is_some() {
                self.run_hook(object, info, None)?.0
            } else {
                match object.props.borrow().get(&key) {
                    Some(value) if !matches!(value, Value::Uninit) => value,
                    // With hooks it is listed before it is written.
                    _ if info.has_hooks() => Value::Null,
                    _ => continue,
                }
            };
            list.set(key, value);
        }
        for (key, slot) in object.props.borrow().iter() {
            if is_wanted(key) && !declared.contains(key) {
                list.set_slot(key.clone(), slot.clone());
            }
        }
        Ok(list)
    }
}

/// Whether listing the properties of an object of `class` calls its `get`
/// hooks. A parent's private hooks do not count where the class declares the
/// name anew.
pub fn reads_through_hooks(class: &Class) -> bool {
    class.layout.iter().any(|p| {
        let private = matches!(p.key.as_slice(), [0, second, ..] if *second != b'*');
        p.has_hooks() && !(private && class.layout.iter().any(|o| o.name == p.name && o.key != p.key))
    })
}

/// PHP names `readonly` only beside `protected(set)`.
fn readonly_word(info: &PropertyInfo) -> &'static str {
    if info.is_readonly && info.set_visibility == Visibility::Protected {
        " readonly"
    } else {
        ""
    }
}

/// A declared property written again after `unset()` is back in its place:
/// the declared ones come first, in the order of their declarations.
pub(super) fn restore_declared_order(object: &Object, class: &Class) {
    let mut properties = object.props.borrow_mut();
    let mut ordered = blitz_runtime::Array::new();
    for info in &class.layout {
        let key = Key::from_bytes(&info.key);
        if let Some(slot) = properties.remove(&key) {
            ordered.set_slot(key, slot);
        }
    }
    let rest: Vec<Key> = properties.iter().map(|(key, _)| key.clone()).collect();
    for key in rest {
        if let Some(slot) = properties.remove(&key) {
            ordered.set_slot(key, slot);
        }
    }
    *properties = ordered;
}
