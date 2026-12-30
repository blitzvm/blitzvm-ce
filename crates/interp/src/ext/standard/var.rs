//! `var_dump`, `print_r` and `var_export`.
//!
//! Follows `ext/standard/var.c` and `Zend/zend.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::class::property::reads_through_hooks;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::{printed_class, unmangle};
use blitz_runtime::{float, Array, Key, Object, Slot, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("var_dump", var_dump);
    table.add("print_r", print_r);
    table.add("var_export", var_export);
}

fn var_dump(interp: &Interp, args: &mut Args) -> Result<Value> {
    for value in args.values.clone() {
        let mut out = Vec::new();
        interp.dump(&mut out, &value, 0, &mut Vec::new())?;
        interp.echo(&out)?;
        #[cfg(feature = "xmlreader")]
        if let Value::Object(object) = &value
            && let Some(failure) = crate::ext::xmlreader::dump_failure(interp, object)
        {
            return Err(failure);
        }
    }
    Ok(Value::Null)
}

/// The objects any dump is inside of: `var_dump` protects an object before
/// it calls `__debugInfo`, so a dump from inside that shows `*RECURSION*`.
#[derive(Default)]
struct Dumping(std::cell::RefCell<Vec<u32>>);

/// What is being dumped right now, to stop at recursion.
#[derive(PartialEq)]
enum Seen {
    Array(*const Array),
    Object(u32),
}

/// The class name as `print_r` writes it: an anonymous class without what
/// follows the NUL byte.
fn shown_class(object: &Object) -> Vec<u8> {
    let name = dumped_class(object);
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    name[..end].to_vec()
}

/// The class name as the dumps write it; C data adds its C type.
pub(super) fn dumped_class(object: &Object) -> Vec<u8> {
    #[cfg(feature = "ffi")]
    if let Some(name) = crate::ext::ffi::class_name(object) {
        return name;
    }
    object.class_name().to_vec()
}

/// `var_dump` puts `&` before an element that something else refers to too.
/// `&` before a shared value, but not before what will read `*RECURSION*`.
fn mark_reference(out: &mut Vec<u8>, slot: &Slot, seen: &[Seen]) {
    let recursion = match slot.get() {
        Value::Array(array) => seen.contains(&Seen::Array(Rc::as_ptr(&array))),
        Value::Object(object) => seen.contains(&Seen::Object(object.id())),
        _ => false,
    };
    if slot.shared_cell().is_some() && !recursion {
        out.push(b'&');
    }
}

fn pad(out: &mut Vec<u8>, width: usize) {
    out.extend(std::iter::repeat_n(b' ', width));
}

/// What one level of `var_dump` takes of PHP's stack, measured with PHP.
const DUMP_LEVEL: usize = 222;

impl Interp {
    fn dump(&self, out: &mut Vec<u8>, value: &Value, indent: usize, seen: &mut Vec<Seen>) -> Result<()> {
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
                out.extend_from_slice(b"\"\n");
            }
            Value::Resource(r) => {
                let kind = if r.is_closed() { "Unknown" } else { r.kind };
                out.extend_from_slice(format!("resource({}) of type ({kind})\n", r.id).as_bytes());
            }
            Value::Array(array) => {
                let marker = Seen::Array(Rc::as_ptr(array));
                if seen.contains(&marker) {
                    out.extend_from_slice(b"*RECURSION*\n");
                    return Ok(());
                }
                out.extend_from_slice(format!("array({}) {{\n", array.len()).as_bytes());
                seen.push(marker);
                for (key, slot) in array.iter() {
                    pad(out, indent + 2);
                    // `php_array_element_dump`
                    if self.nested_too_deep(indent / 2, DUMP_LEVEL) {
                        out.extend_from_slice(b"nesting level too deep");
                        continue;
                    }
                    match key {
                        Key::Int(i) => out.extend_from_slice(format!("[{i}]=>\n").as_bytes()),
                        Key::Str(s) => {
                            out.extend_from_slice(b"[\"");
                            out.extend_from_slice(s);
                            out.extend_from_slice(b"\"]=>\n");
                        }
                    }
                    pad(out, indent + 2);
                    mark_reference(out, slot, seen);
                    self.dump(out, &slot.get(), indent + 2, seen)?;
                }
                seen.pop();
                pad(out, indent);
                out.extend_from_slice(b"}\n");
            }
            Value::Object(object) => self.dump_object(out, object, indent, seen)?,
        }
        Ok(())
    }

    fn dump_object(&self, out: &mut Vec<u8>, object: &Object, indent: usize, seen: &mut Vec<Seen>) -> Result<()> {
        let class = self.class_of(object);
        let case = class.is_enum().then(|| {
            let name = match object.props.borrow().get_str("name") {
                Some(Value::String(name)) => name.to_vec(),
                _ => Vec::new(),
            };
            [b"enum(", &class.name[..], b"::", &name, b")"].concat()
        });
        if let Some(case) = &case
            && class.method(b"__debuginfo").is_none()
        {
            out.extend_from_slice(case);
            out.push(b'\n');
            return Ok(());
        }
        let marker = Seen::Object(object.id());
        let dumping = self.state::<Dumping>();
        if seen.contains(&marker) || dumping.0.borrow().contains(&object.id()) {
            out.extend_from_slice(b"*RECURSION*\n");
            return Ok(());
        }
        dumping.0.borrow_mut().push(object.id());
        let result = self.dump_properties(out, object, case, indent, seen);
        dumping.0.borrow_mut().pop();
        result
    }

    fn dump_properties(
        &self,
        out: &mut Vec<u8>,
        object: &Object,
        case: Option<Vec<u8>>,
        indent: usize,
        seen: &mut Vec<Seen>,
    ) -> Result<()> {
        let class = self.class_of(object);
        let marker = Seen::Object(object.id());
        let properties = self.debug_properties(object)?;
        // Uninitialized properties are listed but not counted.
        let count = properties.iter().filter(|(_, slot)| !matches!(slot.get(), Value::Uninit)).count();
        if object.is_lazy_proxy() {
            out.extend_from_slice(b"lazy proxy ");
        } else if object.is_lazy() {
            out.extend_from_slice(b"lazy ghost ");
        }
        match &case {
            Some(case) => {
                out.extend_from_slice(case);
                out.extend_from_slice(format!(" ({count}) {{\n").as_bytes());
            }
            None => {
                out.extend_from_slice(b"object(");
                // An anonymous class with what follows the NUL byte of its name.
                out.extend_from_slice(&dumped_class(object));
                out.extend_from_slice(format!(")#{} ({count}) {{\n", object.id()).as_bytes());
            }
        }
        seen.push(marker);
        // A property named as a number is shown as the string it is; only
        // `__debugInfo` can list actual integer keys.
        let listed_by_method = class.method(b"__debuginfo").is_some();
        for (key, slot) in properties.iter() {
            pad(out, indent + 2);
            if self.nested_too_deep(indent / 2, DUMP_LEVEL) {
                out.extend_from_slice(b"nesting level too deep");
                continue;
            }
            let stored = match key {
                Key::Int(i) => {
                    if listed_by_method {
                        out.extend_from_slice(format!("[{i}]=>\n").as_bytes());
                    } else {
                        out.extend_from_slice(format!("[\"{i}\"]=>\n").as_bytes());
                    }
                    i.to_string().into_bytes()
                }
                Key::Str(s) => {
                    let (marker, name) = unmangle(s);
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
            pad(out, indent + 2);
            mark_reference(out, slot, seen);
            let value = slot.get();
            if matches!(value, Value::Uninit) {
                let type_ = self.property_type_display(object, &stored).unwrap_or_default();
                out.extend_from_slice(format!("uninitialized({type_})\n").as_bytes());
            } else {
                self.dump(out, &value, indent + 2, seen)?;
            }
        }
        seen.pop();
        pad(out, indent);
        out.extend_from_slice(b"}\n");
        Ok(())
    }
}

fn print_r(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let mut out = Vec::new();
    interp.print_readable(&mut out, &value, 0, &mut Vec::new())?;
    if args.bool(1) {
        return Ok(Value::str(out));
    }
    interp.echo(&out)?;
    Ok(Value::Bool(true))
}

impl Interp {
    /// `print_r`'s text for `value`.
    pub(super) fn append_readable(&self, out: &mut Vec<u8>, value: &Value) -> Result<()> {
        self.print_readable(out, value, 0, &mut Vec::new())
    }

    fn print_readable(&self, out: &mut Vec<u8>, value: &Value, indent: usize, seen: &mut Vec<Seen>) -> Result<()> {
        let (heading, entries, marker) = match value {
            Value::Array(array) => (b"Array".to_vec(), (**array).clone(), Seen::Array(Rc::as_ptr(array))),
            Value::Object(object) => {
                let class = self.class_of(object);
                let mut heading = shown_class(object);
                if class.is_enum() {
                    heading.extend_from_slice(b" Enum");
                    if let Some(kind) = class.enum_backing {
                        heading.extend_from_slice(format!(":{kind}").as_bytes());
                    }
                } else {
                    heading.extend_from_slice(b" Object");
                }
                (heading, self.debug_properties(object)?, Seen::Object(object.id()))
            }
            scalar => {
                // `print_r` writes NaN without the warning of a conversion.
                match scalar {
                    Value::Float(f) if f.is_nan() => out.extend_from_slice(b"NAN"),
                    _ => out.extend_from_slice(&self.to_string(scalar)?),
                };
                return Ok(());
            }
        };
        out.extend_from_slice(&heading);
        if seen.contains(&marker) {
            out.extend_from_slice(b"\n *RECURSION*");
            return Ok(());
        }
        out.push(b'\n');
        pad(out, indent);
        out.extend_from_slice(b"(\n");
        seen.push(marker);
        for (key, slot) in entries.iter() {
            let value = slot.get();
            if matches!(value, Value::Uninit) {
                continue;
            }
            pad(out, indent + 4);
            out.push(b'[');
            match key {
                Key::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
                Key::Str(s) => {
                    let is_object = matches!(marker_kind(seen), Some(true));
                    match unmangle(s) {
                        (Some(b"*"), name) if is_object => {
                            out.extend_from_slice(name);
                            out.extend_from_slice(b":protected");
                        }
                        (Some(class), name) if is_object => {
                            out.extend_from_slice(name);
                            out.push(b':');
                            out.extend_from_slice(printed_class(class));
                            out.extend_from_slice(b":private");
                        }
                        _ => out.extend_from_slice(s),
                    }
                }
            }
            out.extend_from_slice(b"] => ");
            self.print_readable(out, &value, indent + 8, seen)?;
            out.push(b'\n');
        }
        seen.pop();
        pad(out, indent);
        out.extend_from_slice(b")\n");
        Ok(())
    }
}

/// Whether the structure being listed is an object.
fn marker_kind(seen: &[Seen]) -> Option<bool> {
    seen.last().map(|s| matches!(s, Seen::Object(_)))
}

fn var_export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let mut out = Vec::new();
    interp.export(&mut out, &value, 1, &mut Vec::new())?;
    if args.bool(1) {
        return Ok(Value::str(out));
    }
    interp.echo(&out)?;
    Ok(Value::Null)
}

fn export_string(out: &mut Vec<u8>, s: &[u8]) {
    out.push(b'\'');
    for &b in s {
        match b {
            b'\'' | b'\\' => out.extend_from_slice(&[b'\\', b]),
            0 => out.extend_from_slice(b"' . \"\\0\" . '"),
            _ => out.push(b),
        }
    }
    out.push(b'\'');
}

impl Interp {
    /// What `var_export` writes for a value `level` deep (`php_var_export_ex`).
    #[cfg(feature = "zend_test")]
    pub(crate) fn exported(&self, value: &Value, level: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.export(&mut out, value, level, &mut Vec::new())?;
        Ok(out)
    }

    /// `level` counts nesting from 1, as PHP's indentation does.
    fn export(&self, out: &mut Vec<u8>, value: &Value, level: usize, seen: &mut Vec<Seen>) -> Result<()> {
        // `php_var_export_ex` gives up on a structure too deep for the stack.
        if matches!(value, Value::Array(_) | Value::Object(_)) {
            self.check_nesting(level / 2, 376)?;
        }
        match value {
            Value::Uninit | Value::Null => out.extend_from_slice(b"NULL"),
            Value::Bool(b) => out.extend_from_slice(b.to_string().as_bytes()),
            Value::Int(i64::MIN) => out.extend_from_slice(format!("{}-1", i64::MIN + 1).as_bytes()),
            Value::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
            Value::Float(f) => {
                let text = float::format(*f, self.ini.get_int("serialize_precision"), true);
                out.extend_from_slice(text.as_bytes());
            }
            Value::String(s) => export_string(out, s),
            Value::Resource(_) => out.extend_from_slice(b"NULL"),
            Value::Array(array) => {
                let marker = Seen::Array(Rc::as_ptr(array));
                if seen.contains(&marker) {
                    self.warning("var_export does not handle circular references")?;
                    out.extend_from_slice(b"NULL");
                    return Ok(());
                }
                if level > 1 {
                    out.push(b'\n');
                    pad(out, level - 1);
                }
                out.extend_from_slice(b"array (\n");
                seen.push(marker);
                for (key, slot) in array.iter() {
                    pad(out, level + 1);
                    match key {
                        Key::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
                        Key::Str(s) => export_string(out, s),
                    }
                    out.extend_from_slice(b" => ");
                    self.export(out, &slot.get(), level + 2, seen)?;
                    out.extend_from_slice(b",\n");
                }
                seen.pop();
                if level > 1 {
                    pad(out, level - 1);
                }
                out.push(b')');
            }
            Value::Object(object) => self.export_object(out, object, level, seen)?,
        }
        Ok(())
    }

    fn export_object(&self, out: &mut Vec<u8>, object: &Object, level: usize, seen: &mut Vec<Seen>) -> Result<()> {
        let class = self.class_of(object);
        if class.is_enum() {
            if level > 1 {
                out.push(b'\n');
                pad(out, level - 1);
            }
            out.push(b'\\');
            out.extend_from_slice(&class.name);
            out.extend_from_slice(b"::");
            if let Some(Value::String(name)) = object.props.borrow().get_str("name") {
                out.extend_from_slice(&name);
            }
            return Ok(());
        }
        let marker = Seen::Object(object.id());
        if seen.contains(&marker) {
            self.warning("var_export does not handle circular references")?;
            out.extend_from_slice(b"NULL");
            return Ok(());
        }
        if level > 1 {
            out.push(b'\n');
            pad(out, level - 1);
        }
        let std_class = class.name.as_slice() == b"stdClass";
        if std_class {
            out.extend_from_slice(b"(object) array(\n");
        } else {
            out.push(b'\\');
            out.extend_from_slice(&object.class_name());
            out.extend_from_slice(b"::__set_state(array(\n");
        }
        seen.push(marker);
        let target = self.lazy_target(object)?;
        let properties: Array = match crate::ext::simplexml::properties(self, &target, false)? {
            Some(properties) => properties,
            None if self.array_object_elements(&target).is_some() => self.object_to_array(&target),
            None if class.name.as_slice() == b"SensitiveParameterValue" => Array::new(),
            None if reads_through_hooks(&class) => self.properties_through_hooks(&target, false)?,
            None => crate::ext::spl::listed_properties(crate::ext::date::shown_properties(&target), true),
        };
        for (key, slot) in properties.iter() {
            let value = slot.get();
            if matches!(value, Value::Uninit) {
                continue;
            }
            // PHP indents object properties one space more than array items.
            pad(out, level + 2);
            match key {
                // The elements of an SplFixedArray are listed under integers;
                // a property is a name even when it is all digits.
                Key::Int(i)
                    if self.instance_of_name(object.class_id(), b"SplFixedArray")
                        || self.array_object_elements(&target).is_some() =>
                {
                    out.extend_from_slice(i.to_string().as_bytes())
                }
                Key::Int(i) => export_string(out, i.to_string().as_bytes()),
                Key::Str(s) => export_string(out, unmangle(s).1),
            }
            out.extend_from_slice(b" => ");
            self.export(out, &value, level + 2, seen)?;
            out.extend_from_slice(b",\n");
        }
        seen.pop();
        if level > 1 {
            pad(out, level - 1);
        }
        out.extend_from_slice(if std_class { b")" } else { b"))" });
        Ok(())
    }
}
