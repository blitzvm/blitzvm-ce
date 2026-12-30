//! Converting between encodings, checking them, and numeric entities.
//!
//! For `mb_scrub`: Follows `ext/mbstring/mbstring.c` of php-src 8.6, The PHP Group
//! and Contributors; BSD-3-Clause (`PHP_FUNCTION(mb_scrub)`).
//!
//! The other functions also follow `ext/mbstring/mbstring.c` (BSD-3-Clause):
//! `php_mb_convert_encoding_ex`, `php_mb_convert_encoding_recursive`,
//! `mb_recursive_convert_variable`, `mb_check_encoding`,
//! `html_numeric_entity_encode`, `html_numeric_entity_decode`,
//! `mb_output_handler` and, with `mb_gpc.c`, `mb_parse_str`.

use super::codec::{decode, encode, is_valid, BAD};
use super::detect::guess;
use super::encoding::{self, Encoding, Kind};
use super::settings::{
    encode_counted, encode_text, encoding_list, input_list, internal_encoding, set_input_identified, substitute,
};
use super::{argument_error, encoding_argument, invalid_encoding, lookup};
use crate::builtin::{Args, Code, Table};
use crate::control::Result;
use crate::ext::standard::strings::encoding::url_decode;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell as ValueCell, Key, Slot, Value};

pub fn register(table: &mut Table) {
    table.add("mb_convert_encoding", mb_convert_encoding);
    table.add("mb_convert_variables", mb_convert_variables);
    table.add("mb_check_encoding", mb_check_encoding);
    table.add("mb_scrub", mb_scrub);
    table.add("mb_encode_numericentity", mb_encode_numericentity);
    table.add("mb_decode_numericentity", mb_decode_numericentity);
    table.add("mb_output_handler", mb_output_handler);
    table.add("mb_parse_str", mb_parse_str);
}

/// The conversion of one string. Where one side is a transfer encoding, the
/// other side is plain bytes: into BASE64 and Quoted-Printable the input goes
/// as it is, and out of them and UUENCODE the bytes come as they are.
/// (UUENCODE and HTML-ENTITIES are written from characters.)
pub(super) fn convert(interp: &Interp, to: &Encoding, from: &Encoding, bytes: &[u8]) -> Vec<u8> {
    let (from, to) = match (from.kind, to.kind) {
        (_, Kind::Base64 | Kind::QuotedPrintable) => (&encoding::EIGHT_BIT, to),
        (Kind::Base64 | Kind::QuotedPrintable | Kind::Uuencode, _) => (from, &encoding::EIGHT_BIT),
        _ => (from, to),
    };
    let text = decode(from, bytes);
    // PHP has written the `begin` line and the count of the first line before
    // it knows that no character comes, as from a byte order mark alone.
    if to.kind == Kind::Uuencode && text.is_empty() && !bytes.is_empty() {
        return b"begin 0644 filename\n ".to_vec();
    }
    encode_counted(interp, to, &text)
}

/// Converts one string; `None` if its encoding cannot be told.
type Change<'a> = dyn Fn(&[u8]) -> Option<Vec<u8>> + 'a;

/// Calls `change` on every string in the value, keys too. What cannot be
/// converted is left out, with a warning.
fn map_strings(
    interp: &Interp,
    value: &Value,
    change: &Change,
    parents: &mut Vec<*const Array>,
) -> Result<Option<Value>> {
    let convert = |bytes: &[u8]| {
        let converted = change(bytes);
        if converted.is_none() {
            interp.warning(format!("{}(): Unable to detect character encoding", super::function_name(interp)))?;
        }
        Ok::<_, crate::control::Unwind>(converted)
    };
    Ok(Some(match value {
        Value::String(s) => return Ok(convert(s)?.map(Value::str)),
        Value::Array(array) => {
            if parents.contains(&std::rc::Rc::as_ptr(array)) {
                interp.warning(format!(
                    "{}(): Cannot convert recursively referenced values",
                    super::function_name(interp)
                ))?;
                return Ok(None);
            }
            interp.check_nesting(parents.len(), 160)?;
            parents.push(std::rc::Rc::as_ptr(array));
            let mut out = Array::new();
            for (key, slot) in array.iter() {
                let key = match key {
                    Key::Str(s) => match convert(s)? {
                        Some(key) => Key::from_bytes(&key),
                        None => continue,
                    },
                    Key::Int(i) => Key::Int(*i),
                };
                if let Some(item) = map_strings(interp, &slot.get(), change, parents)? {
                    out.set(key, item);
                }
            }
            parents.pop();
            Value::array(out)
        }
        Value::Object(_) => {
            interp.warning(format!("{}(): Object is not supported", super::function_name(interp)))?;
            value.clone()
        }
        other => other.clone(),
    }))
}

/// What goes through the variables of `mb_convert_variables`: each string is
/// given to `string`, which answers with what takes its place.
struct Variables<'a> {
    interp: &'a Interp,
    string: &'a mut dyn FnMut(&[u8]) -> Option<Vec<u8>>,
    /// Whether this is the pass that converts, which warns about other values.
    converting: bool,
    /// The references and objects the walk is inside of.
    inside: Vec<(bool, usize)>,
}

impl Variables<'_> {
    /// The variable that goes into argument `argument`; `false` for one that
    /// holds itself.
    fn reference(&mut self, cell: &ValueCell, argument: usize) -> Result<bool> {
        let id = (false, std::rc::Rc::as_ptr(cell) as usize);
        if self.inside.contains(&id) {
            return Ok(false);
        }
        self.inside.push(id);
        let value = cell.borrow().clone();
        let changed = self.value(value, argument)?;
        self.inside.pop();
        Ok(match changed {
            Some(changed) => {
                *cell.borrow_mut() = changed;
                true
            }
            None => false,
        })
    }

    /// The value converted; `None` if it holds itself.
    fn value(&mut self, value: Value, argument: usize) -> Result<Option<Value>> {
        self.interp.check_nesting(self.inside.len(), 160)?;
        Ok(Some(match value {
            Value::String(s) => (self.string)(&s).map_or(Value::String(s), Value::str),
            Value::Array(array) => {
                let mut out = (*array).clone();
                if !self.elements(&mut out, argument)? {
                    return Ok(None);
                }
                Value::array(out)
            }
            Value::Object(object) => {
                if self.converting {
                    self.interp.deprecated(format!(
                        "mb_convert_variables(): Passing an object for argument #{argument} $vars to mb_convert_variables() is deprecated, call get_object_vars() first instead"
                    ))?;
                }
                let id = (true, object.id() as usize);
                if self.inside.contains(&id) {
                    return Ok(None);
                }
                self.inside.push(id);
                let mut properties = object.props.borrow().clone();
                if !self.elements(&mut properties, argument)? {
                    return Ok(None);
                }
                *object.props.borrow_mut() = properties;
                self.inside.pop();
                Value::Object(object)
            }
            other => {
                if self.converting {
                    self.interp.warning(format!(
                        "mb_convert_variables(): Argument #{argument} must be of type string|array|object or only contain entries of type string|array|object, {} given",
                        match other {
                            Value::Bool(_) => "bool".to_string(),
                            _ => other.type_name(),
                        }
                    ))?;
                }
                other
            }
        }))
    }

    /// The elements of an array. A string takes the place of a reference to
    /// one; a referenced array or object is converted where it is.
    fn elements(&mut self, array: &mut Array, argument: usize) -> Result<bool> {
        let keys: Vec<Key> = array.keys().cloned().collect();
        for key in keys {
            let Some(slot) = array.get_slot(&key) else { continue };
            let value = slot.get();
            if matches!(value, Value::Uninit) {
                continue;
            }
            if let Some(cell) = slot.shared_cell().cloned()
                && !matches!(value, Value::String(_))
            {
                if !self.reference(&cell, argument)? {
                    return Ok(false);
                }
                continue;
            }
            let Some(changed) = self.value(value, argument)? else { return Ok(false) };
            array.set_slot(key, Slot::Value(changed));
        }
        Ok(true)
    }
}

/// The source encoding among several, told from the strings.
fn detect_source(interp: &Interp, strings: &[&[u8]], candidates: Vec<&'static Encoding>) -> Option<&'static Encoding> {
    if candidates.len() == 1 {
        return Some(candidates[0]);
    }
    let strict = interp.ini.get("mbstring.strict_detection").is_some_and(|v| v != b"0" && !v.is_empty());
    guess(interp, strings, &candidates, strict)
}

fn mb_convert_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    let input = args.get(0);
    let name = args.str(1);
    let to = lookup(interp, &name)?.ok_or_else(|| invalid_encoding(interp, args, 1, &name))?;
    let candidates = match args.non_null(2) {
        Some(list) => encoding_list(interp, args, 2, &list)?,
        None => vec![internal_encoding(interp)],
    };
    if candidates.is_empty() {
        return Err(argument_error(interp, args, 2, "must specify at least one encoding"));
    }
    // Each string is told apart by itself.
    let change = |bytes: &[u8]| {
        let from = detect_source(interp, &[bytes], candidates.clone())?;
        Some(convert(interp, to, from, bytes))
    };
    Ok(map_strings(interp, &input, &change, &mut Vec::new())?.unwrap_or(Value::Bool(false)))
}

fn mb_convert_variables(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let to = lookup(interp, &name)?.ok_or_else(|| invalid_encoding(interp, args, 0, &name))?;
    let candidates = encoding_list(interp, args, 1, &args.get(1))?;
    if candidates.is_empty() {
        return Err(argument_error(interp, args, 1, "must specify at least one encoding"));
    }
    let cells: Vec<_> = (2..args.len()).map(|i| args.cell(i)).collect();
    let recursive = || {
        interp.warning("mb_convert_variables(): Cannot handle recursive references")?;
        Ok(Value::Bool(false))
    };
    let mut strings = Vec::new();
    if candidates.len() > 1 {
        let mut collect = |bytes: &[u8]| {
            strings.push(bytes.to_vec());
            None
        };
        let mut walk = Variables { interp, string: &mut collect, converting: false, inside: Vec::new() };
        for (number, cell) in (3..).zip(&cells) {
            if !walk.reference(cell, number)? {
                return recursive();
            }
        }
    }
    let strings: Vec<&[u8]> = strings.iter().map(Vec::as_slice).collect();
    let Some(from) = detect_source(interp, &strings, candidates) else {
        interp.warning("mb_convert_variables(): Unable to detect encoding")?;
        return Ok(Value::Bool(false));
    };
    let mut change = |bytes: &[u8]| Some(convert(interp, to, from, bytes));
    let mut walk = Variables { interp, string: &mut change, converting: true, inside: Vec::new() };
    for (number, cell) in (3..).zip(&cells) {
        if !walk.reference(cell, number)? {
            return recursive();
        }
    }
    Ok(Value::str(from.name))
}

/// `php_mb_check_encoding_recursive`: the keys and values of arrays, too.
fn all_valid(interp: &Interp, value: &Value, encoding: &Encoding, parents: &mut Vec<*const Array>) -> Result<bool> {
    Ok(match value {
        Value::String(s) => is_valid(encoding, s),
        Value::Array(array) => {
            interp.check_nesting(parents.len(), 160)?;
            if parents.contains(&std::rc::Rc::as_ptr(array)) {
                interp.warning("mb_check_encoding(): Cannot not handle circular references")?;
                return Ok(false);
            }
            parents.push(std::rc::Rc::as_ptr(array));
            let mut valid = true;
            for (key, slot) in array.iter() {
                valid = match key {
                    Key::Str(s) => is_valid(encoding, s),
                    Key::Int(_) => true,
                } && all_valid(interp, &slot.get(), encoding, parents)?;
                if !valid {
                    break;
                }
            }
            parents.pop();
            valid
        }
        Value::Object(_) => false,
        _ => true,
    })
}

fn mb_check_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.non_null(0).is_none() {
        interp.deprecated("mb_check_encoding(): Calling mb_check_encoding() without argument is deprecated")?;
    }
    let encoding = encoding_argument(interp, args, 1)?;
    Ok(Value::Bool(all_valid(interp, &args.get(0), encoding, &mut Vec::new())?))
}

fn mb_scrub(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    let bytes = args.str(0);
    // Only valid UTF-8 is known to come out as it went in.
    if encoding.kind == Kind::Utf8 && is_valid(encoding, &bytes) {
        return Ok(Value::String(bytes));
    }
    Ok(Value::str(convert(interp, encoding, encoding, &bytes)))
}

/// The ranges of a numeric entity map: start, end, offset and mask.
fn entity_map(interp: &Interp, args: &Args) -> Result<Vec<[u32; 4]>> {
    let values: Vec<Value> = args.array(1).values().collect();
    if values.len() % 4 != 0 {
        return Err(argument_error(interp, args, 1, "must have a multiple of 4 elements"));
    }
    let is_int = |v: &Value| match v {
        Value::Array(_) | Value::Object(_) => false,
        Value::String(text) => blitz_runtime::numeric::parse(text).is_some(),
        _ => true,
    };
    if !values.iter().all(is_int) {
        return Err(argument_error(interp, args, 1, "must only be composed of values of type int"));
    }
    let number = |v: &Value| blitz_runtime::convert::to_int(v) as u32;
    Ok(values.chunks(4).map(|c| [number(&c[0]), number(&c[1]), number(&c[2]), number(&c[3])]).collect())
}

fn mb_encode_numericentity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 2)?;
    let map = entity_map(interp, args)?;
    let hex = args.bool(3);
    let mut out = Vec::new();
    for code in decode(encoding, &args.str(0)) {
        // PHP's mark for invalid input is a number the map can cover.
        let value = if code == BAD { u32::MAX } else { code };
        let range = map.iter().find(|[start, end, ..]| (*start..=*end).contains(&value));
        let Some(&[_, _, offset, mask]) = range else {
            out.push(code);
            continue;
        };
        let number = value.wrapping_add(offset) & mask;
        let entity = if hex { format!("&#x{number:X};") } else { format!("&#{number};") };
        out.extend(entity.bytes().map(u32::from));
    }
    Ok(Value::str(encode_text(interp, encoding, &out)))
}

/// The character of a numeric entity at the start of `text` and how much of
/// the text it is; the semicolon may be left out.
fn numeric_entity(text: &[u32], map: &[[u32; 4]]) -> Option<(u32, usize)> {
    let at = |i: usize| text.get(i).and_then(|&c| char::from_u32(c));
    if at(0) != Some('&') || at(1) != Some('#') {
        return None;
    }
    let hex = matches!(at(2), Some('x' | 'X'));
    let (radix, start, longest) = if hex { (16, 3, 8) } else { (10, 2, 10) };
    let mut end = start;
    let mut number: u64 = 0;
    while let Some(digit) = at(end).and_then(|c| c.to_digit(radix)) {
        if end - start == longest {
            return None;
        }
        number = number * u64::from(radix) + u64::from(digit);
        end += 1;
    }
    if end == start {
        return None;
    }
    let number = u32::try_from(number).ok()?;
    // The mask plays no part here.
    let code = map.iter().find_map(|&[first, last, offset, _]| {
        let code = number.wrapping_sub(offset);
        (first..=last).contains(&code).then_some(code)
    })?;
    Some((code, end + usize::from(at(end) == Some(';'))))
}

fn mb_decode_numericentity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 2)?;
    let map = entity_map(interp, args)?;
    let text = decode(encoding, &args.str(0));
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        match numeric_entity(&text[i..], &map) {
            Some((code, length)) => {
                out.push(code);
                i += length;
            }
            None => {
                out.push(text[i]);
                i += 1;
            }
        }
    }
    Ok(Value::str(encode_text(interp, encoding, &out)))
}

/// Converts output from the internal encoding to `mb_http_output`'s.
fn mb_output_handler(interp: &Interp, args: &mut Args) -> Result<Value> {
    let from = internal_encoding(interp);
    let to = super::settings::http_output(interp);
    let status = args.int(1);
    if status & crate::output::HANDLER_START != 0 {
        super::settings::start_output(interp);
    }
    // A part of the output may end within a character, so parts that need no
    // other encoding are left alone.
    let whole = status & crate::output::HANDLER_START != 0 && status & crate::output::HANDLER_FINAL != 0;
    if to.name == "pass" || (from.kind == to.kind && !whole) || !super::settings::converts_output(interp) {
        return Ok(Value::String(args.str(0)));
    }
    let text = decode(from, &args.str(0));
    Ok(Value::str(encode(to, &text, substitute(interp), &mut 0)))
}

/// The encoding the names and values of a query are in: the one of
/// `mbstring.http_input`, or the best guess among several; `None` for `pass`.
/// (`_php_mb_encoding_handler_ex` of php-src.)
pub(super) fn query_encoding(interp: &Interp, pieces: &[&[u8]], teller: &str) -> Result<Option<&'static Encoding>> {
    let list = input_list(interp);
    if list.len() < 2 {
        return Ok(list.first().copied().flatten());
    }
    let candidates = list.into_iter().flatten().collect();
    let found = detect_source(interp, pieces, candidates);
    if found.is_none() {
        interp.warning(format!("{teller}: Unable to detect encoding"))?;
    }
    Ok(found)
}

/// `parse_str`, with the names and values converted from the input encoding to
/// the internal one.
fn mb_parse_str(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Code::Plain(parse_str) = interp.builtins[b"parse_str".as_slice()].code else {
        return Ok(Value::Bool(false));
    };
    let query = args.str(0);
    // PHP first lists where each name and value starts and how long it is
    // (_php_mb_encoding_handler_ex).
    let pieces = query.iter().filter(|&&byte| byte == b'&').count().saturating_add(1);
    interp.check_room(pieces.saturating_mul(2 * 8))?;
    parse_str(interp, args)?;
    // Nothing to read, so no encoding was told.
    if query.is_empty() {
        set_input_identified(interp, None);
        return Ok(Value::Bool(false));
    }
    let separators = interp.ini.get("arg_separator.input").unwrap_or_else(|| b"&".to_vec());
    let decoded: Vec<Vec<u8>> = query
        .split(|b| separators.contains(b))
        .filter(|pair| !pair.is_empty())
        .flat_map(|pair| pair.splitn(2, |&b| b == b'='))
        .map(|piece| url_decode(piece, false))
        .collect();
    let decoded: Vec<&[u8]> = decoded.iter().map(Vec::as_slice).collect();
    let from = query_encoding(interp, &decoded, "mb_parse_str()")?;
    set_input_identified(interp, Some(from.map_or("pass", |encoding| encoding.name)));
    if let Some(from) = from {
        let to = internal_encoding(interp);
        let cell = args.cell(1);
        let parsed = cell.borrow().clone();
        let change = |bytes: &[u8]| Some(encode_counted(interp, to, &decode(from, bytes)));
        if let Some(value) = map_strings(interp, &parsed, &change, &mut Vec::new())? {
            *cell.borrow_mut() = value;
        }
    }
    Ok(Value::Bool(true))
}
