//! Making, cloning and destroying objects.

use super::{Class, ConstantState, PropertyInfo};
use crate::call::closure::ClosureData;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Slot, Array, Key, Lazy, LazyState, Object, Value};
use blitz_syntax::ast::{ClassKind, Expr, Visibility};
use std::rc::Rc;

impl Interp {
    /// A new object with its default property values; no constructor runs.
    pub fn instantiate(&self, class: &Rc<Class>) -> Result<Object> {
        if class.internal && class.name.as_slice() == b"Directory" {
            return Err(self.error("Cannot directly construct Directory, use dir() instead"));
        }
        self.instantiate_row(class)
    }

    /// The object a database row fills, or reflection makes without a
    /// constructor: PHP asks a class for none, so `Directory` does not refuse.
    pub(crate) fn instantiate_row(&self, class: &Rc<Class>) -> Result<Object> {
        let refused = match class.kind {
            ClassKind::Interface => Some("interface"),
            ClassKind::Trait => Some("trait"),
            ClassKind::Enum => Some("enum"),
            ClassKind::Class if class.is_abstract => Some("abstract class"),
            ClassKind::Class => None,
        };
        if let Some(kind) = refused {
            return Err(self.error(format!("Cannot instantiate {kind} {}", class.name_str())));
        }
        if class.internal {
            match &class.name[..] {
                b"Closure" => return Err(self.error("Instantiation of class Closure is not allowed")),
                b"Generator" => {
                    return Err(self.error(
                        "The \"Generator\" class is reserved for internal use and cannot be manually instantiated",
                    ));
                }
                b"PDORow" => return Err(crate::ext::pdo::throw(self, "You may not create a PDORow manually")),
                _ => {}
            }
        }
        self.evaluate_class_constants(class)?;
        self.allocate(class)
    }

    /// `zend_update_class_constants`: evaluates the constants and property
    /// defaults of a class before its first object is made.
    pub(crate) fn update_class_constants(&self, class: &Rc<Class>) -> Result<()> {
        self.evaluate_class_constants(class)?;
        for info in class.properties.values() {
            if let Some(default) = &info.default
                && !self.class(info.class_id).internal
            {
                self.property_default_value(info, default)?;
            }
        }
        Ok(())
    }

    fn allocate(&self, class: &Rc<Class>) -> Result<Object> {
        let mut properties = Array::new();
        for info in &class.layout {
            if info.is_virtual {
                continue;
            }
            let value = match &info.default {
                Some(default) => self.property_default_value(info, default)?,
                None if info.type_.is_some() => Value::Uninit,
                None => Value::Null,
            };
            properties.set(Key::Str(info.key.clone()), value);
        }
        // A suspended fiber has `finally` blocks to run when it goes.
        // An XMLWriter has text to write when it goes.
        let writer = self.instance_of_name(class.id, b"XMLWriter");
        // A ZipArchive has its changes to write.
        let archive = cfg!(feature = "zip") && self.instance_of_name(class.id, b"ZipArchive");
        let destructor = writer
            || archive
            || class.methods.contains_key(b"__destruct".as_slice())
            || class.name.as_slice() == b"Fiber";
        let object = Object::new(&self.objects, class.id, class.name.clone(), properties, destructor);
        if destructor {
            self.destructible.borrow_mut().push(object.downgrade());
        }
        if self.instance_of_name(class.id, b"SimpleXMLElement") {
            crate::ext::simplexml::prepare(&object);
        }
        if self.instance_of_name(class.id, b"Throwable") {
            self.init_throwable(&object)?;
        }
        Ok(object)
    }

    /// The declared default of a property, which has to fit its type even
    /// when it names a constant that was unknown at compile time.
    pub(crate) fn property_default_value(&self, info: &PropertyInfo, default: &Expr) -> Result<Value> {
        let value = self.evaluate_constant(default, Some(info.class_id))?;
        let Some(type_) = &info.type_ else {
            return Ok(value);
        };
        match self.coerce_to_type(value, type_, Some(info.class_id), Some(info.class_id), true)? {
            Ok(value) => Ok(value),
            Err(value) => Err(self.type_error(format!(
                "Cannot assign {} to property {}::${} of type {}",
                value.type_name(),
                self.class(info.class_id).name_str(),
                String::from_utf8_lossy(&info.name),
                self.declared_type_display(type_, info.class_id)
            ))),
        }
    }

    /// An object of a built-in class that PHP code cannot create directly.
    pub fn new_internal_object(&self, class: &[u8]) -> Result<Object> {
        let class = self.require_class(class)?;
        self.allocate(&class)
    }

    pub fn new_std_class(&self, properties: Array) -> Result<Object> {
        let object = self.new_internal_object(b"stdClass")?;
        let old = object.props.replace(properties);
        drop(old);
        Ok(object)
    }

    /// Calls `__destruct` of the objects whose last handle has gone.
    pub fn run_destructors(&self) -> Result<()> {
        let due = self.objects.has_pending_destructors();
        // Every destructor runs; what one throws has what was thrown before
        // as its previous (zend_objects_destroy_object).
        let mut thrown = Ok(());
        while self.objects.has_pending_destructors() {
            self.forget_weak_keys();
            for object in self.objects.take_pending_destructors() {
                let next = self.destruct(&object);
                thrown = match thrown {
                    Ok(()) => next,
                    Err(earlier) => Err(self.thrown_on_the_way(earlier, next)),
                };
                if matches!(thrown, Err(Unwind::Exit)) {
                    return thrown;
                }
            }
        }
        // A destructor's own code comes here with nothing due.
        if due {
            self.objects.free_waiting_numbers();
        }
        thrown
    }

    pub fn destruct(&self, object: &Object) -> Result<()> {
        // A lazy object was never made; the real instance of a proxy has its
        // own destructor.
        if object.is_lazy() {
            return Ok(());
        }
        if let Some(generator) = object.internal::<crate::generator::Generator>() {
            return self.close_generator(&generator);
        }
        if let Some(fiber) = object.internal::<crate::fiber::Fiber>() {
            return self.close_fiber(object, &fiber);
        }
        if let Some(writer) = object.internal::<crate::ext::xmlwriter::WriterObject>() {
            writer.flush_to_stream(self)?;
        }
        self.call_destructor(object)?;
        #[cfg(feature = "zip")]
        crate::ext::zip::release(self, object)?;
        Ok(())
    }

    fn call_destructor(&self, object: &Object) -> Result<()> {
        let class = self.class_of(object);
        let Some(method) = class.method(b"__destruct").cloned() else {
            return Ok(());
        };
        let (scope, _, _) = self.calling_scope();
        if !self.method_visible(&method, scope) {
            let message = format!(
                "Call to {} {}::__destruct() from {}",
                crate::call::visibility_word(method.visibility),
                class.name_str(),
                self.scope_words(scope)
            );
            if self.shutting_down.get() {
                // No script code is running then.
                let message = format!("{message} during shutdown ignored");
                return self.diagnose_at(crate::errors::E_WARNING, message.as_bytes(), std::rc::Rc::new(b"Unknown".to_vec()), 0);
            }
            return Err(self.error(message));
        }
        self.call_method(&method, Some(object.clone()), class.id, Vec::new())?;
        Ok(())
    }

    /// A class of the Reflection extension, or one that extends it.
    pub fn is_reflector(&self, class: &Class) -> bool {
        (class.internal && class.name.starts_with(b"Reflection"))
            || class.parent.as_ref().is_some_and(|parent| self.is_reflector(parent))
    }

    /// `clone`: a shallow copy, then `__clone`, then any changed properties.
    pub fn clone_value(&self, value: Value, changes: Option<Value>, scope: Option<usize>) -> Result<Value> {
        let Value::Object(original) = value else {
            return Err(self.type_error(format!(
                "clone(): Argument #1 ($object) must be of type object, {} given",
                value.type_name()
            )));
        };
        let class = self.class_of(&original);
        if self.has_no_clone_handler(&class) {
            return Err(self.error(format!("Trying to clone an uncloneable object of class {}", class.name_str())));
        }
        let method = class.method(b"__clone").cloned();
        if let Some(method) = &method
            && !self.method_visible(method, scope)
        {
            return Err(self.error(format!(
                "Call to {} method {}::__clone() from {}",
                crate::call::visibility_word(method.visibility),
                self.class(method.class_id).name_str(),
                self.scope_words(scope)
            )));
        }
        let copy = self.clone_object(&original)?;
        if let Some(changes) = changes {
            let Value::Array(changes) = changes else {
                return Err(self.type_error(format!(
                    "clone(): Argument #2 ($withProperties) must be of type array, {} given",
                    changes.type_name()
                )));
            };
            self.cloning.borrow_mut().push((copy.id(), Vec::new()));
            // The writes are made for the caller's class, not its called class.
            let caller = self.scope.replace((scope, None, scope));
            let mut result = Ok(());
            for (key, slot) in changes.iter() {
                let name = match key {
                    Key::Int(i) => Rc::new(i.to_string().into_bytes()),
                    Key::Str(s) => s.clone(),
                };
                result = if matches!(slot, Slot::Ref(cell) if Rc::strong_count(cell) > 1) {
                    Err(self.error("Cannot assign by reference when cloning with updated properties"))
                } else if name.first() == Some(&0) {
                    Err(self.error("Cannot access property starting with \"\\0\""))
                } else {
                    self.write_property(&copy, &name, slot.get())
                };
                if result.is_err() {
                    break;
                }
            }
            drop(self.scope.replace(caller));
            self.cloning.borrow_mut().pop();
            result?;
        }
        Ok(Value::Object(copy))
    }

    /// The copy itself, with `__clone` run on it. A lazy object is initialized
    /// first; of an initialized proxy the real instance is copied too, and the
    /// new proxy stands for that copy.
    fn clone_object(&self, original: &Object) -> Result<Object> {
        let target = match original.is_uninitialized_lazy() {
            true => self.lazy_target(original)?,
            false => original.clone(),
        };
        // A ghost is now the object itself, a proxy leads to its instance.
        if let Some(lazy) = original.lazy()
            && let LazyState::Done(instance) = &lazy.state
        {
            let instance = self.clone_object(instance)?;
            let properties = original.props.borrow().clone();
            let copy = self.copy_of(original, properties);
            copy.set_lazy(Some(Lazy { state: LazyState::Done(instance), ..lazy }));
            return Ok(copy);
        }
        #[cfg(feature = "ffi")]
        crate::ext::ffi::check_clone(self, &target)?;
        let properties = target.props.borrow().clone();
        let copy = self.copy_of(&target, properties);
        let class = self.class_of(&copy);
        // The copy shares the references, which now have it as a holder too.
        for info in &class.layout {
            let key = Key::from_str_value(&info.key);
            let shared = match copy.props.borrow().get_slot(&key) {
                Some(blitz_runtime::array::Slot::Ref(cell)) => Some(cell.clone()),
                _ => None,
            };
            if let Some(cell) = shared {
                self.constrain_reference(&cell, info, Some(&copy));
            }
        }
        if let Some(method) = class.method(b"__clone").cloned() {
            // Readonly properties may be written once more while cloning.
            self.cloning.borrow_mut().push((copy.id(), Vec::new()));
            let result = self.call_method(&method, Some(copy.clone()), class.id, Vec::new());
            self.cloning.borrow_mut().pop();
            result?;
        }
        Ok(copy)
    }

    /// A new object with the class and built-in state of `original`.
    fn copy_of(&self, original: &Object, properties: Array) -> Object {
        let class = self.class_of(original);
        let destructor = class.methods.contains_key(b"__destruct".as_slice());
        let copy = Object::new(&self.objects, class.id, class.name.clone(), properties, destructor);
        if destructor {
            self.destructible.borrow_mut().push(copy.downgrade());
        }
        let internal = original.internal.borrow().clone();
        if let Some(internal) = internal {
            copy.set_internal(internal);
        }
        if let Some(order) = original.order() {
            copy.set_order(order);
        }
        // An SplDoublyLinkedList gets elements of its own.
        crate::ext::spl::linked_list::clone_state(original, &copy);
        // A random engine gets a state of its own.
        crate::ext::random::clone_state(original, &copy);
        // A SimpleXML object gets a node of its own.
        crate::ext::simplexml::clone_state(original, &copy);
        // C data gets memory of its own.
        #[cfg(feature = "ffi")]
        crate::ext::ffi::clone_state(original, &copy);
        // A BcMath\Number stays true or false by its value.
        #[cfg(feature = "bcmath")]
        crate::ext::bcmath::clone_state(original, &copy);
        // As does a GMP number.
        #[cfg(feature = "gmp")]
        crate::ext::gmp::clone_state(original, &copy);
        copy
    }

    /// `(array) $object`: every stored property under its mangled name.
    pub fn object_to_array(&self, object: &Object) -> Array {
        // Its value is not given away.
        if object.class_name().as_ref() == b"SensitiveParameterValue" {
            return Array::new();
        }
        self.object_members(object, true)
    }

    /// The same, for `get_mangled_object_vars` without the elements of an
    /// `SplFixedArray`.
    pub fn object_members(&self, object: &Object, with_elements: bool) -> Array {
        if object.internal::<ClosureData>().is_some() {
            return Array::from_values([Value::Object(object.clone())]);
        }
        // Making the objects for the child elements of a SimpleXML object
        // does not fail: the class is loaded.
        if let Ok(Some(properties)) = crate::ext::simplexml::properties(self, object, false) {
            return properties;
        }
        if with_elements && let Some(elements) = self.array_object_elements(object) {
            return (*elements.table()).clone();
        }
        let mut array = Array::new();
        let class = self.class_of(object);
        let unlisted: Vec<Key> = class
            .layout
            .iter()
            .filter(|p| crate::ext::mysqli::access::unlisted(&self.class(p.class_id).name, &p.key))
            .map(|p| Key::from_str_value(&p.key))
            .collect();
        let properties = crate::ext::date::shown_properties(&object.holder());
        for (key, slot) in crate::ext::spl::listed_properties(properties, with_elements).iter() {
            if matches!(slot.get(), Value::Uninit) || unlisted.contains(key) {
                continue;
            }
            let key = match key {
                Key::Str(s) => Key::from_str_value(s),
                other => other.clone(),
            };
            array.set_slot(key, slot.clone());
        }
        array
    }

    /// The name, visibility marker and value of each property that `var_dump`
    /// and `print_r` show.
    pub fn debug_properties(&self, object: &Object) -> Result<Array> {
        if let Some(closure) = object.internal::<ClosureData>() {
            return Ok(self.closure_debug_info(&closure));
        }
        let class = self.class_of(object);
        if let Some(method) = class.method(b"__debuginfo").cloned() {
            let (result, _) = self.call_method(&method, Some(object.clone()), class.id, Vec::new())?;
            return match result {
                Value::Array(a) => Ok((*a).clone()),
                Value::Null => {
                    let name = String::from_utf8_lossy(&class.name).into_owned();
                    self.deprecated(format!("Returning null from {name}::__debugInfo() is deprecated, return an empty array instead"))?;
                    Ok(Array::new())
                }
                _ => Err(self.fatal("__debugInfo() must return an array")),
            };
        }
        #[cfg(feature = "xmlreader")]
        if let Some(shown) = crate::ext::xmlreader::debug_properties(self, object) {
            return Ok(shown);
        }
        if let Some(shown) = crate::ext::dom::debug_properties(self, object)? {
            return Ok(shown);
        }
        #[cfg(feature = "intl")]
        if let Some(shown) = crate::ext::intl::debug_properties(self, object) {
            return Ok(shown);
        }
        if let Some(instance) = object.lazy_instance() {
            let mut shown = Array::new();
            shown.set_str("instance", Value::Object(instance));
            return Ok(shown);
        }
        let mut shown = crate::ext::date::shown_properties(object);
        self.list_unset_properties(object, &mut shown);
        // Only a typed property is listed as uninitialized.
        let untyped: Vec<Key> = shown
            .iter()
            .filter(|(key, slot)| {
                matches!(slot.get(), Value::Uninit)
                    && matches!(key, Key::Str(key) if self.property_type_display(object, key).is_none())
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in untyped {
            shown.remove(&key);
        }
        // What `mysqli` cannot answer for in this state is not shown.
        for info in &class.layout {
            let owner = &self.class(info.class_id).name;
            if crate::ext::mysqli::access::owns(owner)
                && crate::ext::mysqli::access::refusal(object, owner, &info.key).is_some()
            {
                shown.remove(&Key::from_str_value(&info.key));
            }
        }
        Ok(shown)
    }

    /// A typed property that was `unset()` is still listed, as uninitialized
    /// and in the place of its declaration.
    fn list_unset_properties(&self, object: &Object, shown: &mut Array) {
        let class = self.class_of(object);
        let typed = |info: &PropertyInfo| !info.is_virtual && info.type_.is_some();
        let missing = |info: &Rc<PropertyInfo>| typed(info) && !shown.contains_key(&Key::from_str_value(&info.key));
        if class.internal || !class.layout.iter().any(missing) {
            return;
        }
        let mut listed = Array::new();
        for info in &class.layout {
            let key = Key::from_str_value(&info.key);
            match shown.remove(&key) {
                Some(slot) => listed.set_slot(key, slot),
                None if typed(info) => listed.set(key, Value::Uninit),
                None => {}
            }
        }
        let others: Vec<Key> = shown.iter().map(|(key, _)| key.clone()).collect();
        for key in others {
            if let Some(slot) = shown.remove(&key) {
                listed.set_slot(key, slot);
            }
        }
        *shown = listed;
    }

    /// The type of an uninitialized property, for `var_dump`.
    pub fn property_type_display(&self, object: &Object, key: &[u8]) -> Option<String> {
        let class = self.class_of(object);
        let info = class.layout.iter().find(|p| p.key.as_slice() == key)?;
        info.type_.as_ref().map(|t| self.declared_type_display(t, info.class_id))
    }

    /// The value of a class constant, evaluating it on first use.
    pub fn class_constant(&self, class: &Rc<Class>, name: &[u8]) -> Result<Value> {
        let Some(info) = class.constants.get(name).cloned() else {
            return Err(self.error(format!(
                "Undefined constant {}::{}",
                class.name_str(),
                String::from_utf8_lossy(name)
            )));
        };
        // The first use of a case of a backed enum evaluates all of them, so
        // that two cases sharing a value are found.
        if info.is_case && class.enum_backing.is_some() {
            self.evaluate_cases(class)?;
        }
        let expr = match &*info.state.borrow() {
            ConstantState::Done(value) => return Ok(value.clone()),
            ConstantState::Pending(expr) => expr.clone(),
            ConstantState::Evaluating => {
                return Err(self.error(format!(
                    "Cannot declare self-referencing constant {}::{}",
                    class.name_str(),
                    String::from_utf8_lossy(name)
                )));
            }
        };
        // Code run meanwhile, an autoloader for one, may read the constant and
        // evaluates it for itself. A case stays one object.
        if info.is_case {
            *info.state.borrow_mut() = ConstantState::Evaluating;
        }
        let evaluated = self.evaluate_constant(&expr, Some(info.class_id)).and_then(|value| {
            if info.is_case {
                self.make_case(info.class_id, &info.name, value)
            } else {
                self.check_constant_type(&info, value)
            }
        });
        match evaluated {
            Ok(value) => {
                if let ConstantState::Done(first) = &*info.state.borrow() {
                    return Ok(first.clone());
                }
                *info.state.borrow_mut() = ConstantState::Done(value.clone());
                Ok(value)
            }
            Err(e) => {
                *info.state.borrow_mut() = ConstantState::Pending(expr);
                Err(e)
            }
        }
    }

    fn evaluate_cases(&self, class: &Rc<Class>) -> Result<()> {
        let cases: Vec<_> = class.constants.iter().filter(|(_, c)| c.is_case).collect();
        // Nothing to do when all are evaluated, or when this is the evaluation
        // of one of them.
        let states: Vec<ConstantState> = cases.iter().map(|(_, c)| c.state.borrow().clone()).collect();
        if states.iter().any(|s| matches!(s, ConstantState::Evaluating))
            || states.iter().all(|s| matches!(s, ConstantState::Done(_)))
        {
            return Ok(());
        }
        for (_, info) in &cases {
            let pending = match &*info.state.borrow() {
                ConstantState::Pending(expr) => expr.clone(),
                _ => continue,
            };
            *info.state.borrow_mut() = ConstantState::Evaluating;
            let case = self
                .evaluate_constant(&pending, Some(info.class_id))
                .and_then(|value| self.make_case(info.class_id, &info.name, value));
            match case {
                Ok(value) => *info.state.borrow_mut() = ConstantState::Done(value),
                Err(e) => {
                    // The enum stays unusable, and says so again next time.
                    for ((_, info), state) in cases.iter().zip(&states) {
                        *info.state.borrow_mut() = state.clone();
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    fn check_constant_type(&self, info: &super::ClassConstantInfo, value: Value) -> Result<Value> {
        let Some(type_) = &info.type_ else {
            return Ok(value);
        };
        match self.coerce_to_type(value, type_, Some(info.class_id), Some(info.class_id), true)? {
            Ok(value) => Ok(value),
            Err(value) => Err(self.type_error(format!(
                "Cannot assign {} to class constant {}::{} of type {}",
                value.type_name(),
                self.class(info.class_id).name_str(),
                String::from_utf8_lossy(&info.name),
                self.declared_type_display(type_, info.class_id)
            ))),
        }
    }

    fn make_case(&self, class_id: usize, name: &Rc<Vec<u8>>, backing: Value) -> Result<Value> {
        let class = self.class(class_id);
        let mut properties = Array::new();
        properties.set_str("name", Value::String(name.clone()));
        if let Some(wanted) = class.enum_backing {
            let ok = match wanted {
                "int" => matches!(backing, Value::Int(_)),
                _ => matches!(backing, Value::String(_)),
            };
            if !ok {
                return Err(self.type_error(format!(
                    "Enum case type {} does not match enum backing type {wanted}",
                    backing.type_name()
                )));
            }
            // Two cases may not share a value.
            for (other_name, other) in &class.constants {
                if !other.is_case || other.name.as_slice() == name.as_slice() {
                    continue;
                }
                let other_value = match &*other.state.borrow() {
                    ConstantState::Done(Value::Object(o)) => o.props.borrow().get_str("value"),
                    _ => None,
                };
                if other_value.is_some_and(|v| self.identical(&v, &backing).unwrap_or(false)) {
                    return Err(self.error(format!(
                        "Duplicate value in enum {} for cases {} and {}",
                        class.name_str(),
                        String::from_utf8_lossy(other_name),
                        String::from_utf8_lossy(name)
                    )));
                }
            }
            properties.set_str("value", backing);
        }
        let object = Object::new(&self.objects, class.id, class.name.clone(), properties, false);
        Ok(Value::Object(object))
    }

    /// Whether a constant can be seen from `scope`.
    pub fn constant_visible(&self, info: &super::ClassConstantInfo, scope: Option<usize>) -> bool {
        match info.visibility {
            Visibility::Public => true,
            Visibility::Private => scope == Some(info.class_id),
            Visibility::Protected => scope.is_some_and(|s| self.related(s, info.class_id)),
        }
    }
}

impl Interp {
    /// Classes PHP has no clone handler for.
    pub(crate) fn has_no_clone_handler(&self, class: &Class) -> bool {
        let uncloneable = matches!(
            class.name.as_slice(),
            b"Generator" | b"Directory" | b"Io\\Poll\\Context" | b"Io\\Poll\\Watcher" | b"StreamPollHandle" | b"WeakReference" | b"XMLParser" | b"XSLTProcessor" | b"PgSql\\Connection" | b"PgSql\\Result" | b"PgSql\\Lob" | b"LDAP\\Connection" | b"LDAP\\Result" | b"LDAP\\ResultEntry" | b"Dba\\Connection" | b"mysqli" | b"mysqli_stmt" | b"mysqli_result" | b"mysqli_warning" | b"mysqli_driver" | b"Random\\Engine\\Secure" | b"Random\\Randomizer" | b"ResourceBundle" | b"IntlListFormatter" | b"IntlNumberRangeFormatter" | b"IntlIterator" | b"IntlPartsIterator" | b"DOMNodeList" | b"DOMNamedNodeMap" | b"Dom\\NodeList" | b"Dom\\NamedNodeMap" | b"Dom\\DtdNamedNodeMap" | b"Dom\\HTMLCollection" | b"Dom\\TokenList" | b"Dom\\Implementation"
        );
        let is_a = |name: &str| self.instance_of_name(class.id, name.as_bytes());
        class.is_enum()
            || uncloneable
            || ["tidy", "tidyNode", "XMLWriter", "XMLReader", "PDO", "PDOStatement", "PDORow", "SplFileObject"].iter().any(|name| is_a(name))
            || self.is_reflector(class)
    }
}
