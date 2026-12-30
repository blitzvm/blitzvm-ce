//! `unserialize`: the options, the scalar and array tokens, and what happens
//! after the last one.
//!
//! Every value is read into a storage cell and numbered, so that `r:` and
//! `R:` can point back at it. Array elements are stored as references to
//! their cells; when all is read, the references that no `R:` asked for are
//! turned back into plain values (see `settle`).
//!
//! Follows `ext/standard/var_unserializer.re` and `ext/standard/var.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::shared;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Key, Object, Slot, Value};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// What one numbering remembers.
#[derive(Default)]
pub struct Table {
    /// The cell of value number `index + 1`; `None` after a failure.
    cells: Vec<Option<Cell>>,
    /// Cells that an `R:` shares: they stay references.
    referenced: HashSet<usize>,
    /// Calls of `__wakeup` and `__unserialize`, made after all is read.
    delayed: Vec<Delayed>,
    /// Lower-case names; `None` allows every class.
    pub(super) allowed_classes: Option<HashSet<Vec<u8>>>,
    max_depth: i64,
    depth: i64,
    /// Every object is read as `__PHP_Incomplete_Class` without its class
    /// being looked up, so that no user code runs
    /// (`php_var_unserialize_set_incomplete_classes_only`).
    pub(super) incomplete_only: bool,
}

pub(super) enum Delayed {
    Wakeup(Object),
    Unserialize(Object, Cell),
}

pub(super) type Offered = shared::Offered<Table>;

pub(super) struct Reader<'a> {
    pub interp: &'a Interp,
    /// The function whose name warnings carry.
    pub at: &'a str,
    pub data: &'a [u8],
    /// Where the next token starts, or where reading failed.
    pub pos: usize,
    pub table: Rc<RefCell<Table>>,
}

/// Runs `action` with one numbering for every `Sequence` it reads.
pub fn with_one_numbering<R>(interp: &Interp, action: impl FnOnce() -> R) -> R {
    let slot = interp.state::<Offered>();
    let (table, outermost) = shared::current(&*slot);
    if outermost {
        table.borrow_mut().max_depth = interp.ini.get_int("unserialize_max_depth");
    }
    shared::offering(&slot, &table, action)
}

pub fn unserialize(interp: &Interp, data: &[u8], options: &Array) -> Result<Value> {
    unserialize_as(interp, "unserialize()", data, options)
}

/// `unserialize` done by another function, whose name `at` its messages carry
/// (`php_unserialize_with_options`).
pub fn unserialize_as(interp: &Interp, at: &str, data: &[u8], options: &Array) -> Result<Value> {
    let (table, outermost) = shared::current(&*interp.state::<Offered>());
    if outermost {
        table.borrow_mut().max_depth = interp.ini.get_int("unserialize_max_depth");
    }
    let old = {
        let table = table.borrow();
        (table.allowed_classes.clone(), table.max_depth, table.depth)
    };
    let result = read_with_options(interp, at, data, options, &table);
    {
        let mut table = table.borrow_mut();
        (table.allowed_classes, table.max_depth, table.depth) = old;
    }
    let (root, succeeded) = result?;

    let root = root.filter(|_| succeeded);
    if let Some(root) = &root {
        settle(root, &table.borrow().referenced);
    }
    if outermost {
        run_delayed(interp, &table)?;
    }
    // Read only now: `__wakeup` may have written through a reference to it.
    Ok(root.map_or(Value::Bool(false), |root| root.borrow().clone()))
}

/// The value at the start of `data`, as the extensions that keep serialized
/// values read it: `None` if there is none, without the warnings of
/// `unserialize()`. `at` names the caller in other messages.
pub fn unserialize_stored(interp: &Interp, at: &str, data: &[u8]) -> Result<Option<Value>> {
    let mut sequence = Sequence::new(interp, at, data);
    let Some((cell, _)) = sequence.read(0)? else {
        return Ok(None);
    };
    let mut value = None;
    sequence.finish(vec![cell], |slots| value = slots.first().map(Slot::get))?;
    Ok(value)
}

/// Several values read one by one from one text with one numbering.
pub struct Sequence<'a> {
    interp: &'a Interp,
    data: &'a [u8],
    table: Rc<RefCell<Table>>,
    /// Not inside another call whose numbering this shares.
    outermost: bool,
    at: &'a str,
}

impl<'a> Sequence<'a> {
    pub fn new(interp: &'a Interp, at: &'a str, data: &'a [u8]) -> Sequence<'a> {
        let (table, outermost) = shared::current(&*interp.state::<Offered>());
        if outermost {
            table.borrow_mut().max_depth = interp.ini.get_int("unserialize_max_depth");
        }
        Sequence { interp, data, table, outermost, at }
    }

    /// Reads every object as `__PHP_Incomplete_Class`.
    pub fn keep_incomplete(&mut self) {
        self.table.borrow_mut().incomplete_only = true;
    }

    /// The value that starts at `position` and where it ends; `None` if there
    /// is none to read.
    pub fn read(&mut self, position: usize) -> Result<Option<(Cell, usize)>> {
        let mut reader = Reader { interp: self.interp, at: self.at, data: self.data, pos: position, table: self.table.clone() };
        let value = reader.value()?;
        Ok(value.map(|value| (value, reader.pos)))
    }

    /// One value for a class that reads its own payload, piece by piece: the
    /// value that starts at `position` and where it ends, or no value and
    /// where reading failed. The objects' `__unserialize` and `__wakeup` wait
    /// for the call of `unserialize()` around it, if there is one.
    pub fn read_piece(self, position: usize) -> Result<(Option<Value>, usize)> {
        let mut reader = Reader { interp: self.interp, at: self.at, data: self.data, pos: position, table: self.table.clone() };
        let Some(cell) = reader.value()? else {
            return Ok((None, reader.pos));
        };
        let end = reader.pos;
        settle(&cell, &self.table.borrow().referenced);
        if self.outermost {
            run_delayed(self.interp, &self.table)?;
        }
        let value = cell.borrow().clone();
        Ok((Some(value), end))
    }

    /// Hands the values read, each a plain value or a reference others share,
    /// to `store`, then calls the objects' `__unserialize` and `__wakeup`.
    pub fn finish(self, cells: Vec<Cell>, store: impl FnOnce(Vec<Slot>)) -> Result<()> {
        for cell in &cells {
            settle(cell, &self.table.borrow().referenced);
        }
        let slots = cells
            .into_iter()
            .map(|cell| {
                if self.table.borrow().referenced.contains(&(Rc::as_ptr(&cell) as usize)) {
                    Slot::Ref(cell)
                } else {
                    Slot::Value(cell.borrow().clone())
                }
            })
            .collect();
        store(slots);
        run_delayed(self.interp, &self.table)
    }
}

/// Returns the root cell and whether reading succeeded.
fn read_with_options(
    interp: &Interp,
    at: &str,
    data: &[u8],
    options: &Array,
    table: &Rc<RefCell<Table>>,
) -> Result<(Option<Cell>, bool)> {
    set_options(interp, at, options, table)?;
    let mut reader = Reader { interp, at, data, pos: 0, table: table.clone() };
    let mark = table.borrow().cells.len();
    let root = reader.value()?;
    match &root {
        None => {
            interp.warning(format!(
                "{at}: Error at offset {} of {} bytes",
                reader.pos,
                data.len()
            ))?;
            // Nothing read by the failed call may be referred to again.
            for cell in table.borrow_mut().cells.iter_mut().skip(mark) {
                *cell = None;
            }
        }
        Some(_) if reader.pos < data.len() => {
            interp.warning(format!(
                "{at}: Extra data starting at offset {} of {} bytes",
                reader.pos,
                data.len()
            ))?;
        }
        Some(_) => {}
    }
    let succeeded = root.is_some();
    Ok((root, succeeded))
}

fn set_options(interp: &Interp, at: &str, options: &Array, table: &Rc<RefCell<Table>>) -> Result<()> {
    if let Some(classes) = options.get(&Key::from_bytes(b"allowed_classes")) {
        let allowed = match &classes {
            Value::Bool(true) => None,
            Value::Bool(false) => Some(HashSet::new()),
            Value::Array(names) => Some(class_names(interp, at, names)?),
            other => {
                return Err(interp.type_error(format!(
                    "{at}: Option \"allowed_classes\" must be of type array|bool, {} given",
                    other.type_name()
                )));
            }
        };
        table.borrow_mut().allowed_classes = allowed;
    }
    if let Some(max_depth) = options.get(&Key::from_bytes(b"max_depth")) {
        let Value::Int(max_depth) = max_depth else {
            return Err(interp.type_error(format!(
                "{at}: Option \"max_depth\" must be of type int, {} given",
                max_depth.type_name()
            )));
        };
        if max_depth < 0 {
            return Err(interp.value_error(format!("{at}: Option \"max_depth\" must be greater than or equal to 0")));
        }
        let mut table = table.borrow_mut();
        table.max_depth = max_depth;
        table.depth = 0;
    }
    Ok(())
}

fn class_names(interp: &Interp, at: &str, names: &Array) -> Result<HashSet<Vec<u8>>> {
    let mut allowed = HashSet::new();
    for entry in names.values() {
        if !matches!(entry, Value::String(_) | Value::Object(_)) {
            return Err(interp.type_error(format!(
                "{at}: Option \"allowed_classes\" must be an array of class names, {} given",
                entry.type_name()
            )));
        }
        let name = interp.to_string(&entry)?;
        if !valid_class_name(&name) {
            return Err(interp.value_error(format!(
                "{at}: Option \"allowed_classes\" must be an array of class names, \"{}\" given",
                String::from_utf8_lossy(&name)
            )));
        }
        allowed.insert(name.to_ascii_lowercase());
    }
    Ok(allowed)
}

pub(super) fn valid_class_name(name: &[u8]) -> bool {
    name.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\\' || b >= 0x80)
}

/// Turns the references that nothing asked for back into plain values, all
/// through the value in `root`.
fn settle(root: &Cell, referenced: &HashSet<usize>) {
    let mut settler = Settler { referenced, cells: HashSet::new(), objects: HashSet::new() };
    settler.cell(root);
}

struct Settler<'a> {
    referenced: &'a HashSet<usize>,
    cells: HashSet<usize>,
    objects: HashSet<u32>,
}

impl Settler<'_> {
    fn cell(&mut self, cell: &Cell) {
        if self.cells.insert(Rc::as_ptr(cell) as usize) {
            let mut value = cell.take();
            self.value(&mut value);
            cell.replace(value);
        }
    }

    fn value(&mut self, value: &mut Value) {
        match value {
            Value::Array(array) => self.array(Rc::make_mut(array)),
            Value::Object(object) => {
                if self.objects.insert(object.id()) {
                    let mut properties = object.props.take();
                    self.array(&mut properties);
                    object.props.replace(properties);
                }
            }
            _ => {}
        }
    }

    fn array(&mut self, array: &mut Array) {
        for (_, slot) in array.iter_mut() {
            slot.unref();
            match slot.shared_cell().cloned() {
                Some(cell) => {
                    self.cell(&cell);
                    if !self.referenced.contains(&(Rc::as_ptr(&cell) as usize)) {
                        let value = cell.borrow().clone();
                        *slot = blitz_runtime::Slot::Value(value);
                    }
                }
                None => {
                    let mut value = slot.get();
                    self.value(&mut value);
                    slot.set(value);
                }
            }
        }
    }
}

/// Calls `__unserialize` and `__wakeup` in the order the objects were
/// completed. After one throws, the rest are skipped and will not be
/// destructed.
fn run_delayed(interp: &Interp, table: &Rc<RefCell<Table>>) -> Result<()> {
    let delayed = std::mem::take(&mut table.borrow_mut().delayed);
    // What `__unserialize` is given is not reachable from the result before
    // the call: all of it is settled before any call sees an object.
    for call in &delayed {
        if let Delayed::Unserialize(_, data) = call {
            settle(data, &table.borrow().referenced);
        }
    }
    let mut result = Ok(());
    for call in delayed {
        let (object, method, arguments) = match call {
            Delayed::Wakeup(object) => (object, "__wakeup", Vec::new()),
            Delayed::Unserialize(object, data) => {
                let data = data.borrow().clone();
                (object, "__unserialize", vec![data])
            }
        };
        if result.is_ok() {
            // `__unserialize` may write once more the readonly properties
            // that have a value, such as their default
            // (zend_object_set_properties_reinitable).
            let reinitable = method == "__unserialize";
            if reinitable {
                interp.cloning.borrow_mut().push((object.id(), Vec::new()));
            }
            result = shared::hidden(&interp.state::<Offered>(), || interp.call_named_method(&object, method, arguments)).map(|_| ());
            if reinitable {
                interp.cloning.borrow_mut().pop();
            }
        }
        if result.is_err() {
            object.disable_destructor();
        }
    }
    result
}

/// The cell of an element that was read already.
pub(super) fn element_cell(array: &Array, key: &Key) -> Option<Cell> {
    array.get_slot(key)?.shared_cell().cloned()
}

/// An unsigned decimal number at the start of `text` and its length.
fn digits(text: &[u8]) -> (u64, usize) {
    let length = text.iter().take_while(|b| b.is_ascii_digit()).count();
    let number = text[..length]
        .iter()
        .fold(0u64, |n, &b| n.saturating_mul(10).saturating_add(u64::from(b - b'0')));
    (number, length)
}

/// Is `text` an optionally signed decimal integer?
fn is_integer(text: &[u8]) -> bool {
    let text = text.strip_prefix(b"-").or_else(|| text.strip_prefix(b"+")).unwrap_or(text);
    !text.is_empty() && text.iter().all(u8::is_ascii_digit)
}

/// The float syntax after `d:`: `[+-]digits[.digits][e[+-]digits]`, NAN, INF.
fn parse_float(text: &[u8]) -> Option<f64> {
    match text {
        b"NAN" => return Some(f64::NAN),
        b"INF" => return Some(f64::INFINITY),
        b"-INF" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    let mantissa_end = text.iter().position(|&b| b == b'e' || b == b'E').unwrap_or(text.len());
    let (mantissa, exponent) = text.split_at(mantissa_end);
    let mantissa = mantissa.strip_prefix(b"-").or_else(|| mantissa.strip_prefix(b"+")).unwrap_or(mantissa);
    let well_formed = mantissa.iter().any(u8::is_ascii_digit)
        && mantissa.iter().all(|&b| b.is_ascii_digit() || b == b'.')
        && mantissa.iter().filter(|&&b| b == b'.').count() <= 1
        && (exponent.is_empty() || is_integer(&exponent[1..]));
    if !well_formed {
        return None;
    }
    std::str::from_utf8(text).ok()?.parse().ok()
}

impl Reader<'_> {
    pub(super) fn at(&self, pos: usize) -> u8 {
        self.data.get(pos).copied().unwrap_or(0)
    }

    pub(super) fn remaining(&self, pos: usize) -> usize {
        self.data.len().saturating_sub(pos)
    }

    /// Reads one value into a cell; `None` if the data is bad.
    pub(super) fn value(&mut self) -> Result<Option<Cell>> {
        if self.pos >= self.data.len() {
            return Ok(None);
        }
        if self.at(self.pos) == b'R' {
            return self.back_reference();
        }
        let cell = Value::Null.cell();
        self.table.borrow_mut().cells.push(Some(cell.clone()));
        Ok(self.value_into(&cell)?.then_some(cell))
    }

    /// The number of `r:N;` or `R:N;`, and the value it names.
    fn referred(&mut self) -> Option<Cell> {
        if self.at(self.pos + 1) != b':' {
            return None;
        }
        let (number, length) = digits(self.data.get(self.pos + 2..)?);
        if length == 0 || self.at(self.pos + 2 + length) != b';' {
            return None;
        }
        self.pos += 3 + length;
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        self.table.borrow().cells.get(index)?.clone()
    }

    fn back_reference(&mut self) -> Result<Option<Cell>> {
        let Some(cell) = self.referred() else {
            return Ok(None);
        };
        self.table.borrow_mut().referenced.insert(Rc::as_ptr(&cell) as usize);
        Ok(Some(cell))
    }

    /// The text between `pos + 2` and the next `;`.
    fn until_semicolon(&self) -> Option<&[u8]> {
        if self.at(self.pos + 1) != b':' {
            return None;
        }
        let rest = self.data.get(self.pos + 2..)?;
        let end = rest.iter().position(|&b| b == b';')?;
        Some(&rest[..end])
    }

    fn value_into(&mut self, cell: &Cell) -> Result<bool> {
        match self.at(self.pos) {
            b'r' => {
                let Some(target) = self.referred() else {
                    return Ok(false);
                };
                let value = target.borrow().clone();
                if Rc::ptr_eq(&target, cell) || !matches!(value, Value::Object(_)) {
                    return Ok(false);
                }
                cell.replace(value);
            }
            b'N' if self.at(self.pos + 1) == b';' => self.pos += 2,
            b'b' => match self.until_semicolon() {
                Some(flag @ (b"0" | b"1")) => {
                    let flag = flag == b"1";
                    cell.replace(Value::Bool(flag));
                    self.pos += 4;
                }
                _ => return Ok(false),
            },
            b'i' => {
                let Some(text) = self.until_semicolon().filter(|t| is_integer(t)) else {
                    return Ok(false);
                };
                let length = text.len();
                let text = String::from_utf8_lossy(text).into_owned();
                self.pos += 3 + length;
                let number = match text.parse::<i64>() {
                    Ok(number) => number,
                    Err(_) => {
                        self.interp.warning(format!("{}: Numerical result out of range", self.at))?;
                        if text.starts_with('-') { i64::MIN } else { i64::MAX }
                    }
                };
                cell.replace(Value::Int(number));
            }
            b'd' => {
                let Some((number, length)) =
                    self.until_semicolon().and_then(|t| Some((parse_float(t)?, t.len())))
                else {
                    return Ok(false);
                };
                self.pos += 3 + length;
                cell.replace(Value::Float(number));
            }
            b's' | b'S' => {
                let escaped = self.at(self.pos) == b'S';
                let Some(string) = self.string(escaped) else {
                    return Ok(false);
                };
                if escaped {
                    self.interp.deprecated(format!("{}: Unserializing the 'S' format is deprecated", self.at))?;
                }
                cell.replace(Value::str(string));
            }
            b'a' => return self.array(cell),
            b'O' | b'C' => return self.object(cell),
            b'E' => return self.enum_case(cell),
            b'}' => {
                self.interp.warning(format!("{}: Unexpected end of serialized data", self.at))?;
                return Ok(false);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Reads `X:len:"` and returns the length, leaving `pos` unchanged.
    /// The second number is where the text starts.
    pub(super) fn length_and_quote(&self) -> Option<(usize, usize)> {
        if self.at(self.pos + 1) != b':' {
            return None;
        }
        let (length, count) = digits(self.data.get(self.pos + 2..)?);
        let quote = self.pos + 2 + count;
        if count == 0 || self.at(quote) != b':' || self.at(quote + 1) != b'"' {
            return None;
        }
        Some((usize::try_from(length).unwrap_or(usize::MAX), quote + 2))
    }

    /// Reads `s:len:"...";`, or `S:` where `\xx` is a byte in hex.
    fn string(&mut self, escaped: bool) -> Option<Vec<u8>> {
        let (length, mut at) = self.length_and_quote()?;
        if self.remaining(at) < length {
            self.pos += 2;
            return None;
        }
        let mut string = Vec::new();
        if escaped {
            for _ in 0..length {
                let mut byte = *self.data.get(at)?;
                if byte == b'\\' {
                    let hex = self.data.get(at + 1..at + 3)?;
                    if !hex.iter().all(u8::is_ascii_hexdigit) {
                        return None;
                    }
                    byte = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
                    at += 2;
                }
                string.push(byte);
                at += 1;
            }
        } else {
            string.extend_from_slice(&self.data[at..at + length]);
            at += length;
        }
        if self.at(at) != b'"' {
            self.pos = at;
            return None;
        }
        if self.at(at + 1) != b';' {
            self.pos = at + 1;
            return None;
        }
        self.pos = at + 2;
        Some(string)
    }

    /// An array key or property name: an int or a string. These take no number.
    pub(super) fn key(&mut self) -> Result<Option<Value>> {
        match self.at(self.pos) {
            b'i' | b's' | b'S' | b'N' | b'b' | b'd' => {
                let cell = Value::Null.cell();
                if !self.value_into(&cell)? {
                    return Ok(None);
                }
                let key = cell.take();
                Ok(matches!(key, Value::Int(_) | Value::String(_)).then_some(key))
            }
            b'}' => {
                self.interp.warning(format!("{}: Unexpected end of serialized data", self.at))?;
                Ok(None)
            }
            // PHP reads these tokens before it rejects them as keys.
            b'r' | b'R' => {
                self.referred();
                Ok(None)
            }
            b'a' => {
                self.array_header();
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Counts one level of nesting against `max_depth`.
    pub(super) fn enter(&mut self) -> Result<bool> {
        let (max_depth, depth) = {
            let table = self.table.borrow();
            (table.max_depth, table.depth)
        };
        self.interp.check_nesting(usize::try_from(depth).unwrap_or(0), 300)?;
        if max_depth > 0 && depth >= max_depth {
            self.interp.warning(format!(
                "{}: Maximum depth of {max_depth} exceeded. The depth limit can be changed \
                 using the max_depth unserialize() option or the unserialize_max_depth ini setting",
                self.at
            ))?;
            return Ok(false);
        }
        self.table.borrow_mut().depth += 1;
        Ok(true)
    }

    pub(super) fn leave(&mut self) {
        self.table.borrow_mut().depth -= 1;
    }

    /// An element or property value must be followed by another one only after
    /// `;` or `}`.
    pub(super) fn ends_well(&mut self, more: bool) -> bool {
        if more && !matches!(self.at(self.pos - 1), b';' | b'}') {
            self.pos -= 1;
            return false;
        }
        true
    }

    /// The count and `:{` after `a:` or a class name; `pos` is at the count.
    pub(super) fn element_count(&mut self) -> Option<usize> {
        let negative = self.at(self.pos) == b'-';
        let sign = usize::from(matches!(self.at(self.pos), b'-' | b'+'));
        let (count, length) = digits(self.data.get(self.pos + sign..)?);
        self.pos += sign + length;
        // Each element takes at least two bytes.
        let count = usize::try_from(count).ok()?;
        if (negative && count != 0) || count > self.remaining(self.pos) / 2 {
            return None;
        }
        if self.at(self.pos) != b':' {
            return None;
        }
        if self.at(self.pos + 1) != b'{' {
            self.pos += 1;
            return None;
        }
        self.pos += 2;
        Some(count)
    }

    pub(super) fn closing_brace(&mut self) -> bool {
        if self.pos < self.data.len() && self.at(self.pos) == b'}' {
            self.pos += 1;
            return true;
        }
        false
    }

    /// Steps over `a:count:{` and returns the digits of the count; `pos` stays
    /// if the text is not of that shape.
    fn array_header(&mut self) -> Option<Vec<u8>> {
        if self.at(self.pos + 1) != b':' {
            return None;
        }
        let data = self.data;
        let start = self.pos + 2;
        let (_, length) = digits(data.get(start..)?);
        if length == 0 || self.at(start + length) != b':' || self.at(start + length + 1) != b'{' {
            return None;
        }
        self.pos = start + length + 2;
        Some(data[start..start + length].to_vec())
    }

    fn array(&mut self, cell: &Cell) -> Result<bool> {
        let Some(text) = self.array_header() else {
            return Ok(false);
        };
        let count = self.checked_count(&text)?;
        // Each element takes at least two bytes.
        let Some(count) = count.filter(|&c| c <= self.remaining(self.pos) / 2) else {
            return Ok(false);
        };
        // PHP makes room for all of them now, 16 bytes each.
        self.interp.check_allocation(count.saturating_mul(16))?;
        cell.replace(Value::array(Array::new()));
        if count == 0 {
            return Ok(self.closing_brace());
        }
        Ok(self.elements(count, cell)? && self.closing_brace())
    }

    /// The number written by `text`, with PHP's warning if it does not fit.
    pub(super) fn checked_count(&mut self, text: &[u8]) -> Result<Option<usize>> {
        let count = std::str::from_utf8(text).ok().and_then(|t| t.parse::<i64>().ok());
        if count.is_none() {
            self.interp.warning(format!("{}: Numerical result out of range", self.at))?;
        }
        Ok(count.and_then(|c| usize::try_from(c).ok()))
    }

    /// Reads `count` pairs into the array in `cell`.
    pub(super) fn elements(&mut self, count: usize, cell: &Cell) -> Result<bool> {
        if !self.enter()? {
            return Ok(false);
        }
        let mut complete = true;
        for index in 0..count {
            let Some(key) = self.key()? else {
                complete = false;
                break;
            };
            let key = match key {
                Value::String(s) => Key::from_str_value(&s),
                Value::Int(i) => Key::Int(i),
                _ => unreachable!("keys are ints or strings"),
            };
            let old = match &*cell.borrow() {
                Value::Array(array) => element_cell(array, &key),
                _ => None,
            };
            let Some(element) = self.value_replacing(old)? else {
                complete = false;
                break;
            };
            if let Value::Array(array) = &mut *cell.borrow_mut() {
                Rc::make_mut(array).set_slot(key, blitz_runtime::Slot::Ref(element));
            }
            if !self.ends_well(index + 1 < count) {
                complete = false;
                break;
            }
        }
        self.leave();
        Ok(complete)
    }

    /// Reads the value for a place that holds `old` already. PHP reads into
    /// the same place, so `R:` to an earlier number of it means the new
    /// value. An `R:` in the place itself takes the place over, and one back
    /// to the place is refused.
    pub(super) fn value_replacing(&mut self, old: Option<Cell>) -> Result<Option<Cell>> {
        let Some(old) = old else {
            return self.value();
        };
        // A place that already refers elsewhere is let go of instead.
        let shared = self.table.borrow().referenced.contains(&(Rc::as_ptr(&old) as usize));
        if self.pos < self.data.len() && self.at(self.pos) != b'R' && !shared {
            self.table.borrow_mut().cells.push(Some(old.clone()));
            old.replace(Value::Null);
            return Ok(self.value_into(&old)?.then_some(old));
        }
        let value = self.value()?;
        let Some(new) = &value else {
            return Ok(value);
        };
        if Rc::ptr_eq(&old, new) {
            return Ok(None);
        }
        for cell in self.table.borrow_mut().cells.iter_mut().flatten() {
            if Rc::ptr_eq(cell, &old) {
                *cell = new.clone();
            }
        }
        Ok(value)
    }

    pub(super) fn delay(&mut self, call: Delayed) {
        self.table.borrow_mut().delayed.push(call);
    }
}
