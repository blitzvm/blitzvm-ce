//! A prepared SQLite statement.
//
// A close port of `ext/pdo_sqlite/sqlite_statement.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong.

use super::host::{self, to_php};
use super::{Database, ATTR_BUSY_STATEMENT, ATTR_EXPLAIN_STATEMENT, ATTR_READONLY_STATEMENT};
use crate::ext::pdo::{self, Fail, Op, Param, Statement};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Value};
use blitz_sqlite as sqlite;
use std::cell::Cell;
use std::rc::Rc;

pub struct SqliteStatement {
    database: Rc<Database>,
    statement: sqlite::Statement,
    executed: Cell<bool>,
    /// The first row was read by the execution and not yet fetched.
    fetched_ahead: Cell<bool>,
    done: Cell<bool>,
    columns: Cell<usize>,
    changed: Cell<i64>,
    /// Set while SQLite works on a row: a function it calls then must not
    /// touch the statement.
    stepping: Cell<bool>,
}

impl SqliteStatement {
    pub fn new(database: Rc<Database>, statement: sqlite::Statement) -> SqliteStatement {
        SqliteStatement {
            database,
            statement,
            executed: Cell::new(false),
            fetched_ahead: Cell::new(false),
            done: Cell::new(false),
            columns: Cell::new(0),
            changed: Cell::new(0),
            stepping: Cell::new(false),
        }
    }

    fn reset(&self, interp: &Interp) -> Op<()> {
        host::run(interp, &self.database, |host| self.statement.reset(host))?;
        Ok(())
    }

    fn step(&self, interp: &Interp) -> Op<sqlite::Step> {
        self.stepping.set(true);
        let step = host::run(interp, &self.database, |host| self.statement.step(host));
        self.stepping.set(false);
        Ok(step?)
    }

    fn not_stepping(&self, interp: &Interp, refused: &str) -> Op<()> {
        match self.stepping.get() {
            true => Err(Fail::Raised(interp.error(format!("Cannot {refused} a PDOStatement while it is executing")))),
            false => Ok(()),
        }
    }

    /// Resets after an error, then keeps what SQLite says about it.
    fn failed(&self, interp: &Interp) -> Fail {
        match self.reset(interp) {
            Ok(()) => self.database.error(),
            Err(fail) => fail,
        }
    }
}

/// The text of a parameter, which the bound variable becomes.
fn text_of(interp: &Interp, param: &Param, value: &Value) -> Op<Vec<u8>> {
    let text = interp.to_string(value)?;
    let old = param.value.replace(Value::String(text.clone()));
    drop(old);
    Ok(text.to_vec())
}

impl Statement for SqliteStatement {
    fn bind(&self, interp: &Interp, param: &mut Param) -> Op<()> {
        self.not_stepping(interp, "execute")?;
        if self.executed.get() && !self.done.get() {
            self.reset(interp)?;
            self.done.set(true);
        }
        if param.number == -1 {
            param.number = self.statement.parameter_index(param.name.as_deref().unwrap_or_default()) - 1;
        }
        let value = param.value.borrow().clone();
        let bound = match param.base_kind() {
            pdo::PARAM_STMT => return Err(Fail::Quiet),
            pdo::PARAM_NULL => sqlite::Value::Null,
            _ if value.is_null() => sqlite::Value::Null,
            pdo::PARAM_INT | pdo::PARAM_BOOL => {
                let number = convert::to_int(&value);
                let old = param.value.replace(Value::Int(number));
                drop(old);
                sqlite::Value::Int(number)
            }
            pdo::PARAM_LOB => {
                let value = match value {
                    Value::Resource(_) => interp.call_value(&Value::str("stream_get_contents"), vec![value])?,
                    other => other,
                };
                sqlite::Value::Blob(text_of(interp, param, &value)?)
            }
            _ => sqlite::Value::Text(text_of(interp, param, &value)?),
        };
        if self.statement.bind(param.number + 1, &bound) { Ok(()) } else { Err(self.database.error()) }
    }

    fn execute(&self, interp: &Interp) -> Op<()> {
        self.not_stepping(interp, "execute")?;
        if self.executed.get() && !self.done.get() {
            self.reset(interp)?;
        }
        self.done.set(false);
        match self.step(interp)? {
            sqlite::Step::Row => {
                self.fetched_ahead.set(true);
                self.columns.set(self.statement.data_count());
            }
            sqlite::Step::Done => {
                self.columns.set(self.statement.column_count());
                self.changed.set(self.database.sqlite.changes());
                self.reset(interp)?;
                self.done.set(true);
            }
            sqlite::Step::Error => return Err(self.failed(interp)),
        }
        self.executed.set(true);
        Ok(())
    }

    fn fetch(&self, interp: &Interp, _orientation: i64, _offset: i64) -> Op<bool> {
        self.not_stepping(interp, "fetch from")?;
        if self.fetched_ahead.replace(false) {
            return Ok(true);
        }
        if self.done.get() {
            return Ok(false);
        }
        match self.step(interp)? {
            sqlite::Step::Row => Ok(true),
            sqlite::Step::Done => {
                self.done.set(true);
                self.reset(interp)?;
                Ok(false)
            }
            sqlite::Step::Error => Err(self.failed(interp)),
        }
    }

    fn column_count(&self) -> usize {
        self.columns.get()
    }

    fn column_name(&self, index: usize) -> Vec<u8> {
        self.statement.column_name(index)
    }

    fn column(&self, _interp: &Interp, index: usize) -> Op<Value> {
        if index >= self.statement.data_count() {
            return Err(self.database.error());
        }
        Ok(to_php(self.statement.column(index)))
    }

    fn row_count(&self) -> i64 {
        self.changed.get()
    }

    fn column_meta(&self, _interp: &Interp, index: usize) -> Op<Option<Array>> {
        if index >= self.statement.column_count() {
            return Err(self.database.error());
        }
        let mut flags = Array::new();
        let (native, kind) = match self.statement.column(index) {
            sqlite::Value::Null => ("null", pdo::PARAM_NULL),
            sqlite::Value::Float(_) => ("double", pdo::PARAM_STR),
            sqlite::Value::Blob(_) => {
                flags.push(Value::from("blob"));
                ("string", pdo::PARAM_STR)
            }
            sqlite::Value::Text(_) => ("string", pdo::PARAM_STR),
            sqlite::Value::Int(_) => ("integer", pdo::PARAM_INT),
        };
        let mut meta = Array::new();
        meta.set_str("native_type", Value::from(native));
        meta.set_str("pdo_type", kind);
        if let Some(declared) = self.statement.column_declared_type(index) {
            meta.set_str("sqlite:decl_type", Value::str(declared));
        }
        if let Some(table) = self.statement.column_table(index) {
            meta.set_str("table", Value::str(table));
        }
        meta.set_str("flags", Value::array(flags));
        Ok(Some(meta))
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        Ok(match attribute {
            ATTR_READONLY_STATEMENT => Some(Value::Bool(self.statement.is_readonly())),
            ATTR_BUSY_STATEMENT => Some(Value::Bool(self.statement.is_busy())),
            ATTR_EXPLAIN_STATEMENT => Some(Value::Int(self.statement.explain_mode())),
            _ => None,
        })
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        if attribute != ATTR_EXPLAIN_STATEMENT {
            return Ok(false);
        }
        let Value::Int(mode) = value else {
            let message = format!("explain mode must be of type int, {} given", value.type_name());
            return Err(Fail::Raised(interp.type_error(message)));
        };
        if !(0..=2).contains(mode) {
            let message = "explain mode must be one of the Pdo\\Sqlite::EXPLAIN_MODE_* constants";
            return Err(Fail::Raised(interp.value_error(message)));
        }
        Ok(host::run(interp, &self.database, |host| self.statement.set_explain_mode(*mode, host))?)
    }

    fn next_rowset(&self, _interp: &Interp) -> Op<Option<bool>> {
        Ok(None)
    }

    fn close_cursor(&self, interp: &Interp) -> Op<()> {
        self.not_stepping(interp, "close the cursor of")?;
        self.reset(interp)
    }
}
