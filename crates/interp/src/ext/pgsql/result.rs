//! Result sets: their fields, their rows and what went wrong.
//
// A port of parts of `ext/pgsql/pgsql.c` of php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Zeev Suraski, Jouni Ahto, Yasuo Ohgaki, Chris Kings-Lynne.

use super::Conn;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::mysqli::result::fill;
use crate::interp::Interp;
use blitz_pq as pq;
use blitz_runtime::{Array, Key, Value};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub const ASSOC: i64 = 1;
pub const NUM: i64 = 2;
const BOTH_WANTED: &str = "must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH";
const STATUS_LONG: i64 = 1;
const STATUS_STRING: i64 = 2;

/// What a `PgSql\Result` holds.
struct Rows {
    /// `None` once freed.
    result: RefCell<Option<Rc<pq::QueryResult>>>,
    conn: Weak<Conn>,
    /// The row a fetch without a number takes next.
    row: Cell<i64>,
}

/// A new `PgSql\Result`.
pub fn object(interp: &Interp, conn: &Rc<Conn>, result: pq::QueryResult) -> Result<Value> {
    let object = interp.new_internal_object(b"PgSql\\Result")?;
    let rows = Rows { result: RefCell::new(Some(Rc::new(result))), conn: Rc::downgrade(conn), row: Cell::new(0) };
    object.set_internal(Rc::new(rows));
    Ok(Value::Object(object))
}

fn rows(args: &Args) -> Rc<Rows> {
    args.object(0).and_then(|o| o.internal::<Rows>()).expect("a result has its rows")
}

/// The result of the first argument, which must not have been freed.
fn open(interp: &Interp, args: &Args) -> Result<(Rc<Rows>, Rc<pq::QueryResult>)> {
    let rows = rows(args);
    let result = rows.result.borrow().clone();
    match result {
        Some(result) => Ok((rows, result)),
        None => Err(interp.error("PostgreSQL result has already been closed")),
    }
}

fn result_of(interp: &Interp, args: &Args) -> Result<Rc<pq::QueryResult>> {
    Ok(open(interp, args)?.1)
}

pub fn register(table: &mut Table) {
    table.add("pg_num_rows", num_rows);
    table.add("pg_numrows", num_rows);
    table.add("pg_num_fields", num_fields);
    table.add("pg_numfields", num_fields);
    table.add("pg_affected_rows", affected_rows);
    table.add("pg_cmdtuples", affected_rows);
    table.add("pg_last_oid", last_oid);
    table.add("pg_getlastoid", last_oid);
    table.add("pg_free_result", free_result);
    table.add("pg_freeresult", free_result);
    table.add("pg_result_memory_size", |interp, args| {
        Ok(Value::Int(result_of(interp, args)?.memory_size() as i64))
    });
    table.add("pg_result_status", status);
    table.add("pg_result_error", |_, args| {
        let result = rows(args).result.borrow().clone();
        Ok(result.map_or(Value::Bool(false), |r| Value::str(r.error_message())))
    });
    table.add("pg_result_error_field", error_field);
    table.add("pg_field_table", field_table);
    table.add("pg_field_name", field_name);
    table.add("pg_fieldname", field_name);
    table.add("pg_field_size", field_size);
    table.add("pg_fieldsize", field_size);
    table.add("pg_field_type", field_type);
    table.add("pg_fieldtype", field_type);
    table.add("pg_field_type_oid", |interp, args| {
        let (_, result, column) = column(interp, args)?;
        Ok(Value::Int(result.column_type(column).into()))
    });
    table.add("pg_field_num", field_num);
    table.add("pg_fieldnum", field_num);
    table.add("pg_fetch_result", |interp, args| {
        if args.len() == 2 {
            interp.deprecated(
                "Calling pg_fetch_result() with 2 arguments is deprecated, \
                 use the 3-parameter signature with a null $row parameter instead",
            )?;
        }
        fetch_result(interp, args)
    });
    table.add("pg_result", |interp: &Interp, args: &mut Args| {
        integer_row(interp, args)?;
        fetch_result(interp, args)
    });
    table.add("pg_field_prtlen", |interp, args| {
        nullable_row(interp, args)?;
        data_info(interp, args, false)
    });
    table.add("pg_field_is_null", |interp, args| {
        nullable_row(interp, args)?;
        data_info(interp, args, true)
    });
    table.add("pg_fieldprtlen", |interp: &Interp, args: &mut Args| {
        integer_row(interp, args)?;
        data_info(interp, args, false)
    });
    table.add("pg_fieldisnull", |interp: &Interp, args: &mut Args| {
        integer_row(interp, args)?;
        data_info(interp, args, true)
    });
    table.add("pg_fetch_row", |interp, args| fetch(interp, args, args.int_or(2, NUM)));
    table.add("pg_fetch_assoc", |interp, args| fetch(interp, args, ASSOC));
    table.add("pg_fetch_array", |interp, args| fetch(interp, args, args.int_or(2, ASSOC | NUM)));
    table.add("pg_fetch_object", fetch_object);
    table.add("pg_fetch_all", fetch_all);
    table.add("pg_fetch_all_columns", fetch_all_columns);
    table.add("pg_result_seek", |interp, args| {
        let (rows, result) = open(interp, args)?;
        let row = args.int(1);
        let found = row >= 0 && row < i64::from(result.rows());
        if found {
            rows.row.set(row);
        }
        Ok(Value::Bool(found))
    });
}

fn num_rows(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(result_of(interp, args)?.rows().into()))
}

fn num_fields(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(result_of(interp, args)?.columns().into()))
}

fn affected_rows(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(result_of(interp, args)?.command_tuples()))
}

fn last_oid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let oid = result_of(interp, args)?.oid();
    Ok(if oid == 0 { Value::Bool(false) } else { Value::Int(oid.into()) })
}

fn free_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (rows, _) = open(interp, args)?;
    let old = rows.result.borrow_mut().take();
    drop(old);
    Ok(Value::Bool(true))
}

fn status(interp: &Interp, args: &mut Args) -> Result<Value> {
    let result = result_of(interp, args)?;
    match args.int_or(1, STATUS_LONG) {
        STATUS_LONG => Ok(Value::Int(result.status().into())),
        STATUS_STRING => Ok(Value::str(result.command_status())),
        _ => Err(interp.argument_value_error(args, 1, "must be either PGSQL_STATUS_LONG or PGSQL_STATUS_STRING")),
    }
}

fn error_field(_: &Interp, args: &mut Args) -> Result<Value> {
    let Some(result) = rows(args).result.borrow().clone() else {
        return Ok(Value::Bool(false));
    };
    let code = args.int(1);
    let known = b"SCMDHPpqWFLR".iter().fold(0, |all, &letter| all | i64::from(letter));
    if code & known == 0 {
        return Ok(Value::Bool(false));
    }
    Ok(result.error_field(code as u8).map_or(Value::Null, Value::str))
}

/// The result and the column number of the second argument.
fn column(interp: &Interp, args: &Args) -> Result<(Rc<Rows>, Rc<pq::QueryResult>, i32)> {
    let (rows, result) = open(interp, args)?;
    let column = args.int(1);
    if column < 0 {
        return Err(interp.argument_value_error(args, 1, "must be greater than or equal to 0"));
    }
    if column >= i64::from(result.columns()) {
        let why = "must be less than the number of fields for this result set";
        return Err(interp.argument_value_error(args, 1, why));
    }
    Ok((rows, result, column as i32))
}

fn field_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, result, column) = column(interp, args)?;
    Ok(Value::str(result.column_name(column)))
}

fn field_size(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, result, column) = column(interp, args)?;
    Ok(Value::Int(result.column_size(column).into()))
}

fn field_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (rows, result, column) = column(interp, args)?;
    let oid = result.column_type(column);
    let Some(conn) = rows.conn.upgrade() else {
        return Ok(Value::str(""));
    };
    if !conn.types.borrow().contains_key(&oid)
        && let Some(types) = conn.pq.exec(b"select oid,typname from pg_type").filter(|r| r.status() == pq::TUPLES_OK)
    {
        let mut names = conn.types.borrow_mut();
        for row in 0..types.rows() {
            if let Some(oid) = std::str::from_utf8(types.value(row, 0)).ok().and_then(|t| t.parse().ok()) {
                names.insert(oid, types.value(row, 1).to_vec());
            }
        }
    }
    let name = conn.types.borrow().get(&oid).cloned().unwrap_or_default();
    Ok(Value::str(name))
}

fn field_table(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (rows, result, column) = column(interp, args)?;
    let oid = result.column_table(column);
    if oid == 0 {
        return Ok(Value::Bool(false));
    }
    if args.bool(2) {
        return Ok(Value::Int(oid.into()));
    }
    let Some(conn) = rows.conn.upgrade() else {
        return Ok(Value::Bool(false));
    };
    let known = conn.tables.borrow().get(&oid).cloned();
    if let Some(name) = known {
        return Ok(Value::str(name));
    }
    let sql = format!("select relname from pg_class where oid={oid}");
    let Some(found) = conn.pq.exec(sql.as_bytes()).filter(|r| r.status() == pq::TUPLES_OK && r.rows() > 0) else {
        return Ok(Value::Bool(false));
    };
    let name = found.value(0, 0).to_vec();
    conn.tables.borrow_mut().insert(oid, name.clone());
    Ok(Value::str(name))
}

fn field_num(interp: &Interp, args: &mut Args) -> Result<Value> {
    let result = result_of(interp, args)?;
    Ok(Value::Int(result.column_number(&args.str(1)).into()))
}

/// The old names take an integer for the row, and null as zero.
fn integer_row(interp: &Interp, args: &mut Args) -> Result<()> {
    if args.len() == 3 && args.get(1).is_null() {
        let function = &args.function.name;
        interp.deprecated(format!("{function}(): Passing null to parameter #2 ($row) of type int is deprecated"))?;
        args.values[1] = Value::Int(0);
    }
    Ok(())
}

fn nullable_row(interp: &Interp, args: &Args) -> Result<()> {
    if args.len() == 2 {
        interp.deprecated(format!(
            "Calling {}() with 2 arguments is deprecated, \
             use the 3-parameter signature with a null $row parameter instead",
            args.function.name
        ))?;
    }
    Ok(())
}

/// The row and column of a cell named by `($row, $field)` or `($field)`, the
/// latter being in the current row. `None` if there is no such row.
fn cell(interp: &Interp, args: &Args, rows: &Rows, result: &pq::QueryResult) -> Result<Option<(i32, i32, bool)>> {
    let count = args.len();
    if !(2..=3).contains(&count) {
        let (bound, limit) = if count < 2 { ("at least", 2) } else { ("at most", 3) };
        let message = format!("{}() expects {bound} {limit} arguments, {count} given", args.function.name);
        return Err(interp.argument_count_error(message));
    }
    let given = (count == 3).then(|| args.non_null(1)).flatten();
    let (row, current) = match given {
        None => {
            let row = rows.row.get().max(0);
            if row >= i64::from(result.rows()) {
                return Ok(None);
            }
            (row, true)
        }
        Some(_) => {
            let row = args.int(1);
            if row < 0 {
                return Err(interp.argument_value_error(args, 1, "must be greater than or equal to 0"));
            }
            if row >= i64::from(result.rows()) {
                beyond(interp, args, row)?;
                return Ok(None);
            }
            (row, false)
        }
    };
    let column = match args.get(count - 1) {
        Value::String(name) => {
            let column = result.column_number(&name);
            if column < 0 {
                let message = format!("Argument #{count} must be a field name from this result set");
                return Err(interp.value_error(message));
            }
            column
        }
        value => {
            let column = blitz_runtime::convert::to_int(&value);
            if column < 0 {
                return Err(interp.value_error(format!("Argument #{count} must be greater than or equal to 0")));
            }
            if column >= i64::from(result.columns()) {
                let message = format!("Argument #{count} must be less than the number of fields for this result set");
                return Err(interp.value_error(message));
            }
            column as i32
        }
    };
    Ok(Some((row as i32, column, current)))
}

fn beyond(interp: &Interp, args: &Args, row: i64) -> Result<()> {
    let index = args.object(0).map_or(0, |o| o.id());
    interp.warning(format!(
        "{}(): Unable to jump to row {row} on PostgreSQL result index {index}",
        args.function.name
    ))
}

fn fetch_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (rows, result) = open(interp, args)?;
    let Some((row, column, current)) = cell(interp, args, &rows, &result)? else {
        return Ok(Value::Bool(false));
    };
    if current {
        rows.row.set(i64::from(row) + 1);
    }
    Ok(if result.is_null(row, column) { Value::Null } else { Value::str(result.value(row, column).to_vec()) })
}

fn data_info(interp: &Interp, args: &mut Args, null: bool) -> Result<Value> {
    let (rows, result) = open(interp, args)?;
    let Some((row, column, _)) = cell(interp, args, &rows, &result)? else {
        return Ok(Value::Bool(false));
    };
    let answer = if null { i64::from(result.is_null(row, column)) } else { result.value(row, column).len() as i64 };
    Ok(Value::Int(answer))
}

fn value(result: &pq::QueryResult, row: i32, column: i32) -> Value {
    if result.is_null(row, column) { Value::Null } else { Value::str(result.value(row, column).to_vec()) }
}

/// The values of a row, by number, by name or both.
fn row_array(result: &pq::QueryResult, row: i32, mode: i64) -> Array {
    let mut array = Array::new();
    for column in 0..result.columns() {
        if mode & NUM != 0 {
            array.set(Key::Int(column.into()), value(result, row, column));
        }
        if mode & ASSOC != 0 {
            array.set(Key::from_bytes(&result.column_name(column)), value(result, row, column));
        }
    }
    array
}

/// The row asked for by the second argument, or else the current one.
fn take_row(interp: &Interp, args: &Args, mode: i64) -> Result<Option<Array>> {
    let given = args.non_null(1).map(|_| args.int(1));
    if given.is_some_and(|row| row < 0) {
        return Err(interp.argument_value_error(args, 1, "must be greater than or equal to 0"));
    }
    if mode & (ASSOC | NUM) == 0 {
        return Err(interp.argument_value_error(args, 2, BOTH_WANTED));
    }
    let (rows, result) = open(interp, args)?;
    let count = i64::from(result.rows());
    let row = match given {
        Some(row) if row >= count => {
            beyond(interp, args, row)?;
            return Ok(None);
        }
        Some(row) => {
            rows.row.set(row);
            row
        }
        None => {
            let row = rows.row.get();
            if row < 0 || row >= count {
                return Ok(None);
            }
            rows.row.set(row + 1);
            row
        }
    };
    Ok(Some(row_array(&result, row as i32, mode)))
}

fn fetch(interp: &Interp, args: &mut Args, mode: i64) -> Result<Value> {
    Ok(take_row(interp, args, mode)?.map_or(Value::Bool(false), Value::array))
}

fn fetch_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = match args.non_null(2) {
        Some(name) => {
            let name = interp.to_string(&name)?;
            match interp.autoload_class(&name)? {
                Some(class) => class,
                None => {
                    return Err(interp.type_error(format!(
                        "pg_fetch_object(): Argument #3 ($class) must be a valid class name, \"{}\" given",
                        String::from_utf8_lossy(&name)
                    )));
                }
            }
        }
        None => interp.require_class(b"stdClass")?,
    };
    if class.is_abstract {
        return Err(interp.error(format!("Cannot instantiate abstract class {}", class.name_str())));
    }
    let made = interp.instantiate(&class)?;
    let Some(row) = take_row(interp, args, ASSOC)? else {
        return Ok(Value::Bool(false));
    };
    let bare = made.props.borrow().is_empty() && class.method(b"__set").is_none();
    for (key, slot) in row.iter() {
        if bare {
            made.props.borrow_mut().set(key.clone(), slot.get());
        } else {
            let name = match key {
                Key::Int(number) => number.to_string().into_bytes(),
                Key::Str(name) => name.to_vec(),
            };
            if let Err(value) = fill(&made, &name, slot.get()) {
                interp.write_property(&made, &Rc::new(name), value)?;
            }
        }
    }
    let constructor_args = if args.len() > 3 { args.array(3) } else { Rc::default() };
    let constructor = class.method(b"__construct").cloned();
    if constructor.is_none() && !constructor_args.is_empty() {
        return Err(interp.value_error(format!(
            "pg_fetch_object(): Argument #4 ($constructor_args) must be empty when the specified class ({}) does not have a constructor",
            class.name_str()
        )));
    }
    if let Some(constructor) = constructor {
        let passed = constructor_args
            .iter()
            .map(|(key, slot)| {
                let mut passed = crate::call::Passed::value(slot.get());
                if let Key::Str(name) = key {
                    passed.name = Some(name.clone());
                }
                passed
            })
            .collect();
        // An object whose constructor threw has no destructor to run.
        if let Err(thrown) = interp.call_method(&constructor, Some(made.clone()), class.id, passed) {
            made.disable_destructor();
            return Err(thrown);
        }
    }
    Ok(Value::Object(made))
}

/// Every row of a result.
pub fn all_rows(result: &pq::QueryResult, mode: i64) -> Array {
    let mut array = Array::new();
    for row in 0..result.rows() {
        array.push(Value::array(row_array(result, row, mode)));
    }
    array
}

fn fetch_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.int_or(1, ASSOC);
    if mode & (ASSOC | NUM) == 0 {
        return Err(interp.argument_value_error(args, 1, BOTH_WANTED));
    }
    Ok(Value::array(all_rows(&*result_of(interp, args)?, mode)))
}

fn fetch_all_columns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let result = result_of(interp, args)?;
    let column = args.int_or(1, 0);
    if column < 0 {
        return Err(interp.argument_value_error(args, 1, "must be greater than or equal to 0"));
    }
    if column >= i64::from(result.columns()) {
        let why = "must be less than the number of fields for this result set";
        return Err(interp.argument_value_error(args, 1, why));
    }
    let mut array = Array::new();
    for row in 0..result.rows() {
        array.push(value(&result, row, column as i32));
    }
    Ok(Value::array(array))
}
