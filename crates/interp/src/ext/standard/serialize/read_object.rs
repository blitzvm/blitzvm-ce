//! Reading objects (`O:`), `Serializable` payloads (`C:`) and enum cases
//! (`E:`).
//!
//! Follows `ext/standard/var_unserializer.re` and `ext/standard/var.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::read::{element_cell, valid_class_name, Delayed, Reader, Offered};
use super::shared;
use super::{not_serializable, INCOMPLETE_CLASS, INCOMPLETE_ENUM_CASE, INCOMPLETE_NAME, INCOMPLETE_SERIALIZED};
use crate::builtin::callback_reason;
use crate::class::Class;
use crate::control::Result;
use blitz_runtime::object::unmangle;
use blitz_runtime::{Cell, Key, Object, Slot, Str, Value};
use std::rc::Rc;


impl Reader<'_> {
    /// `O:len:"Name":count:{...}` or `C:len:"Name":len:{...}`
    pub(super) fn object(&mut self, cell: &Cell) -> Result<bool> {
        let custom = self.at(self.pos) == b'C';
        let Some((length, start)) = self.length_and_quote() else {
            return Ok(false);
        };
        if self.remaining(start) < length || length == 0 {
            self.pos += 2;
            return Ok(false);
        }
        let end = start + length;
        if self.at(end) != b'"' {
            self.pos = end;
            return Ok(false);
        }
        if self.at(end + 1) != b':' {
            self.pos = end + 1;
            return Ok(false);
        }
        // PHP makes a string of the name, and a lowercased one to look the
        // class up with.
        self.interp.check_string_growth(length.saturating_mul(2))?;
        let name = self.data[start..end].to_vec();
        if !valid_class_name(&name) || name.starts_with(b"\\") {
            return Ok(false);
        }
        let (class, incomplete) = self.class_for(&name)?;
        // After the name: at its closing quote.
        self.pos = end;
        if not_serializable(self.interp, &class) {
            let message = format!("Unserialization of '{}' is not allowed", class.name_str());
            return Err(self.interp.throw_new("Exception", message));
        }
        let stored_name = incomplete.then_some(name.as_slice());
        if custom {
            return self.custom_payload(cell, &class, stored_name);
        }

        if self.pos + 2 >= self.data.len() {
            self.interp.warning("Bad unserialize data")?;
            return Ok(false);
        }
        self.pos += 2;
        let written = self.data[self.pos..].iter().take_while(|b| b.is_ascii_digit()).count();
        if written > 0 {
            // `parse_iv2` warns of a count no integer holds.
            let data = self.data;
            self.checked_count(&data[self.pos..self.pos + written])?;
        }
        let Some(count) = self.element_count() else {
            return Ok(false);
        };

        let interp = self.interp;
        let has_unserialize = !incomplete && class.method(b"__unserialize").is_some();
        if !incomplete && !has_unserialize && interp.instance_of_name(class.id, b"Serializable") {
            interp.warning(format!("Erroneous data format for unserializing '{}'", class.name_str()))?;
            return Ok(false);
        }
        let object = self.create(&class, stored_name)?;
        cell.replace(Value::Object(object.clone()));

        if has_unserialize {
            let data = Value::array(blitz_runtime::Array::new()).cell();
            let complete = (count == 0 || self.elements(count, &data)?) && self.closing_brace();
            if complete {
                self.delay(Delayed::Unserialize(object, data));
            } else {
                object.disable_destructor();
            }
            return Ok(complete);
        }
        let has_wakeup = !incomplete && class.method(b"__wakeup").is_some();
        let complete = self.properties(count, &object, &class)? && self.closing_brace();
        if has_wakeup {
            if complete {
                self.delay(Delayed::Wakeup(object));
            } else {
                object.disable_destructor();
            }
        }
        Ok(complete)
    }

    /// The class to build, and whether it is the stand-in for `name`.
    fn class_for(&mut self, name: &[u8]) -> Result<(Rc<Class>, bool)> {
        if self.table.borrow().incomplete_only {
            return Ok((self.incomplete_class()?, true));
        }
        let allowed = self
            .table
            .borrow()
            .allowed_classes
            .as_ref()
            .is_none_or(|classes| classes.contains(&name.to_ascii_lowercase()));
        if allowed {
            let interp = self.interp;
            if let Some(class) = shared::hidden(&interp.state::<Offered>(), || interp.autoload_class(name))? {
                return Ok((class, false));
            }
            let callback = interp.ini.get("unserialize_callback_func").unwrap_or_default();
            if !callback.is_empty() {
                let callback = Value::str(callback);
                if let Err(reason) = interp.resolve_callable(&callback)? {
                    let shown = String::from_utf8_lossy(&interp.to_string(&callback)?).into_owned();
                    let mut reason = callback_reason(&callback, &reason);
                    // PHP's reason quotes the name only up to a NUL byte.
                    if let (Some(from), Some(to)) = (reason.find('\0'), reason.rfind('"')) {
                        reason.replace_range(from..to.max(from), "");
                    }
                    return Err(interp.error(format!("Invalid callback {shown}, {reason}")));
                }
                interp.report_relative_callable(&callback)?;
                shared::hidden(&interp.state::<Offered>(), || interp.call_value(&callback, vec![Value::str(name)]))?;
                if let Some(class) = shared::hidden(&interp.state::<Offered>(), || interp.autoload_class(name))? {
                    return Ok((class, false));
                }
                let callback = interp.to_string(&callback)?;
                interp.warning(format!(
                    "unserialize(): Function {}() hasn't defined the class it was called for",
                    String::from_utf8_lossy(&callback)
                ))?;
            }
        }
        Ok((self.incomplete_class()?, true))
    }

    fn incomplete_class(&mut self) -> Result<Rc<Class>> {
        self.interp.require_class(INCOMPLETE_CLASS)
    }

    /// An object without its constructor run. The stand-in class remembers the
    /// name it stands for.
    fn create(&mut self, class: &Rc<Class>, stored_name: Option<&[u8]>) -> Result<Object> {
        let object = self.interp.instantiate(class)?;
        if let Some(name) = stored_name {
            object.props.borrow_mut().set(Key::from_bytes(INCOMPLETE_NAME), Value::str(name));
        }
        Ok(object)
    }

    /// The payload of `C:`, given to `Serializable::unserialize` at once.
    fn custom_payload(&mut self, cell: &Cell, class: &Rc<Class>, stored_name: Option<&[u8]>) -> Result<bool> {
        let interp = self.interp;
        // `pos` is at the quote that closes the name.
        let number = self.pos + 2;
        let text = self.data.get(number..).unwrap_or_default();
        let digits = text.iter().take_while(|b| b.is_ascii_digit() || **b == b'-').count();
        let text = std::str::from_utf8(&text[..digits]).unwrap_or_default();
        let length = match text.parse::<i64>() {
            Ok(length) => length,
            Err(_) if digits > 0 => {
                interp.warning("unserialize(): Numerical result out of range")?;
                i64::MAX
            }
            Err(_) => 0,
        };
        self.pos = number + digits;
        if self.remaining(self.pos) < 2 || self.at(self.pos) != b':' {
            return Ok(false);
        }
        if self.at(self.pos + 1) != b'{' {
            self.pos += 1;
            return Ok(false);
        }
        self.pos += 2;
        let present = self.remaining(self.pos);
        let Some(length) = usize::try_from(length).ok().filter(|&l| l < present) else {
            interp.warning(format!(
                "Insufficient data for unserializing - {length} required, {present} present"
            ))?;
            return Ok(false);
        };
        if self.at(self.pos + length) != b'}' {
            self.pos += length;
            return Ok(false);
        }
        #[cfg(feature = "gmp")]
        if stored_name.is_none() && class.name.as_slice() == b"GMP" {
            let object = self.create(class, None)?;
            cell.replace(Value::Object(object.clone()));
            self.gmp_payload(&object, self.pos, length)?;
            self.pos += length + 1;
            return Ok(true);
        }
        if self.table.borrow().incomplete_only {
            // The payload is kept as it is, to be written back.
            let object = self.create(class, stored_name)?;
            let payload = Value::str(&self.data[self.pos..self.pos + length]);
            object.props.borrow_mut().set(Key::from_bytes(INCOMPLETE_SERIALIZED), payload);
            cell.replace(Value::Object(object));
        } else if stored_name.is_none() && interp.instance_of_name(class.id, b"Serializable") {
            let object = self.create(class, None)?;
            cell.replace(Value::Object(object.clone()));
            let payload = Value::str(&self.data[self.pos..self.pos + length]);
            shared::offering(&interp.state::<Offered>(), &self.table, || {
                interp.call_named_method(&object, "unserialize", vec![payload])
            })?;
        } else {
            interp.warning(format!("Class {} has no unserializer", class.name_str()))?;
            if stored_name.is_none() {
                return Ok(false);
            }
            let object = self.create(class, stored_name)?;
            cell.replace(Value::Object(object));
        }
        self.pos += length + 1;
        Ok(true)
    }

    /// The payload of `C:3:"GMP"`, the format of PHP before 8.1: the number
    /// in base 10 and an array of properties, numbered with the values around
    /// them (`gmp_unserialize` in gmp.c).
    #[cfg(feature = "gmp")]
    fn gmp_payload(&mut self, object: &Object, start: usize, length: usize) -> Result<()> {
        let (interp, data) = (self.interp, self.data);
        let data = &data[start..start + length];
        let mut payload = Reader { interp, at: self.at, data, pos: 0, table: self.table.clone() };
        let number = payload.value()?.map(|cell| cell.borrow().clone());
        let restored = matches!(&number, Some(Value::String(text)) if crate::ext::gmp::restore(object, text));
        if !restored {
            return Err(interp.throw_new("Exception", "Could not unserialize number"));
        }
        let Some(Value::Array(properties)) = payload.value()?.map(|cell| cell.borrow().clone()) else {
            return Err(interp.throw_new("Exception", "Could not unserialize properties"));
        };
        for (key, slot) in properties.iter() {
            object.props.borrow_mut().set_slot(key.clone(), slot.clone());
        }
        Ok(())
    }

    fn properties(&mut self, count: usize, object: &Object, class: &Rc<Class>) -> Result<bool> {
        if !self.enter()? {
            return Ok(false);
        }
        let mut complete = true;
        for index in 0..count {
            if !self.property(object, class)? || !self.ends_well(index + 1 < count) {
                complete = false;
                break;
            }
        }
        self.leave();
        Ok(complete)
    }

    fn property(&mut self, object: &Object, class: &Rc<Class>) -> Result<bool> {
        let name: Str = match self.key()? {
            Some(Value::String(s)) => s,
            Some(Value::Int(i)) => Rc::new(i.to_string().into_bytes()),
            _ => return Ok(false),
        };
        // What this mode writes itself may not be in the data.
        if self.table.borrow().incomplete_only
            && [INCOMPLETE_NAME, INCOMPLETE_SERIALIZED, INCOMPLETE_ENUM_CASE].contains(&name.as_slice())
        {
            return Ok(false);
        }
        let key = self.property_key(object, class, &name)?;
        let Some(key) = key else {
            return Ok(false);
        };
        let old = element_cell(&object.props.borrow(), &key);
        let Some(value) = self.value_replacing(old)? else {
            return Ok(false);
        };

        // A typed property accepts only a value of its type.
        let stored = match &key {
            Key::Str(s) => class.layout.iter().find(|p| p.key == *s),
            Key::Int(_) => None,
        };
        if let Some(info) = stored
            && let Some(type_) = &info.type_
        {
            let current = value.borrow().clone();
            let checked =
                self.interp
                    .coerce_to_type(current, type_, Some(info.class_id), Some(class.id), true)?;
            match checked {
                Ok(converted) => {
                    // A reference that another typed property holds keeps its
                    // value.
                    let held = value.borrow().clone();
                    if converted.type_name() != held.type_name() {
                        self.interp.check_still_compatible(&value, &held, info)?;
                    }
                    value.replace(converted);
                    self.interp.constrain_reference(&value, info, Some(object));
                }
                Err(refused) => {
                    return Err(self.interp.type_error(format!(
                        "Cannot assign {} to property {}::${} of type {}",
                        refused.type_name(),
                        self.interp.class(info.class_id).name_str(),
                        String::from_utf8_lossy(&info.name),
                        self.interp.declared_type_display(type_, info.class_id)
                    )));
                }
            }
        }
        object.props.borrow_mut().set_slot(key, Slot::Ref(value));
        Ok(true)
    }

    /// Where the property `name` of the data belongs in the object. The class
    /// may have changed the visibility since the data was written.
    fn property_key(&mut self, object: &Object, class: &Rc<Class>, name: &Str) -> Result<Option<Key>> {
        let key = Key::from_str_value(name);
        if object.props.borrow().contains_key(&key) {
            return Ok(Some(key));
        }
        let (marker, plain) = unmangle(name);
        if name.first() == Some(&0) && marker.is_none() {
            return Ok(None);
        }
        let ours = marker.is_none_or(|m| m == b"*" || m.eq_ignore_ascii_case(&class.name));
        if ours
            && let Some(info) = class.properties.get(plain)
            && !info.is_static
        {
            if info.is_virtual {
                self.interp.warning(format!(
                    "unserialize(): Cannot unserialize value for virtual property {}::${}",
                    self.interp.class(info.class_id).name_str(),
                    String::from_utf8_lossy(name)
                ))?;
                return Ok(None);
            }
            return Ok(Some(Key::Str(info.key.clone())));
        }
        let property = format!("{}::${}", class.name_str(), String::from_utf8_lossy(plain));
        if class.is_readonly {
            return Err(self.interp.error(format!("Cannot create dynamic property {property}")));
        }
        if !class.allow_dynamic && class.name.as_slice() != INCOMPLETE_CLASS {
            self.interp.deprecated(format!("Creation of dynamic property {property} is deprecated"))?;
        }
        Ok(Some(key))
    }

    /// `E:len:"Enum:Case";`
    pub(super) fn enum_case(&mut self, cell: &Cell) -> Result<bool> {
        let interp = self.interp;
        let Some((length, start)) = self.length_and_quote() else {
            return Ok(false);
        };
        if self.remaining(start) < length || length == 0 {
            self.pos += 2;
            return Ok(false);
        }
        let end = start + length;
        if self.at(end) != b'"' {
            self.pos = end;
            return Ok(false);
        }
        if self.at(end + 1) != b';' {
            self.pos = end + 1;
            return Ok(false);
        }
        let text = self.data[start..end].to_vec();
        let Some(colon) = text.iter().position(|&b| b == b':') else {
            interp.warning(format!(
                "unserialize(): Invalid enum name '{}' (missing colon)",
                String::from_utf8_lossy(&text)
            ))?;
            return Ok(false);
        };
        let (enum_name, case_name) = (&text[..colon], &text[colon + 1..]);
        if !valid_class_name(enum_name) {
            return Ok(false);
        }
        if self.table.borrow().incomplete_only {
            // The enum is not loaded: its case is kept by name.
            self.pos = end + 2;
            let class = self.incomplete_class()?;
            let object = self.create(&class, Some(enum_name))?;
            object.props.borrow_mut().set(Key::from_bytes(INCOMPLETE_ENUM_CASE), Value::str(case_name));
            cell.replace(Value::Object(object));
            return Ok(true);
        }
        let shown_enum = String::from_utf8_lossy(enum_name);
        let shown_case = String::from_utf8_lossy(case_name);
        let Some(class) = shared::hidden(&interp.state::<Offered>(), || interp.autoload_class(enum_name))? else {
            interp.warning(format!("unserialize(): Class '{shown_enum}' not found"))?;
            return Ok(false);
        };
        if !class.is_enum() {
            interp.warning(format!("unserialize(): Class '{shown_enum}' is not an enum"))?;
            return Ok(false);
        }
        self.pos = end + 2;
        let Some(constant) = class.constants.get(case_name) else {
            interp.warning(format!("unserialize(): Undefined constant {shown_enum}::{shown_case}"))?;
            return Ok(false);
        };
        if !constant.is_case {
            interp.warning(format!("unserialize(): {shown_enum}::{shown_case} is not an enum case"))?;
            return Ok(false);
        }
        cell.replace(shared::hidden(&interp.state::<Offered>(), || interp.class_constant(&class, case_name))?);
        Ok(true)
    }
}
