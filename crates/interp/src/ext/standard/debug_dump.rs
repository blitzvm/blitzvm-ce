//! `debug_zval_dump`, following `ext/standard/var.c` of php-src (see
//! THIRD_PARTY_NOTICES). The reference counts are this interpreter's, so they
//! are not always the ones PHP would show.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::{printed_class, unmangle};
use blitz_runtime::{float, Array, Key, Object, Slot, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("debug_zval_dump", debug_zval_dump);
}

fn debug_zval_dump(interp: &Interp, args: &mut Args) -> Result<Value> {
    for value in &args.values {
        let mut out = Vec::new();
        // The trace's copy of the arguments is not counted.
        interp.debug_dump(&mut out, value, 0, 1, &mut Vec::new())?;
        interp.echo(&out)?;
    }
    Ok(Value::Null)
}

/// What one level of `debug_zval_dump` takes of PHP's stack, measured with PHP.
const DUMP_LEVEL: usize = 222;

fn pad(out: &mut Vec<u8>, width: usize) {
    out.extend(std::iter::repeat_n(b' ', width));
}

/// PHP calls a list of increasing integer keys "packed".
fn packed(array: &Array) -> bool {
    let mut last = -1;
    !array.is_empty()
        && array.iter().all(|(key, _)| match key {
            Key::Int(i) if *i > last => {
                last = *i;
                true
            }
            _ => false,
        })
}

/// The arrays and objects being dumped, to stop at recursion.
#[derive(PartialEq)]
enum Seen {
    Array(*const Array),
    Object(u32),
}

impl Interp {
    fn debug_element(&self, out: &mut Vec<u8>, slot: &Slot, indent: usize, seen: &mut Vec<Seen>) -> Result<()> {
        pad(out, indent);
        if let Slot::Ref(cell) = slot {
            out.extend_from_slice(format!("reference refcount({}) {{\n", Rc::strong_count(cell)).as_bytes());
            pad(out, indent + 2);
            let value = cell.borrow().clone();
            self.debug_dump(out, &value, indent + 2, 1, seen)?;
            pad(out, indent);
            out.extend_from_slice(b"}\n");
            return Ok(());
        }
        self.debug_dump(out, &slot.get(), indent, 1, seen)
    }

    /// `hidden` holders of `value` are this interpreter's own.
    fn debug_dump(
        &self,
        out: &mut Vec<u8>,
        value: &Value,
        indent: usize,
        hidden: usize,
        seen: &mut Vec<Seen>,
    ) -> Result<()> {
        match value {
            Value::Uninit | Value::Null => out.extend_from_slice(b"NULL\n"),
            Value::Bool(b) => out.extend_from_slice(format!("bool({b})\n").as_bytes()),
            Value::Int(i) => out.extend_from_slice(format!("int({i})\n").as_bytes()),
            Value::Float(f) => {
                let text = float::format(*f, self.ini.get_int("serialize_precision"), false);
                out.extend_from_slice(format!("float({text})\n").as_bytes());
            }
            Value::String(s) => {
                out.extend_from_slice(format!("string({}) \"", s.len()).as_bytes());
                out.extend_from_slice(s);
                // PHP keeps one copy of the empty and one-byte strings.
                if s.len() <= 1 {
                    out.extend_from_slice(b"\" interned\n");
                } else {
                    out.extend_from_slice(format!("\" refcount({})\n", Rc::strong_count(s) - hidden).as_bytes());
                }
            }
            Value::Resource(r) => {
                let kind = if r.is_closed() { "Unknown" } else { r.kind };
                let count = Rc::strong_count(r) - hidden;
                out.extend_from_slice(format!("resource({}) of type ({kind}) refcount({count})\n", r.id).as_bytes());
            }
            Value::Array(array) => {
                let marker = Seen::Array(Rc::as_ptr(array));
                if seen.contains(&marker) {
                    out.extend_from_slice(b"*RECURSION*\n");
                    return Ok(());
                }
                let shape = if packed(array) { "packed " } else { "" };
                let count = if array.is_empty() {
                    "interned ".to_string()
                } else {
                    format!("refcount({})", Rc::strong_count(array) - hidden)
                };
                out.extend_from_slice(format!("array({}) {shape}{count}{{\n", array.len()).as_bytes());
                seen.push(marker);
                for (key, slot) in array.iter() {
                    pad(out, indent + 2);
                    if self.nested_too_deep(indent / 2, DUMP_LEVEL) {
                        out.extend_from_slice(b"nesting level too deep");
                        continue;
                    }
                    match key {
                        Key::Int(i) => out.extend_from_slice(format!("[{i}]=>\n").as_bytes()),
                        Key::Str(s) => {
                            out.extend_from_slice(b"[\"");
                            out.extend_from_slice(&s);
                            out.extend_from_slice(b"\"]=>\n");
                        }
                    }
                    self.debug_element(out, slot, indent + 2, seen)?;
                }
                seen.pop();
                pad(out, indent);
                out.extend_from_slice(b"}\n");
            }
            Value::Object(object) => self.debug_dump_object(out, object, indent, hidden, seen)?,
        }
        Ok(())
    }

    fn debug_dump_object(
        &self,
        out: &mut Vec<u8>,
        object: &Object,
        indent: usize,
        hidden: usize,
        seen: &mut Vec<Seen>,
    ) -> Result<()> {
        let marker = Seen::Object(object.id());
        if seen.contains(&marker) {
            out.extend_from_slice(b"*RECURSION*\n");
            return Ok(());
        }
        let count = object.handle_count() - hidden;
        let properties = self.debug_properties(object)?;
        let listed = properties.iter().filter(|(_, slot)| !matches!(slot.get(), Value::Uninit)).count();
        if object.is_lazy_proxy() {
            out.extend_from_slice(b"lazy proxy ");
        } else if object.is_lazy() {
            out.extend_from_slice(b"lazy ghost ");
        }
        out.extend_from_slice(b"object(");
        out.extend_from_slice(&super::var::dumped_class(object));
        out.extend_from_slice(format!(")#{} ({listed}) refcount({count}){{\n", object.id()).as_bytes());
        seen.push(marker);
        for (key, slot) in properties.iter() {
            pad(out, indent + 2);
            if self.nested_too_deep(indent / 2, DUMP_LEVEL) {
                out.extend_from_slice(b"nesting level too deep");
                continue;
            }
            let stored = match key {
                Key::Int(i) => {
                    out.extend_from_slice(format!("[{i}]=>\n").as_bytes());
                    i.to_string().into_bytes()
                }
                Key::Str(s) => {
                    let (marker, name) = unmangle(&s);
                    out.extend_from_slice(b"[\"");
                    out.extend_from_slice(name);
                    out.push(b'"');
                    match marker {
                        Some(b"*") => out.extend_from_slice(b":protected"),
                        Some(class) => {
                            out.extend_from_slice(b":\"");
                            out.extend_from_slice(printed_class(class));
                            out.extend_from_slice(b"\":private");
                        }
                        None => {}
                    }
                    out.extend_from_slice(b"]=>\n");
                    s.to_vec()
                }
            };
            if matches!(slot.get(), Value::Uninit) {
                pad(out, indent + 2);
                let type_ = self.property_type_display(object, &stored).unwrap_or_default();
                out.extend_from_slice(format!("uninitialized({type_})\n").as_bytes());
            } else {
                self.debug_element(out, slot, indent + 2, seen)?;
            }
        }
        seen.pop();
        pad(out, indent);
        out.extend_from_slice(b"}\n");
        Ok(())
    }
}
