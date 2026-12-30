//! Query strings: `parse_str` and `http_build_query`.
//!
//! Translated from php-src 8.6 main/php_variables.c and ext/standard/http.c
//! (Copyright The PHP Group and Contributors; authors Rasmus Lerdorf, Zeev Suraski, Moriyoshi Koizumi and others),
//! Modified BSD License (BSD-3-Clause).

use super::{url_decode, url_encode};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{float, Array, Key, Object, Slot, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("parse_str", parse_str);
    table.add("http_build_query", http_build_query);
}

/// The part of a variable name PHP cannot have in a name becomes '_'.
fn underscore(text: &mut [u8], unwanted: &[u8]) {
    for b in text {
        if unwanted.contains(b) {
            *b = b'_';
        }
    }
}

/// Splits `a[x][][y]` into the name and its indexes; `None` stands for "[]".
fn split_name(name: &[u8]) -> (Vec<u8>, Vec<Option<Vec<u8>>>) {
    let open = name.iter().position(|&b| b == b'[');
    let mut base = name[..open.unwrap_or(name.len())].to_vec();
    underscore(&mut base, b" .");
    let mut indexes = Vec::new();
    // A name starting with '[' is no name at all.
    let Some(mut open) = open.filter(|_| !base.is_empty()) else {
        return (base, indexes);
    };
    loop {
        let mut pos = open + 1;
        let start = pos;
        if name.get(pos).is_some_and(|b| b.is_ascii_whitespace() || *b == 0x0B) {
            pos += 1;
        }
        let close = if name.get(pos) == Some(&b']') {
            indexes.push(None);
            pos
        } else if let Some(close) = name[pos..].iter().position(|&b| b == b']') {
            indexes.push(Some(name[start..pos + close].to_vec()));
            pos + close
        } else {
            // An unclosed '[' is part of the name; deeper down the rest is
            // dropped.
            if indexes.is_empty() {
                let mut rest = name[start..].to_vec();
                underscore(&mut rest, b" .[");
                base.push(b'_');
                base.extend(rest);
            }
            break;
        };
        if name.get(close + 1) != Some(&b'[') {
            break;
        }
        open = close + 1;
    }
    (base, indexes)
}

/// Names that only mangling made look like a cookie prefix are discarded.
fn is_forbidden(key: &[u8], name: &[u8]) -> bool {
    [&b"__Host-"[..], b"__Secure-"].iter().any(|prefix| key.starts_with(prefix) && !name.starts_with(prefix))
}

/// Stores `value` at the end of `path`, making arrays on the way.
fn store(array: &mut Array, path: &[Option<Vec<u8>>], value: Value, name: &[u8], keep_first: bool) {
    let Some((step, rest)) = path.split_first() else {
        return;
    };
    let key = match step {
        Some(key) if is_forbidden(key, name) => return,
        Some(key) => Some(Key::from_bytes(key)),
        None => None,
    };
    if rest.is_empty() {
        match key {
            Some(key) if keep_first && array.get(&key).is_some() => {}
            Some(key) => array.set(key, value),
            None => {
                array.push(value);
            }
        }
        return;
    }
    // Only the variable itself is kept, not the entries within.
    let Some(key) = key else {
        let mut inner = Array::new();
        store(&mut inner, rest, value, name, false);
        array.push(Value::array(inner));
        return;
    };
    // The array is filled where it is: taking a copy out for every entry
    // would make the time grow with the square of their number.
    if !matches!(array.get(&key), Some(Value::Array(_))) {
        array.set(key.clone(), Value::array(Array::new()));
    }
    if let Slot::Value(Value::Array(inner)) = array.slot_or_insert(key) {
        store(Rc::make_mut(inner), rest, value, name, false);
    }
}

/// Adds one `name=value` pair to the result, as for a request's variables.
/// `keep_first` leaves an entry that is there, as for cookies; `at` begins
/// the warning.
pub(crate) fn register_variable(
    interp: &Interp,
    result: &mut Array,
    name: &[u8],
    value: Value,
    keep_first: bool,
    at: &str,
) -> Result<()> {
    // The name is a C string: it ends at a zero byte.
    let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
    let name = &name[name.iter().take_while(|&&b| b == b' ').count()..];
    let (base, indexes) = split_name(name);
    if base.is_empty() {
        return Ok(());
    }
    let limit = interp.ini.get("max_input_nesting_level").map_or(64, |v| crate::ini::parse_quantity(&v));
    if indexes.len() as i64 > limit {
        result.remove(&Key::from_bytes(&base));
        // The warning is kept off the screen: it would disclose a setting.
        if !interp.ini.get_bool("display_errors") {
            interp.warning(format!(
                "{at}: Input variable nesting level exceeded {limit}. To increase the limit change max_input_nesting_level in php.ini."
            ))?;
        }
        return Ok(());
    }
    let mut path = vec![Some(base)];
    path.extend(indexes);
    store(result, &path, value, name, keep_first);
    Ok(())
}

fn parse_str(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if text.contains(&0) {
        return Err(interp.value_error("parse_str(): Argument #1 ($string) must not contain any null bytes"));
    }
    let separators = interp.ini.get("arg_separator.input").unwrap_or_else(|| b"&".to_vec());
    let limit = interp.ini.get_int("max_input_vars");
    let mut result = Array::new();
    let pairs = text.split(|b| separators.contains(b)).filter(|pair| !pair.is_empty());
    for (count, pair) in pairs.enumerate() {
        if count as i64 >= limit {
            interp.warning(format!(
                "parse_str(): Input variables exceeded {limit}. To increase the limit change max_input_vars in php.ini."
            ))?;
            break;
        }
        let equals = pair.iter().position(|&b| b == b'=');
        let (name, value) = match equals {
            Some(i) => (&pair[..i], url_decode(&pair[i + 1..], false)),
            None => (pair, Vec::new()),
        };
        let value = match crate::ext::filter::default_filtered(interp, &value)? {
            Some(filtered) => filtered,
            None => Value::str(value),
        };
        register_variable(interp, &mut result, &url_decode(name, false), value, false, "parse_str()")?;
    }
    let cell = args.cell(1);
    let old = cell.replace(Value::array(result));
    drop(old);
    Ok(Value::Null)
}

/// What one `http_build_query()` call works with.
struct Query<'a> {
    interp: &'a Interp,
    out: Vec<u8>,
    pairs: usize,
    separator: Vec<u8>,
    /// `PHP_QUERY_RFC3986` rather than RFC 1738.
    raw: bool,
    /// The arrays and objects being written, to stop at recursion.
    open: Vec<usize>,
}

enum Data {
    Array(Rc<Array>),
    Object(Object),
}

impl Query<'_> {
    fn is_enum(&self, object: &Object) -> bool {
        self.interp.class_of(object).is_enum()
    }

    fn warn_object(&self) -> Result<()> {
        self.interp.deprecated(
            "http_build_query(): object values within argument #1 $data to http_build_query() being interpreted as arrays is deprecated, instead the $data argument should be preprocessed with get_object_vars()",
        )
    }

    /// The entries of an array, or the properties of an object that the caller
    /// may see.
    fn entries(&self, data: &Data) -> Result<Vec<(Key, Value)>> {
        Ok(match data {
            Data::Array(array) => array.pairs(),
            Data::Object(object) => {
                let (scope, _, _) = self.interp.calling_scope();
                let properties = self.interp.visible_properties(object, scope)?;
                properties.into_iter().map(|(name, slot)| (Key::from_str_value(&name), slot.get())).collect()
            }
        })
    }

    /// `prefix` is the encoded "name%5B" of the enclosing levels;
    /// `number_prefix` goes before numeric keys of the outermost one.
    fn write(&mut self, data: Data, prefix: Option<&[u8]>, number_prefix: &[u8]) -> Result<()> {
        let identity = match &data {
            Data::Array(array) => Rc::as_ptr(array) as usize,
            Data::Object(object) => std::ptr::from_ref(&**object) as usize,
        };
        if self.open.contains(&identity) {
            return Ok(());
        }
        // `php_url_encode_hash_ex` has its own message.
        if self.interp.nested_too_deep(self.open.len(), 278) {
            return Err(self.interp.error("Maximum call stack size reached."));
        }
        self.open.push(identity);
        for (key, value) in self.entries(&data)? {
            let name = match &key {
                Key::Str(s) => url_encode(s, self.raw),
                Key::Int(i) => [number_prefix, i.to_string().as_bytes()].concat(),
            };
            let mut full = prefix.map_or_else(Vec::new, <[u8]>::to_vec);
            full.extend(&name);
            if prefix.is_some() {
                full.extend_from_slice(b"%5D");
            }
            let nested = match value {
                Value::Array(array) => Data::Array(array),
                Value::Object(object) if !self.is_enum(&object) => {
                    self.warn_object()?;
                    Data::Object(object)
                }
                other => {
                    self.write_scalar(&full, other)?;
                    continue;
                }
            };
            full.extend_from_slice(b"%5B");
            self.write(nested, Some(&full), b"")?;
        }
        self.open.pop();
        Ok(())
    }

    fn write_scalar(&mut self, name: &[u8], value: Value) -> Result<()> {
        let text = match value {
            Value::Null | Value::Uninit | Value::Resource(_) => return Ok(()),
            Value::String(s) => url_encode(&s, self.raw),
            Value::Int(i) => i.to_string().into_bytes(),
            Value::Bool(b) => vec![if b { b'1' } else { b'0' }],
            Value::Float(f) => {
                let text = float::format(f, self.interp.ini.get_int("precision"), false);
                url_encode(text.as_bytes(), self.raw)
            }
            Value::Object(object) => {
                let case = object.props.borrow().get_str("value");
                let Some(case) = case else {
                    return Err(self.interp.value_error(format!(
                        "Unbacked enum {} cannot be converted to a string",
                        String::from_utf8_lossy(&object.class_name())
                    )));
                };
                return self.write_scalar(name, case);
            }
            Value::Array(_) => return Ok(()),
        };
        if self.pairs > 0 {
            self.out.extend_from_slice(&self.separator);
        }
        self.pairs += 1;
        self.out.extend_from_slice(name);
        self.out.push(b'=');
        self.out.extend(text);
        Ok(())
    }
}

fn http_build_query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number_prefix = if args.len() > 1 { args.str(1) } else { Rc::default() };
    let separator = match args.non_null(2) {
        Some(value) => interp.to_string(&value)?.to_vec(),
        None => interp.ini.get("arg_separator.output").filter(|s| !s.is_empty()).unwrap_or_else(|| b"&".to_vec()),
    };
    let raw = args.len() > 3 && args.int(3) == 2;
    let mut query = Query { interp, out: Vec::new(), pairs: 0, separator, raw, open: Vec::new() };
    let data = match args.get(0) {
        Value::Object(object) => {
            if query.is_enum(&object) {
                return Err(interp.type_error(format!(
                    "http_build_query(): Argument #1 ($data) must not be an enum, {} given",
                    String::from_utf8_lossy(&object.class_name())
                )));
            }
            interp.deprecated(
                "http_build_query(): Passing an object for argument #1 $data to http_build_query() is deprecated, call get_object_vars() first instead",
            )?;
            Data::Object(object)
        }
        _ => Data::Array(args.array(0)),
    };
    query.write(data, None, &number_prefix)?;
    Ok(Value::str(query.out))
}
