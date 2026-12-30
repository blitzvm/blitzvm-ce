//! The `SQLite3Stmt` and `SQLite3Result` classes, and the methods of
//! `SQLite3` that make them.
//!
//! Follows `ext/sqlite3/sqlite3.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::database::{this, uninitialised, Database, Open};
use super::host;
use crate::builtin::{Args, Handler};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Cell, Key, Object, Value};
use blitz_sqlite::{self as sqlite, Step};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) const METHODS: &[(&str, Handler)] = &[
    ("bindParam", bind_param),
    ("bindValue", bind_value),
    ("clear", clear),
    ("close", close),
    ("execute", execute),
    ("getSQL", get_sql),
    ("paramCount", param_count),
    ("readOnly", read_only),
    ("reset", reset),
    ("busy", busy),
    ("explain", explain),
    ("setExplain", set_explain),
];

pub(super) const RESULT_METHODS: &[(&str, Handler)] = &[
    ("numColumns", num_columns),
    ("columnName", column_name),
    ("columnType", column_type),
    ("fetchArray", fetch_array),
    ("fetchAll", fetch_all),
    ("reset", result_reset),
    ("finalize", finalize),
];

const ASSOC: i64 = 1;
const NUM: i64 = 2;

const INTEGER: i64 = 1;
const FLOAT: i64 = 2;
const TEXT: i64 = 3;
const BLOB: i64 = 4;
const NULL: i64 = 5;

/// A prepared statement.
pub(super) struct Stmt {
    /// Gone once closed.
    statement: RefCell<Option<Rc<sqlite::Statement>>>,
    /// The `SQLite3` object, which lives as long as its statements.
    owner: Object,
    bound: RefCell<Vec<(Position, Bound)>>,
}

impl Stmt {
    pub fn finalize(&self) {
        let old = self.statement.take();
        drop(old);
    }
}

/// How a parameter was named when it was bound.
#[derive(PartialEq)]
enum Position {
    Name(Vec<u8>),
    Number(i64),
}

#[derive(Clone)]
struct Bound {
    number: i64,
    kind: i64,
    value: Held,
}

#[derive(Clone)]
enum Held {
    /// `bindValue`
    Value(Value),
    /// `bindParam`: the variable as it is when the statement runs.
    Variable(Cell),
}

/// What a `SQLite3Result` object holds.
struct Rows {
    stmt: Object,
    /// Made by `execute` rather than `query`.
    prepared: bool,
}

impl Drop for Rows {
    fn drop(&mut self) {
        let Some(stmt) = self.stmt.internal::<Stmt>() else {
            return;
        };
        let statement = stmt.statement.borrow().clone();
        if let Some(statement) = statement {
            statement.reset(&Quiet);
        }
    }
}

/// The callbacks of a statement that is reset as it goes away.
struct Quiet;

impl sqlite::Host for Quiet {
    fn scalar(&self, _: usize, _: Vec<sqlite::Value>) -> std::result::Result<sqlite::Value, sqlite::Failed> {
        Err(sqlite::Failed)
    }

    fn step(&self, _: usize, _: &mut Option<Box<dyn std::any::Any>>, _: i64, _: Vec<sqlite::Value>) {}

    fn finish(
        &self,
        _: usize,
        _: Option<Box<dyn std::any::Any>>,
        _: i64,
    ) -> std::result::Result<sqlite::Value, sqlite::Failed> {
        Err(sqlite::Failed)
    }

    fn compare(&self, _: usize, _: &[u8], _: &[u8]) -> i32 {
        0
    }

    fn authorize(&self, _: i32, _: [Option<&[u8]>; 4]) -> i32 {
        sqlite::AUTH_OK
    }
}

/// A statement ready for use.
struct Ready {
    stmt: Rc<Stmt>,
    database: Rc<Database>,
    open: Rc<Open>,
    statement: Rc<sqlite::Statement>,
}

impl Ready {
    /// Runs an operation that may call PHP functions.
    fn run<T>(&self, interp: &Interp, function: &str, action: impl FnOnce(&dyn sqlite::Host) -> T) -> (T, Option<Unwind>) {
        host::run(interp, &self.database, &self.open, function, action)
    }

    fn step(&self, interp: &Interp, function: &str) -> (Step, Option<Unwind>) {
        self.run(interp, function, |host| self.statement.step(host))
    }

    fn report(&self, interp: &Interp, function: &str, message: &str, error: &sqlite::Error) -> Result<()> {
        let message = [message.as_bytes(), b": ", &error.message].concat();
        self.database.report(interp, function, error.code, &message)
    }
}

/// The parts of a statement object, or PHP's error naming `class`.
fn ready_stmt(interp: &Interp, object: Option<&Object>, class: &str) -> Result<Ready> {
    let stmt = object.and_then(|o| o.internal::<Stmt>()).ok_or_else(|| uninitialised(interp, class))?;
    let database = Database::of(&stmt.owner);
    let open = database.open(interp).map_err(|_| uninitialised(interp, class))?;
    let statement = stmt.statement.borrow().clone().ok_or_else(|| uninitialised(interp, class))?;
    Ok(Ready { stmt, database, open, statement })
}

fn ready(interp: &Interp, args: &Args) -> Result<Ready> {
    ready_stmt(interp, args.this.as_ref(), "SQLite3")
}

/// Also refuses a statement made from text without one.
fn compiled(interp: &Interp, args: &Args) -> Result<Ready> {
    let ready = ready(interp, args)?;
    if ready.statement.is_empty() {
        return Err(uninitialised(interp, "SQLite3Stmt"));
    }
    Ok(ready)
}

/// A new statement object, or `None` after reporting why there is none.
fn new_stmt(interp: &Interp, args: &Args, owner: &Object, database: &Rc<Database>) -> Result<Option<Object>> {
    let open = database.open(interp)?;
    let sql = args.str(0);
    let object = interp.new_internal_object(b"SQLite3Stmt")?;
    let function = &args.function.name;
    let (prepared, thrown) = host::run(interp, database, &open, function, |host| open.sqlite.prepare(&sql, host));
    let statement = match prepared {
        Ok(statement) => statement,
        Err(error) => {
            refused(interp, database, function, error, thrown)?;
            return Ok(None);
        }
    };
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    let stmt = Rc::new(Stmt {
        statement: RefCell::new(Some(Rc::new(statement))),
        owner: owner.clone(),
        bound: RefCell::default(),
    });
    open.track(&stmt);
    object.set_internal(stmt);
    Ok(Some(object))
}

pub(super) fn prepare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (owner, database) = this(interp, args)?;
    database.open(interp)?;
    if args.str(0).is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(new_stmt(interp, args, &owner, &database)?.map_or(Value::Bool(false), Value::Object))
}

fn new_result(interp: &Interp, stmt: Object, prepared: bool) -> Result<Value> {
    let result = interp.new_internal_object(b"SQLite3Result")?;
    result.set_internal(Rc::new(Rows { stmt, prepared }));
    Ok(Value::Object(result))
}

pub(super) fn query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (owner, database) = this(interp, args)?;
    database.open(interp)?;
    if args.str(0).is_empty() {
        return Ok(Value::Bool(false));
    }
    if args.discarded {
        return run_discarded(interp, args, &database);
    }
    let Some(stmt) = new_stmt(interp, args, &owner, &database)? else {
        return Ok(Value::Bool(false));
    };
    let ready = ready_stmt(interp, Some(&stmt), "SQLite3")?;
    let result = new_result(interp, stmt, false)?;
    let function = &args.function.name;
    let (step, thrown) = ready.step(interp, function);
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    if let Step::Error = step {
        ready.report(interp, function, "Unable to execute statement", &ready.open.sqlite.last_error())?;
        ready.stmt.finalize();
        return Ok(Value::Bool(false));
    }
    ready.statement.reset(&Quiet);
    Ok(result)
}

/// `query` and `querySingle` run all of the text when nothing takes the
/// value, as `exec` does.
fn run_discarded(interp: &Interp, args: &Args, database: &Database) -> Result<Value> {
    let open = database.open(interp)?;
    let sql = args.str(0);
    let function = &args.function.name;
    let (result, thrown) = host::run(interp, database, &open, function, |host| open.sqlite.exec(&sql, host));
    host::complete(interp, database, function, result, thrown)?;
    Ok(Value::Bool(false))
}

/// A statement that could not be prepared, reported.
fn refused(
    interp: &Interp,
    database: &Database,
    function: &str,
    error: sqlite::Error,
    thrown: Option<Unwind>,
) -> Result<()> {
    let message = [b"Unable to prepare statement: ".as_slice(), &error.message].concat();
    host::complete(interp, database, function, Err(sqlite::Error { message, ..error }), thrown)
}

/// The columns of the current row, numbered, named or both.
fn row(statement: &sqlite::Statement, columns: usize, mode: i64) -> Value {
    let mut row = Array::new();
    for index in 0..columns {
        let value = host::to_php(statement.column(index));
        if mode & NUM != 0 {
            row.set(Key::Int(index as i64), value.clone());
        }
        if mode & ASSOC != 0 {
            row.set(Key::from_bytes(&statement.column_name(index)), value);
        }
    }
    Value::Array(Rc::new(row))
}

pub(super) fn query_single(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, database) = this(interp, args)?;
    let open = database.open(interp)?;
    let (sql, entire) = (args.str(0), args.bool(1));
    if sql.is_empty() {
        return Ok(Value::Bool(false));
    }
    if args.discarded {
        return run_discarded(interp, args, &database);
    }
    let function = &args.function.name;
    let (prepared, thrown) = host::run(interp, &database, &open, function, |host| open.sqlite.prepare(&sql, host));
    let statement = match prepared {
        Ok(statement) => statement,
        Err(error) => {
            refused(interp, &database, function, error, thrown)?;
            return Ok(Value::Bool(false));
        }
    };
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    let (step, thrown) = host::run(interp, &database, &open, function, |host| statement.step(host));
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    Ok(match step {
        Step::Row if entire => row(&statement, statement.data_count(), ASSOC),
        Step::Row => host::to_php(statement.column(0)),
        Step::Done if entire => Value::Array(Rc::default()),
        Step::Done => Value::Null,
        Step::Error => {
            let error = open.sqlite.last_error();
            let message = [b"Unable to execute statement: ".as_slice(), &error.message].concat();
            database.report(interp, function, error.code, &message)?;
            Value::Bool(false)
        }
    })
}

fn bind_param(interp: &Interp, args: &mut Args) -> Result<Value> {
    let variable = args.cell(1);
    bind(interp, args, Held::Variable(variable), TEXT)
}

fn bind_value(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(1);
    let kind = match &value {
        Value::Null => NULL,
        Value::Int(_) | Value::Bool(_) => INTEGER,
        Value::Float(_) => FLOAT,
        _ => TEXT,
    };
    bind(interp, args, Held::Value(value), kind)
}

fn bind(interp: &Interp, args: &mut Args, value: Held, guessed: i64) -> Result<Value> {
    let ready = compiled(interp, args)?;
    let kind = args.non_null(2).map_or(guessed, |v| convert::to_int(&v));
    let (position, number) = match args.get(0) {
        Value::Int(number) => (Position::Number(number), number),
        _ => {
            let mut name = args.str(0).to_vec();
            if !matches!(name.first(), Some(b':' | b'@')) {
                name.insert(0, b':');
            }
            let number = ready.statement.parameter_index(&name);
            (Position::Name(name), number)
        }
    };
    if number < 1 {
        return Ok(Value::Bool(false));
    }
    let mut bound = ready.stmt.bound.borrow_mut();
    bound.retain(|(p, _)| *p != Position::Number(number));
    let entry = Bound { number, kind, value };
    let old = match bound.iter_mut().find(|(p, _)| *p == position) {
        Some(found) => Some(std::mem::replace(&mut found.1, entry)),
        None => {
            bound.push((position, entry));
            None
        }
    };
    drop(bound);
    drop(old);
    Ok(Value::Bool(true))
}

/// Gives SQLite the bound values. False if the statement cannot be run.
fn bind_all(interp: &Interp, ready: &Ready, function: &str) -> Result<bool> {
    let parameters: Vec<Bound> = ready.stmt.bound.borrow().iter().map(|(_, b)| b.clone()).collect();
    for Bound { number, kind, value } in parameters {
        let current = match &value {
            Held::Value(value) => value.clone(),
            Held::Variable(cell) => cell.borrow().clone(),
        };
        // PHP converts a bound variable itself.
        let converted = |new: Value| {
            if let Held::Variable(cell) = &value {
                let old = cell.replace(new);
                drop(old);
            }
        };
        let given = match kind {
            INTEGER | FLOAT | BLOB | TEXT | NULL if current.is_null() => sqlite::Value::Null,
            INTEGER => {
                let number = convert::to_int(&current);
                converted(Value::Int(number));
                sqlite::Value::Int(number)
            }
            FLOAT => {
                let number = convert::to_float(&current);
                converted(Value::Float(number));
                sqlite::Value::Float(number)
            }
            BLOB => {
                let contents = match current {
                    Value::Resource(_) => interp.call_value(&Value::str("stream_get_contents"), vec![current])?,
                    other => other,
                };
                sqlite::Value::Blob(interp.to_string(&contents)?.to_vec())
            }
            TEXT => sqlite::Value::Text(interp.to_string(&current)?.to_vec()),
            NULL => sqlite::Value::Null,
            _ if current.is_null() => sqlite::Value::Null,
            _ => {
                let message = format!("Unknown parameter type: {kind} for parameter {number}");
                ready.database.report(interp, function, 0, message.as_bytes())?;
                return Ok(false);
            }
        };
        if !ready.statement.bind(number, &given) {
            let message = format!("Unable to bind parameter number {number}");
            let code = ready.statement.error().code;
            ready.database.report(interp, function, code, message.as_bytes())?;
        }
    }
    Ok(true)
}

fn execute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let ready = ready(interp, args)?;
    let function = &args.function.name;
    // A statement left part way through starts again.
    ready.run(interp, function, |host| ready.statement.reset(host));
    if !bind_all(interp, &ready, function)? {
        return Ok(Value::Bool(false));
    }
    let (step, thrown) = ready.step(interp, function);
    if let Step::Error = step {
        let error = ready.statement.error();
        if error.code == sqlite::ERROR {
            ready.statement.reset(&Quiet);
        }
        match thrown {
            Some(unwind) => return Err(unwind),
            None => ready.report(interp, function, "Unable to execute statement", &error)?,
        }
        return Ok(Value::Bool(false));
    }
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    ready.statement.reset(&Quiet);
    let object = args.this.clone().ok_or_else(|| uninitialised(interp, "SQLite3"))?;
    new_result(interp, object, true)
}

fn clear(interp: &Interp, args: &mut Args) -> Result<Value> {
    let ready = compiled(interp, args)?;
    if !ready.statement.clear_bindings() {
        ready.report(interp, &args.function.name, "Unable to clear statement", &ready.statement.error())?;
        return Ok(Value::Bool(false));
    }
    let old = ready.stmt.bound.take();
    drop(old);
    Ok(Value::Bool(true))
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    ready(interp, args)?.stmt.finalize();
    Ok(Value::Bool(true))
}

fn get_sql(interp: &Interp, args: &mut Args) -> Result<Value> {
    let expand = args.bool(0);
    let ready = compiled(interp, args)?;
    if !bind_all(interp, &ready, &args.function.name)? {
        return Ok(Value::Bool(false));
    }
    Ok(match expand {
        true => ready.statement.expanded_sql().map_or(Value::Bool(false), Value::str),
        false => Value::str(ready.statement.sql()),
    })
}

fn param_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(compiled(interp, args)?.statement.parameter_count()))
}

fn read_only(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(compiled(interp, args)?.statement.is_readonly()))
}

fn busy(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(compiled(interp, args)?.statement.is_busy()))
}

fn reset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let ready = compiled(interp, args)?;
    let function = &args.function.name;
    let (done, thrown) = ready.run(interp, function, |host| ready.statement.reset(host));
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    if !done {
        ready.report(interp, function, "Unable to reset statement", &ready.statement.error())?;
    }
    Ok(Value::Bool(done))
}

fn explain(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(compiled(interp, args)?.statement.explain_mode()))
}

fn set_explain(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.int(0);
    if !(0..=2).contains(&mode) {
        return Err(interp.value_error(
            "SQLite3Stmt::setExplain(): Argument #1 ($mode) must be one of the SQLite3Stmt::EXPLAIN_MODE_* constants",
        ));
    }
    let ready = compiled(interp, args)?;
    let function = &args.function.name;
    let (done, thrown) = ready.run(interp, function, |host| ready.statement.set_explain_mode(mode, host));
    thrown.map_or(Ok(Value::Bool(done)), Err)
}

/// The rows of a result object and the statement they come from.
fn rows(interp: &Interp, args: &Args) -> Result<(Rc<Rows>, Ready)> {
    let rows = args.this.as_ref().and_then(|o| o.internal::<Rows>());
    let rows = rows.ok_or_else(|| uninitialised(interp, "SQLite3Result"))?;
    let ready = ready_stmt(interp, Some(&rows.stmt), "SQLite3Result")?;
    Ok((rows, ready))
}

fn num_columns(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(rows(interp, args)?.1.statement.column_count() as i64))
}

/// A column number that there is.
fn column(statement: &sqlite::Statement, number: i64) -> Option<usize> {
    usize::try_from(number).ok().filter(|&i| i < statement.column_count())
}

fn column_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let statement = rows(interp, args)?.1.statement;
    let name = column(&statement, args.int(0)).map(|i| Value::str(statement.column_name(i)));
    Ok(name.unwrap_or(Value::Bool(false)))
}

fn column_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let statement = rows(interp, args)?.1.statement;
    if statement.data_count() == 0 {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Int(column(&statement, args.int(0)).map_or(NULL, |i| statement.column_type(i))))
}

fn fetch_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.int_or(0, ASSOC | NUM);
    let ready = rows(interp, args)?.1;
    let function = &args.function.name;
    let (step, thrown) = ready.step(interp, function);
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    Ok(match step {
        Step::Row => row(&ready.statement, ready.statement.column_count(), mode),
        Step::Done => Value::Bool(false),
        Step::Error => {
            ready.report(interp, function, "Unable to execute statement", &ready.statement.error())?;
            Value::Bool(false)
        }
    })
}

fn fetch_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.int_or(0, ASSOC | NUM);
    let ready = rows(interp, args)?.1;
    let function = &args.function.name;
    let mut all = Array::new();
    loop {
        let (step, thrown) = ready.step(interp, function);
        if let Some(unwind) = thrown {
            return Err(unwind);
        }
        match step {
            Step::Row => {
                all.push(row(&ready.statement, ready.statement.column_count(), mode));
                interp.check_allocation(all.len() * size_of::<Value>())?;
            }
            Step::Done => return Ok(Value::Array(Rc::new(all))),
            Step::Error => {
                ready.report(interp, function, "Unable to execute statement", &ready.statement.error())?;
                return Ok(Value::Bool(false));
            }
        }
    }
}

fn result_reset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let ready = rows(interp, args)?.1;
    let (done, thrown) = ready.run(interp, &args.function.name, |host| ready.statement.reset(host));
    thrown.map_or(Ok(Value::Bool(done)), Err)
}

fn finalize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (rows, ready) = rows(interp, args)?;
    if rows.prepared {
        ready.statement.reset(&Quiet);
    } else {
        ready.stmt.finalize();
    }
    Ok(Value::Bool(true))
}
