//! Fetching rows in the many forms PDO has.
//
// A close port of `ext/pdo/pdo_stmt.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Marcus Boerger, Sterling Hughes.

use super::driver::{Fail, PARAM_BOOL, PARAM_INT, PARAM_LOB, PARAM_NULL, PARAM_STR};
use super::stmt::{self, Stmt, FETCH_ASSOC, FETCH_BOTH, FETCH_BOUND, FETCH_CLASS, FETCH_CLASSTYPE, FETCH_COLUMN};
use super::stmt::{FETCH_DEFAULT, FETCH_FLAGS, FETCH_FUNC, FETCH_GROUP, FETCH_INTO, FETCH_LAZY, FETCH_NAMED};
use super::stmt::{FETCH_NUM, FETCH_OBJ, FETCH_PROPS_LATE, FETCH_SERIALIZE, FETCH_UNIQUE};
use super::Column;
use crate::call::callable::Target;
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Object, Str, Value};
use std::rc::Rc;

const NULL_EMPTY_STRING: i64 = 1;
const NULL_TO_STRING: i64 = 2;
const CASE_UPPER: i64 = 1;
const CASE_LOWER: i64 = 2;
/// Where a fetched row goes by default.
const ORIENTATION_NEXT: i64 = 0;

impl Stmt {
    /// Reads the column names, once the result's shape is known.
    pub fn describe(&self) {
        let case = self.dbh.case();
        let columns: Vec<Column> = (0..self.column_count.get())
            .map(|index| {
                let mut name = self.driver.column_name(index);
                match case {
                    CASE_UPPER => name.make_ascii_uppercase(),
                    CASE_LOWER => name.make_ascii_lowercase(),
                    _ => {}
                }
                Column { name }
            })
            .collect();
        let mut bound = self.columns_bound.borrow_mut();
        for (index, column) in columns.iter().enumerate() {
            if let Some(param) = bound.values_mut().find(|p| p.name.as_ref() == Some(&column.name)) {
                param.number = index as i64;
            }
        }
        drop(bound);
        *self.columns.borrow_mut() = Some(Rc::new(columns));
    }

    /// The driver's word on how many columns there are now.
    pub fn update_column_count(&self) {
        let count = self.driver.column_count();
        if count != self.column_count.get() {
            self.columns.borrow_mut().take();
            self.column_count.set(count);
        }
    }

    /// Keeps the state of a failed driver call for the caller to report.
    fn keep(&self, fail: Fail) -> Result<()> {
        match fail {
            Fail::Raised(unwind) => Err(unwind),
            Fail::Driver(state) => {
                self.set_state(&state);
                Ok(())
            }
            Fail::Pdo(state, _) => {
                self.set_state(state);
                Ok(())
            }
            Fail::Quiet => Ok(()),
        }
    }

    /// Goes to the next row and fills the bound columns; false when there is
    /// none or the driver failed.
    pub fn advance(&self, interp: &Interp, orientation: i64, offset: i64) -> Result<bool> {
        if !self.executed.get() || self.incomplete.get() {
            return Ok(false);
        }
        match self.driver.fetch(interp, orientation, offset) {
            Ok(true) => {}
            Ok(false) => return Ok(false),
            Err(fail) => {
                self.keep(fail)?;
                return Ok(false);
            }
        }
        if self.columns.borrow().is_none() {
            self.describe();
        }
        let bound: Vec<_> = self.columns_bound.borrow().values().cloned().collect();
        for param in bound {
            if param.number >= 0 {
                let value = self.value(interp, param.number, Some(param.kind))?;
                let old = param.value.replace(value);
                drop(old);
                interp.run_destructors()?;
            }
        }
        Ok(true)
    }

    /// A column of the current row as the settings ask for it.
    pub fn value(&self, interp: &Interp, column: i64, kind: Option<i64>) -> Result<Value> {
        if column < 0 {
            return Err(interp.value_error("Column index must be greater than or equal to 0"));
        }
        if column >= self.column_count.get() as i64 {
            return Err(interp.value_error("Invalid column index"));
        }
        let large = match kind {
            Some(kind) if kind & 0xFFFF == super::PARAM_LOB => self.driver.large_column(interp, column as usize),
            _ => Ok(None),
        };
        let read = large.and_then(|large| match large {
            Some(value) => Ok(value),
            None => self.driver.column(interp, column as usize),
        });
        let mut value = match read {
            Ok(value) => value,
            Err(fail) => {
                self.keep(fail)?;
                Value::Null
            }
        };
        let nulls = self.dbh.oracle_nulls();
        if nulls == NULL_EMPTY_STRING && matches!(&value, Value::String(s) if s.is_empty()) {
            value = Value::Null;
        }
        let kind = if self.dbh.stringifies() { Some(PARAM_STR) } else { kind };
        if let Some(kind) = kind
            && !value.is_null()
        {
            value = match kind & 0x1fff_ffff {
                PARAM_INT => Value::Int(convert::to_int(&value)),
                PARAM_BOOL => Value::Bool(convert::to_bool(&value)),
                PARAM_STR => match value {
                    // What a database without booleans would give.
                    Value::Bool(false) => Value::from("0"),
                    Value::Resource(_) => {
                        interp.call_value(&Value::str("stream_get_contents"), vec![value])?
                    }
                    other => Value::String(interp.to_string(&other)?),
                },
                PARAM_NULL => Value::Null,
                PARAM_LOB => match value {
                    Value::String(data) => crate::ext::standard::file::memory_stream(interp, data.to_vec()),
                    other => other,
                },
                _ => value,
            };
        }
        if nulls == NULL_TO_STRING && value.is_null() {
            value = Value::from("");
        }
        Ok(value)
    }

    /// The next row as `mode` says; with `group`, the first column is taken as
    /// the key of the row's group. None when there is no row or it failed.
    pub fn fetch_row(
        self: &Rc<Self>,
        interp: &Interp,
        function: &str,
        this: &Object,
        mode: i64,
        orientation: i64,
        offset: i64,
        group: Option<&mut Value>,
    ) -> Result<Option<Value>> {
        let mode = if mode == FETCH_DEFAULT { self.default_fetch.get() } else { mode };
        let flags = mode & FETCH_FLAGS;
        let how = mode & !FETCH_FLAGS;
        if !self.advance(interp, orientation, offset)? {
            return Ok(None);
        }
        if how == FETCH_BOUND {
            return Ok(Some(Value::Bool(true)));
        }
        if how == FETCH_LAZY {
            return self.lazy_row(interp, this).map(Some);
        }
        if how == FETCH_COLUMN {
            return self.fetch_single_column(interp, flags, group).map(Some);
        }
        self.in_fetch.set(true);
        let row = self.build_row(interp, function, how, flags, group);
        self.in_fetch.set(false);
        row
    }

    fn fetch_single_column(&self, interp: &Interp, flags: i64, group: Option<&mut Value>) -> Result<Value> {
        let chosen = self.settings.borrow().column;
        let grouped = flags & (FETCH_GROUP | FETCH_UNIQUE) != 0;
        let column = if grouped && chosen == -1 { 1 } else { chosen };
        if column < 0 {
            return Err(interp.value_error("Column index must be greater than or equal to 0"));
        }
        if column >= self.column_count.get() as i64 {
            return Err(interp.value_error("Invalid column index"));
        }
        let value = if flags == FETCH_GROUP && chosen == -1 {
            self.value(interp, 1, None)?
        } else if flags == FETCH_GROUP && column != 0 {
            self.value(interp, 0, None)?
        } else {
            self.value(interp, column, None)?
        };
        if let Some(group) = group {
            let key = if flags == FETCH_GROUP && chosen > 0 { column } else { 0 };
            let key = self.value(interp, key, None)?;
            *group = Value::String(interp.to_string(&key)?);
        }
        Ok(value)
    }

    fn columns(&self) -> Rc<Vec<Column>> {
        self.described().unwrap_or_default()
    }

    fn build_row(
        &self,
        interp: &Interp,
        function: &str,
        how: i64,
        flags: i64,
        group: Option<&mut Value>,
    ) -> Result<Option<Value>> {
        let mut index = 0;
        let count = self.column_count.get();
        let mut row = Array::new();
        let mut object = None;
        let mut class = None;
        match how {
            FETCH_DEFAULT | FETCH_ASSOC | FETCH_BOTH | FETCH_NUM | FETCH_NAMED | FETCH_FUNC => {}
            FETCH_OBJ => object = Some(interp.new_std_class(Array::new())?),
            FETCH_CLASS => {
                let chosen = if flags & FETCH_CLASSTYPE != 0 {
                    let name = self.value(interp, index, None)?;
                    index += 1;
                    // A name that is no string leaves the class that was set.
                    let found = match &name {
                        Value::String(name) => interp.autoload_class(name)?,
                        _ => self.settings.borrow().class.clone(),
                    };
                    match found {
                        Some(found) => found,
                        None => interp.require_class(b"stdClass")?,
                    }
                } else {
                    match self.settings.borrow().class.clone() {
                        Some(class) => class,
                        None => {
                            self.target().raise(interp, function, "HY000", Some("No fetch class specified"))?;
                            return Ok(None);
                        }
                    }
                };
                if flags & FETCH_SERIALIZE != 0 {
                    let serializable = interp.require_class(b"Serializable")?;
                    if !chosen.is_a(serializable.id) {
                        self.target().raise(interp, function, "HY000", Some("cannot unserialize class"))?;
                        return Ok(None);
                    }
                }
                let made = interp.instantiate_row(&chosen)?;
                if flags & FETCH_PROPS_LATE != 0 && flags & FETCH_SERIALIZE == 0 {
                    self.run_fetch_constructor(interp, &made, &chosen)?;
                }
                object = Some(made);
                class = Some(chosen);
            }
            FETCH_INTO => match self.settings.borrow().into.clone() {
                Some(into) => object = Some(into),
                None => {
                    self.target().raise(interp, function, "HY000", Some("No fetch-into object specified."))?;
                    return Ok(None);
                }
            },
            _ => return Ok(None),
        }
        let function_target = if how == FETCH_FUNC {
            match self.settings.borrow().function.clone() {
                Some(target) => Some(target),
                None => {
                    self.target().raise(interp, function, "HY000", Some("No fetch function specified"))?;
                    return Ok(None);
                }
            }
        } else {
            None
        };
        if let Some(group) = group {
            let key = self.value(interp, index, None)?;
            *group = Value::String(interp.to_string(&key)?);
            index += 1;
        }
        if flags & FETCH_SERIALIZE != 0
            && how == FETCH_CLASS
            && let Some(object) = &object
        {
            let text = match self.value(interp, index, None)? {
                Value::String(text) => text,
                _ => Str::default(),
            };
            interp.call_named_method(object, "unserialize", vec![Value::String(text)])?;
            index += 1;
        }
        let columns = self.columns();
        let mut arguments = Vec::new();
        while (index as usize) < count {
            let value = self.value(interp, index, None)?;
            let Some(column) = columns.get(index as usize) else {
                break;
            };
            let key = Key::from_bytes(&column.name);
            match how {
                FETCH_ASSOC => row.set(key, value),
                FETCH_DEFAULT | FETCH_BOTH => {
                    row.set(key, value.clone());
                    if row.get(&Key::Int(index)).is_none() {
                        row.set(Key::Int(index), value);
                    }
                }
                FETCH_NAMED => match row.get(&key) {
                    Some(Value::Array(list)) => {
                        let mut list = (*list).clone();
                        list.push(value);
                        row.set(key, Value::array(list));
                    }
                    Some(first) => row.set(key, Value::array(Array::from_values([first, value]))),
                    None => row.set(key, value),
                },
                FETCH_NUM => {
                    row.push(value);
                }
                FETCH_FUNC => arguments.push(value),
                _ => {
                    if let Some(object) = &object {
                        // Into an object of the caller's, as from global code.
                        let scope = class.as_ref().map(|c| c.id);
                        let scope = if how == FETCH_OBJ { None } else { scope };
                        write_in_scope(interp, object, &column.name, value, scope)?;
                    }
                }
            }
            index += 1;
        }
        if how == FETCH_CLASS
            && flags & (FETCH_PROPS_LATE | FETCH_SERIALIZE) == 0
            && let (Some(object), Some(class)) = (&object, &class)
        {
            self.run_fetch_constructor(interp, object, class)?;
        }
        Ok(Some(match (object, function_target) {
            (Some(object), _) => Value::Object(object),
            (None, Some(target)) => {
                let passed = arguments.into_iter().map(crate::call::Passed::value).collect();
                interp.call_with_values(&target, passed)?
            }
            (None, None) => Value::array(row),
        }))
    }

    fn run_fetch_constructor(&self, interp: &Interp, object: &Object, class: &Rc<Class>) -> Result<()> {
        let Some(constructor) = class.method(b"__construct").cloned() else {
            return Ok(());
        };
        let arguments = self.settings.borrow().arguments.clone();
        let passed = match &arguments {
            Some(list) => stmt::passed_arguments(interp, list)?,
            None => Vec::new(),
        };
        let target = Target::Method { method: constructor, this: Some(object.clone()), static_class: class.id };
        interp.call_with_values(&target, passed)?;
        Ok(())
    }

    /// Adds the next row to `rows` as key and value.
    pub fn fetch_key_pair(&self, interp: &Interp, function: &str, orientation: i64, offset: i64, rows: &mut Array) -> Result<bool> {
        if !self.advance(interp, orientation, offset)? {
            return Ok(false);
        }
        if self.column_count.get() != 2 {
            let detail = "PDO::FETCH_KEY_PAIR fetch mode requires the result set to contain exactly 2 columns.";
            self.target().raise(interp, function, "HY000", Some(detail))?;
            return Ok(false);
        }
        let key = self.value(interp, 0, None)?;
        let value = self.value(interp, 1, None)?;
        let key = match key {
            Value::Int(i) => Key::Int(i),
            other => Key::from_str_value(&interp.to_string(&other)?),
        };
        rows.set(key, value);
        Ok(true)
    }

    /// The next row for `foreach`.
    pub fn next_for_iteration(self: &Rc<Self>, interp: &Interp, function: &str, this: &Object) -> Result<Option<Value>> {
        let row = self.fetch_row(interp, function, this, FETCH_DEFAULT, ORIENTATION_NEXT, 0, None)?;
        if row.is_none() {
            self.report(interp, function)?;
        }
        Ok(row)
    }
}

/// Writes a property as code of the class `scope` would.
fn write_in_scope(interp: &Interp, object: &Object, name: &[u8], value: Value, scope: Option<usize>) -> Result<()> {
    let outer = interp.scope.replace((scope, None, scope));
    let result = interp.write_property(object, &Rc::new(name.to_vec()), value);
    let inner = interp.scope.replace(outer);
    drop(inner);
    result
}
