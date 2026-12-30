//! Fetch for write: the `Place…` instructions, and writing, referring to and
//! unsetting what they reach. Walking a place is in `place/walk.rs`.

use super::frame::{Frame, Temporary, Variable, index};
use crate::class::MethodBody;
use crate::control::Result;
use crate::interp::Interp;
use crate::place::{Place, Step};
use blitz_compiler::bytecode::Register;
use blitz_runtime::{Array, Cell, Value, convert};
use std::rc::Rc;

impl Interp {
    /// The register as a place to go on from: a variable's storage, the place
    /// so far, or a value such as an object a call gave.
    fn take_place(&self, frame: &mut Frame, register: Register) -> Place {
        if let Register::Variable(i) = register {
            return Place::of(self.reference(frame, i as usize));
        }
        let slot = &mut frame.temporaries[index(register)];
        if let Temporary::Reference(cell) = slot {
            return Place::of(cell.clone());
        }
        match std::mem::replace(slot, Temporary::Value(Value::Null)) {
            Temporary::Place(place) => *place,
            Temporary::Value(value) => Place::of(value.cell()),
            _ => Place::of(Value::Null.cell()),
        }
    }

    fn is_unwritten(&self, frame: &Frame, variable: usize) -> bool {
        match &frame.variables[variable] {
            Variable::Value(value) => matches!(value, Value::Uninit),
            Variable::Reference(cell) => matches!(*cell.borrow(), Value::Uninit),
        }
    }

    fn step_into(&self, frame: &mut Frame, dst: Register, base: Register, step: Step) {
        // A property of a variable never written does not make it exist.
        let mut place = match base {
            Register::Variable(i) if matches!(step, Step::Property(_)) && self.is_unwritten(frame, i as usize) => {
                Place::of(unwritten_cell(frame, i as usize))
            }
            _ => self.take_place(frame, base),
        };
        place.steps.push(step);
        self.hold(frame, dst, Temporary::Place(Box::new(place)));
    }

    pub(super) fn place_element(&self, frame: &mut Frame, dst: Register, base: Register, key: Register) -> Result<()> {
        if let (Register::Variable(base), Register::Variable(key_variable)) = (base, key)
            && self.is_unwritten(frame, key_variable as usize)
        {
            return self.place_element_at_unwritten_key(frame, dst, base as usize, key);
        }
        let key = self.read(frame, key)?;
        self.step_into(frame, dst, base, Step::Index(key));
        Ok(())
    }

    /// `$a[$never_written]` to write to: as ZEND_ASSIGN_DIM, the container is
    /// seen to first. A scalar is refused without a word about the key, and
    /// null or false is an array before the key is warned about.
    fn place_element_at_unwritten_key(&self, frame: &mut Frame, dst: Register, base: usize, key: Register) -> Result<()> {
        let held = match self.quietly(frame, base) {
            Value::Bool(true) | Value::Int(_) | Value::Float(_) => {
                self.step_into(frame, dst, Register::Variable(base as u32), Step::Index(Value::Null));
                return Ok(());
            }
            Value::Uninit | Value::Null | Value::Bool(false) | Value::Array(_) => {
                let cell = self.reference(frame, base);
                let held = self.make_array(&cell)?;
                Some((cell, held))
            }
            // A string or an object takes the key as it comes.
            _ => None,
        };
        let Some((cell, held)) = held else {
            let key = self.read(frame, key)?;
            self.step_into(frame, dst, Register::Variable(base as u32), Step::Index(key));
            return Ok(());
        };
        // Whether the variable still has the array, and nothing else does.
        let kept = |held: &Rc<Array>| {
            Rc::strong_count(held) == 2 && matches!(&*cell.borrow(), Value::Array(array) if Rc::ptr_eq(array, held))
        };
        let mut abandoned = held.is_none();
        let mut offset = Value::Null;
        if let Some(held) = held {
            self.read(frame, key)?;
            abandoned = !kept(&held);
            if !abandoned {
                self.array_key(&offset)?;
                abandoned = !kept(&held);
                offset = Value::str(Vec::new());
            }
        }
        let mut place = Place::of(cell.clone());
        place.abandoned = abandoned;
        place.steps.push(Step::Index(offset));
        self.hold(frame, dst, Temporary::Place(Box::new(place)));
        Ok(())
    }

    pub(super) fn place_append(&self, frame: &mut Frame, dst: Register, base: Register) {
        self.step_into(frame, dst, base, Step::Append);
    }

    pub(super) fn place_property(&self, frame: &mut Frame, dst: Register, object: Register, member: Register) -> Result<()> {
        let name = self.read_name(frame, member)?;
        self.step_into(frame, dst, object, Step::Property(name));
        Ok(())
    }

    pub(super) fn place_global(&self, frame: &mut Frame, dst: Register, name: Register) -> Result<()> {
        let name = self.read_name(frame, name)?;
        let defined = self.globals.borrow().get(&name[..]).is_some_and(|cell| !matches!(*cell.borrow(), Value::Uninit));
        let mut place = Place::of(self.global(&name));
        place.undefined_global = !defined;
        place.global = Some(std::rc::Rc::new(name.to_vec()));
        self.hold(frame, dst, Temporary::Place(Box::new(place)));
        Ok(())
    }

    /// `++` and `--` on an element of a PHP `ArrayAccess` object change what
    /// `offsetGet` gave and never call `offsetSet`: the change stays only
    /// through a reference. False if `target` is something else.
    pub(super) fn step_offset(
        &self,
        frame: &mut Frame,
        target: Register,
        up: bool,
        post: bool,
        dst: Option<Register>,
    ) -> Result<bool> {
        if let Register::Variable(_) = target {
            return Ok(false);
        }
        let Temporary::Place(place) = &mut frame.temporaries[index(target)] else {
            return Ok(false);
        };
        self.enter_objects(place)?;
        let Some((Step::Index(key), before)) = place.steps.split_last() else {
            return Ok(false);
        };
        let key = key.clone();
        let container = Place { steps: before.to_vec(), ..Place::of(place.root.clone()) };
        let Some(Value::Object(object)) = self.peek_place(&container)? else {
            return Ok(false);
        };
        if !self.has_coded_offsets(&object) {
            return Ok(false);
        }
        let key = self.written_offset(&object, key)?;
        let (element, reference) = self.offset_get_for_modification(&object, key, true)?;
        let current = reference.as_ref().map_or_else(|| element.clone(), |cell| cell.borrow().clone());
        if reference.is_none() && !matches!(element, Value::Object(_)) {
            self.notice(format!(
                "Indirect modification of overloaded element of {} has no effect",
                String::from_utf8_lossy(&object.class_name())
            ))?;
        }
        let next = self.stepped(current.clone(), up)?;
        if let Some(cell) = reference {
            if matches!((&current, &next), (Value::Int(_), Value::Float(_))) {
                self.check_step_past_int(&cell, up)?;
            }
            let written = self.typed_reference_value(&cell, next.clone())?;
            let old = cell.replace(written);
            drop(old);
        }
        if let Some(dst) = dst {
            self.store(frame, dst, if post { current } else { next });
        }
        Ok(true)
    }

    /// `+=` and `++` inside an element of an `ArrayAccess` object ask
    /// `offsetGet` for it once and work on what it gave.
    fn enter_objects(&self, place: &mut Place) -> Result<()> {
        if place.static_property.is_some() {
            return Ok(());
        }
        let mut container = place.root.borrow().clone();
        let mut at = 0;
        while at + 1 < place.steps.len() {
            let next = match (&container, &place.steps[at]) {
                // Only looked at: the read and the write after give the warnings.
                (Value::Array(array), Step::Index(Value::Int(key))) => array.get(&blitz_runtime::Key::Int(*key)),
                (Value::Array(array), Step::Index(Value::String(key))) => {
                    array.get(&blitz_runtime::Key::from_str_value(key))
                }
                (Value::Object(object), Step::Index(key)) if self.has_coded_offsets(object) => {
                    let key = self.written_offset(object, key.clone())?;
                    let (element, reference) = self.offset_get_for_modification(object, key, true)?;
                    if reference.is_none() && !matches!(element, Value::Object(_)) {
                        self.notice(format!(
                            "Indirect modification of overloaded element of {} has no effect",
                            String::from_utf8_lossy(&object.class_name())
                        ))?;
                    }
                    place.root = reference.unwrap_or_else(|| element.cell());
                    place.global = None;
                    place.steps.drain(..=at);
                    container = place.root.borrow().clone();
                    at = 0;
                    continue;
                }
                _ => None,
            };
            let Some(next) = next else { break };
            container = next;
            at += 1;
        }
        Ok(())
    }

    /// An object whose `offsetGet` is written in PHP.
    fn has_coded_offsets(&self, object: &blitz_runtime::Object) -> bool {
        self.class_of(object).method(b"offsetGet").is_some_and(|m| matches!(m.body, MethodBody::Code(_)))
    }

    /// Writes to a variable or a place and gives what the assignment is worth.
    fn write_target(&self, frame: &mut Frame, target: Register, value: Value) -> Result<Value> {
        if let Register::Variable(i) = target {
            self.store(frame, target, value.clone());
            // A reference a typed property holds may have converted the value.
            if let Variable::Reference(cell) = &frame.variables[i as usize]
                && self.is_typed_reference(cell)
            {
                return Ok(cell.borrow().clone());
            }
            return Ok(value);
        }
        let place = self.take_place(frame, target);
        if place.abandoned {
            return Ok(Value::Null);
        }
        // Writing a string offset gives the written byte.
        if let Some(Step::Index(key)) = place.steps.last()
            && self.place_is_in_string(&place)
        {
            // An offset before the start writes nothing and gives null.
            let before_start = match &*place.root.borrow() {
                Value::String(string) => convert::to_int(key).saturating_add(string.len() as i64) < 0,
                _ => false,
            };
            // An offset no string has is refused before the value is read.
            let no_offset = match key {
                Value::String(s) => blitz_runtime::numeric::number_prefix(s).is_none(),
                Value::Array(_) | Value::Object(_) => true,
                _ => false,
            };
            if no_offset {
                self.write_place(&place, value.clone())?;
            }
            let text = self.to_string(&value)?;
            self.write_place(&place, value)?;
            return Ok(match before_start {
                true => Value::Null,
                false => Value::str(text.first().map(|&b| vec![b]).unwrap_or_default()),
            });
        }
        self.write_place(&place, value.clone())?;
        // A typed property may have converted the value.
        if self.place_is_typed_property(&place)?
            && let Some(stored) = self.peek_place(&place)?
        {
            return Ok(stored);
        }
        // So may an element that is such a property's reference.
        if self.has_typed_references()
            && let Some(stored) = self.stored_value(place.root.borrow().clone(), &place.steps)
        {
            return Ok(stored);
        }
        Ok(value)
    }

    /// Whether the place is a typed property that holds its value itself,
    /// found without running `__get` or a hook.
    pub(super) fn place_is_typed_property(&self, place: &Place) -> Result<bool> {
        let typed = |class: &crate::class::Class, name: &[u8]| {
            class.properties.get(name).is_some_and(|info| info.type_.is_some() && !info.has_hooks())
        };
        Ok(match (place.steps.split_last(), &place.static_property) {
            (None, Some((class, name))) => typed(&self.class(*class), name),
            (Some((Step::Property(name), before)), _) => match self.stored_value(place.root.borrow().clone(), before) {
                Some(Value::Object(object)) => {
                    typed(&self.class_of(&object), name) && self.stores_property(&object, name)
                }
                _ => false,
            },
            _ => false,
        })
    }

    /// What the steps lead to through values that are simply stored.
    pub(super) fn stored_value(&self, mut value: Value, steps: &[Step]) -> Option<Value> {
        for step in steps {
            value = match (step, &value) {
                (Step::Property(name), Value::Object(object)) if self.stores_property(object, name) => {
                    object.props.borrow().get(&blitz_runtime::Key::from_bytes(name))?
                }
                (Step::Index(key), Value::Array(array)) => array.get(&self.array_key(key).ok()?)?,
                _ => return None,
            };
        }
        Some(value)
    }

    pub(super) fn assign_target(&self, frame: &mut Frame, target: Register, value: Register, dst: Option<Register>) -> Result<()> {
        let value = match value {
            Register::Variable(i) if matches!(target, Register::Temporary(_)) && self.is_unwritten(frame, i as usize) => {
                self.read_unwritten_element(frame, target, value)?
            }
            _ => self.read(frame, value)?,
        };
        let result = self.write_target(frame, target, value)?;
        if let Some(dst) = dst {
            self.store(frame, dst, result);
        }
        Ok(())
    }

    /// The value of `$a[…] = $never_written`, which ZEND_ASSIGN_DIM reads
    /// after it has seen to the container: what refuses the write does so
    /// without a warning, and null or false is an array before there is one.
    fn read_unwritten_element(&self, frame: &mut Frame, target: Register, value: Register) -> Result<Value> {
        let mut place = self.take_place(frame, target);
        let mut held = None;
        if !place.abandoned
            && let [step @ (Step::Index(_) | Step::Append)] = place.steps.as_slice()
        {
            let refused = match &*place.root.borrow() {
                Value::Bool(true) | Value::Int(_) | Value::Float(_) => true,
                Value::String(_) => matches!(step, Step::Append),
                _ => false,
            };
            if refused {
                self.write_place(&place, Value::Null)?;
            }
            if matches!(*place.root.borrow(), Value::Null | Value::Uninit | Value::Bool(false) | Value::Array(_)) {
                held = self.make_array(&place.root)?;
                place.abandoned = held.is_none();
            }
        }
        let value = match place.abandoned {
            true => Value::Null,
            false => self.read(frame, value)?,
        };
        // The warning's handler may have dropped the array altogether.
        if held.is_some_and(|held| Rc::strong_count(&held) == 1) {
            place.abandoned = true;
        }
        self.hold(frame, target, Temporary::Place(Box::new(place)));
        Ok(value)
    }

    /// A call that does not return by reference left only a value, as `__get`
    /// does. It is then taken apart as a value: a scalar gives null.
    pub(super) fn referenceable_source(&self, frame: &mut Frame, register: Register) -> Result<()> {
        // The list fetches an element of a reference to false without the
        // deprecation that other writes have.
        if let Temporary::Reference(cell) = &frame.temporaries[index(register)]
            && std::rc::Rc::strong_count(cell) > 1
            && matches!(*cell.borrow(), Value::Bool(false))
        {
            *cell.borrow_mut() = Value::Null;
        }
        let value = match &frame.temporaries[index(register)] {
            Temporary::Value(value) => value.clone(),
            // What `__get` returned is in storage nothing else holds.
            Temporary::Reference(cell) if std::rc::Rc::strong_count(cell) == 1 => cell.borrow().clone(),
            _ => return Ok(()),
        };
        let scalar = matches!(value, Value::Bool(true) | Value::Int(_) | Value::Float(_) | Value::String(_));
        let kind = value.type_name();
        self.notice("Attempting to set reference to non referenceable value")?;
        if scalar {
            self.warning(&format!("Cannot use {kind} as array"))?;
            frame.temporaries[index(register)] = Temporary::Value(Value::Null);
        }
        Ok(())
    }

    /// `target =& source`
    pub(super) fn assign_reference(
        &self,
        frame: &mut Frame,
        target: Register,
        source: Register,
        dst: Option<Register>,
    ) -> Result<()> {
        let cell = match source {
            Register::Variable(i) => self.reference(frame, i as usize),
            Register::Temporary(_) => match &frame.temporaries[index(source)] {
                // What a function returns by value is assigned as by `=`
                // (ZEND_ASSIGN_REF).
                Temporary::Value(_) => {
                    self.notice("Only variables should be assigned by reference")?;
                    return self.assign_target(frame, target, source, dst);
                }
                _ => {
                    let place = self.take_place(frame, source);
                    self.make_reference(&place)?
                }
            },
        };
        let bound = dst.map(|_| cell.clone());
        match target {
            Register::Variable(i) => self.bind_variable(frame, i as usize, cell),
            Register::Temporary(_) => {
                let place = self.take_place(frame, target);
                self.bind_place(&place, cell)?;
            }
        }
        // The result is read after the destructor of what was there before,
        // which may write through the new reference (ZEND_ASSIGN_OBJ_REF).
        if let (Some(dst), Some(cell)) = (dst, bound) {
            self.run_destructors()?;
            let value = cell.borrow().clone();
            self.store(frame, dst, value);
        }
        Ok(())
    }

    /// Reads the target of `+=` or `++`, with the warnings of a read, and keeps
    /// the place for the write.
    pub(super) fn read_target(&self, frame: &mut Frame, target: Register) -> Result<(Value, Option<Place>)> {
        if let Register::Variable(_) = target {
            return Ok((self.peek(frame, target)?, None));
        }
        let mut place = self.take_place(frame, target);
        self.enter_objects(&mut place)?;
        // Reading to write fetches the global first (BP_VAR_RW): what a
        // handler of the warning throws leaves it unmade.
        if let Some(name) = &place.global
            && place.undefined_global
        {
            let warned = self.warning(format!("Undefined global variable ${}", String::from_utf8_lossy(name)));
            if warned.is_err() {
                self.globals.borrow_mut().shift_remove(&name[..]);
                self.globals_changes.set(self.globals_changes.get() + 1);
            }
            warned?;
        }
        // Null and false are an array before the read says anything, as
        // ZEND_ASSIGN_DIM_OP makes them one.
        let held = match place.steps.as_slice() {
            [Step::Index(_) | Step::Append]
                if !place.abandoned && matches!(*place.root.borrow(), Value::Null | Value::Uninit | Value::Bool(false)) =>
            {
                let held = self.make_array(&place.root)?;
                place.abandoned = held.is_none();
                held
            }
            _ => None,
        };
        // A handler of the "Undefined array key" warning may replace the
        // arrays, and then nothing is written
        // (`zend_undefined_offset_write`). Holding them makes any change to
        // them a change of the variable.
        let before = (!place.abandoned && self.lacks_element(&place)).then(|| place.root.borrow().clone());
        let value = match place.abandoned {
            true => Value::Null,
            false => self.read_place(&place)?,
        };
        if let Some(before) = before {
            let kept = match (&before, &*place.root.borrow()) {
                (Value::Array(before), Value::Array(now)) => Rc::ptr_eq(before, now),
                (Value::Null, Value::Null) => true,
                _ => false,
            };
            if !kept {
                return Ok((value, None));
            }
        }
        if held.is_some_and(|held| Rc::strong_count(&held) == 1) {
            place.abandoned = true;
        }
        // The read has said what null and a resource stand for: the write does
        // not say it again.
        self.settle_array_keys(&mut place);
        Ok((value, Some(place)))
    }

    /// Whether reading a place reaches an array element that is not there.
    fn lacks_element(&self, place: &Place) -> bool {
        let mut container = place.root.borrow().clone();
        for step in &place.steps {
            let Step::Index(key) = step else { return false };
            let found = match (&container, key) {
                (Value::Null, _) => None,
                (Value::Array(array), Value::Int(i)) => array.get(&blitz_runtime::Key::Int(*i)),
                (Value::Array(array), Value::String(s)) => array.get(&blitz_runtime::Key::from_str_value(s)),
                _ => return false,
            };
            match found {
                Some(found) => container = found.clone(),
                None => return true,
            }
        }
        false
    }

    /// Replaces the offsets into arrays that stand for another key by that
    /// key. An object's `offsetSet` still gets them as written.
    fn settle_array_keys(&self, place: &mut Place) {
        if place.static_property.is_some() {
            return;
        }
        // `None` below the point where the arrays do not exist yet.
        let mut container = Some(place.root.borrow().clone());
        for step in &mut place.steps {
            let Step::Index(key) = step else { return };
            if !matches!(container, None | Some(Value::Array(_) | Value::Null | Value::Uninit)) {
                return;
            }
            match key {
                Value::Null => *key = Value::str(Vec::new()),
                Value::Resource(resource) => *key = Value::Int(resource.id),
                Value::Array(_) | Value::Object(_) => return,
                _ => {}
            }
            container = match &container {
                Some(Value::Array(array)) => {
                    let found = match key {
                        Value::Int(i) => array.get(&blitz_runtime::Key::Int(*i)),
                        Value::String(s) => array.get(&blitz_runtime::Key::from_str_value(s)),
                        _ => None,
                    };
                    found.map(|value| value.clone())
                }
                _ => None,
            };
        }
    }

    pub(super) fn write_back(&self, frame: &mut Frame, target: Register, place: Option<Place>, value: Value) -> Result<()> {
        match place {
            Some(place) => self.write_place(&place, value),
            None => {
                self.store(frame, target, value);
                Ok(())
            }
        }
    }

    pub(super) fn quiet_place(&self, frame: &mut Frame, dst: Register, register: Register) -> Result<()> {
        let value = match &frame.temporaries[index(register)] {
            Temporary::Place(place) => self.peek_place(place)?.unwrap_or_default(),
            _ => self.peek(frame, register)?,
        };
        self.store(frame, dst, value);
        Ok(())
    }

    pub(super) fn unset_element(&self, frame: &mut Frame, base: Register, key: Register) -> Result<()> {
        let key = self.read(frame, key)?;
        let mut place = self.take_place(frame, base);
        place.steps.push(Step::Index(key));
        self.unset_place(&place)
    }

    pub(super) fn unset_property_of(&self, frame: &mut Frame, object: Register, member: Register) -> Result<()> {
        let name = self.read_name(frame, member)?;
        let mut place = self.take_place(frame, object);
        place.steps.push(Step::Property(name));
        self.unset_place(&place)
    }

    /// The storage an argument taken by reference refers to.
    pub(super) fn reference_of(&self, frame: &mut Frame, register: Register) -> Result<blitz_runtime::Cell> {
        let place = self.take_place(frame, register);
        self.make_reference(&place)
    }
}

/// The storage of a variable never written, which stays so until something is
/// written to it.
fn unwritten_cell(frame: &mut Frame, variable: usize) -> Cell {
    let slot = &mut frame.variables[variable];
    if let Variable::Reference(cell) = slot {
        return cell.clone();
    }
    let cell = Value::Uninit.cell();
    *slot = Variable::Reference(cell.clone());
    cell
}
