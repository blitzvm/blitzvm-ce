//! Reading the rows of a result.
//
// A port of `ext/odbc/php_odbc.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Stig Sæther Bakken, Andreas Karajannis, Frank M. Kromann, Daniel
// R. Kalowsky and others.

use super::result::{Data, hold, shared};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_odbc as odbc;
use blitz_runtime::{Array, Key, Value};
use std::rc::Rc;

fn is_binary(kind: i16) -> bool {
    matches!(kind, odbc::BINARY | odbc::VARBINARY | odbc::LONGVARBINARY)
}

fn is_long(kind: i16) -> bool {
    matches!(kind, odbc::LONGVARBINARY | odbc::LONGVARCHAR | odbc::WLONGVARCHAR)
}

/// Whether the column is read with SQLGetData rather than from a bound buffer.
fn is_read_on_demand(kind: i16) -> bool {
    is_binary(kind) || matches!(kind, odbc::LONGVARCHAR | odbc::WLONGVARCHAR)
}

/// A column of the fetched row as `odbc_fetch_*` gives it; None after an
/// error that ends the fetch.
fn row_value(interp: &Interp, function: &str, data: &mut Data, index: usize) -> Result<Option<Value>> {
    let number = index as u16 + 1;
    let kind = data.columns[index].kind;
    if is_read_on_demand(kind) {
        let mut value_kind = odbc::C_CHAR;
        if is_binary(kind) {
            if data.binary_mode <= 0 {
                return Ok(Some(Value::str(Vec::new())));
            }
            if data.binary_mode == 1 {
                value_kind = odbc::C_BINARY;
            }
        }
        if is_long(kind) && data.long_read_length <= 0 {
            return Ok(Some(Value::str(Vec::new())));
        }
        let room = usize::try_from(data.long_read_length).unwrap_or(0);
        let mut buffer = interp.zeroed_buffer(room.saturating_add(1))?;
        let (code, length) = data.statement.get_data(number, value_kind, &mut buffer);
        return Ok(match code {
            odbc::ERROR => {
                data.report(interp, function, "SQLGetData")?;
                None
            }
            odbc::SUCCESS_WITH_INFO => {
                buffer.truncate(room);
                Some(Value::str(buffer))
            }
            odbc::SUCCESS if length == odbc::NULL_DATA => Some(Value::Null),
            odbc::SUCCESS if length == odbc::NO_TOTAL => no_length(interp, function, number)?,
            odbc::SUCCESS => {
                buffer.truncate(length as usize);
                Some(Value::str(buffer))
            }
            _ => {
                interp.warning(format!("{function}(): Cannot get data of column #{number} (retcode {code})"))?;
                Some(Value::Bool(false))
            }
        });
    }
    let limit = data.columns[index].bound.unwrap_or(0);
    Ok(match data.statement.bound_column(number) {
        Some((odbc::NULL_DATA, _)) => Some(Value::Null),
        Some((odbc::NO_TOTAL, _)) => no_length(interp, function, number)?,
        Some((length, buffer)) => {
            let length = usize::try_from(length).unwrap_or(0).min(limit).min(buffer.len());
            Some(Value::str(buffer[..length].to_vec()))
        }
        None => Some(Value::str(Vec::new())),
    })
}

fn no_length(interp: &Interp, function: &str, number: u16) -> Result<Option<Value>> {
    let message = format!("{function}(): Cannot get data of column #{number} (driver cannot determine length)");
    interp.warning(message)?;
    Ok(Some(Value::Bool(false)))
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// `odbc_fetch_row`: nothing but whether there was a row.
    Row,
    /// `odbc_fetch_array` and `odbc_fetch_object`: by name.
    Named,
    /// `odbc_fetch_into`: by number, into the second argument.
    Into,
}

fn fetch(interp: &Interp, args: &mut Args, way: Way) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let row_argument = if way == Way::Into { 2 } else { 1 };
    let row = args.non_null(row_argument).map(|_| args.int(row_argument));
    if row.is_some_and(|row| row < 1) {
        return Err(interp.argument_value_error(args, row_argument, "must be greater than or equal to 1"));
    }
    let function = args.function.name.clone();
    let mut data = hold(interp, &data)?;
    if data.columns.is_empty() {
        interp.warning(format!("{function}(): No tuples available at this result index"))?;
        return Ok(Value::Bool(false));
    }
    // An empty result still leaves an array in the variable.
    if way == Way::Into {
        let old = args.cell(1).replace(Value::array(Array::new()));
        drop(old);
    }
    let code = data.fetch(row);
    if !odbc::succeeded(code) {
        if code == odbc::ERROR {
            data.report(interp, &function, "SQLFetchScroll")?;
        }
        return Ok(Value::Bool(false));
    }
    match row {
        Some(row) if data.fetch_absolute => data.fetched = row,
        _ => data.fetched += 1,
    }
    if way == Way::Row {
        return Ok(Value::Bool(true));
    }
    let mut array = Array::new();
    for index in 0..data.columns.len() {
        let Some(value) = row_value(interp, &function, &mut data, index)? else {
            return Ok(Value::Bool(false));
        };
        if way == Way::Into {
            array.set(Key::Int(index as i64), value);
        } else {
            // PHP keeps a name of digits as a string key (zend_hash_str_update).
            // A column without a name is known by its value.
            let key = match &value {
                Value::String(text) if data.columns[index].name.is_empty() => Key::from_str_value(text),
                _ => Key::Str(Rc::new(data.columns[index].name.clone())),
            };
            array.set(key, value);
        }
    }
    if way == Way::Into {
        let columns = data.columns.len() as i64;
        let old = args.cell(1).replace(Value::array(array));
        drop(old);
        return Ok(Value::Int(columns));
    }
    Ok(Value::array(array))
}

fn fetch_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    match fetch(interp, args, Way::Named)? {
        Value::Array(row) => Ok(Value::Object(interp.new_std_class((*row).clone())?)),
        other => Ok(other),
    }
}

/// Echoes a column too long to return, piece by piece.
fn stream(interp: &Interp, function: &str, data: &mut Data, number: u16, value_kind: i16) -> Result<Value> {
    let mut buffer = vec![0; if value_kind == odbc::C_CHAR { 4096 } else { 4095 }];
    loop {
        let (code, length) = data.statement.get_data(number, value_kind, &mut buffer);
        if code == odbc::ERROR {
            data.report(interp, function, "SQLGetData")?;
            return Ok(Value::Bool(false));
        }
        if !odbc::succeeded(code) {
            interp.warning(format!("{function}(): Cannot get data of column #{number} (retcode {code})"))?;
            return Ok(Value::Bool(false));
        }
        if length == odbc::NULL_DATA {
            return Ok(Value::Null);
        }
        if length == odbc::NO_TOTAL {
            no_length(interp, function, number)?;
            return Ok(Value::Bool(false));
        }
        // The last byte of a full piece of text is its NUL.
        let written = if code == odbc::SUCCESS_WITH_INFO { 4095 } else { length as usize };
        interp.echo(&buffer[..written.min(buffer.len())])?;
        if code == odbc::SUCCESS {
            return Ok(Value::Bool(true));
        }
    }
}

fn result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let field = args.get(1);
    let function = args.function.name.clone();
    let mut data = hold(interp, &data)?;
    if data.columns.is_empty() {
        interp.warning(format!("{function}(): No tuples available at this result index"))?;
        return Ok(Value::Bool(false));
    }
    let index = match &field {
        Value::String(name) => match data.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name)) {
            Some(index) => index,
            None => {
                let mut message = format!("{function}(): Field ").into_bytes();
                message.extend_from_slice(name);
                message.extend_from_slice(b" not found");
                interp.warning(message)?;
                return Ok(Value::Bool(false));
            }
        },
        _ => {
            let number = args.int(1);
            if number < 1 || number as u64 > data.columns.len() as u64 {
                interp.warning(format!("{function}(): Field index is larger than the number of fields"))?;
                return Ok(Value::Bool(false));
            }
            number as usize - 1
        }
    };
    // Without an `odbc_fetch_row` before, the next row is fetched here.
    if data.fetched == 0 {
        let code = data.fetch(None);
        if !odbc::succeeded(code) {
            if code == odbc::ERROR {
                data.report(interp, &function, "SQLFetchScroll")?;
            }
            return Ok(Value::Bool(false));
        }
        data.fetched += 1;
    }
    let number = index as u16 + 1;
    let kind = data.columns[index].kind;
    if !is_read_on_demand(kind) {
        let Some(limit) = data.columns[index].bound else {
            return stream(interp, &function, &mut data, number, odbc::C_CHAR);
        };
        return Ok(match data.statement.bound_column(number) {
            Some((odbc::NULL_DATA, _)) => Value::Null,
            Some((odbc::NO_TOTAL, _)) => {
                no_length(interp, &function, number)?;
                Value::Bool(false)
            }
            Some((length, buffer)) => {
                let length = usize::try_from(length).unwrap_or(0).min(limit).min(buffer.len());
                Value::str(buffer[..length].to_vec())
            }
            None => Value::str(Vec::new()),
        });
    }
    let mut value_kind = odbc::C_CHAR;
    if is_binary(kind) {
        if data.binary_mode <= 1 {
            value_kind = odbc::C_BINARY;
        }
        if data.binary_mode <= 0 {
            return stream(interp, &function, &mut data, number, value_kind);
        }
    }
    if is_long(kind) && data.long_read_length <= 0 {
        return stream(interp, &function, &mut data, number, value_kind);
    }
    let room = if data.long_read_length <= 0 { 4096 } else { data.long_read_length as usize };
    let mut buffer = interp.zeroed_buffer(room)?;
    let (code, length) = data.statement.get_data(number, value_kind, &mut buffer);
    if code == odbc::ERROR {
        data.report(interp, &function, "SQLGetData")?;
        return Ok(Value::Bool(false));
    }
    if !odbc::succeeded(code) {
        interp.warning(format!("{function}(): Cannot get data of column #{number} (retcode {code})"))?;
        return Ok(Value::Bool(false));
    }
    if length == odbc::NULL_DATA {
        return Ok(Value::Null);
    }
    if length == odbc::NO_TOTAL {
        no_length(interp, &function, number)?;
        return Ok(Value::Bool(false));
    }
    // Text loses the byte its NUL takes.
    let text = matches!(kind, odbc::LONGVARCHAR | odbc::WLONGVARCHAR);
    let kept = if code == odbc::SUCCESS_WITH_INFO { room - usize::from(text) } else { length as usize };
    buffer.truncate(kept);
    Ok(Value::str(buffer))
}

/// Prints the rows that are left as an HTML table.
fn result_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let format = args.non_null(1).map(|_| args.str(1));
    let function = args.function.name.clone();
    let mut data = hold(interp, &data)?;
    if data.columns.is_empty() {
        interp.warning(format!("{function}(): No tuples available at this result index"))?;
        return Ok(Value::Bool(false));
    }
    let mut code = data.fetch(None);
    if !odbc::succeeded(code) {
        interp.echo(b"<h2>No rows found</h2>\n")?;
        return Ok(Value::Int(0));
    }
    let mut head = b"<table".to_vec();
    if let Some(format) = format {
        head.push(b' ');
        head.extend_from_slice(&format);
        head.push(b' ');
    }
    head.extend_from_slice(b"><tr>");
    for column in &data.columns {
        head.extend_from_slice(b"<th>");
        head.extend_from_slice(&column.name);
        head.extend_from_slice(b"</th>");
    }
    head.extend_from_slice(b"</tr>\n");
    interp.echo(&head)?;
    let mut buffer = Vec::new();
    while odbc::succeeded(code) {
        data.fetched += 1;
        interp.echo(b"<tr>")?;
        for index in 0..data.columns.len() {
            let number = index as u16 + 1;
            let kind = data.columns[index].kind;
            if !is_read_on_demand(kind) {
                let cell = match data.statement.bound_column(number) {
                    Some((odbc::NULL_DATA, _)) => b"<td>NULL</td>".to_vec(),
                    Some((odbc::NO_TOTAL, _)) => {
                        no_length(interp, &function, number)?;
                        b"<td>FALSE</td>".to_vec()
                    }
                    Some((_, text)) => {
                        let text = text.split(|&b| b == 0).next().unwrap_or_default();
                        [b"<td>", text, b"</td>"].concat()
                    }
                    None => b"<td></td>".to_vec(),
                };
                interp.echo(&cell)?;
                continue;
            }
            let mut value_kind = odbc::C_CHAR;
            if is_binary(kind) {
                if data.binary_mode <= 0 {
                    interp.echo(b"<td>Not printable</td>")?;
                    continue;
                }
                if data.binary_mode <= 1 {
                    value_kind = odbc::C_BINARY;
                }
            }
            if is_long(kind) && data.long_read_length <= 0 {
                interp.echo(b"<td>Not printable</td>")?;
                continue;
            }
            let room = usize::try_from(data.long_read_length).unwrap_or(0);
            if buffer.len() != room.max(1) {
                buffer = interp.zeroed_buffer(room.max(1))?;
            }
            let (got, length) = data.statement.get_data(number, value_kind, &mut buffer);
            interp.echo(b"<td>")?;
            if got == odbc::ERROR {
                data.report(interp, &function, "SQLGetData")?;
                interp.echo(b"</td></tr></table>")?;
                return Ok(Value::Bool(false));
            }
            let failed = match got {
                odbc::SUCCESS_WITH_INFO if length == odbc::NO_TOTAL => {
                    Some("(driver cannot determine length)".to_string())
                }
                odbc::SUCCESS_WITH_INFO => {
                    interp.echo(&buffer[..room.min(buffer.len())])?;
                    None
                }
                odbc::SUCCESS if length == odbc::NULL_DATA => {
                    interp.echo(b"<td>NULL</td>")?;
                    continue;
                }
                odbc::SUCCESS => {
                    let length = usize::try_from(length).unwrap_or(0).min(buffer.len());
                    interp.echo(&buffer[..length])?;
                    None
                }
                _ => Some(format!("(retcode {got})")),
            };
            if let Some(why) = failed {
                interp.echo(b"</td></tr></table>")?;
                interp.warning(format!("{function}(): Cannot get data of column #{number} {why}"))?;
                return Ok(Value::Bool(false));
            }
            interp.echo(b"</td>")?;
        }
        interp.echo(b"</tr>\n")?;
        code = data.fetch(None);
    }
    interp.echo(b"</table>\n")?;
    Ok(Value::Int(data.fetched))
}

pub(super) fn register(table: &mut Table) {
    table.add("odbc_fetch_row", |interp, args| fetch(interp, args, Way::Row));
    table.add("odbc_fetch_array", |interp, args| fetch(interp, args, Way::Named));
    table.add("odbc_fetch_into", |interp, args| fetch(interp, args, Way::Into));
    table.add("odbc_fetch_object", fetch_object);
    table.add("odbc_result", result);
    table.add("odbc_result_all", result_all);
}
