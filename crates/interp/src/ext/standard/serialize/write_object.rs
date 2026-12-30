//! Writing objects: enum cases, `__serialize`, `Serializable`, `__sleep` and
//! the plain properties, in that order of preference.
//!
//! Follows `ext/standard/var.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::shared;
use super::write::{elements, Element, Writer, Offered};
use super::{not_serializable, INCOMPLETE_CLASS, INCOMPLETE_ENUM_CASE, INCOMPLETE_NAME, INCOMPLETE_SERIALIZED};
use crate::class::Class;
use crate::control::Result;
use blitz_runtime::object::mangle;
use blitz_runtime::{Key, Object, Value};
use std::rc::Rc;

impl Writer<'_> {
    pub(super) fn object(&mut self, object: &Object) -> Result<()> {
        let interp = self.interp;
        let class = interp.class_of(object);
        let anonymous = class.name.contains(&0);
        if anonymous || not_serializable(interp, &class) {
            // The whole name of an anonymous class, its NUL included.
            let message = format!("Serialization of '{}' is not allowed", class.name_str());
            return Err(interp.throw_new("Exception", message));
        }
        if class.is_enum() {
            let case = object.props.borrow().get_str("name");
            let case = match case {
                Some(Value::String(name)) => name,
                _ => Rc::default(),
            };
            self.text(&format!("E:{}:\"", class.name.len() + 1 + case.len()));
            self.out.extend_from_slice(&class.name);
            self.out.push(b':');
            self.out.extend_from_slice(&case);
            self.text("\";");
            return Ok(());
        }
        if class.method(b"__serialize").is_some() {
            return self.with_serialize_method(object, &class);
        }
        if interp.instance_of_name(class.id, b"Serializable") {
            return self.with_serializable(object, &class);
        }
        let incomplete = class.name.as_slice() == INCOMPLETE_CLASS;
        if !incomplete && class.method(b"__sleep").is_some() {
            return self.with_sleep(object, &class);
        }

        let mut name = class.name.to_vec();
        let mut properties = present_properties(&self.serialized(object)?);
        if incomplete {
            let stored = properties.iter().position(|p| is_key(&p.key, INCOMPLETE_NAME));
            if let Some(position) = stored
                && let Value::String(original) = properties.remove(position).value
            {
                name = original.to_vec();
            }
        }
        if incomplete && self.kept && self.kept_entry(&name, &properties) {
            return Ok(());
        }
        self.class_name(&name);
        self.nested(properties)
    }

    /// The `C:` or `E:` entry an incomplete object was read from, if it was one.
    fn kept_entry(&mut self, name: &[u8], properties: &[Element]) -> bool {
        let text = |member: &[u8]| {
            properties.iter().find(|p| is_key(&p.key, member)).and_then(|p| match &p.value {
                Value::String(text) => Some(text.clone()),
                _ => None,
            })
        };
        if let Some(payload) = text(INCOMPLETE_SERIALIZED) {
            self.text(&format!("C:{}:\"", name.len()));
            self.out.extend_from_slice(name);
            self.text(&format!("\":{}:{{", payload.len()));
            self.out.extend_from_slice(&payload);
            self.text("}");
        } else if let Some(case) = text(INCOMPLETE_ENUM_CASE) {
            self.text(&format!("E:{}:\"", name.len() + 1 + case.len()));
            self.out.extend_from_slice(name);
            self.out.push(b':');
            self.out.extend_from_slice(&case);
            self.text("\";");
        } else {
            return false;
        }
        true
    }

    /// The object whose properties are written: a lazy object is initialized,
    /// unless it asks not to be.
    fn serialized(&self, object: &Object) -> Result<Object> {
        match object.lazy() {
            Some(lazy) if !lazy.skip_initialization_on_serialize => self.interp.lazy_target(object),
            _ => Ok(object.holder()),
        }
    }

    /// `O:len:"name":`
    fn class_name(&mut self, name: &[u8]) {
        self.text(&format!("O:{}:\"", name.len()));
        self.out.extend_from_slice(name);
        self.text("\":");
    }

    fn with_serialize_method(&mut self, object: &Object, class: &Rc<Class>) -> Result<()> {
        let interp = self.interp;
        let result = shared::hidden(&interp.state::<Offered>(), || interp.call_named_method(object, "__serialize", Vec::new()))?;
        let Value::Array(data) = result else {
            return Err(interp.type_error(format!("{}::__serialize() must return an array", class.name_str())));
        };
        self.class_name(&class.name);
        self.nested(elements(&data))
    }

    /// `C:len:"name":len:{data}`, the data being whatever the method returns.
    fn with_serializable(&mut self, object: &Object, class: &Rc<Class>) -> Result<()> {
        let interp = self.interp;
        let numbering = self.numbering.clone();
        let result = shared::offering(&interp.state::<Offered>(), &numbering, || {
            interp.call_named_method(object, "serialize", Vec::new())
        })?;
        match result {
            Value::String(data) => {
                self.text(&format!("C:{}:\"", class.name.len()));
                self.out.extend_from_slice(&class.name);
                self.text(&format!("\":{}:{{", data.len()));
                self.out.extend_from_slice(&data);
                self.text("}");
            }
            Value::Null => {
                self.failed(object);
                self.text("N;");
            }
            _ => {
                let message = format!("{}::serialize() must return a string or NULL", class.name_str());
                return Err(interp.throw_new("Exception", message));
            }
        }
        Ok(())
    }

    /// `__sleep` names the properties to write.
    fn with_sleep(&mut self, object: &Object, class: &Rc<Class>) -> Result<()> {
        let interp = self.interp;
        let result = shared::hidden(&interp.state::<Offered>(), || interp.call_named_method(object, "__sleep", Vec::new()))?;
        let bad_return = format!(
            "serialize(): {}::__sleep() should return an array only containing the names of instance-variables to serialize",
            class.name_str()
        );
        let Value::Array(names) = result else {
            interp.warning(bad_return)?;
            self.text("N;");
            return Ok(());
        };

        let object = &self.serialized(object)?;
        let mut chosen: Vec<Element> = Vec::new();
        for value in names.values() {
            if !matches!(value, Value::String(_)) {
                interp.warning(&bad_return)?;
            }
            let name = interp.to_string(&value)?;
            // As a public, then a private, then a protected property.
            let candidates = [
                name.to_vec(),
                mangle(&name, Some(&class.name)),
                mangle(&name, Some(b"*")),
            ];
            let mut found = false;
            for candidate in candidates {
                let key = Key::from_bytes(&candidate);
                let element = {
                    let properties = object.props.borrow();
                    elements(&properties).into_iter().find(|e| e.key == key)
                };
                let Some(element) = element else {
                    continue;
                };
                found = true;
                if matches!(element.value, Value::Uninit) {
                    // A typed property without a value is left out.
                } else if chosen.iter().any(|e| e.key == key) {
                    let name = String::from_utf8_lossy(&name);
                    interp.warning(format!("serialize(): \"{name}\" is returned from __sleep() multiple times"))?;
                } else {
                    chosen.push(element);
                }
                break;
            }
            if !found {
                let name = String::from_utf8_lossy(&name);
                interp.warning(format!(
                    "serialize(): \"{name}\" returned as member variable from __sleep() but does not exist"
                ))?;
            }
        }
        self.class_name(&class.name);
        self.nested(chosen)
    }
}

fn is_key(key: &Key, name: &[u8]) -> bool {
    matches!(key, Key::Str(s) if s.as_slice() == name)
}

/// The properties that have a value. Their names are always written as
/// strings, also the numeric ones.
fn present_properties(object: &Object) -> Vec<Element> {
    let mut properties = elements(&object.props.borrow());
    properties.retain(|p| !matches!(p.value, Value::Uninit) && !crate::ext::spl::is_state(&p.key));
    for property in &mut properties {
        if let Key::Int(i) = property.key {
            property.key = Key::Str(Rc::new(i.to_string().into_bytes()));
        }
    }
    properties
}
