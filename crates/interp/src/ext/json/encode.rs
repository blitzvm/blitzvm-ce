//! `json_encode`, following php-src ext/json/json_encoder.c.

use super::*;
use crate::class::Class;
use crate::ext::spl::array_object::Storage;
use blitz_runtime::{float, numeric, Array, Key, Object};
use std::cell::RefCell;
use std::rc::Rc;

/// The JSON text and the last error met. With an error the text is only of use
/// under JSON_PARTIAL_OUTPUT_ON_ERROR.
pub fn encode(interp: &Interp, value: &Value, options: i64, max_depth: i64) -> Result<(Vec<u8>, JsonError)> {
    let mut encoder = Encoder {
        interp,
        options,
        max_depth,
        depth: 0,
        error: JsonError::None,
        out: Vec::new(),
        open: Vec::new(),
    };
    // The error is also recorded in the encoder.
    let _ = encoder.value(value)?;
    Ok((encoder.out, encoder.error))
}

/// Gave up: `Encoder::error` says why. Without
/// JSON_PARTIAL_OUTPUT_ON_ERROR it ends the whole encoding.
struct Failed;

type Step = std::result::Result<(), Failed>;

/// An array or object that is being written, to notice recursion.
#[derive(PartialEq)]
enum Open {
    Array(*const Array),
    Object(u32),
}

struct Encoder<'a> {
    interp: &'a Interp,
    options: i64,
    max_depth: i64,
    depth: i64,
    error: JsonError,
    out: Vec<u8>,
    open: Vec<Open>,
}

/// Objects whose `jsonSerialize` runs or whose result is being written. The
/// guard is shared by nested `json_encode` calls made from inside it.
#[derive(Default)]
struct Serializing(RefCell<Vec<u32>>);

impl Encoder<'_> {
    fn has(&self, option: i64) -> bool {
        self.options & option != 0
    }

    /// Records an error and writes `replacement` where the value would be.
    fn fail(&mut self, error: JsonError, replacement: &str) -> Step {
        self.error = error;
        self.out.extend_from_slice(replacement.as_bytes());
        Err(Failed)
    }

    /// What stands for a value that cannot be written.
    fn null_if_partial(&self) -> &'static str {
        if self.has(PARTIAL_OUTPUT_ON_ERROR) { "null" } else { "" }
    }

    fn value(&mut self, value: &Value) -> Result<Step> {
        match value {
            Value::Uninit | Value::Null => self.out.extend_from_slice(b"null"),
            Value::Bool(true) => self.out.extend_from_slice(b"true"),
            Value::Bool(false) => self.out.extend_from_slice(b"false"),
            Value::Int(i) => self.out.extend_from_slice(i.to_string().as_bytes()),
            Value::Float(f) if f.is_finite() => self.double(*f),
            Value::Float(_) => {
                // Not fatal to the encoding: a 0 takes its place.
                self.error = JsonError::InfOrNan;
                self.out.push(b'0');
            }
            Value::String(s) => {
                let numeric_check = self.has(NUMERIC_CHECK);
                return Ok(self.string(s, numeric_check));
            }
            Value::Array(a) => return self.array(a),
            Value::Object(o) => return self.object(o),
            Value::Resource(_) => {
                let replacement = self.null_if_partial();
                return Ok(self.fail(JsonError::UnsupportedType, replacement));
            }
        }
        Ok(Ok(()))
    }

    fn double(&mut self, f: f64) {
        let precision = self.interp.ini.get_int("serialize_precision");
        let mut text = float::format(f, precision, false).replace('E', "e");
        if self.has(PRESERVE_ZERO_FRACTION) && !text.contains('.') {
            text.push_str(".0");
        }
        self.out.extend_from_slice(text.as_bytes());
    }

    fn string(&mut self, s: &[u8], numeric_check: bool) -> Step {
        if numeric_check {
            match numeric::parse(s) {
                Some(numeric::Number::Int(i)) => {
                    self.out.extend_from_slice(i.to_string().as_bytes());
                    return Ok(());
                }
                Some(numeric::Number::Float(f)) if f.is_finite() => {
                    self.double(f);
                    return Ok(());
                }
                _ => {}
            }
        }
        let checkpoint = self.out.len();
        self.out.push(b'"');
        let mut rest: &[u8] = s;
        while !rest.is_empty() {
            let (character, length) = next_utf8(rest);
            rest = &rest[length..];
            match character {
                Some(c) => self.character(c),
                None if self.has(INVALID_UTF8_IGNORE) => {}
                None if self.has(INVALID_UTF8_SUBSTITUTE) => {
                    let replacement = if self.has(UNESCAPED_UNICODE) { "\u{fffd}" } else { "\\ufffd" };
                    self.out.extend_from_slice(replacement.as_bytes());
                }
                None => {
                    self.out.truncate(checkpoint);
                    let replacement = self.null_if_partial();
                    return self.fail(JsonError::Utf8, replacement);
                }
            }
        }
        self.out.push(b'"');
        Ok(())
    }

    fn character(&mut self, c: char) {
        let escape = match c {
            '"' if self.has(HEX_QUOT) => "\\u0022",
            '"' => "\\\"",
            '\\' => "\\\\",
            '/' if !self.has(UNESCAPED_SLASHES) => "\\/",
            '\x08' => "\\b",
            '\x0c' => "\\f",
            '\n' => "\\n",
            '\r' => "\\r",
            '\t' => "\\t",
            '<' if self.has(HEX_TAG) => "\\u003C",
            '>' if self.has(HEX_TAG) => "\\u003E",
            '&' if self.has(HEX_AMP) => "\\u0026",
            '\'' if self.has(HEX_APOS) => "\\u0027",
            _ => return self.other_character(c),
        };
        self.out.extend_from_slice(escape.as_bytes());
    }

    /// Control characters are always escaped; other characters beyond ASCII
    /// unless JSON_UNESCAPED_UNICODE, which still escapes the two Unicode line
    /// terminators unless told not to.
    fn other_character(&mut self, c: char) {
        let line_terminator = matches!(c, '\u{2028}' | '\u{2029}');
        let plain = if c.is_ascii() {
            c >= ' '
        } else {
            self.has(UNESCAPED_UNICODE) && (!line_terminator || self.has(UNESCAPED_LINE_TERMINATORS))
        };
        if plain {
            self.out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                self.out.extend_from_slice(format!("\\u{unit:04x}").as_bytes());
            }
        }
    }

    fn object(&mut self, object: &Object) -> Result<Step> {
        if self.interp.instance_of_name(object.class_id(), b"JsonSerializable") {
            return self.serializable(object);
        }
        if let Some(storage) = self.interp.array_object_elements(object) {
            return self.storage(object, storage);
        }
        let class = self.interp.class_of(object);
        if class.is_enum() {
            if class.enum_backing.is_none() {
                return Ok(self.fail(JsonError::NonBackedEnum, "0"));
            }
            let value = object.props.borrow().get_str("value").unwrap_or_default();
            return self.value(&value);
        }
        self.object_properties(object, &class)
    }

    /// An ArrayObject's storage is written as an object, whatever its keys.
    fn storage(&mut self, object: &Object, storage: Storage) -> Result<Step> {
        let open = Open::Object(object.id());
        if self.open.contains(&open) {
            return Ok(self.fail(JsonError::Recursion, "null"));
        }
        let mut entries = storage.table().pairs();
        if storage.is_object() {
            entries.retain(|(key, _)| !matches!(key, Key::Str(name) if name.first() == Some(&0)));
        }
        self.open.push(open);
        let step = self.container(entries, true)?;
        self.open.pop();
        Ok(step)
    }

    fn serializable(&mut self, object: &Object) -> Result<Step> {
        let guard = self.interp.state::<Serializing>();
        if guard.0.borrow().contains(&object.id()) {
            let replacement = self.null_if_partial();
            return Ok(self.fail(JsonError::Recursion, replacement));
        }
        guard.0.borrow_mut().push(object.id());
        let step = self.serialized_result(object, &guard);
        guard.0.borrow_mut().retain(|&id| id != object.id());
        step
    }

    fn serialized_result(&mut self, object: &Object, guard: &Serializing) -> Result<Step> {
        let result = self.interp.call_named_method(object, "jsonSerialize", Vec::new())?;
        match &result {
            // `return $this;` means: encode the properties.
            Value::Object(returned) if returned.ptr_eq(object) => {
                guard.0.borrow_mut().retain(|&id| id != object.id());
                self.object_properties(object, &self.interp.class_of(object))
            }
            other => self.value(other),
        }
    }

    /// The public properties, hooked ones read through their `get` hook.
    fn public_properties(&mut self, object: &Object, class: &Class) -> Result<Vec<(Key, Value)>> {
        let is_public = |key: &Key| !matches!(key, Key::Str(s) if s.first() == Some(&0));
        if !class.layout.iter().any(|p| p.has_hooks()) {
            let props = match crate::ext::simplexml::properties(self.interp, object, false)? {
                Some(properties) => properties,
                None => crate::ext::date::shown_properties(object),
            };
            return Ok(props
                .iter()
                .filter(|(key, _)| is_public(key))
                .map(|(key, slot)| (key.clone(), slot.get()))
                .filter(|(_, value)| !matches!(value, Value::Uninit))
                .collect());
        }
        let list = self.interp.properties_through_hooks(object, true)?;
        Ok(list.iter().map(|(key, slot)| (key.clone(), slot.get())).collect())
    }

    fn object_properties(&mut self, object: &Object, class: &Class) -> Result<Step> {
        let target = self.interp.lazy_target(object)?;
        if !target.ptr_eq(object) {
            return self.object_properties(&target, &self.interp.class_of(&target));
        }
        let open = Open::Object(object.id());
        if self.open.contains(&open) {
            return Ok(self.fail(JsonError::Recursion, "null"));
        }
        let properties = self.public_properties(object, class)?;
        // A date object makes a new table of properties each time it is asked,
        // so that PHP does not see it inside itself and runs out of depth.
        let marked = !crate::ext::date::makes_properties(object);
        if marked {
            self.open.push(open);
        }
        let step = self.container(properties, true)?;
        if marked {
            self.open.pop();
        }
        Ok(step)
    }

    fn array(&mut self, array: &Rc<Array>) -> Result<Step> {
        let open = Open::Array(Rc::as_ptr(array));
        if self.open.contains(&open) {
            return Ok(self.fail(JsonError::Recursion, "null"));
        }
        let as_object = self.has(FORCE_OBJECT) || !array.is_list();
        self.open.push(open);
        let step = self.container(array.pairs(), as_object)?;
        self.open.pop();
        Ok(step)
    }

    fn new_line(&mut self) {
        if self.has(PRETTY_PRINT) {
            self.out.push(b'\n');
            for _ in 0..self.depth {
                self.out.extend_from_slice(b"    ");
            }
        }
    }

    fn container(&mut self, entries: Vec<(Key, Value)>, as_object: bool) -> Result<Step> {
        let partial = self.has(PARTIAL_OUTPUT_ON_ERROR);
        self.out.push(if as_object { b'{' } else { b'[' });
        self.depth += 1;
        // Deeper nesting than this would exhaust the stack.
        if self.depth > 10_000 {
            return Ok(self.fail(JsonError::Depth, "null"));
        }
        let empty = entries.is_empty();
        for (index, (key, value)) in entries.into_iter().enumerate() {
            if index > 0 {
                self.out.push(b',');
            }
            self.new_line();
            if as_object {
                let name = match &key {
                    Key::Str(s) => s.to_vec(),
                    Key::Int(i) => i.to_string().into_bytes(),
                };
                if self.string(&name, false).is_err() {
                    if !partial {
                        return Ok(Err(Failed));
                    }
                    // A broken key becomes the empty string.
                    self.out.truncate(self.out.len() - 4);
                    self.out.extend_from_slice(b"\"\"");
                }
                self.out.push(b':');
                if self.has(PRETTY_PRINT) {
                    self.out.push(b' ');
                }
            }
            if self.value(&value)?.is_err() && !partial {
                return Ok(Err(Failed));
            }
        }
        if self.depth > self.max_depth {
            self.error = JsonError::Depth;
            if !partial {
                return Ok(Err(Failed));
            }
        }
        self.depth -= 1;
        if !empty {
            self.new_line();
        }
        self.out.push(if as_object { b'}' } else { b']' });
        Ok(Ok(()))
    }
}

/// The character at the start of `text` and its length. For a broken sequence
/// the length is what PHP skips: up to the next byte that could start a
/// character (php_next_utf8_char, ext/standard/html.c).
fn next_utf8(text: &[u8]) -> (Option<char>, usize) {
    let expected = match text[0] {
        0x00..0x80 => 1,
        0xc2..0xe0 => 2,
        0xe0..0xf0 => 3,
        0xf0..0xf5 => 4,
        _ => return (None, 1),
    };
    let trails = |b: &u8| (0x80..=0xbf).contains(b);
    if text.len() < expected || !text[1..expected].iter().all(trails) {
        let could_start = |b: u8| b < 0x80 || (0xc2..=0xf4).contains(&b);
        let skipped = (1..expected).find(|&i| text.get(i).is_none_or(|&b| could_start(b))).unwrap_or(expected);
        return (None, skipped);
    }
    // Overlong forms, surrogates and too large numbers are refused here.
    match std::str::from_utf8(&text[..expected]) {
        Ok(one) => (one.chars().next(), expected),
        Err(_) => (None, expected),
    }
}
