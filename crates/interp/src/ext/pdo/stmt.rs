//! The methods of `PDOStatement` and `PDORow`.
//
// A close port of `ext/pdo/pdo_stmt.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Marcus Boerger, Sterling Hughes.

use super::driver::{Param, Statement, PARAM_STR};
use super::params::ParamKey;
use super::{add_method, dbh, throw, value_list, Column, Dbh, ErrorTarget, ATTR_EMULATE_PREPARES, NO_ERROR};
use crate::builtin::{Args, Builtin};
use crate::call::callable::Target;
use crate::call::{Passed, PassedValue};
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::WeakObject;
use blitz_runtime::{convert, Array, Cell, Key, Object, Str, Value};
use indexmap::IndexMap;
use std::cell::{Cell as Flag, RefCell};
use std::rc::Rc;

pub const FETCH_DEFAULT: i64 = 0;
pub const FETCH_LAZY: i64 = 1;
pub const FETCH_ASSOC: i64 = 2;
pub const FETCH_NUM: i64 = 3;
pub const FETCH_BOTH: i64 = 4;
pub const FETCH_OBJ: i64 = 5;
pub const FETCH_BOUND: i64 = 6;
pub const FETCH_COLUMN: i64 = 7;
pub const FETCH_CLASS: i64 = 8;
pub const FETCH_INTO: i64 = 9;
pub const FETCH_FUNC: i64 = 10;
pub const FETCH_NAMED: i64 = 11;
pub const FETCH_KEY_PAIR: i64 = 12;
/// The bits of a fetch mode above the mode itself.
pub const FETCH_FLAGS: i64 = !0xf;
pub const FETCH_GROUP: i64 = 32;
pub const FETCH_UNIQUE: i64 = 64;
pub const FETCH_CLASSTYPE: i64 = 128;
pub const FETCH_PROPS_LATE: i64 = 256;
pub const FETCH_SERIALIZE: i64 = 512;
const FIRST_INVALID_FLAG: i64 = 1024;

/// What the chosen fetch mode needs.
#[derive(Default, Clone)]
pub struct FetchSettings {
    pub column: i64,
    pub class: Option<Rc<Class>>,
    pub arguments: Option<Rc<Array>>,
    pub into: Option<Object>,
    pub function: Option<Target>,
}

/// What a `PDOStatement` object holds.
pub struct Stmt {
    pub dbh: Rc<Dbh>,
    /// Keeps the `PDO` object alive.
    connection_object: RefCell<Option<Object>>,
    pub driver: Box<dyn Statement>,
    pub query: Str,
    error_code: RefCell<String>,
    pub executed: Flag<bool>,
    pub incomplete: Flag<bool>,
    pub column_count: Flag<usize>,
    pub columns: RefCell<Option<Rc<Vec<Column>>>>,
    pub params: RefCell<IndexMap<ParamKey, Param>>,
    pub columns_bound: RefCell<IndexMap<ParamKey, Param>>,
    pub default_fetch: Flag<i64>,
    pub settings: RefCell<FetchSettings>,
    pub in_fetch: Flag<bool>,
    pub binding: Flag<bool>,
    lazy: RefCell<Option<WeakObject>>,
}

impl Stmt {
    pub fn new(dbh: Rc<Dbh>, connection_object: Option<Object>, query: Str, driver: Box<dyn Statement>) -> Stmt {
        Stmt {
            default_fetch: Flag::new(dbh.default_fetch.get()),
            dbh,
            connection_object: RefCell::new(connection_object),
            driver,
            query,
            error_code: RefCell::new(String::new()),
            executed: Flag::new(false),
            incomplete: Flag::new(false),
            column_count: Flag::new(0),
            columns: RefCell::new(None),
            params: RefCell::default(),
            columns_bound: RefCell::default(),
            settings: RefCell::default(),
            in_fetch: Flag::new(false),
            binding: Flag::new(false),
            lazy: RefCell::new(None),
        }
    }

    pub fn target(&self) -> ErrorTarget<'_> {
        ErrorTarget { dbh: &self.dbh, statement: Some(&self.error_code) }
    }

    pub fn state(&self) -> String {
        self.error_code.borrow().clone()
    }

    pub fn set_state(&self, state: &str) {
        *self.error_code.borrow_mut() = state.to_string();
    }

    pub fn clear_error(&self) {
        self.set_state(NO_ERROR);
    }

    pub fn report(&self, interp: &Interp, function: &str) -> Result<()> {
        self.target().report(interp, function)
    }

    pub fn release_connection_object(&self) -> Option<Object> {
        self.connection_object.borrow_mut().take()
    }

    pub fn described(&self) -> Option<Rc<Vec<Column>>> {
        self.columns.borrow().clone()
    }

    /// Runs the statement with what is bound; false after reporting.
    pub fn run(&self, interp: &Interp, function: &str) -> Result<bool> {
        if let Err(fail) = self.driver.execute(interp) {
            self.target().fail(interp, function, fail)?;
            return Ok(false);
        }
        self.executed_now();
        Ok(true)
    }

    /// Executes, leaving what the driver refused for the caller to report.
    /// Executes, leaving what the driver refused for the caller to report.
    pub fn run_unreported(&self, interp: &Interp, function: &str) -> Result<bool> {
        if let Err(fail) = self.driver.execute(interp) {
            self.target().keep(interp, function, fail)?;
            return Ok(false);
        }
        self.executed_now();
        Ok(true)
    }

    fn executed_now(&self) {
        self.incomplete.set(false);
        self.update_column_count();
        if !self.executed.get() {
            if self.columns.borrow().is_none() {
                self.describe();
            }
            self.executed.set(true);
        }
    }

    fn close_cursor(&self, interp: &Interp, function: &str) -> Result<bool> {
        match self.driver.close_cursor(interp) {
            Ok(()) => Ok(true),
            Err(fail) => {
                self.target().fail(interp, function, fail)?;
                Ok(false)
            }
        }
    }

    /// The `PDORow` of this statement, one while it is alive.
    pub fn lazy_row(self: &Rc<Self>, interp: &Interp, this: &Object) -> Result<Value> {
        if let Some(row) = self.lazy.borrow().as_ref().and_then(WeakObject::upgrade) {
            return Ok(Value::Object(row));
        }
        let row = interp.new_internal_object(b"PDORow")?;
        row.set_internal(Rc::new(Row { statement: this.clone() }));
        *self.lazy.borrow_mut() = Some(row.downgrade());
        Ok(Value::Object(row))
    }

    /// Checks a fetch mode given as argument `number` of `function`.
    fn verify_mode(&self, interp: &Interp, function: &str, default: i64, mode: i64, number: usize, all: bool) -> Result<()> {
        let name = if function.ends_with("query") { "fetchMode" } else { "mode" };
        let refuse = |message: &str| {
            Err(interp.value_error(format!("{function}(): Argument #{number} (${name}) {message}")))
        };
        if !(0..FIRST_INVALID_FLAG).contains(&mode) {
            return refuse("must be a bitmask of PDO::FETCH_* constants");
        }
        let (mut flags, mut how) = (mode & FETCH_FLAGS, mode & !FETCH_FLAGS);
        if how == FETCH_DEFAULT {
            flags = default & FETCH_FLAGS;
            how = default & !FETCH_FLAGS;
        }
        if flags & (FETCH_CLASSTYPE | FETCH_PROPS_LATE | FETCH_SERIALIZE) != 0 && how != FETCH_CLASS {
            return refuse(
                "cannot use PDO::FETCH_CLASSTYPE, PDO::FETCH_PROPS_LATE, or PDO::FETCH_SERIALIZE fetch flags with a \
                 fetch mode other than PDO::FETCH_CLASS",
            );
        }
        if flags & FETCH_SERIALIZE != 0 {
            interp.deprecated(format!("{function}(): The PDO::FETCH_SERIALIZE mode is deprecated"))?;
        }
        match how {
            FETCH_FUNC if !all => refuse("PDO::FETCH_FUNC can only be used with PDOStatement::fetchAll()"),
            FETCH_LAZY if all => refuse("PDO::FETCH_LAZY cannot be used with PDOStatement::fetchAll()"),
            FETCH_INTO if all => refuse("PDO::FETCH_INTO cannot be used with PDOStatement::fetchAll()"),
            FETCH_LAZY..=FETCH_KEY_PAIR => Ok(()),
            _ => refuse("must be a bitmask of PDO::FETCH_* constants"),
        }
    }

    /// `setFetchMode`: `mode` was argument `number`, `args` follow it.
    pub fn setup_fetch_mode(
        &self,
        interp: &Interp,
        function: &str,
        mode: i64,
        number: usize,
        args: &[Value],
    ) -> Result<bool> {
        self.verify_mode(interp, function, self.dbh.default_fetch.get(), mode, number, false)?;
        let flags = mode & FETCH_FLAGS;
        let how = mode & !FETCH_FLAGS;
        let total = number + args.len();
        let count_error = |word: &str, expected: usize| {
            Err(interp.argument_count_error(format!(
                "{function}() expects {word} {expected} arguments for the fetch mode provided, {total} given"
            )))
        };
        let type_error = |position: usize, expected: &str, given: &Value| {
            Err(interp.type_error(format!(
                "{function}(): Argument #{position} must be of type {expected}, {} given",
                given.type_name()
            )))
        };
        let mut settings = FetchSettings::default();
        match how {
            FETCH_DEFAULT | FETCH_LAZY | FETCH_ASSOC | FETCH_NUM | FETCH_BOTH | FETCH_OBJ | FETCH_BOUND
            | FETCH_NAMED | FETCH_KEY_PAIR => {
                if !args.is_empty() {
                    return count_error("exactly", number);
                }
            }
            FETCH_COLUMN => {
                if args.len() != 1 {
                    return count_error("exactly", number + 1);
                }
                let Value::Int(column) = args[0] else {
                    return type_error(number + 1, "int", &args[0]);
                };
                if column < 0 {
                    let message = format!("{function}(): Argument #{} must be greater than or equal to 0", number + 1);
                    return Err(interp.value_error(message));
                }
                settings.column = column;
            }
            FETCH_CLASS if flags & FETCH_CLASSTYPE != 0 => {
                if !args.is_empty() {
                    return count_error("exactly", number);
                }
            }
            FETCH_CLASS => {
                if args.is_empty() {
                    return count_error("at least", number + 1);
                }
                if args.len() > 2 {
                    return count_error("at most", number + 2);
                }
                let Value::String(name) = &args[0] else {
                    return type_error(number + 1, "string", &args[0]);
                };
                let Some(class) = interp.autoload_class(name)? else {
                    let message = format!("{function}(): Argument #{} must be a valid class", number + 1);
                    return Err(interp.type_error(message));
                };
                match args.get(1) {
                    None | Some(Value::Null) => {}
                    Some(Value::Array(arguments)) => {
                        if !arguments.is_empty() {
                            if class.method(b"__construct").is_none() {
                                return Err(interp.value_error(format!(
                                    "{function}(): Argument #{} must be empty when class provided in argument #{} \
                                     ($class) does not have a constructor",
                                    number + 2,
                                    number + 1
                                )));
                            }
                            settings.arguments = Some(arguments.clone());
                        }
                    }
                    Some(other) => return type_error(number + 2, "?array", other),
                }
                settings.class = Some(class);
            }
            FETCH_INTO => {
                if args.len() != 1 {
                    return count_error("exactly", number + 1);
                }
                let Value::Object(into) = &args[0] else {
                    return type_error(number + 1, "object", &args[0]);
                };
                settings.into = Some(into.clone());
            }
            _ => {
                let message =
                    format!("{function}(): Argument #{number} must be one of the PDO::FETCH_* constants");
                return Err(interp.value_error(message));
            }
        }
        let old = self.settings.replace(settings);
        drop(old);
        self.default_fetch.set(if how == FETCH_DEFAULT { self.dbh.default_fetch.get() } else { mode });
        Ok(true)
    }
}

/// Constructor arguments as a PHP call passes them: string keys are names.
pub fn passed_arguments(interp: &Interp, list: &Array) -> Result<Vec<Passed>> {
    let mut arguments: Vec<Passed> = Vec::new();
    for (key, slot) in list.iter() {
        let mut passed = Passed::value(slot.get());
        if let Some(cell) = slot.shared_cell() {
            passed.value = PassedValue::Ref(cell.clone());
        }
        if let Key::Str(name) = key {
            passed.name = Some(name.clone());
        } else if arguments.last().is_some_and(|last| last.name.is_some()) {
            return Err(interp.error("Cannot use positional argument after named argument"));
        }
        arguments.push(passed);
    }
    Ok(arguments)
}

const BIND: &str = "param:string|int:;var:mixed:r;type:int:o;maxLength:int:o;driverOptions:mixed:o";

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_method(table, "PDOStatement::execute", "params:?array:o", 0, execute);
    add_method(table, "PDOStatement::fetch", "mode:int:o;cursorOrientation:int:o;cursorOffset:int:o", 0, fetch);
    add_method(table, "PDOStatement::fetchObject", "class:?string:o;constructorArgs:array:o", 0, fetch_object);
    add_method(table, "PDOStatement::fetchColumn", "column:int:o", 0, fetch_column);
    add_method(table, "PDOStatement::fetchAll", "mode:int:o;args:mixed:v", 0, fetch_all);
    add_method(table, "PDOStatement::bindValue", "param:string|int:;value:mixed:;type:int:o", 2, bind_value);
    add_method(table, "PDOStatement::bindParam", BIND, 2, bind_param);
    add_method(table, "PDOStatement::bindColumn", &BIND.replace("param:", "column:"), 2, bind_column);
    add_method(table, "PDOStatement::rowCount", "", 0, row_count);
    add_method(table, "PDOStatement::errorCode", "", 0, error_code);
    add_method(table, "PDOStatement::errorInfo", "", 0, error_info);
    add_method(table, "PDOStatement::setAttribute", "attribute:int:;value:mixed:", 2, set_attribute);
    add_method(table, "PDOStatement::getAttribute", "name:int:", 1, get_attribute);
    add_method(table, "PDOStatement::columnCount", "", 0, column_count);
    add_method(table, "PDOStatement::getColumnMeta", "column:int:", 1, column_meta);
    add_method(table, "PDOStatement::setFetchMode", "mode:int:;args:mixed:v", 1, set_fetch_mode);
    add_method(table, "PDOStatement::nextRowset", "", 0, next_rowset);
    add_method(table, "PDOStatement::closeCursor", "", 0, close_cursor);
    add_method(table, "PDOStatement::debugDumpParams", "", 0, debug_dump_params);
    add_method(table, "PDOStatement::__row", "", 0, iteration_row);
    add_method(table, "PDORow::__get", "name:string:", 1, row_get);
    add_method(table, "PDORow::__isset", "name:string:", 1, row_isset);
    add_method(table, "PDORow::offsetGet", "offset:mixed:", 1, row_offset_get);
    add_method(table, "PDORow::offsetExists", "offset:mixed:", 1, row_offset_exists);
    add_method(table, "PDORow::__debugInfo", "", 0, row_debug_info);
}

fn statement(interp: &Interp, args: &Args) -> Result<(Object, Rc<Stmt>)> {
    let object = args.this.clone().ok_or_else(|| interp.error("PDOStatement object is uninitialized"))?;
    match object.internal::<Stmt>() {
        Some(statement) => Ok((object, statement)),
        None => Err(interp.error(format!(
            "{} object is uninitialized",
            String::from_utf8_lossy(&object.class_name())
        ))),
    }
}

fn execute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    let function = args.function.name.clone();
    stmt.check_not_binding(interp)?;
    if stmt.executed.get() {
        // A failure to reset shows again when the statement runs.
        let _ = stmt.driver.close_cursor(interp);
    }
    stmt.incomplete.set(true);
    stmt.clear_error();
    if args.non_null(0).is_some() {
        let old = std::mem::take(&mut *stmt.params.borrow_mut());
        drop(old);
        for (key, slot) in args.array(0).iter() {
            let (number, name) = match key {
                Key::Str(name) => (-1, Some(name.to_vec())),
                Key::Int(number) => (*number, None),
            };
            let param = Param { number, name, value: slot.get().cell(), kind: PARAM_STR, max_length: 0, driver_options: Value::Null };
            if !stmt.register(interp, &function, param, 0, true)? {
                return Ok(Value::Bool(false));
            }
        }
    }
    if !stmt.bind_all(interp, &function)? {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(stmt.run(interp, &function)?))
}

fn fetch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, stmt) = statement(interp, args)?;
    let function = args.function.name.clone();
    let mode = args.int_or(0, FETCH_DEFAULT);
    let (orientation, offset) = (args.int(1), args.int(2));
    stmt.clear_error();
    stmt.verify_mode(interp, &function, stmt.default_fetch.get(), mode, 1, false)?;
    if mode & !FETCH_FLAGS == FETCH_KEY_PAIR {
        let mut row = Array::new();
        if !stmt.fetch_key_pair(interp, &function, orientation, offset, &mut row)? {
            stmt.report(interp, &function)?;
            return Ok(Value::Bool(false));
        }
        return Ok(Value::array(row));
    }
    match stmt.fetch_row(interp, &function, &this, mode, orientation, offset, None)? {
        Some(row) => Ok(row),
        None => {
            stmt.report(interp, &function)?;
            Ok(Value::Bool(false))
        }
    }
}

fn fetch_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, stmt) = statement(interp, args)?;
    let function = args.function.name.clone();
    stmt.clear_error();
    let class = match args.non_null(0) {
        Some(_) => match interp.autoload_class(&args.str(0))? {
            Some(class) => class,
            None => {
                return Err(interp.type_error(format!(
                    "{function}(): Argument #1 ($class) must be a valid class name or null, \"{}\" given",
                    String::from_utf8_lossy(&args.str(0))
                )));
            }
        },
        None => interp.require_class(b"stdClass")?,
    };
    let arguments = args.array(1);
    if !arguments.is_empty() && class.method(b"__construct").is_none() {
        return Err(interp.value_error(format!(
            "{function}(): Argument #2 ($constructorArgs) must be empty when class provided in argument #1 ($class) \
             does not have a constructor"
        )));
    }
    let old = stmt.settings.borrow().clone();
    {
        let mut settings = stmt.settings.borrow_mut();
        settings.class = Some(class);
        settings.arguments = Some(arguments);
    }
    let row = stmt.fetch_row(interp, &function, &this, FETCH_CLASS, 0, 0, None);
    let used = stmt.settings.replace(old);
    drop(used);
    match row? {
        Some(row) => Ok(row),
        None => {
            stmt.report(interp, &function)?;
            Ok(Value::Bool(false))
        }
    }
}

fn fetch_column(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    stmt.clear_error();
    if !stmt.advance(interp, 0, 0)? {
        stmt.report(interp, &args.function.name)?;
        return Ok(Value::Bool(false));
    }
    stmt.value(interp, args.int(0), None)
}

fn fetch_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, stmt) = statement(interp, args)?;
    let function = args.function.name.clone();
    let mut mode = args.int_or(0, FETCH_DEFAULT);
    let rest = args.rest(1);
    let second = rest.first().filter(|v| !v.is_null()).cloned();
    stmt.verify_mode(interp, &function, stmt.default_fetch.get(), mode, 1, true)?;
    let mut how = mode & !FETCH_FLAGS;
    let mut flags = mode & FETCH_FLAGS;
    let old = stmt.settings.borrow().clone();
    let given = args.len().max(1);
    match how {
        FETCH_CLASS => {
            let class = match &second {
                Some(Value::String(name)) => match interp.autoload_class(name)? {
                    Some(class) => class,
                    None => {
                        let message = format!("{function}(): Argument #2 must be a valid class");
                        return Err(interp.type_error(message));
                    }
                },
                Some(other) => {
                    return Err(interp.type_error(format!(
                        "{function}(): Argument #2 must be of type string, {} given",
                        other.type_name()
                    )));
                }
                None => interp.require_class(b"stdClass")?,
            };
            if let Some(Value::Array(arguments)) = rest.get(1)
                && !arguments.is_empty()
            {
                if class.method(b"__construct").is_none() {
                    return Err(interp.value_error(format!(
                        "{function}(): Argument #3 must be empty when class provided in argument #2 ($class) does not \
                         have a constructor"
                    )));
                }
                stmt.settings.borrow_mut().arguments = Some(arguments.clone());
            }
            stmt.settings.borrow_mut().class = Some(class);
        }
        FETCH_FUNC => {
            if given != 2 {
                return Err(interp.argument_count_error(format!(
                    "{function}() expects exactly 2 argument for PDO::FETCH_FUNC, {given} given"
                )));
            }
            let Some(callable) = &second else {
                let message = format!("{function}(): Argument #2 must be a callable, null given");
                return Err(interp.type_error(message));
            };
            interp.report_relative_callable(callable)?;
            match interp.resolve_callable(callable)? {
                Ok(target) => stmt.settings.borrow_mut().function = Some(target),
                Err(reason) => {
                    return Err(interp.type_error(crate::builtin::callback_reason(callable, &reason)));
                }
            }
        }
        FETCH_COLUMN => {
            if given > 2 {
                return Err(interp.argument_count_error(format!(
                    "{function}() expects at most 2 argument for the fetch mode provided, {given} given"
                )));
            }
            let column = match &second {
                Some(Value::Int(column)) if *column >= 0 => *column,
                Some(Value::Int(_)) => {
                    let message = format!("{function}(): Argument #2 must be greater than or equal to 0");
                    return Err(interp.value_error(message));
                }
                Some(other) => {
                    return Err(interp.type_error(format!(
                        "{function}(): Argument #2 must be of type int, {} given",
                        other.type_name()
                    )));
                }
                None if flags & (FETCH_GROUP | FETCH_UNIQUE) != 0 => -1,
                None => 0,
            };
            stmt.settings.borrow_mut().column = column;
        }
        _ => {
            if given > 1 {
                return Err(interp.argument_count_error(format!(
                    "{function}() expects exactly 1 argument for the fetch mode provided, {given} given"
                )));
            }
        }
    }
    if how == FETCH_DEFAULT {
        flags |= stmt.default_fetch.get() & FETCH_FLAGS;
        how = stmt.default_fetch.get() & !FETCH_FLAGS;
        mode = how | flags;
    }
    stmt.clear_error();
    let mut rows = Array::new();
    let result: Result<()> = (|| {
        if how == FETCH_KEY_PAIR {
            while stmt.fetch_key_pair(interp, &function, 0, 0, &mut rows)? {}
        } else if flags & (FETCH_GROUP | FETCH_UNIQUE) != 0 {
            let mut groups: IndexMap<Key, Vec<Value>> = IndexMap::new();
            let mut key = Value::Null;
            while let Some(row) = stmt.fetch_row(interp, &function, &this, mode, 0, 0, Some(&mut key))? {
                let key = match &key {
                    Value::String(text) => Key::from_str_value(text),
                    _ => Key::from_bytes(b""),
                };
                if flags & FETCH_UNIQUE == FETCH_UNIQUE {
                    rows.set(key, row);
                } else {
                    groups.entry(key).or_default().push(row);
                }
            }
            for (key, group) in groups {
                rows.set(key, value_list(group));
            }
        } else {
            while let Some(row) = stmt.fetch_row(interp, &function, &this, mode, 0, 0, None)? {
                rows.push(row);
            }
        }
        Ok(())
    })();
    // The column stays chosen; the class and its arguments do not.
    {
        let mut settings = stmt.settings.borrow_mut();
        settings.class = old.class;
        settings.arguments = old.arguments;
    }
    result?;
    if stmt.state() != NO_ERROR {
        stmt.report(interp, &function)?;
        return Ok(Value::array(Array::new()));
    }
    Ok(Value::array(rows))
}

/// The position or name of a binding, and the value with its type.
fn bound(interp: &Interp, args: &Args, value: Cell, kind: i64) -> Result<Param> {
    let function = &args.function.name;
    let parameter = args.function.params[0].name.clone();
    let (number, name) = match args.get(0) {
        Value::String(name) => {
            if name.is_empty() {
                let message = format!("{function}(): Argument #1 (${parameter}) must not be empty");
                return Err(interp.value_error(message));
            }
            (-1, Some(name.to_vec()))
        }
        other => {
            let number = convert::to_int(&other);
            if number < 1 {
                let message = format!("{function}(): Argument #1 (${parameter}) must be greater than or equal to 1");
                return Err(interp.value_error(message));
            }
            (number - 1, None)
        }
    };
    Ok(Param { number, name, value, kind, max_length: 0, driver_options: args.get(4) })
}

fn bind_value(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    stmt.check_not_binding(interp)?;
    let param = bound(interp, args, args.get(1).cell(), args.int_or(2, PARAM_STR))?;
    Ok(Value::Bool(stmt.register(interp, &args.function.name, param, 0, true)?))
}

fn bind_variable(interp: &Interp, args: &mut Args, is_param: bool) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    stmt.check_not_binding(interp)?;
    let value = args.cell(1);
    let param = bound(interp, args, value, args.int_or(2, PARAM_STR))?;
    Ok(Value::Bool(stmt.register(interp, &args.function.name, param, args.int(3), is_param)?))
}

fn bind_param(interp: &Interp, args: &mut Args) -> Result<Value> {
    bind_variable(interp, args, true)
}

fn bind_column(interp: &Interp, args: &mut Args) -> Result<Value> {
    bind_variable(interp, args, false)
}

fn row_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    Ok(Value::Int(stmt.driver.row_count()))
}

fn error_code(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    let state = stmt.state();
    Ok(if state.is_empty() { Value::Null } else { Value::from(state.as_str()) })
}

fn error_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    Ok(dbh::info_list(&stmt.dbh, &stmt.state()))
}

fn set_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    stmt.clear_error();
    match stmt.driver.set_attribute(interp, args.int(0), &args.get(1)) {
        Ok(true) => Ok(Value::Bool(true)),
        Ok(false) => {
            stmt.report(interp, &args.function.name)?;
            Ok(Value::Bool(false))
        }
        Err(fail) => {
            stmt.target().fail(interp, &args.function.name, fail)?;
            Ok(Value::Bool(false))
        }
    }
}

fn get_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    let attribute = args.int(0);
    stmt.clear_error();
    match stmt.driver.attribute(interp, attribute) {
        Ok(Some(value)) => Ok(value),
        Ok(None) if attribute == ATTR_EMULATE_PREPARES => Ok(Value::Bool(stmt.driver.sent_query().is_some())),
        Ok(None) => {
            let detail = "driver doesn't support getting that attribute";
            stmt.target().raise(interp, &args.function.name, "IM001", Some(detail))?;
            Ok(Value::Bool(false))
        }
        Err(fail) => {
            stmt.target().fail(interp, &args.function.name, fail)?;
            Ok(Value::Bool(false))
        }
    }
}

fn column_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    Ok(Value::Int(stmt.column_count.get() as i64))
}

fn column_meta(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    let function = args.function.name.clone();
    let column = args.int(0);
    if column < 0 {
        let message = format!("{function}(): Argument #1 ($column) must be greater than or equal to 0");
        return Err(interp.value_error(message));
    }
    stmt.clear_error();
    let meta = if stmt.executed.get() || stmt.driver.has_meta_before_execute() {
        stmt.driver.column_meta(interp, column as usize)
    } else {
        Ok(None)
    };
    let mut meta = match meta {
        Ok(Some(meta)) => meta,
        Ok(None) => {
            stmt.report(interp, &function)?;
            return Ok(Value::Bool(false));
        }
        Err(fail) => {
            stmt.target().fail(interp, &function, fail)?;
            return Ok(Value::Bool(false));
        }
    };
    let described = stmt.described();
    let Some(found) = described.as_ref().and_then(|columns| columns.get(column as usize)) else {
        stmt.target().raise(interp, &function, "07009", Some("invalid column index"))?;
        return Ok(Value::Bool(false));
    };
    meta.set_str("name", Value::str(found.name.clone()));
    let (length, precision) = stmt.driver.column_size(column as usize);
    meta.set_str("len", length);
    meta.set_str("precision", precision);
    Ok(Value::array(meta))
}

fn set_fetch_mode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    if stmt.in_fetch.get() {
        return Err(interp.error("Cannot change default fetch mode while fetching"));
    }
    stmt.setup_fetch_mode(interp, &args.function.name, args.int(0), 1, &args.rest(1))?;
    Ok(Value::Bool(true))
}

fn next_rowset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    let function = args.function.name.clone();
    stmt.clear_error();
    stmt.columns.borrow_mut().take();
    match stmt.driver.next_rowset(interp) {
        Ok(Some(true)) => {
            stmt.update_column_count();
            stmt.columns.borrow_mut().take();
            stmt.describe();
            Ok(Value::Bool(true))
        }
        Ok(Some(false)) => {
            stmt.executed.set(false);
            stmt.column_count.set(0);
            stmt.report(interp, &function)?;
            Ok(Value::Bool(false))
        }
        Ok(None) => {
            stmt.describe();
            let detail = "driver does not support multiple rowsets";
            stmt.target().raise(interp, &function, "IM001", Some(detail))?;
            Ok(Value::Bool(false))
        }
        Err(fail) => {
            stmt.target().fail(interp, &function, fail)?;
            Ok(Value::Bool(false))
        }
    }
}

fn close_cursor(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    stmt.check_not_binding(interp)?;
    stmt.clear_error();
    if !stmt.close_cursor(interp, &args.function.name)? {
        return Ok(Value::Bool(false));
    }
    stmt.executed.set(false);
    Ok(Value::Bool(true))
}

fn debug_dump_params(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, stmt) = statement(interp, args)?;
    stmt.dump_params(interp)?;
    Ok(Value::Null)
}

/// The next row in a list of one, or null, for `getIterator`.
fn iteration_row(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, stmt) = statement(interp, args)?;
    let row = stmt.next_for_iteration(interp, "PDOStatement::getIterator", &this)?;
    Ok(row.map_or(Value::Null, |row| value_list([row])))
}

/// What a `PDORow` object holds: its statement's object.
struct Row {
    statement: Object,
}

fn row_statement(interp: &Interp, args: &Args) -> Result<Rc<Stmt>> {
    args.this
        .as_ref()
        .and_then(|this| this.internal::<Row>())
        .and_then(|row| row.statement.internal::<Stmt>())
        .ok_or_else(|| throw(interp, "You may not create a PDORow manually"))
}

/// The column a `PDORow` property or offset names.
fn column_named(stmt: &Stmt, offset: &Value) -> Option<i64> {
    let count = stmt.column_count.get() as i64;
    let number = |i: i64| (0..count).contains(&i).then_some(i);
    match offset {
        Value::Int(i) => number(*i),
        other => {
            let Value::String(name) = other else {
                return None;
            };
            match blitz_runtime::numeric::parse(name) {
                Some(blitz_runtime::numeric::Number::Int(i)) => number(i),
                _ => stmt.described()?.iter().position(|c| c.name == **name).map(|i| i as i64),
            }
        }
    }
}

fn row_value(interp: &Interp, stmt: &Stmt, offset: &Value) -> Result<Value> {
    if matches!(offset, Value::String(name) if name.as_slice() == b"queryString") {
        return Ok(Value::String(stmt.query.clone()));
    }
    match column_named(stmt, offset) {
        Some(column) => stmt.value(interp, column, None),
        None => Ok(Value::Null),
    }
}

fn row_get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let stmt = row_statement(interp, args)?;
    row_value(interp, &stmt, &args.get(0))
}

fn row_isset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let stmt = row_statement(interp, args)?;
    let value = match column_named(&stmt, &args.get(0)) {
        Some(column) => stmt.value(interp, column, None)?,
        None => Value::Null,
    };
    Ok(Value::Bool(!value.is_null()))
}

fn row_offset_get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let stmt = row_statement(interp, args)?;
    row_value(interp, &stmt, &args.get(0))
}

fn row_offset_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let stmt = row_statement(interp, args)?;
    let offset = args.get(0);
    let exists = match column_named(&stmt, &offset) {
        Some(_) if matches!(offset, Value::Int(_)) => true,
        Some(column) => !stmt.value(interp, column, None)?.is_null(),
        None => false,
    };
    Ok(Value::Bool(exists))
}

fn row_debug_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let stmt = row_statement(interp, args)?;
    let mut shown = Array::new();
    shown.set_str("queryString", Value::String(stmt.query.clone()));
    for (index, column) in stmt.described().unwrap_or_default().iter().enumerate() {
        if column.name != b"queryString" {
            let value = stmt.value(interp, index as i64, None)?;
            shown.set(Key::from_bytes(&column.name), value);
        }
    }
    Ok(Value::array(shown))
}
