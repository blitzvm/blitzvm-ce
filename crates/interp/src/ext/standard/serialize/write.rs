//! Writing the serialized form.
//!
//! Follows `ext/standard/var.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::shared;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::ObjectData;
use blitz_runtime::{float, Array, Cell, Key, Object, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The values written so far, by number, to write repeats as `r:` and `R:`.
#[derive(Default)]
pub struct Numbering {
    /// Every value written takes the next number.
    count: i64,
    /// Objects and references by address; -1 for an object that failed.
    seen: HashMap<usize, i64>,
    /// Keeps them alive, so that an address is not used twice.
    keep: Vec<(Value, Option<Cell>)>,
}

pub(super) type Offered = shared::Offered<Numbering>;

/// An element of an array or object: its value, and the reference if it is one.
pub(super) struct Element {
    pub key: Key,
    pub value: Value,
    pub reference: Option<Cell>,
}

/// The elements of an array. A reference that nothing else holds is not one.
pub(super) fn elements(array: &Array) -> Vec<Element> {
    array
        .iter()
        .map(|(key, slot)| {
            let reference = slot.shared_cell().cloned();
            Element { key: key.clone(), value: slot.get(), reference }
        })
        .collect()
}

pub(super) struct Writer<'a> {
    pub interp: &'a Interp,
    pub out: Vec<u8>,
    pub numbering: Rc<RefCell<Numbering>>,
    /// How many arrays and objects the value being written is inside of.
    depth: usize,
    /// Set for `serialize_kept`.
    pub kept: bool,
}

/// What a level of nesting takes of PHP's stack.
const LEVEL: usize = 1589;

pub fn serialize(interp: &Interp, value: &Value) -> Result<Vec<u8>> {
    let (numbering, _) = shared::current(&*interp.state::<Offered>());
    let mut writer = Writer { interp, out: Vec::new(), numbering, depth: 0, kept: false };
    writer.value(value, None)?;
    Ok(writer.out)
}

/// Runs `action` with one numbering for every `serialize` it calls.
pub fn with_one_written_numbering<R>(interp: &Interp, action: impl FnOnce() -> R) -> R {
    let slot = interp.state::<Offered>();
    let (numbering, _) = shared::current(&*slot);
    shared::offering(&slot, &numbering, action)
}

/// The values of an array written one by one with one numbering, so that
/// they can refer to each other.
/// `serialize` of data read with no class looked up: what was kept of a `C:`
/// or `E:` entry is written as it was
/// (`php_var_serialize_set_incomplete_classes_only`).
pub fn serialize_kept(interp: &Interp, value: &Value) -> Result<Vec<u8>> {
    let (numbering, _) = shared::current(&*interp.state::<Offered>());
    let mut writer = Writer { interp, out: Vec::new(), numbering, depth: 0, kept: true };
    writer.value(value, None)?;
    Ok(writer.out)
}

pub fn serialize_members(interp: &Interp, array: &Array, kept: bool) -> Result<Vec<Vec<u8>>> {
    let (numbering, _) = shared::current(&*interp.state::<Offered>());
    let mut writer = Writer { interp, out: Vec::new(), numbering, depth: 0, kept };
    let mut written = Vec::new();
    for element in elements(array) {
        writer.value(&element.value, element.reference.as_ref())?;
        written.push(std::mem::take(&mut writer.out));
    }
    Ok(written)
}

impl Writer<'_> {
    pub(super) fn value(&mut self, value: &Value, reference: Option<&Cell>) -> Result<()> {
        if let Some(number) = self.number(value, reference) {
            if number == -1 {
                self.out.extend_from_slice(b"N;");
                return Ok(());
            }
            if reference.is_some() {
                self.text(&format!("R:{number};"));
                return Ok(());
            }
            if matches!(value, Value::Object(_)) {
                self.text(&format!("r:{number};"));
                return Ok(());
            }
        }
        match value {
            Value::Uninit | Value::Null => self.text("N;"),
            Value::Bool(b) => self.text(if *b { "b:1;" } else { "b:0;" }),
            Value::Int(i) => self.int(*i),
            Value::Float(f) => {
                let precision = self.interp.ini.get_int("serialize_precision");
                let text = float::serialized(*f, precision);
                self.text(&format!("d:{text};"));
            }
            Value::String(s) => self.string(s),
            Value::Array(array) => {
                self.text("a:");
                let mut elements = elements(array);
                // An array that holds itself, by a reference nothing else
                // holds, is written as null there.
                for element in &mut elements {
                    if element.reference.is_none() && matches!(&element.value, Value::Array(inner) if Rc::ptr_eq(inner, array))
                    {
                        element.value = Value::Null;
                    }
                }
                self.nested(elements)?;
            }
            Value::Object(object) => self.object(object)?,
            // A resource cannot be kept: PHP writes 0.
            Value::Resource(_) => self.text("i:0;"),
        }
        Ok(())
    }

    /// Gives the value its number. Returns the earlier number of an object or
    /// reference that was written before.
    fn number(&mut self, value: &Value, reference: Option<&Cell>) -> Option<i64> {
        let mut numbering = self.numbering.borrow_mut();
        numbering.count += 1;
        // A reference to an object counts as the object itself.
        let address = match (value, reference) {
            (Value::Object(object), _) => address_of(object),
            (_, Some(cell)) => Rc::as_ptr(cell) as usize,
            _ => return None,
        };
        if let Some(&number) = numbering.seen.get(&address) {
            // A repeated reference takes no number of its own.
            if reference.is_some() && number != -1 {
                numbering.count -= 1;
            }
            return Some(number);
        }
        let count = numbering.count;
        numbering.seen.insert(address, count);
        numbering.keep.push((value.clone(), reference.cloned()));
        None
    }

    /// Forget an object that could not be serialized.
    pub(super) fn failed(&mut self, object: &Object) {
        self.numbering.borrow_mut().seen.insert(address_of(object), -1);
    }

    pub(super) fn text(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    pub(super) fn int(&mut self, i: i64) {
        self.text(&format!("i:{i};"));
    }

    pub(super) fn string(&mut self, s: &[u8]) {
        self.text(&format!("s:{}:\"", s.len()));
        self.out.extend_from_slice(s);
        self.text("\";");
    }

    /// `count:{key value ...}`
    pub(super) fn nested(&mut self, elements: Vec<Element>) -> Result<()> {
        self.depth += 1;
        self.interp.check_nesting(self.depth, LEVEL)?;
        self.text(&format!("{}:{{", elements.len()));
        for element in elements {
            match &element.key {
                Key::Int(i) => self.int(*i),
                Key::Str(s) => self.string(s),
            }
            self.value(&element.value, element.reference.as_ref())?;
        }
        self.text("}");
        self.depth -= 1;
        Ok(())
    }
}

fn address_of(object: &Object) -> usize {
    std::ptr::from_ref::<ObjectData>(object) as usize
}
