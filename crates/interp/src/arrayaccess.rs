//! `$object[...]` on objects implementing `ArrayAccess`.

use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Cell, Key, Object, Value};

impl Interp {
    pub fn offset_get(&self, object: &Object, offset: Value) -> Result<Value> {
        self.call_named_method(object, "offsetGet", vec![offset])
    }

    /// `offsetGet` for an element about to be changed: the storage it returns
    /// if it is declared `&offsetGet`. With `read` the old value is used too
    /// (`++`, `+=`), so a missing element of an ArrayObject is reported.
    pub fn offset_get_for_modification(&self, object: &Object, offset: Value, read: bool) -> Result<(Value, Option<Cell>)> {
        let class = self.class_of(object);
        let Some(method) = class.method(b"offsetGet").cloned() else {
            return Ok((self.offset_get(object, offset)?, None));
        };
        // A row has nothing to append to, not even to read through.
        if offset.is_null() && object.class_name().as_ref() == b"PDORow" {
            return Err(self.error("Cannot append to PDORow offset"));
        }
        if let Some(cell) = self.array_object_element(object, method.class_id, &offset, read)? {
            let element = cell.borrow().clone();
            return Ok((element, Some(cell)));
        }
        let args = vec![crate::call::Passed::value(offset)];
        self.call_method(&method, Some(object.clone()), class.id, args)
    }

    /// The offset of an element that is to be written into. For an ArrayObject
    /// a null one, unlike `[]`, is the key "" (spl_array_get_dimension_ptr).
    pub(crate) fn written_offset(&self, object: &Object, offset: Value) -> Result<Value> {
        if offset.is_null() && self.is_array_object_access(object) {
            self.array_key(&offset)?;
            return Ok(Value::from(""));
        }
        Ok(offset)
    }

    /// The `offsetGet` of ArrayObject and ArrayIterator hands the element
    /// itself to code that writes into it (`spl_array_get_dimension_ptr`).
    fn array_object_element(&self, object: &Object, declared_in: usize, offset: &Value, read: bool) -> Result<Option<Cell>> {
        // An offset that is no key is for `offsetGet` to refuse.
        if matches!(offset, Value::Null | Value::Array(_) | Value::Object(_)) {
            return Ok(None);
        }
        if !["ArrayObject", "ArrayIterator"].iter().any(|builtin| self.find_class(builtin.as_bytes()).is_some_and(|c| c.id == declared_in)) {
            return Ok(None);
        }
        let key = self.array_key(offset)?;
        if read && self.array_object_storage(object)?.element(&key).is_none() {
            self.warning(self.undefined_key_message(&key))?;
        }
        Ok(Some(self.array_object_storage(object)?.change(|table| table.slot_or_insert(key).make_ref())))
    }

    pub fn offset_set(&self, object: &Object, offset: Value, value: Value) -> Result<()> {
        self.call_named_method(object, "offsetSet", vec![offset, value])?;
        Ok(())
    }

    pub fn offset_exists(&self, object: &Object, offset: Value) -> Result<Value> {
        self.call_named_method(object, "offsetExists", vec![offset])
    }

    /// Whether `isset` finds an element that `offsetExists` reported: the
    /// `offsetExists` of ArrayObject and ArrayIterator is also true for a null
    /// value, which `isset` is not.
    pub fn offset_is_set(&self, object: &Object, offset: &Value) -> Result<bool> {
        let class = self.class_of(object);
        let Some(exists) = class.method(b"offsetExists") else {
            return Ok(true);
        };
        for builtin in ["ArrayObject", "ArrayIterator"] {
            if self.find_class(builtin.as_bytes()).is_some_and(|declaring| declaring.id == exists.class_id) {
                // offsetExists has already said what there is to say
                // about the offset.
                let key = match offset {
                    Value::Null => Key::from_bytes(b""),
                    Value::Float(_) => Key::Int(convert::to_int(offset)),
                    Value::Resource(r) => Key::Int(r.id),
                    _ => self.array_key(offset)?,
                };
                return Ok(self.array_object_storage(object)?.element(&key).is_some_and(|v| !v.is_null()));
            }
        }
        Ok(true)
    }

    /// Whether neither `offsetExists` nor `offsetGet` of an ArrayObject or
    /// ArrayIterator is overridden.
    pub fn is_array_object_access(&self, object: &Object) -> bool {
        let class = self.class_of(object);
        [b"offsetExists".as_slice(), b"offsetGet"].iter().all(|name| {
            class.method(name).is_some_and(|method| {
                ["ArrayObject", "ArrayIterator"]
                    .iter()
                    .any(|builtin| self.find_class(builtin.as_bytes()).is_some_and(|c| c.id == method.class_id))
            })
        })
    }

    /// `empty` of an element of an SplFixedArray, which asks `offsetExists` and
    /// then looks at the element itself, without `offsetGet`
    /// (`spl_fixedarray_has_dimension`). None for any other object.
    pub fn fixed_array_empty(&self, object: &Object, offset: &Value) -> Result<Option<bool>> {
        if !self.instance_of_name(object.class_id(), b"SplFixedArray") {
            return Ok(None);
        }
        if !self.truthy(&self.offset_exists(object, offset.clone())?)? {
            return Ok(Some(true));
        }
        // The answer of an overriding method is taken as it is.
        let declared_in = self.class_of(object).method(b"offsetExists").map(|method| method.class_id);
        if declared_in != self.find_class(b"SplFixedArray").map(|class| class.id) {
            return Ok(Some(false));
        }
        let data = object.props.borrow().get(&Key::from_bytes(b"\0SplFixedArray\0data"));
        let element = match data {
            Some(Value::Array(elements)) => elements.get(&Key::Int(convert::to_int(offset))),
            _ => None,
        };
        Ok(Some(!self.truthy(&element.unwrap_or_default())?))
    }

    pub fn offset_unset(&self, object: &Object, offset: Value) -> Result<()> {
        self.call_named_method(object, "offsetUnset", vec![offset])?;
        Ok(())
    }
}
