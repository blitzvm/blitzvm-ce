//! Binding parameters and columns, and `debugDumpParams`.
//
// A close port of `ext/pdo/pdo_stmt.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Marcus Boerger, Sterling Hughes.

use super::driver::{Fail, Param, PARAM_BOOL, PARAM_INT, PARAM_STR};
use super::stmt::Stmt;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Value};

/// What a bound parameter or column is kept under.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum ParamKey {
    Name(Vec<u8>),
    Number(i64),
}

impl Stmt {
    /// Hooks running for the parameters may not change them.
    pub fn check_not_binding(&self, interp: &Interp) -> Result<()> {
        if self.binding.get() {
            return Err(interp.error("Cannot modify a PDOStatement while parameter hooks are running"));
        }
        Ok(())
    }

    /// Keeps a parameter or a column binding; false if it was refused.
    pub fn register(&self, interp: &Interp, function: &str, mut param: Param, max_length: i64, is_param: bool) -> Result<bool> {
        param.max_length = max_length;
        let value = param.value.borrow().clone();
        let converted = match param.base_kind() {
            PARAM_STR if max_length <= 0 && !value.is_null() => Some(Value::String(interp.to_string(&value)?)),
            PARAM_INT if matches!(value, Value::Bool(_)) => Some(Value::Int(convert::to_int(&value))),
            PARAM_BOOL if matches!(value, Value::Int(_)) => Some(Value::Bool(convert::to_bool(&value))),
            _ => None,
        };
        if let Some(converted) = converted {
            let old = param.value.replace(converted);
            drop(old);
        }
        if !is_param
            && let Some(name) = &param.name
            && let Some(columns) = self.described()
        {
            if let Some(index) = columns.iter().position(|c| &c.name == name) {
                param.number = index as i64;
            }
            if param.number == -1 {
                let detail = format!(
                    "Did not find column name '{}' in the defined columns; it will not be bound",
                    String::from_utf8_lossy(name)
                );
                self.target().raise(interp, function, "HY000", Some(&detail))?;
                return Ok(false);
            }
        }
        if is_param
            && let Some(name) = &mut param.name
            && name.first() != Some(&b':')
        {
            name.insert(0, b':');
        }
        if is_param && let Err(fail) = self.driver.register(interp, &mut param) {
            self.target().fail(interp, function, fail)?;
            return Ok(false);
        }
        let key = match &param.name {
            Some(name) => ParamKey::Name(name.clone()),
            None => ParamKey::Number(param.number),
        };
        let mut list = if is_param { self.params.borrow_mut() } else { self.columns_bound.borrow_mut() };
        let mut replaced = Vec::new();
        if param.number >= 0 && param.name.is_some() {
            replaced.extend(list.shift_remove(&ParamKey::Number(param.number)));
        }
        replaced.extend(list.insert(key, param));
        drop(list);
        drop(replaced);
        Ok(true)
    }

    /// Gives every bound parameter to the driver before execution.
    pub fn bind_all(&self, interp: &Interp, function: &str) -> Result<bool> {
        let mut params = std::mem::take(&mut *self.params.borrow_mut());
        self.binding.set(true);
        let mut failed = None;
        for param in params.values_mut() {
            if let Err(fail) = self.driver.bind(interp, param) {
                failed = Some(fail);
                break;
            }
        }
        self.binding.set(false);
        *self.params.borrow_mut() = params;
        match failed {
            None => Ok(true),
            Some(Fail::Raised(unwind)) => Err(unwind),
            Some(fail) => {
                self.target().fail(interp, function, fail)?;
                Ok(false)
            }
        }
    }

    pub fn dump_params(&self, interp: &Interp) -> Result<()> {
        let mut out = format!("SQL: [{}] ", self.query.len()).into_bytes();
        out.extend_from_slice(&self.query);
        out.push(b'\n');
        if let Some(sent) = self.driver.sent_query()
            && sent != *self.query
        {
            out.extend_from_slice(format!("Sent SQL: [{}] ", sent.len()).as_bytes());
            out.extend_from_slice(&sent);
            out.push(b'\n');
        }
        let params = self.params.borrow();
        out.extend_from_slice(format!("Params:  {}\n", params.len()).as_bytes());
        for (key, param) in params.iter() {
            match key {
                ParamKey::Name(name) => {
                    out.extend_from_slice(format!("Key: Name: [{}] ", name.len()).as_bytes());
                    out.extend_from_slice(name);
                    out.push(b'\n');
                }
                ParamKey::Number(number) => {
                    out.extend_from_slice(format!("Key: Position #{number}:\n").as_bytes());
                }
            }
            let name = param.name.as_deref().unwrap_or_default();
            out.extend_from_slice(format!("paramno={}\nname=[{}] \"", param.number, name.len()).as_bytes());
            out.extend_from_slice(name);
            let is_param = 1;
            out.extend_from_slice(format!("\"\nis_param={is_param}\nparam_type={}\n", param.kind).as_bytes());
        }
        drop(params);
        interp.echo(&out)
    }
}
