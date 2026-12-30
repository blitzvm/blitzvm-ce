//! `mysqli_result`: the columns and rows of one result, and where in them
//! the script has got to.
//
// A close port of `ext/mysqli` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors:
// Zak Greant, Georg Richter, Andrey Hristov, Ulf Wendel.

use super::{put, target, LinkObject};
use crate::builtin::{Args, Handler, Table};
use crate::control::Result;
use crate::ext::mysqlnd::{types, Client, Column, Error};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use std::cell::RefCell;
use std::rc::Rc;

const ASSOC: i64 = 1;
const NUM: i64 = 2;
/// The flag mysqlnd adds to columns that hold numbers.
const NUM_FLAG: u16 = 32768;

#[derive(Default)]
struct State {
    /// Why the rows end before the server's do.
    bad: Vec<String>,
    /// The error that ended them, for the fetch to report.
    failure: Option<Error>,
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    /// The next row to give.
    at: usize,
    /// The next field to give.
    field: usize,
    buffered: bool,
    freed: bool,
    /// Where an unbuffered result reads its rows from, until the last one.
    source: Option<Source>,
}

/// The connection an unbuffered result's rows are on.
pub(super) struct Source {
    pub link: Rc<LinkObject>,
    pub client: Rc<RefCell<Client>>,
}

/// Rows left unfetched are dropped with the result, to free the connection.
impl Drop for State {
    fn drop(&mut self) {
        if let Some(source) = &self.source
            && let Ok(mut client) = source.client.try_borrow_mut()
        {
            client.discard_rows();
        }
    }
}

#[derive(Default)]
struct ResultObject(RefCell<State>);

/// A result object over rows that have been read.
pub(super) fn make(interp: &Interp, columns: Vec<Column>, rows: Vec<Vec<Value>>, buffered: bool) -> Result<Object> {
    let class = interp.require_class(b"mysqli_result")?;
    let object = interp.instantiate(&class)?;
    set_up(&object, columns, rows, buffered);
    Ok(object)
}

/// Warnings to raise when a fetch finds no row left.
pub(super) fn end_with(object: &Object, notices: Vec<String>) {
    if let Some(result) = object.internal::<ResultObject>() {
        let mut state = result.0.borrow_mut();
        // A buffered result counts the row that cannot be read.
        let extra = i64::from(!notices.is_empty() && state.buffered);
        let count = state.rows.len() as i64 + extra;
        state.bad = notices;
        drop(state);
        if extra > 0 {
            put(object, "num_rows", Value::Int(count));
        }
    }
}

/// A result object whose rows are read as they are fetched.
pub(super) fn make_unbuffered(interp: &Interp, columns: Vec<Column>, source: Source) -> Result<Object> {
    let object = make(interp, columns, Vec::new(), false)?;
    if let Some(result) = object.internal::<ResultObject>() {
        result.0.borrow_mut().source = Some(source);
    }
    Ok(object)
}

fn set_up(object: &Object, columns: Vec<Column>, rows: Vec<Vec<Value>>, buffered: bool) {
    let fields = columns.len();
    let count = rows.len();
    let mut state = State::default();
    (state.columns, state.rows, state.buffered) = (columns, rows, buffered);
    object.set_internal(Rc::new(ResultObject(RefCell::new(state))));
    put(object, "current_field", Value::Int(0));
    put(object, "field_count", Value::Int(fields as i64));
    put(object, "lengths", Value::Null);
    put(object, "num_rows", Value::Int(if buffered { count as i64 } else { 0 }));
    put(object, "type", Value::Int(i64::from(!buffered)));
}

/// Whether the object still has its rows.
pub(super) fn is_open(object: &Object) -> bool {
    object.internal::<ResultObject>().is_some_and(|result| !result.0.borrow().freed)
}

fn open(interp: &Interp, args: &Args) -> Result<(Object, usize, Rc<ResultObject>)> {
    let (object, first) = target(interp, args, "mysqli_result")?;
    match object.internal::<ResultObject>() {
        Some(result) if !result.0.borrow().freed => Ok((object, first, result)),
        _ => Err(interp.error("mysqli_result object is already closed")),
    }
}

/// The next row, noting its lengths on the object.
fn advance(object: &Object, result: &ResultObject) -> Option<Vec<Value>> {
    let mut state = result.0.borrow_mut();
    let row = if state.buffered { state.rows.get(state.at).cloned() } else { fetch_next(&mut state) };
    match &row {
        Some(row) => {
            state.at += 1;
            let lengths = row.iter().map(|value| match value {
                Value::Null => Value::Int(0),
                Value::String(text) => Value::Int(text.len() as i64),
                Value::Int(n) => Value::Int(n.to_string().len() as i64),
                _ => Value::Int(0),
            });
            let lengths = Value::array(Array::from_values(lengths));
            let count = (!state.buffered).then_some(state.at);
            drop(state);
            put(object, "lengths", lengths);
            if let Some(count) = count {
                put(object, "num_rows", Value::Int(count as i64));
            }
        }
        None => {
            drop(state);
            put(object, "lengths", Value::Null);
        }
    }
    row
}

/// The next row of an unbuffered result, from the connection.
fn fetch_next(state: &mut State) -> Option<Vec<Value>> {
    let source = state.source.as_ref()?;
    let row = source.client.borrow_mut().row(&state.columns, false);
    match row {
        Ok(Some(row)) => super::typed(&source.link, &state.columns, vec![row]).pop(),
        ended => {
            if let Err(error) = ended {
                state.bad.clone_from(&error.notices);
                super::keep_trouble(&source.link, &error);
                state.failure = error.notices.is_empty().then_some(error);
            }
            state.source = None;
            None
        }
    }
}

fn shaped(columns: &[Column], row: Vec<Value>, mode: i64) -> Value {
    let mut out = Array::new();
    for (position, (value, column)) in row.into_iter().zip(columns).enumerate() {
        // A column named as a number may have taken the place already.
        let place = Key::Int(position as i64);
        if mode & NUM != 0 && out.get(&place).is_none() {
            out.set(place, value.clone());
        }
        if mode & ASSOC != 0 {
            out.set(Key::from_bytes(&column.name), value);
        }
    }
    Value::array(out)
}

/// What a fetch past the last row says: null, or false after a failure.
fn ended(interp: &Interp, args: &Args, result: &ResultObject) -> Result<Value> {
    let failure = result.0.borrow_mut().failure.take();
    if let Some(error) = failure {
        return super::report(interp, &args.function.name, &super::Trouble::of(&error));
    }
    let bad = std::mem::take(&mut result.0.borrow_mut().bad);
    let failed = !bad.is_empty();
    super::warn_of(interp, &args.function.name, &bad)?;
    Ok(if failed { Value::Bool(false) } else { Value::Null })
}

fn fetch(interp: &Interp, args: &Args, mode: i64) -> Result<Value> {
    let (object, _, result) = open(interp, args)?;
    Ok(match advance(&object, &result) {
        Some(row) => shaped(&result.0.borrow().columns, row, mode),
        None => ended(interp, args, &result)?,
    })
}

fn checked_mode(interp: &Interp, args: &Args, first: usize, default: i64) -> Result<i64> {
    let mode = if args.len() > first { args.int(first) } else { default };
    if !(1..=3).contains(&mode) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($mode) must be one of MYSQLI_NUM, MYSQLI_ASSOC, or MYSQLI_BOTH",
            args.function.name,
            first + 1
        )));
    }
    Ok(mode)
}

fn fetch_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first) = target(interp, args, "mysqli_result")?;
    let mode = checked_mode(interp, args, first, ASSOC | NUM)?;
    fetch(interp, args, mode)
}

fn fetch_assoc(interp: &Interp, args: &mut Args) -> Result<Value> {
    fetch(interp, args, ASSOC)
}

fn fetch_row(interp: &Interp, args: &mut Args) -> Result<Value> {
    fetch(interp, args, NUM)
}

fn fetch_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first) = target(interp, args, "mysqli_result")?;
    let mode = checked_mode(interp, args, first, NUM)?;
    let (object, _, result) = open(interp, args)?;
    let mut all = Array::new();
    while let Some(row) = advance(&object, &result) {
        let row = shaped(&result.0.borrow().columns, row, mode);
        all.push(row);
    }
    Ok(Value::array(all))
}

/// Puts a column into the declared property of its name, whatever its
/// visibility; gives the value back when there is none.
pub(crate) fn fill(object: &Object, name: &[u8], value: Value) -> std::result::Result<(), Value> {
    let class = object.class_name();
    let spellings = [
        name.to_vec(),
        [b"\0*\0".as_slice(), name].concat(),
        [b"\0".as_slice(), &class, b"\0", name].concat(),
    ];
    for spelling in spellings {
        let key = Key::from_bytes(&spelling);
        if let Some(slot) = object.props.borrow_mut().get_slot_mut(&key) {
            let old = slot.get();
            slot.set(value);
            drop(old);
            return Ok(());
        }
    }
    Err(value)
}

fn fetch_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    // The class is looked up with the arguments, before the result is.
    let first = usize::from(args.this.is_none());
    let class = match args.non_null(first) {
        Some(name) => {
            let name = interp.to_string(&name)?;
            match interp.autoload_class(&name)? {
                Some(class) => class,
                None => {
                    return Err(interp.type_error(format!(
                        "{}(): Argument #{} ($class) must be a valid class name, \"{}\" given",
                        args.function.name,
                        first + 1,
                        String::from_utf8_lossy(&name)
                    )));
                }
            }
        }
        None => interp.require_class(b"stdClass")?,
    };
    if args.len() > first + 1 && args.non_null(first + 1).is_none() {
        return Err(interp.type_error(format!(
            "{}(): Argument #{} ($constructor_args) must be of type array, null given",
            args.function.name,
            first + 2
        )));
    }
    let (object, _, result) = open(interp, args)?;
    let constructor_args = if args.len() > first + 1 { args.array(first + 1) } else { Rc::default() };
    let Some(row) = advance(&object, &result) else {
        return ended(interp, args, &result);
    };
    let constructor = class.method(b"__construct").cloned();
    if constructor.is_none() && !constructor_args.is_empty() {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($constructor_args) must be empty when the specified class ({}) does not have a constructor",
            args.function.name,
            first + 2,
            class.name_str()
        )));
    }
    if class.is_abstract {
        return Err(interp.error(format!("Class {} cannot be instantiated", class.name_str())));
    }
    let made = interp.instantiate(&class)?;
    let names: Vec<Vec<u8>> = result.0.borrow().columns.iter().map(|c| c.name.clone()).collect();
    // A class without declared properties takes the columns as they are;
    // otherwise each is written from inside the class, with what that brings.
    let bare = made.props.borrow().is_empty();
    for (name, value) in names.into_iter().zip(row) {
        if bare {
            made.props.borrow_mut().set(Key::from_bytes(&name), value);
        } else if let Err(value) = fill(&made, &name, value) {
            interp.write_property(&made, &Rc::new(name), value)?;
        }
    }
    if let Some(constructor) = constructor {
        let passed = constructor_args
            .iter()
            .map(|(key, slot)| match key {
                Key::Int(_) => crate::call::Passed::value(slot.get()),
                Key::Str(name) => {
                    let mut passed = crate::call::Passed::value(slot.get());
                    passed.name = Some(name.clone());
                    passed
                }
            })
            .collect();
        interp.call_method(&constructor, Some(made.clone()), class.id, passed)?;
    }
    Ok(Value::Object(made))
}

fn fetch_column(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, result) = open(interp, args)?;
    let column = if args.len() > first { args.int(first) } else { 0 };
    let refuse = |what: &str| {
        interp.value_error(format!("{}(): Argument #{} ($column) must be {what}", args.function.name, first + 1))
    };
    if column < 0 {
        return Err(refuse("greater than or equal to 0"));
    }
    if column as usize >= result.0.borrow().columns.len() {
        return Err(refuse("less than the number of fields for this result set"));
    }
    Ok(match advance(&object, &result) {
        Some(row) => row.into_iter().nth(column as usize).unwrap_or(Value::Null),
        None => Value::Bool(false),
    })
}

fn field_object(interp: &Interp, column: &Column) -> Result<Value> {
    let numeric = matches!(column.kind, 0..=6 | 8 | 9 | 13 | types::NEWDECIMAL);
    let flags = column.flags | if numeric { NUM_FLAG } else { 0 };
    let mut field = Array::new();
    let text = |bytes: &[u8]| Value::str(bytes.to_vec());
    field.set_str("name", text(&column.name));
    field.set_str("orgname", text(&column.org_name));
    field.set_str("table", text(&column.table));
    field.set_str("orgtable", text(&column.org_table));
    field.set_str("def", text(b""));
    field.set_str("db", text(&column.database));
    field.set_str("catalog", text(b"def"));
    field.set_str("max_length", Value::Int(0));
    field.set_str("length", Value::Int(i64::from(column.length)));
    field.set_str("charsetnr", Value::Int(i64::from(column.charset)));
    field.set_str("flags", Value::Int(i64::from(flags)));
    field.set_str("type", Value::Int(i64::from(column.kind)));
    field.set_str("decimals", Value::Int(i64::from(column.decimals)));
    Ok(Value::Object(interp.new_std_class(field)?))
}

fn fetch_field(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, result) = open(interp, args)?;
    let (column, at) = {
        let mut state = result.0.borrow_mut();
        let column = state.columns.get(state.field).cloned();
        state.field += usize::from(column.is_some());
        (column, state.field)
    };
    put(&object, "current_field", Value::Int(at as i64));
    match column {
        Some(column) => field_object(interp, &column),
        None => Ok(Value::Bool(false)),
    }
}

fn fetch_fields(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, result) = open(interp, args)?;
    let columns = result.0.borrow().columns.clone();
    let mut all = Array::new();
    for column in &columns {
        all.push(field_object(interp, column)?);
    }
    Ok(Value::array(all))
}

fn fetch_field_direct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, result) = open(interp, args)?;
    let index = args.int(first);
    let count = result.0.borrow().columns.len() as i64;
    let refuse = |what: &str| {
        interp.value_error(format!("{}(): Argument #{} ($index) must be {what}", args.function.name, first + 1))
    };
    if index < 0 {
        return Err(refuse("greater than or equal to 0"));
    }
    if index >= count {
        return Err(refuse("less than the number of fields for this result set"));
    }
    let column = result.0.borrow().columns[index as usize].clone();
    field_object(interp, &column)
}

fn field_seek(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, result) = open(interp, args)?;
    let index = args.int(first);
    let count = result.0.borrow().columns.len() as i64;
    let refuse = |what: &str| {
        interp.value_error(format!("{}(): Argument #{} ($index) must be {what}", args.function.name, first + 1))
    };
    if index < 0 {
        return Err(refuse("greater than or equal to 0"));
    }
    if index >= count {
        return Err(refuse("less than the number of fields for this result set"));
    }
    result.0.borrow_mut().field = index as usize;
    put(&object, "current_field", Value::Int(index));
    Ok(Value::Bool(true))
}

/// Readies the iterator, as `php_mysqli_result_iterator_rewind` does: stored
/// rows start over, and rows fetched as they come are read only once.
fn rewind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, result) = open(interp, args)?;
    let read_out = {
        let mut state = result.0.borrow_mut();
        if state.buffered {
            state.at = 0;
        }
        !state.buffered && state.source.is_none()
    };
    if read_out {
        interp.warning("Data fetched with MYSQLI_USE_RESULT can be iterated only once".to_string())?;
    }
    Ok(Value::Bool(!read_out))
}

fn data_seek(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, result) = open(interp, args)?;
    let offset = args.int(first);
    let mut state = result.0.borrow_mut();
    if !state.buffered {
        drop(state);
        return Err(interp.error(format!("{}() cannot be used in MYSQLI_USE_RESULT mode", args.function.name)));
    }
    if offset < 0 {
        drop(state);
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($offset) must be greater than or equal to 0",
            args.function.name,
            first + 1
        )));
    }
    let found = (offset as usize) < state.rows.len();
    if found {
        state.at = offset as usize;
    }
    Ok(Value::Bool(found))
}

fn free(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, result) = open(interp, args)?;
    let mut emptied = State::default();
    emptied.freed = true;
    let old = std::mem::replace(&mut *result.0.borrow_mut(), emptied);
    drop(old);
    Ok(Value::Null)
}

/// The functions that only read one property of a result.
fn property(interp: &Interp, args: &Args, name: &str) -> Result<Value> {
    let (object, ..) = open(interp, args)?;
    let value = object.props.borrow().get_str(name);
    Ok(value.unwrap_or(Value::Null))
}

fn num_rows(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, result) = open(interp, args)?;
    // An unbuffered result knows its rows once the last one is read.
    if !result.0.borrow().buffered && result.0.borrow().source.is_some() {
        return Err(interp.error(format!("{}() cannot be used in MYSQLI_USE_RESULT mode", args.function.name)));
    }
    property(interp, args, "num_rows")
}

fn num_fields(interp: &Interp, args: &mut Args) -> Result<Value> {
    property(interp, args, "field_count")
}

fn field_tell(interp: &Interp, args: &mut Args) -> Result<Value> {
    property(interp, args, "current_field")
}

fn fetch_lengths(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match property(interp, args, "lengths")? {
        Value::Null => Value::Bool(false),
        lengths => lengths,
    })
}

/// The operations that are a method of `mysqli_result` and a function.
const RESULT: &[(&str, &str, Handler)] = &[
    ("data_seek", "mysqli_data_seek", data_seek),
    ("fetch_field", "mysqli_fetch_field", fetch_field),
    ("fetch_fields", "mysqli_fetch_fields", fetch_fields),
    ("fetch_field_direct", "mysqli_fetch_field_direct", fetch_field_direct),
    ("fetch_all", "mysqli_fetch_all", fetch_all),
    ("fetch_array", "mysqli_fetch_array", fetch_array),
    ("fetch_assoc", "mysqli_fetch_assoc", fetch_assoc),
    ("fetch_object", "mysqli_fetch_object", fetch_object),
    ("fetch_row", "mysqli_fetch_row", fetch_row),
    ("fetch_column", "mysqli_fetch_column", fetch_column),
    ("field_seek", "mysqli_field_seek", field_seek),
    ("free", "mysqli_free_result", free),
];

/// `new mysqli_result($link)` takes the rows the link has waiting.
fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = target(interp, args, "mysqli_result")?;
    let Some(mysql) = args.object(0) else { return Ok(Value::Null) };
    let buffered = args.len() < 2 || args.int(1) == 0;
    let (link, client) = super::connected(interp, &mysql)?;
    if args.len() >= 2 && !matches!(args.int(1), 0 | 1) {
        return Err(interp.value_error(
            "mysqli_result::__construct(): Argument #2 ($result_mode) must be either MYSQLI_STORE_RESULT or MYSQLI_USE_RESULT",
        ));
    }
    let waiting = link.0.borrow_mut().waiting.take();
    if let Some(columns) = waiting {
        let rows = match buffered {
            true => match super::read_rows(&link, &client, &columns) {
                Ok(rows) => rows,
                Err(error) => {
                    super::failed(interp, &mysql, "mysqli_result::__construct", &error)?;
                    Vec::new()
                }
            },
            false => Vec::new(),
        };
        set_up(&object, columns, rows, buffered);
        end_with(&object, client.borrow_mut().take_bad_rows());
        if !buffered && let Some(result) = object.internal::<ResultObject>() {
            result.0.borrow_mut().source = Some(Source { link, client });
        }
    }
    Ok(Value::Null)
}

pub(super) fn register(table: &mut Table) {
    for &(_, function, handler) in RESULT {
        table.add(function, handler);
    }
    let functions: [(&str, Handler); 4] = [
        ("mysqli_num_rows", num_rows),
        ("mysqli_num_fields", num_fields),
        ("mysqli_field_tell", field_tell),
        ("mysqli_fetch_lengths", fetch_lengths),
    ];
    for (name, handler) in functions {
        table.add(name, handler);
    }
}

pub(super) fn methods(add: &mut impl FnMut(String, Handler)) {
    for &(method, _, handler) in RESULT {
        add(format!("mysqli_result::{method}"), handler);
    }
    add("mysqli_result::__construct".into(), construct);
    add("mysqli_result::__rewind".into(), rewind);
    add("mysqli_result::close".into(), free);
    add("mysqli_result::free_result".into(), free);
}
