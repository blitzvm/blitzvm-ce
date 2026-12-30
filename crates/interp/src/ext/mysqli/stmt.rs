//! `mysqli_stmt`: a statement the server has prepared.
//
// A close port of `ext/mysqli` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors:
// Zak Greant, Georg Richter, Andrey Hristov, Ulf Wendel.

use super::{report_index, failed, link_of, open_link, put, report, target, typed, warnings_of, LinkObject, Trouble};
use crate::builtin::{Args, Handler, Table};
use crate::control::Result;
use crate::ext::mysqlnd::{Client, Column, Error, Parameter, Reply, Statement};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Cell, Object, Value};
use std::cell::RefCell;
use std::rc::Rc;

const NOT_PREPARED: &str = "mysqli_stmt object is not fully initialized";

#[derive(Default)]
struct State {
    statement: Option<Statement>,
    /// The connection the statement was prepared on.
    client: Option<Rc<RefCell<Client>>>,
    link: Option<Object>,
    types: Vec<u8>,
    bound: Vec<Cell>,
    results: Vec<Cell>,
    /// What `send_long_data` has sent for each parameter.
    long: Vec<Option<Vec<u8>>>,
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    /// The error the server sent after them, for whoever asks past them.
    row_error: Option<Error>,
    at: usize,
    executed: bool,
    /// The last execution has further results on the connection.
    more: bool,
    /// The connection waits for the rows of the last execution to be taken.
    holding: bool,
    /// They are being fetched one by one.
    fetching: bool,
    /// What `execute` was last given, which stands until others are.
    kept: Option<Rc<Array>>,
    /// Rows of the last execution have not been freed.
    pending: bool,
    /// The rows have been taken in by `store_result`.
    stored: bool,
    closed: bool,
    /// Some text has been prepared, which a later failure does not undo for
    /// `close` (`MYSQLI_STATUS_VALID`).
    prepared_once: bool,
    /// The text that was prepared.
    query: Vec<u8>,
    /// `get_result` has handed the rows to a result object.
    taken: bool,
    trouble: Trouble,
    attributes: [i64; 2],
}

impl Drop for State {
    fn drop(&mut self) {
        self.drain();
        if let (Some(statement), Some(client)) = (&self.statement, &self.client)
            && let Ok(mut client) = client.try_borrow_mut()
        {
            client.close(statement);
            // Closing is a command of its own: what the connection last
            // failed with is gone.
            if let Some(link) = &self.link {
                super::forget_trouble(link);
            }
        }
    }
}

impl State {
    /// Lets the connection take other commands again.
    fn release(&mut self) {
        if self.holding
            && let Some(client) = &self.client
            && let Ok(mut client) = client.try_borrow_mut()
        {
            self.holding = false;
            client.hold(false);
        }
    }

    /// Reads and drops the results of the last execution nobody took, which
    /// would leave the connection out of step.
    fn drain(&mut self) {
        self.release();
        if self.more
            && let Some(client) = &self.client
            && let Ok(mut client) = client.try_borrow_mut()
        {
            self.more = false;
            // What goes wrong there is told by the next command.
            let _ = client.drain(true);
        }
    }
}

#[derive(Default)]
struct StmtObject(RefCell<State>);

fn state_of(object: &Object) -> Rc<StmtObject> {
    if let Some(state) = object.internal::<StmtObject>() {
        return state;
    }
    let state = Rc::new(StmtObject::default());
    object.set_internal(state.clone());
    state
}

/// Whether the statement is closed, and whether it has been prepared.
pub(super) fn condition(object: &Object) -> (bool, bool) {
    let shared = state_of(object);
    let state = shared.0.borrow();
    (state.closed, state.prepared_once)
}

fn open(interp: &Interp, args: &Args) -> Result<(Object, usize, Rc<StmtObject>)> {
    let (object, first) = target(interp, args, "mysqli_stmt")?;
    let state = state_of(&object);
    if state.0.borrow().closed {
        return Err(interp.error("mysqli_stmt object is already closed"));
    }
    Ok((object, first, state))
}

/// A statement that has been prepared, with its connection.
fn ready(interp: &Interp, args: &Args) -> Result<(Object, usize, Rc<StmtObject>, Rc<RefCell<Client>>)> {
    let (object, first, state) = open(interp, args)?;
    // Once something has been prepared the statement stays usable, whatever
    // fails afterwards.
    let client = {
        let state = state.0.borrow();
        state.client.clone().filter(|_| state.prepared_once)
    };
    match client {
        Some(client) => Ok((object, first, state, client)),
        None => Err(interp.error(NOT_PREPARED)),
    }
}

/// The properties of a `mysqli_stmt` object, from what is known now.
fn refresh(object: &Object, affected: Option<i64>) {
    let shared = state_of(object);
    let state = shared.0.borrow();
    let insert_id = state.client.as_ref().map_or(0, |c| c.borrow().insert_id as i64);
    let stored = if state.stored { state.rows.len() as i64 } else { 0 };
    let values = [
        ("insert_id", Value::Int(if state.executed { insert_id } else { 0 })),
        ("num_rows", Value::Int(stored)),
        ("param_count", Value::Int(state.statement.as_ref().map_or(0, |s| s.parameters as i64))),
        ("field_count", Value::Int(state.columns.len() as i64)),
        ("errno", Value::Int(i64::from(state.trouble.code))),
        ("error", Value::str(state.trouble.message.clone())),
        ("error_list", Value::array(state.trouble.list())),
        ("sqlstate", Value::from(state.trouble.state())),
        ("id", Value::Int(state.statement.as_ref().map_or(0, |s| i64::from(s.id)))),
    ];
    drop(state);
    if let Some(affected) = affected {
        put(object, "affected_rows", Value::Int(affected));
    }
    for (name, value) in values {
        put(object, name, value);
    }
}

fn stumble(interp: &Interp, object: &Object, function: &str, error: &Error) -> Result<Value> {
    if error.only_warned() {
        super::warn_of(interp, function, &error.notices)?;
        return Ok(Value::Bool(false));
    }
    let trouble = Trouble::of(error);
    state_of(object).0.borrow_mut().trouble = trouble.clone();
    refresh(object, Some(-1));
    super::warn_of(interp, function, &error.notices)?;
    report(interp, function, &trouble)
}

fn new_statement(interp: &Interp, link: &Object) -> Result<Object> {
    let class = interp.require_class(b"mysqli_stmt")?;
    let object = interp.instantiate(&class)?;
    attach(&object, link);
    Ok(object)
}

fn attach(object: &Object, link: &Object) {
    let shared = state_of(object);
    let client = link_of(link).0.borrow().client.clone();
    let mut state = shared.0.borrow_mut();
    state.client = client;
    state.link = Some(link.clone());
    drop(state);
    put(object, "affected_rows", Value::Int(0));
    refresh(object, None);
}

pub(super) fn init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let instead = if args.this.is_some() { "mysqli::prepare" } else { "mysqli_prepare" };
    super::outdated(interp, args, "stmt_init", &format!("8.6, use {instead}() instead"))?;
    let (link, ..) = open_link(interp, args)?;
    Ok(Value::Object(new_statement(interp, &link)?))
}

/// Prepares a statement object; false when the server refuses, which the
/// link tells too.
fn prepare_on(interp: &Interp, object: &Object, function: &str, sql: &[u8]) -> Result<bool> {
    let shared = state_of(object);
    let (old, client, link) = {
        let mut state = shared.0.borrow_mut();
        state.drain();
        state.executed = false;
        state.bound.clear();
        state.kept = None;
        state.results.clear();
        state.types.clear();
        state.rows.clear();
        state.columns.clear();
        state.long.clear();
        state.trouble = Trouble::default();
        (state.statement.take(), state.client.clone(), state.link.clone())
    };
    let Some(client) = client else {
        return Err(interp.error("mysqli object is already closed"));
    };
    if let Some(old) = old {
        client.borrow_mut().close(&old);
    }
    let prepared = client.borrow_mut().prepare(sql);
    match prepared {
        Ok(statement) => {
            let mut state = shared.0.borrow_mut();
            state.columns = statement.columns.clone();
            state.long = vec![None; statement.parameters];
            state.statement = Some(statement);
            state.prepared_once = true;
            state.query = sql.to_vec();
            drop(state);
            refresh(object, Some(0));
            if let Some(link) = &link {
                super::succeeded(interp, link);
            }
            Ok(true)
        }
        Err(error) => {
            if !error.only_warned() {
                shared.0.borrow_mut().trouble = Trouble::of(&error);
            }
            refresh(object, Some(-1));
            match &link {
                Some(link) => failed(interp, link, function, &error)?,
                None => stumble(interp, object, function, &error)?,
            };
            Ok(false)
        }
    }
}

pub(super) fn prepare_new(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (link, first, ..) = open_link(interp, args)?;
    let object = new_statement(interp, &link)?;
    let sql = args.str(first).to_vec();
    Ok(match prepare_on(interp, &object, &args.function.name, &sql)? {
        true => Value::Object(object),
        false => Value::Bool(false),
    })
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = target(interp, args, "mysqli_stmt")?;
    let Some(link) = args.object(0) else { return Ok(Value::Null) };
    if link_of(&link).0.borrow().client.is_none() {
        return Err(interp.error("mysqli object is already closed"));
    }
    attach(&object, &link);
    if args.non_null(1).is_none() {
        interp.deprecated("Instantiation of mysqli_stmt without providing the $query parameter is deprecated")?;
    }
    if let Some(sql) = args.non_null(1) {
        let sql = interp.to_string(&sql)?;
        prepare_on(interp, &object, "mysqli_stmt::__construct", &sql)?;
    }
    Ok(Value::Null)
}

fn prepare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, _) = open(interp, args)?;
    let sql = args.str(first).to_vec();
    Ok(Value::Bool(prepare_on(interp, &object, &args.function.name, &sql)?))
}

fn bind_param(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, shared, _) = ready(interp, args)?;
    let types = args.str(first).to_vec();
    let count = args.len().saturating_sub(first + 1);
    if types.is_empty() {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($types) must not be empty",
            args.function.name,
            first + 1
        )));
    }
    if types.len() != count {
        return Err(interp.argument_count_error(
            "The number of elements in the type definition string must match the number of bind variables",
        ));
    }
    let wanted = shared.0.borrow().statement.as_ref().map_or(0, |s| s.parameters);
    if count != wanted {
        return Err(interp.argument_count_error(
            "The number of variables must match the number of parameters in the prepared statement",
        ));
    }
    if !types.iter().all(|t| b"bdis".contains(t)) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($types) must only contain the \"b\", \"d\", \"i\", \"s\" type specifiers",
            args.function.name,
            first + 1
        )));
    }
    let bound: Vec<Cell> = (first + 1..args.len()).map(|i| args.cell(i)).collect();
    let mut state = shared.0.borrow_mut();
    state.types = types;
    state.bound = bound;
    state.kept = None;
    Ok(Value::Bool(true))
}

fn bind_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, shared, _) = ready(interp, args)?;
    let count = args.len().saturating_sub(first);
    if count != shared.0.borrow().columns.len() {
        return Err(interp.argument_count_error("Number of bind variables doesn't match number of fields in prepared statement"));
    }
    let results: Vec<Cell> = (first..args.len()).map(|i| args.cell(i)).collect();
    shared.0.borrow_mut().results = results;
    Ok(Value::Bool(true))
}

/// The values to send, from the list given to `execute` or the bound
/// variables.
fn parameters(interp: &Interp, state: &State, given: Option<&Array>) -> Result<Vec<Parameter>> {
    if let Some(list) = given {
        return list
            .values()
            .map(|value| {
                Ok(match value {
                    Value::Null => Parameter::Null,
                    other => Parameter::Bytes(interp.to_string(&other)?.to_vec()),
                })
            })
            .collect();
    }
    let mut parameters = Vec::new();
    for (position, long) in state.long.iter().enumerate() {
        let value = state.bound.get(position).map_or(Value::Null, |cell| cell.borrow().clone());
        parameters.push(match (long, state.types.get(position)) {
            (Some(data), _) => Parameter::Bytes(data.clone()),
            _ if value.is_null() => Parameter::Null,
            (None, Some(b'i')) => match &value {
                // A number past the integers is sent as it is written.
                Value::String(text) if convert::to_int(&value).to_string().as_bytes() != &text[..] => {
                    match std::str::from_utf8(text).ok().and_then(|t| t.parse::<u64>().ok()) {
                        Some(_) => Parameter::Bytes(text.to_vec()),
                        None => Parameter::Int(convert::to_int(&value)),
                    }
                }
                _ => Parameter::Int(convert::to_int(&value)),
            },
            (None, Some(b'd')) => Parameter::Double(convert::to_float(&value)),
            // A blob nothing was sent for is empty.
            (None, Some(b'b')) => Parameter::Bytes(Vec::new()),
            _ => Parameter::Bytes(interp.to_string(&value)?.to_vec()),
        });
    }
    Ok(parameters)
}

/// Executes, leaving an error among the rows for when they are asked for, as
/// mysqlnd does, which reads them only then.
fn execute_deferring(
    client: &mut Client,
    statement: &Statement,
    values: &[Parameter],
) -> std::result::Result<Reply, Error> {
    client.defer_row_errors = true;
    let reply = client.execute(statement, values);
    client.defer_row_errors = false;
    reply
}

/// Keeps a result of the statement.
fn keep(interp: &Interp, object: &Object, shared: &StmtObject, reply: Reply) {
    let mut state = shared.0.borrow_mut();
    state.more = state.client.as_ref().is_some_and(|client| client.borrow().more_results());
    state.trouble = Trouble::default();
    state.at = 0;
    state.executed = true;
    state.taken = false;
    state.stored = false;
    state.fetching = false;
    state.pending = true;
    state.row_error = state.client.as_ref().and_then(|client| client.borrow_mut().take_row_error());
    let affected = match reply {
        Reply::Ok { affected } => {
            state.rows.clear();
            state.columns.clear();
            affected as i64
        }
        // How many rows there are is not known before they are taken.
        Reply::Rows { columns, rows } => {
            state.columns = columns;
            state.rows = rows;
            // A cursor keeps the rows on the server.
            if state.attributes[1] == 0 {
                state.holding = true;
                if let Some(client) = &state.client {
                    client.borrow_mut().hold(true);
                }
            }
            -1
        }
    };
    let link = state.link.clone();
    drop(state);
    refresh(object, Some(affected));
    if let Some(link) = link {
        let data = link_of(&link);
        data.0.borrow_mut().affected = affected;
        super::refresh(interp, &link);
    }
}

fn run(interp: &Interp, args: &Args, given: Option<Rc<Array>>) -> Result<bool> {
    let (object, _, shared, client) = ready(interp, args)?;
    let given = given.or_else(|| shared.0.borrow().kept.clone());
    let (wanted, bound, long) = {
        let state = shared.0.borrow();
        let wanted = state.statement.as_ref().map_or(0, |s| s.parameters);
        (wanted, !state.bound.is_empty(), state.long.iter().any(Option::is_some))
    };
    match &given {
        Some(list) => {
            if !list.is_list() {
                return Err(interp.value_error(format!("{}(): Argument #1 ($params) must be a list array", args.function.name)));
            }
            if list.len() != wanted {
                return Err(interp.value_error(format!(
                    "{}(): Argument #1 ($params) must consist of exactly {wanted} elements, {} present",
                    args.function.name,
                    list.len()
                )));
            }
        }
        None if wanted > 0 && !bound && !long => {
            let error = Error::client(2031, "No data supplied for parameters in prepared statement");
            stumble(interp, &object, &args.function.name, &error)?;
            return Ok(false);
        }
        None => {}
    }
    let values = {
        let state = shared.0.borrow();
        parameters(interp, &state, given.as_deref())?
    };
    shared.0.borrow_mut().drain();
    shared.0.borrow_mut().kept = given;
    let reply = {
        let state = shared.0.borrow();
        let Some(statement) = &state.statement else { return Ok(false) };
        let mut client = client.borrow_mut();
        execute_deferring(&mut client, statement, &values)
    };
    shared.0.borrow_mut().long.iter_mut().for_each(|long| *long = None);
    let done = match reply {
        Ok(reply) => {
            keep(interp, &object, &shared, reply);
            true
        }
        Err(error) => {
            // There is nothing to fetch from a statement that failed.
            shared.0.borrow_mut().executed = false;
            // The connection keeps what an execution failed with as well.
            let link = shared.0.borrow().link.clone();
            if let Some(link) = link {
                super::keep_trouble(&link_of(&link), &error);
                super::refresh(interp, &link);
            }
            stumble(interp, &object, &args.function.name, &error)?;
            false
        }
    };
    let query = shared.0.borrow().query.clone();
    report_index(interp, &args.function.name, &client, &query)?;
    Ok(done)
}

fn execute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, _) = open(interp, args)?;
    let given = args.non_null(first).map(|_| args.array(first));
    Ok(Value::Bool(run(interp, args, given)?))
}

pub(super) fn execute_query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (link, first, data, client) = open_link(interp, args)?;
    let sql = args.str(first).to_vec();
    let given = args.non_null(first + 1).map(|_| args.array(first + 1));
    if given.as_ref().is_some_and(|list| !list.is_list()) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($params) must be a list array",
            args.function.name,
            first + 2
        )));
    }
    let statement = new_statement(interp, &link)?;
    if !prepare_on(interp, &statement, &args.function.name, &sql)? {
        return Ok(Value::Bool(false));
    }
    let shared = state_of(&statement);
    let wanted = shared.0.borrow().statement.as_ref().map_or(0, |s| s.parameters);
    let count = given.as_ref().map_or(0, |list| list.len());
    if count != wanted {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($params) must consist of exactly {wanted} elements, {count} present",
            args.function.name,
            first + 2
        )));
    }
    let values = {
        let state = shared.0.borrow();
        parameters(interp, &state, given.as_deref())?
    };
    let reply = {
        let state = shared.0.borrow();
        let Some(prepared) = &state.statement else { return Ok(Value::Bool(false)) };
        let mut client = client.borrow_mut();
        execute_deferring(&mut client, prepared, &values)
    };
    let reply = match reply {
        Ok(reply) => reply,
        Err(error) => {
            // The statement is closed first, and the error outlasts it.
            drop(shared);
            drop(statement);
            let result = failed(interp, &link, &args.function.name, &error)?;
            report_index(interp, &args.function.name, &client, &sql)?;
            return Ok(result);
        }
    };
    keep(interp, &statement, &shared, reply);
    if !shared.0.borrow().columns.is_empty() {
        report_index(interp, &args.function.name, &client, &sql)?;
    }
    take(interp, &data, &shared).map(|result| match result {
        Value::Bool(false) => Value::Bool(true),
        result => result,
    })
}

/// The rows not yet fetched, as a result object; false for a statement that
/// has none.
fn take(interp: &Interp, link: &LinkObject, shared: &StmtObject) -> Result<Value> {
    let (columns, rows) = {
        let mut state = shared.0.borrow_mut();
        if !state.executed || state.columns.is_empty() {
            return Ok(Value::Bool(false));
        }
        state.release();
        let at = state.at.min(state.rows.len());
        let rows = state.rows.split_off(at);
        (state.columns.clone(), rows)
    };
    // Prepared statements give numbers as numbers; only BIT needs work.
    let rows = match columns.iter().any(|c| c.kind == crate::ext::mysqlnd::types::BIT) {
        true => typed(link, &columns, rows),
        false => rows,
    };
    let made = super::result::make(interp, columns, rows, true)?;
    let client = link.0.borrow().client.clone();
    if let Some(client) = client {
        super::result::end_with(&made, client.borrow_mut().take_bad_rows());
    }
    Ok(Value::Object(made))
}

/// Takes the error that ended the rows, which also ends the statement's hold
/// on the connection.
fn take_row_error(shared: &StmtObject) -> Option<Error> {
    let mut state = shared.0.borrow_mut();
    let error = state.row_error.take();
    if error.is_some() {
        state.executed = false;
        state.release();
    }
    error
}

fn get_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, shared, _) = ready(interp, args)?;
    let (link, ran, rows, taken) = {
        let state = shared.0.borrow();
        let taken = state.stored || state.taken || state.fetching || !state.pending;
        (state.link.clone(), state.executed && !state.columns.is_empty(), state.rows.len(), taken)
    };
    let Some(link) = link.filter(|_| ran) else { return Ok(Value::Bool(false)) };
    if taken {
        return stumble(interp, &object, &args.function.name, &Error::out_of_sync());
    }
    if let Some(error) = take_row_error(&shared) {
        return stumble(interp, &object, &args.function.name, &error);
    }
    let result = take(interp, &link_of(&link), &shared)?;
    shared.0.borrow_mut().taken = true;
    refresh(&object, Some(rows as i64));
    Ok(result)
}

fn fetch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, shared, _) = ready(interp, args)?;
    if shared.0.borrow().taken {
        return stumble(interp, &object, &args.function.name, &Error::out_of_sync());
    }
    let (row, results) = {
        let mut state = shared.0.borrow_mut();
        if !state.executed {
            return Ok(Value::Bool(false));
        }
        state.fetching = !state.stored;
        let row = state.rows.get(state.at).cloned();
        state.at += usize::from(row.is_some());
        // Past the last row the connection is free.
        if row.is_none() {
            state.release();
        }
        (row, state.results.clone())
    };
    let Some(row) = row else {
        if let Some(error) = take_row_error(&shared) {
            return stumble(interp, &object, &args.function.name, &error);
        }
        // All rows are known once the last one has been read.
        let rows = shared.0.borrow().rows.len() as i64;
        put(&object, "num_rows", Value::Int(rows));
        return Ok(Value::Null);
    };
    for (cell, value) in results.into_iter().zip(row) {
        let old = cell.replace(value);
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn store_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, shared, _) = ready(interp, args)?;
    let (rows, taken) = {
        let state = shared.0.borrow();
        // There is nothing to store for a statement without a result set.
        if state.columns.is_empty() {
            return Ok(Value::Bool(true));
        }
        if !state.executed {
            return Ok(Value::Bool(false));
        }
        (state.rows.len(), state.stored || state.taken || state.fetching || !state.pending)
    };
    if taken {
        return stumble(interp, &object, &args.function.name, &Error::out_of_sync());
    }
    if let Some(error) = take_row_error(&shared) {
        return stumble(interp, &object, &args.function.name, &error);
    }
    {
        let mut state = shared.0.borrow_mut();
        state.stored = true;
        state.release();
    }
    refresh(&object, Some(rows as i64));
    Ok(Value::Bool(true))
}

fn result_metadata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, shared, _) = ready(interp, args)?;
    let columns = shared.0.borrow().columns.clone();
    if columns.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Object(super::result::make(interp, columns, Vec::new(), true)?))
}

fn data_seek(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, shared, _) = ready(interp, args)?;
    let offset = args.int(first);
    if offset < 0 {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($offset) must be greater than or equal to 0",
            args.function.name,
            first + 1
        )));
    }
    if !shared.0.borrow().stored {
        return Err(interp.error(format!("{}(): No result set associated with the statement", args.function.name)));
    }
    shared.0.borrow_mut().at = offset as usize;
    Ok(Value::Null)
}

fn free_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, shared, _) = ready(interp, args)?;
    let old = std::mem::take(&mut shared.0.borrow_mut().rows);
    drop(old);
    {
        let mut state = shared.0.borrow_mut();
        state.pending = false;
        state.stored = false;
        state.fetching = false;
        state.release();
    }
    refresh(&object, None);
    Ok(Value::Null)
}

fn reset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, shared, client) = ready(interp, args)?;
    let answer = {
        let mut state = shared.0.borrow_mut();
        // Rows that have been stored stay to be fetched.
        state.release();
        if !state.stored {
            state.rows.clear();
            state.executed = false;
        }
        state.long.iter_mut().for_each(|long| *long = None);
        match &state.statement {
            Some(statement) => client.borrow_mut().reset(statement),
            None => Ok(()),
        }
    };
    match answer {
        Ok(()) => {
            shared.0.borrow_mut().trouble = Trouble::default();
            refresh(&object, None);
            Ok(Value::Bool(true))
        }
        Err(error) => stumble(interp, &object, &args.function.name, &error),
    }
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, shared) = open(interp, args)?;
    if !shared.0.borrow().prepared_once {
        return Err(interp.error(NOT_PREPARED));
    }
    let old = std::mem::take(&mut *shared.0.borrow_mut());
    drop(old);
    shared.0.borrow_mut().closed = true;
    Ok(Value::Bool(true))
}

fn send_long_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, shared, _) = ready(interp, args)?;
    let number = args.int(first);
    let data = args.str(first + 1);
    let mut state = shared.0.borrow_mut();
    let count = state.long.len() as i64;
    if number < 0 {
        drop(state);
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($param_num) must be greater than or equal to 0",
            args.function.name,
            first + 1
        )));
    }
    if number >= count {
        state.trouble = Trouble::of(&Error::client(2034, "Invalid parameter number"));
        return Ok(Value::Bool(false));
    }
    state.long[number as usize].get_or_insert_default().extend_from_slice(&data);
    Ok(Value::Bool(true))
}

fn attr_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, shared, _) = ready(interp, args)?;
    let (attribute, value) = (args.int(first), args.int(first + 1));
    let (slot, known) = match attribute {
        // UPDATE_MAX_LENGTH and CURSOR_TYPE.
        0 => (0, matches!(value, 0 | 1)),
        1 => (1, matches!(value, 0 | 1)),
        _ => (0, false),
    };
    if !known {
        let (place, name, what) = match attribute {
            0 => (first + 2, "value", "must be 0 or 1 for attribute MYSQLI_STMT_ATTR_UPDATE_MAX_LENGTH"),
            1 => (first + 2, "value", "must be one of the MYSQLI_CURSOR_TYPE_* constants for attribute MYSQLI_STMT_ATTR_CURSOR_TYPE"),
            _ => (first + 1, "attribute", "must be either MYSQLI_STMT_ATTR_UPDATE_MAX_LENGTH or MYSQLI_STMT_ATTR_CURSOR_TYPE"),
        };
        return Err(interp.value_error(format!("{}(): Argument #{place} (${name}) {what}", args.function.name)));
    }
    shared.0.borrow_mut().attributes[slot] = value;
    Ok(Value::Bool(true))
}

fn attr_get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first, shared, _) = ready(interp, args)?;
    let attribute = args.int(first);
    let value = shared.0.borrow().attributes.get(attribute as usize).copied();
    match value {
        Some(value) => Ok(Value::Int(value)),
        None => Err(interp.value_error(format!(
            "{}(): Argument #{} ($attribute) must be either MYSQLI_STMT_ATTR_UPDATE_MAX_LENGTH or MYSQLI_STMT_ATTR_CURSOR_TYPE",
            args.function.name,
            first + 1
        ))),
    }
}

fn get_warnings(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, _, client) = ready(interp, args)?;
    warnings_of(interp, &client)
}

fn more_results(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, _, client) = ready(interp, args)?;
    let more = client.borrow().more_results();
    Ok(Value::Bool(more))
}

fn next_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, shared, client) = ready(interp, args)?;
    if !client.borrow().more_results() {
        return Ok(Value::Bool(false));
    }
    let reply = client.borrow_mut().next_result(true);
    match reply {
        Ok(reply) => {
            keep(interp, &object, &shared, reply);
            Ok(Value::Bool(true))
        }
        Err(error) => stumble(interp, &object, &args.function.name, &error),
    }
}

/// The functions that only read one property of a statement.
fn property(interp: &Interp, args: &Args, name: &str) -> Result<Value> {
    let (object, ..) = ready(interp, args)?;
    let value = object.props.borrow().get_str(name);
    Ok(value.unwrap_or(Value::Null))
}

/// The error of a statement can be read before anything is prepared.
fn trouble_property(interp: &Interp, args: &Args, name: &str) -> Result<Value> {
    let (object, ..) = open(interp, args)?;
    refresh(&object, None);
    let value = object.props.borrow().get_str(name);
    Ok(value.unwrap_or(Value::Null))
}

macro_rules! properties {
    ($($function:ident: $property:literal;)*) => {
        $(fn $function(interp: &Interp, args: &mut Args) -> Result<Value> {
            property(interp, args, $property)
        })*
    };
}

properties! {
    affected_rows: "affected_rows";
    field_count: "field_count";
    insert_id: "insert_id";
    num_rows: "num_rows";
    param_count: "param_count";
}

fn errno(interp: &Interp, args: &mut Args) -> Result<Value> {
    trouble_property(interp, args, "errno")
}

fn error(interp: &Interp, args: &mut Args) -> Result<Value> {
    trouble_property(interp, args, "error")
}

fn error_list(interp: &Interp, args: &mut Args) -> Result<Value> {
    trouble_property(interp, args, "error_list")
}

fn sqlstate(interp: &Interp, args: &mut Args) -> Result<Value> {
    ready(interp, args)?;
    trouble_property(interp, args, "sqlstate")
}

/// The operations that are a method of `mysqli_stmt` and a function.
const STATEMENT: &[(&str, &str, Handler)] = &[
    ("attr_get", "mysqli_stmt_attr_get", attr_get),
    ("attr_set", "mysqli_stmt_attr_set", attr_set),
    ("bind_param", "mysqli_stmt_bind_param", bind_param),
    ("bind_result", "mysqli_stmt_bind_result", bind_result),
    ("close", "mysqli_stmt_close", close),
    ("data_seek", "mysqli_stmt_data_seek", data_seek),
    ("execute", "mysqli_stmt_execute", execute),
    ("fetch", "mysqli_stmt_fetch", fetch),
    ("get_warnings", "mysqli_stmt_get_warnings", get_warnings),
    ("result_metadata", "mysqli_stmt_result_metadata", result_metadata),
    ("more_results", "mysqli_stmt_more_results", more_results),
    ("next_result", "mysqli_stmt_next_result", next_result),
    ("num_rows", "mysqli_stmt_num_rows", num_rows),
    ("send_long_data", "mysqli_stmt_send_long_data", send_long_data),
    ("free_result", "mysqli_stmt_free_result", free_result),
    ("reset", "mysqli_stmt_reset", reset),
    ("prepare", "mysqli_stmt_prepare", prepare),
    ("store_result", "mysqli_stmt_store_result", store_result),
    ("get_result", "mysqli_stmt_get_result", get_result),
];

pub(super) fn register(table: &mut Table) {
    for &(_, function, handler) in STATEMENT {
        table.add(function, handler);
    }
    table.add("mysqli_execute", execute);
    let functions: [(&str, Handler); 8] = [
        ("mysqli_stmt_affected_rows", affected_rows),
        ("mysqli_stmt_errno", errno),
        ("mysqli_stmt_error", error),
        ("mysqli_stmt_error_list", error_list),
        ("mysqli_stmt_field_count", field_count),
        ("mysqli_stmt_insert_id", insert_id),
        ("mysqli_stmt_param_count", param_count),
        ("mysqli_stmt_sqlstate", sqlstate),
    ];
    for (name, handler) in functions {
        table.add(name, handler);
    }
}

pub(super) fn methods(add: &mut impl FnMut(String, Handler)) {
    for &(method, _, handler) in STATEMENT {
        add(format!("mysqli_stmt::{method}"), handler);
    }
    add("mysqli_stmt::__construct".into(), construct);
}
