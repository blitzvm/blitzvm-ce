//! `foreach`: over an array as it was, over one by reference as it is, over
//! an `Iterator`, or over an object's properties.

use super::frame::{Frame, Temporary, index};
use crate::control::Result;
use crate::generator::{Generator, Resume};
use crate::interp::Interp;
use blitz_compiler::bytecode::Register;
use blitz_runtime::object::TakenNumber;
use blitz_runtime::{Array, Cell, Object, Position, Value, convert};
use std::rc::Rc;

pub enum Iteration {
    Values { array: Rc<Array>, position: usize },
    /// Follows the array as it changes.
    References { cell: Cell, position: Rc<Position>, started: bool },
    /// PHP makes an object of its own to walk an iterator, which takes a
    /// number as long as the loop lasts; freed after the iterator's. None for
    /// a built-in one, which is itself what stands for the generator here.
    Iterator { object: Object, started: bool, _walker: Option<TakenNumber> },
    Properties { object: Object, position: usize, by_reference: bool },
}

/// One round's key and value, or storage of the value.
type Round = (Value, std::result::Result<Value, Cell>);

impl Interp {
    /// An array or Traversable as an array.
    pub fn iterable_to_array(&self, value: &Value) -> Result<Array> {
        Ok(match value {
            Value::Array(a) => (**a).clone(),
            Value::Object(o) => {
                let mut array = Array::new();
                for (k, v) in self.iterate_all(o)? {
                    let key = self.array_key(&k)?;
                    array.set(key, v);
                }
                array
            }
            _ => Array::new(),
        })
    }

    /// All keys and values of a Traversable.
    pub fn iterate_all(&self, object: &Object) -> Result<Vec<(Value, Value)>> {
        let object = self.iterator_of(object.clone())?;
        self.check_traversable(&object)?;
        let mut pairs = Vec::new();
        self.iterator_call(&object, "rewind")?;
        while convert::to_bool(&self.iterator_call(&object, "valid")?) {
            let value = self.iterator_call(&object, "current")?;
            let key = self.iterator_call(&object, "key")?;
            pairs.push((key, value));
            self.iterator_call(&object, "next")?;
        }
        Ok(pairs)
    }

    /// A generator that has finished cannot be walked again
    /// (`zend_generator_get_iterator`).
    pub(crate) fn check_traversable(&self, object: &Object) -> Result<()> {
        if object.internal::<Generator>().is_some_and(|g| g.state.borrow().finished) {
            return Err(self.throw_new("Exception", "Cannot traverse an already closed generator"));
        }
        Ok(())
    }

    /// A method of `Iterator` as a loop calls it: a generator is run
    /// directly, so its trace shows no call of `rewind()` or `next()`.
    pub(crate) fn iterator_call(&self, object: &Object, method: &str) -> Result<Value> {
        let Some(generator) = object.internal::<Generator>() else {
            // A RecursiveIteratorIterator is walked by handlers of its own in
            // PHP (`spl_recursive_it_get_iterator`), so the method it is born
            // with is no frame: the hooks it calls have the loop's line.
            self.inline_next.set(self.walked_by_handler(object, method));
            return self.call_named_method(object, method, Vec::new());
        };
        match method {
            "rewind" => self.rewind_generator(&generator)?,
            "next" => {
                self.ensure_started(&generator)?;
                self.resume(&generator, Resume::Send(Value::Null))?;
            }
            _ => {
                self.ensure_started(&generator)?;
                let (key, value) = self.yielded_by(&generator);
                return Ok(match method {
                    "valid" => Value::Bool(!generator.state.borrow().finished),
                    "current" => value,
                    _ => key,
                });
            }
        }
        self.run_destructors()?;
        Ok(Value::Null)
    }

    /// Whether `method` of `object` is one PHP runs without a call.
    fn walked_by_handler(&self, object: &Object, method: &str) -> bool {
        self.instance_of_name(object.class_id(), b"RecursiveIteratorIterator")
            && self.class_of(object).method(method.as_bytes()).and_then(|m| m.function())
                .is_some_and(|f| f.file.as_slice() == crate::interp::PRELUDE_FILE)
    }

    /// `IteratorAggregate` objects are replaced by what they give.
    pub fn iterator_of(&self, mut object: Object) -> Result<Object> {
        while self.instance_of_name(object.class_id(), b"IteratorAggregate") {
            let class = object.class_name();
            match self.call_named_method(&object, "getIterator", Vec::new())? {
                Value::Object(inner) if self.instance_of_name(inner.class_id(), b"Traversable") => object = inner,
                _ => {
                    return Err(self.throw_new(
                        "Exception",
                        format!(
                            "Objects returned by {}::getIterator() must be traversable or implement interface Iterator",
                            String::from_utf8_lossy(&class)
                        ),
                    ));
                }
            }
        }
        // foreach over a list does not move the list's own position, so
        // that loops over one list can nest (spl_dllist_get_iterator). A
        // subclass with methods of Iterator of its own is walked by those
        // (zend_implement_iterator).
        if self.keeps_iterator_of(&object, b"SplDoublyLinkedList")
            && let Value::Object(walk) = self.call_named_method(&object, "__walk", Vec::new())?
        {
            object = walk;
        }
        Ok(object)
    }

    pub(super) fn iterate_start(
        &self,
        frame: &mut Frame,
        iterator: Register,
        subject: Register,
        by_reference: bool,
        end: u32,
    ) -> Result<()> {
        // By reference the loop works on the subject's own storage.
        let (value, cell) = match by_reference {
            true => {
                let cell = match subject {
                    Register::Temporary(_) if matches!(frame.temporaries[index(subject)], Temporary::Value(_)) => {
                        self.read(frame, subject)?.cell()
                    }
                    _ => self.reference_of(frame, subject)?,
                };
                let value = cell.borrow().clone();
                (value, Some(cell))
            }
            false => (self.read(frame, subject)?, None),
        };
        let iteration = match value {
            Value::Array(array) => match cell {
                Some(cell) => Iteration::References { cell, position: Rc::default(), started: false },
                None => Iteration::Values { array, position: 0 },
            },
            Value::Object(object) => self.iterate_object(object, by_reference)?,
            other => {
                self.warning(format!("foreach() argument must be of type array|object, {} given", other.type_name()))?;
                frame.position = end as usize;
                return Ok(());
            }
        };
        self.hold(frame, iterator, Temporary::Iteration(Box::new(iteration)));
        Ok(())
    }

    fn iterate_object(&self, object: Object, by_reference: bool) -> Result<Iteration> {
        let object = self.iterator_of(object)?;
        if !self.instance_of_name(object.class_id(), b"Iterator") {
            let object = self.lazy_target(&object)?;
            return Ok(Iteration::Properties { object, position: 0, by_reference });
        }
        if by_reference && let Some(iteration) = self.iterate_array_iterator(&object)? {
            return Ok(iteration);
        }
        if by_reference && !self.is_by_ref_generator(&object) {
            // A generator of a built-in class is an iterator like any other.
            return Err(match object.internal::<crate::generator::Generator>().filter(|g| !g.is_builtin()) {
                Some(_) => self.throw_new(
                    "Exception",
                    "You can only iterate a generator by-reference if it declared that it yields by-reference",
                ),
                None => self.error("An iterator cannot be used with foreach by reference"),
            });
        }
        if object.internal::<crate::generator::Generator>().is_some_and(|g| g.state.borrow().finished) {
            return Err(self.throw_new("Exception", "Cannot traverse an already closed generator"));
        }
        let builtin = object.internal::<crate::generator::Generator>().is_some_and(|g| g.is_builtin());
        let walker = (!builtin).then(|| self.objects.take_number());
        self.iterator_call(&object, "rewind")?;
        Ok(Iteration::Iterator { object, started: false, _walker: walker })
    }

    /// Whether the object has the methods of `Iterator` as the built-in class
    /// `of` has them.
    fn keeps_iterator_of(&self, object: &Object, of: &[u8]) -> bool {
        let class = self.class_of(object);
        self.find_class(of).is_some_and(|builtin| {
            [b"rewind".as_slice(), b"valid", b"current", b"key", b"next"]
                .iter()
                .all(|name| class.method(name).is_some_and(|method| method.class_id == builtin.id))
        })
    }

    /// An ArrayIterator that keeps the built-in methods is walked in its
    /// storage, by reference too (`spl_array_get_iterator`).
    fn iterate_array_iterator(&self, object: &Object) -> Result<Option<Iteration>> {
        if !self.keeps_iterator_of(object, b"ArrayIterator") {
            return Ok(None);
        }
        let storage = self.array_object_storage(object)?;
        Ok(Some(match storage.shared_array() {
            Ok(cell) => Iteration::References { cell, position: Rc::default(), started: false },
            Err(object) => Iteration::Properties { object, position: 0, by_reference: true },
        }))
    }

    pub(super) fn iterate_next(
        &self,
        frame: &mut Frame,
        iterator: Register,
        value: Register,
        key: Option<Register>,
        end: u32,
    ) -> Result<()> {
        let slot = index(iterator);
        let Temporary::Iteration(mut iteration) =
            std::mem::replace(&mut frame.temporaries[slot], Temporary::Value(Value::Null))
        else {
            frame.position = end as usize;
            return Ok(());
        };
        let scope = self.calling_scope().0;
        let round = self.next_round(&mut iteration, scope, key.is_some());
        frame.temporaries[slot] = Temporary::Iteration(iteration);
        let Some((found_key, found)) = round? else {
            frame.position = end as usize;
            return Ok(());
        };
        match found {
            Ok(found) => self.store(frame, value, found),
            Err(cell) => self.hold(frame, value, Temporary::Reference(cell)),
        }
        if let Some(key) = key {
            self.store(frame, key, found_key);
        }
        Ok(())
    }

    fn next_round(&self, iteration: &mut Iteration, scope: Option<usize>, wants_key: bool) -> Result<Option<Round>> {
        Ok(match iteration {
            Iteration::Values { array, position } => array.entry_from(*position).map(|(at, key, slot)| {
                *position = at + 1;
                (key.to_value(), Ok(slot.get()))
            }),
            Iteration::References { cell, position, started } => {
                let mut current = cell.borrow_mut();
                let Value::Array(array) = &mut *current else {
                    return Ok(None);
                };
                let array = Rc::make_mut(array);
                // An array put in the variable meanwhile is taken up at its
                // internal pointer.
                if !array.follow(position) && *started {
                    position.set(array.pointer());
                }
                *started = true;
                let Some((at, key, _)) = array.entry_from(position.get()) else {
                    return Ok(None);
                };
                let key = key.clone();
                position.set(at + 1);
                let element = array.get_slot_mut(&key).expect("key just found").make_ref();
                Some((key.to_value(), Err(element)))
            }
            Iteration::Iterator { object, started, .. } => {
                let generator = object.internal::<Generator>().filter(|g| g.by_ref);
                if *started {
                    self.iterator_call(object, "next")?;
                }
                *started = true;
                if !convert::to_bool(&self.iterator_call(object, "valid")?) {
                    return Ok(None);
                }
                let value = self.iterator_call(object, "current")?;
                let key = match wants_key {
                    true => self.iterator_call(object, "key")?,
                    false => Value::Null,
                };
                match generator.and_then(|g| g.state.borrow().cell.clone()) {
                    Some(cell) => Some((key, Err(cell))),
                    None => Some((key, Ok(value))),
                }
            }
            Iteration::Properties { object, position, by_reference } => {
                let Some((at, name, stored)) = self.next_visible_property(object, *position, scope, false)? else {
                    return Ok(None);
                };
                *position = at + 1;
                let value = if *by_reference {
                    self.check_referable_in_foreach(object, &name)?;
                    Err(self.property_reference(object, &name)?)
                } else {
                    Ok(match stored {
                        Some(value) => value,
                        None => self.read_property(object, &name)?,
                    })
                };
                // The key is the property's name, a string even when it reads
                // as a number.
                Some((Value::String(name), value))
            }
        })
    }
}

impl Interp {
    /// `foreach` by reference words its refusals unlike other references.
    fn check_referable_in_foreach(&self, object: &Object, name: &blitz_runtime::Str) -> Result<()> {
        let class = self.class_of(object);
        let Some(info) = class.properties.get(name.as_slice()) else {
            return Ok(());
        };
        let refusal = if info.is_readonly {
            "Cannot acquire reference to readonly property"
        } else if info.has_hooks() && !info.get_hook.as_ref().is_some_and(|hook| hook.decl.returns_ref) {
            "Cannot create reference to property"
        } else {
            return Ok(());
        };
        let owner = self.class(info.class_id);
        Err(self.error(format!("{refusal} {}", self.property_text(&owner, name))))
    }
}
