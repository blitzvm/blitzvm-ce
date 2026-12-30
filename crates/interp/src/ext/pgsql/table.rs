//! Whole tables: their columns, and rows written and read as arrays.
//
// A port of parts of `ext/pgsql/pgsql.c` of php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Zeev Suraski, Jouni Ahto, Yasuo Ohgaki, Chris Kings-Lynne.

use super::result::{all_rows, object, ASSOC, NUM};
use super::{link, Conn};
use super::query::failed;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_pq as pq;
use blitz_runtime::{convert, Array, Key, Value};

const IGNORE_DEFAULT: i64 = 2;
const FORCE_NULL: i64 = 4;
const IGNORE_NOT_NULL: i64 = 8;
const CONVERT_OPTIONS: i64 = IGNORE_DEFAULT | FORCE_NULL | IGNORE_NOT_NULL;
const NO_CONVERT: i64 = 256;
const EXEC: i64 = 512;
const ASYNC: i64 = 1024;
const STRING: i64 = 2048;
const ESCAPE: i64 = 4096;

const INTEGER: &str = r"#^([+-]{0,1}[0-9]+)$#n";
const DECIMAL: &str = r"#^[-+]?[0-9]*\.?[0-9]+([eE][-+]?[0-9]+)?$#n";
const INFINITY: &str = r"#^[+-]{0,1}(inf)(inity){0,1}$#ni";
const DIGITS: &str = r"#^[0-9]+$#n";
const IPV4: &str = r"#^((25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])\.){3,3}(25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])(\/[0-9]{1,3})?$#n";
const IPV6: &str = r"#^(([0-9a-fA-F]{1,4}:){7,7}[0-9a-fA-F]{1,4}|([0-9a-fA-F]{1,4}:){1,7}:|([0-9a-fA-F]{1,4}:){1,6}:[0-9a-fA-F]{1,4}|([0-9a-fA-F]{1,4}:){1,5}(:[0-9a-fA-F]{1,4}){1,2}|([0-9a-fA-F]{1,4}:){1,4}(:[0-9a-fA-F]{1,4}){1,3}|([0-9a-fA-F]{1,4}:){1,3}(:[0-9a-fA-F]{1,4}){1,4}|([0-9a-fA-F]{1,4}:){1,2}(:[0-9a-fA-F]{1,4}){1,5}|[0-9a-fA-F]{1,4}:((:[0-9a-fA-F]{1,4}){1,6})|:((:[0-9a-fA-F]{1,4}){1,7}|:)|fe80:(:[0-9a-fA-F]{0,4}){0,4}%[0-9a-zA-Z]{1,}|::(ffff(:0{1,4}){0,1}:){0,1}((25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])\.){3,3}(25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])|([0-9a-fA-F]{1,4}:){1,4}:((25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])\.){3,3}(25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9]))(\/[0-9]{1,3})?$#n";
const TIMESTAMP: &str = r"#^([0-9]{4}[/-][0-9]{1,2}[/-][0-9]{1,2})(([ \t]+|T)(([0-9]{1,2}:[0-9]{1,2}){1}(:[0-9]{1,2}){0,1}(\.[0-9]+){0,1}([ \t]*([+-][0-9]{1,4}(:[0-9]{1,2}){0,1}|[-a-zA-Z_/+]{1,50})){0,1})){0,1}$#ni";
const DATE: &str = r"#^([0-9]{4}[/-][0-9]{1,2}[/-][0-9]{1,2})$#ni";
const TIME: &str = r"#^(([0-9]{1,2}:[0-9]{1,2}){1}(:[0-9]{1,2}){0,1}){0,1}$#ni";
const INTERVAL: &str = concat!(
    r"#^(@?[ \t]+)?((([-+]?[ \t]+)?[0-9]+(\.[0-9]*)?[ \t]*",
    r"(millenniums|millennia|millennium|mil|mils|centuries|century|cent|c|decades|decade|dec|decs|years|year|y|",
    r"months|month|mon|weeks|week|w|days|day|d|hours|hour|hr|hrs|h|minutes|minute|mins|min|m|seconds|second|secs|sec|s))+|",
    r"((([-+]?[ \t]+)?[0-9]+(\.[0-9]*)?[ \t]*",
    r"(millenniums|millennia|millennium|mil|mils|centuries|century|cent|c|decades|decade|dec|decs|years|year|y|",
    r"months|month|mon|weeks|week|w|days|day|d))+",
    r"([-+]?[ \t]+([0-9]+[ \t]+)+(([0-9]{1,2}:){0,2}[0-9]{0,2}))?))",
    r"([ \t]+ago)?$#ni"
);
const MACADDR: &str = r"#^([0-9a-f]{2,2}:){5,5}[0-9a-f]{2,2}$#ni";

pub fn register(table: &mut Table) {
    table.add("pg_meta_data", meta_data);
    table.add("pg_convert", convert_values);
    table.add("pg_insert", insert);
    table.add("pg_update", update);
    table.add("pg_delete", delete);
    table.add("pg_select", select);
}

/// A column as the catalogue describes it.
struct Column {
    name: Vec<u8>,
    number: i64,
    type_: Vec<u8>,
    length: i64,
    not_null: bool,
    has_default: bool,
    dimensions: i64,
    /// The kind of the type: `b`ase, `e`num, `c`omposite, `p`seudo.
    kind: Vec<u8>,
    description: Vec<u8>,
}

/// The table name argument, which must not be empty.
fn table_name(interp: &Interp, args: &Args) -> Result<Vec<u8>> {
    let name = args.str(1);
    if name.is_empty() {
        return Err(interp.argument_value_error(args, 1, "must not be empty"));
    }
    Ok(name.to_vec())
}

/// The columns of `table` or `schema.table`; `None` after a warning.
fn columns(interp: &Interp, function: &str, conn: &Conn, table: &[u8], extended: bool) -> Result<Option<Vec<Column>>> {
    let shown = String::from_utf8_lossy(table);
    if table.iter().all(|&b| b == b'.') {
        let why = format!("{function}(): Argument #2 ($table_name) must be specified ({shown})");
        return Err(interp.value_error(why));
    }
    let mut parts = table.splitn(2, |&b| b == b'.').filter(|p| !p.is_empty());
    let first = parts.next().unwrap_or_default();
    let (schema, name) = match parts.next() {
        Some(name) => (first, name),
        None => (&b"public"[..], first),
    };
    let failed = |what: &str| interp.warning(format!("{function}(): Escaping table {what} '{shown}' failed"));
    let Some(name) = conn.pq.escape_string(name) else {
        failed("name")?;
        return Ok(None);
    };
    let Some(schema) = conn.pq.escape_string(schema) else {
        failed("namespace")?;
        return Ok(None);
    };
    let (more, join) = if extended {
        (
            ", d.description",
            " LEFT JOIN pg_description d ON (d.objoid=a.attrelid AND d.objsubid=a.attnum AND c.oid=d.objoid)",
        )
    } else {
        ("", "")
    };
    let sql = [
        format!(
            "SELECT a.attname, a.attnum, t.typname, a.attlen, a.attnotnull, a.atthasdef, a.attndims, t.typtype{more} \
             FROM pg_class as c  JOIN pg_attribute a ON (a.attrelid = c.oid)  JOIN pg_type t ON (a.atttypid = t.oid) \
              JOIN pg_namespace n ON (c.relnamespace = n.oid){join} WHERE a.attnum > 0 AND c.relname = '"
        )
        .as_bytes(),
        &name,
        b"' AND n.nspname = '",
        &schema,
        b"' ORDER BY a.attnum;",
    ]
    .concat();
    let found = conn.pq.exec(&sql).filter(|r| r.status() == pq::TUPLES_OK && r.rows() > 0);
    let Some(found) = found else {
        interp.warning(format!("{function}(): Table '{shown}' doesn't exists"))?;
        return Ok(None);
    };
    let columns = (0..found.rows()).map(|row| {
        let text = |column| found.value(row, column).to_vec();
        let number = |column| convert::to_int(&Value::str(text(column)));
        Column {
            name: text(0),
            number: number(1),
            type_: text(2),
            length: number(3),
            not_null: text(4) == b"t",
            has_default: text(5) == b"t",
            dimensions: number(6),
            kind: text(7),
            description: if extended { text(8) } else { Vec::new() },
        }
    });
    Ok(Some(columns.collect()))
}

fn meta_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let table = table_name(interp, args)?;
    let conn = link(interp, args, 0)?;
    let extended = args.bool(2);
    let Some(columns) = columns(interp, &args.function.name, &conn, &table, extended)? else {
        return Ok(Value::Bool(false));
    };
    let mut meta = Array::new();
    for column in columns {
        let mut entry = Array::new();
        entry.set_str("num", Value::Int(column.number));
        entry.set_str("type", Value::str(column.type_));
        entry.set_str("len", Value::Int(column.length));
        entry.set_str("not null", Value::Bool(column.not_null));
        entry.set_str("has default", Value::Bool(column.has_default));
        entry.set_str("array dims", Value::Int(column.dimensions));
        entry.set_str("is enum", Value::Bool(column.kind == b"e"));
        if extended {
            entry.set_str("is base", Value::Bool(column.kind == b"b"));
            entry.set_str("is composite", Value::Bool(column.kind == b"c"));
            entry.set_str("is pseudo", Value::Bool(column.kind == b"p"));
            entry.set_str("description", Value::str(column.description));
        }
        meta.set(Key::from_bytes(&column.name), Value::array(entry));
    }
    Ok(Value::array(meta))
}

/// Why a value does not fit its column.
enum Unfit {
    Type(&'static str),
    Value,
}

fn matches(interp: &Interp, pattern: &str, text: &[u8]) -> Result<bool> {
    if text.iter().any(|&b| matches!(b, b'\n' | b'\r' | 0)) {
        return Ok(false);
    }
    let found = interp.call_value(&Value::str("preg_match"), vec![Value::str(pattern), Value::str(text.to_vec())])?;
    Ok(convert::to_bool(&found))
}

fn sql_text(text: &str) -> Value {
    Value::str(text)
}

fn quoted(text: &[u8]) -> Value {
    Value::str([b"'", text, b"'"].concat())
}

/// A value as it is to stand in a statement for a column of type `type_`.
fn fit(
    interp: &Interp,
    conn: &Conn,
    type_: &[u8],
    value: &Value,
    options: i64,
) -> Result<std::result::Result<Value, Unfit>> {
    if value.is_null() {
        return Ok(Ok(sql_text("NULL")));
    }
    let empty_text = matches!(value, Value::String(s) if s.is_empty());
    let checked = |pattern: &str, text: &[u8]| -> Result<std::result::Result<Value, Unfit>> {
        Ok(if matches(interp, pattern, text)? { Ok(quoted(text)) } else { Err(Unfit::Type("string|null")) })
    };
    let fitted = match type_ {
        b"bool" | b"boolean" => match value {
            _ if empty_text => Ok(sql_text("NULL")),
            Value::String(s) => match s.as_slice() {
                b"t" | b"T" | b"y" | b"Y" | b"true" | b"True" | b"yes" | b"Yes" | b"1" => Ok(sql_text("'t'")),
                b"f" | b"F" | b"n" | b"N" | b"false" | b"False" | b"no" | b"No" | b"0" => Ok(sql_text("'f'")),
                _ => Err(Unfit::Value),
            },
            Value::Int(_) | Value::Bool(_) => Ok(sql_text(if convert::to_bool(value) { "'t'" } else { "'f'" })),
            _ => Err(Unfit::Type("string|null|int|bool")),
        },
        b"oid" | b"int2" | b"smallint" | b"int4" | b"integer" | b"int8" | b"bigint" => match value {
            _ if empty_text => Ok(sql_text("NULL")),
            Value::String(s) if matches(interp, INTEGER, s)? => Ok(value.clone()),
            Value::Int(_) => Ok(value.clone()),
            Value::Float(_) => Ok(Value::Int(convert::to_int(value))),
            _ => Err(Unfit::Type("int|null")),
        },
        b"numeric" | b"money" | b"float4" | b"real" | b"float8" | b"double precision" => match value {
            _ if empty_text => Ok(sql_text("NULL")),
            Value::String(s) if matches(interp, DECIMAL, s)? => Ok(value.clone()),
            Value::String(s) if matches(interp, INFINITY, s)? => Ok(quoted(s)),
            Value::Int(_) | Value::Float(_) => Ok(value.clone()),
            _ => Err(Unfit::Type(if type_ == b"money" { "money|int|null" } else { "float|int|null" })),
        },
        b"abstime" | b"reltime" | b"tinterval" => match value {
            _ if empty_text => Ok(sql_text("NULL")),
            Value::String(s) if matches(interp, DIGITS, s)? => Ok(Value::Int(convert::to_int(value))),
            Value::Int(_) | Value::Float(_) => Ok(Value::Int(convert::to_int(value))),
            _ => Err(Unfit::Type("int|null")),
        },
        b"cidr" | b"inet" => match value {
            _ if empty_text => Ok(sql_text("NULL")),
            Value::String(s) if matches(interp, IPV4, s)? || matches(interp, IPV6, s)? => Ok(quoted(s)),
            Value::String(_) => Err(Unfit::Value),
            _ => Err(Unfit::Type("string|null")),
        },
        b"time with time zone" | b"timetz" | b"timestamp without time zone" | b"timestamp"
        | b"timestamp with time zone" | b"timestamptz" => match value {
            _ if empty_text => Ok(sql_text("NULL")),
            Value::String(s) if s.eq_ignore_ascii_case(b"now()") => Ok(sql_text("NOW()")),
            Value::String(s) => checked(TIMESTAMP, s)?,
            _ => Err(Unfit::Type("string|null")),
        },
        b"date" | b"time" | b"interval" | b"macaddr" => {
            let pattern = match type_ {
                b"date" => DATE,
                b"time" => TIME,
                b"interval" => INTERVAL,
                _ => MACADDR,
            };
            match value {
                _ if empty_text => Ok(sql_text("NULL")),
                Value::String(s) => checked(pattern, s)?,
                _ => Err(Unfit::Type("string|null")),
            }
        }
        b"bytea" => match value {
            _ if empty_text => Ok(sql_text("NULL")),
            Value::String(s) => match conn.pq.escape_bytea(s) {
                Some(escaped) => Ok(quoted(&escaped)),
                None => Err(Unfit::Value),
            },
            Value::Int(_) | Value::Float(_) => Ok(Value::str(interp.to_string(value)?.to_vec())),
            _ => Err(Unfit::Type("string|null")),
        },
        // The rest, and types not known, are texts.
        _ => match value {
            Value::String(s) if s.is_empty() => {
                Ok(sql_text(if options & FORCE_NULL != 0 { "NULL" } else { "''" }))
            }
            Value::String(s) => match conn.pq.escape_string(s) {
                Some(escaped) => Ok(quoted(&escaped)),
                None => Err(Unfit::Value),
            },
            Value::Int(_) | Value::Float(_) => Ok(Value::str(interp.to_string(value)?.to_vec())),
            _ => Err(Unfit::Type("string|null")),
        },
    };
    Ok(fitted)
}

/// Whether the text is an identifier between quotes.
fn is_escaped(identifier: &[u8]) -> bool {
    let [b'"', inner @ .., b'"'] = identifier else {
        return false;
    };
    if inner.is_empty() {
        return false;
    }
    let mut bytes = inner.iter();
    while let Some(&b) = bytes.next() {
        if b == b'"' && bytes.next() != Some(&b'"') {
            return false;
        }
    }
    true
}

/// The values made to fit the columns of the table, under escaped names.
/// `None` after a warning or a notice.
fn converted(
    interp: &Interp,
    function: &str,
    conn: &Conn,
    table: &[u8],
    values: &Array,
    options: i64,
) -> Result<Option<Array>> {
    let Some(columns) = columns(interp, function, conn, table, false)? else {
        return Ok(None);
    };
    let mut result = Array::new();
    for (key, slot) in values.iter() {
        let Key::Str(field) = key else {
            return Err(interp.value_error("Array of values must be an associative array with string keys"));
        };
        let shown = String::from_utf8_lossy(field);
        let Some(column) = columns.iter().find(|c| c.name == field.as_slice()) else {
            interp.notice(format!("{function}(): Invalid field name ({shown}) in values"))?;
            return Ok(None);
        };
        let value = slot.get();
        if matches!(value, Value::Array(_) | Value::Object(_) | Value::Resource(_)) {
            let message = format!("Values must be of type string|int|float|bool|null, {} given", value.type_name());
            return Err(interp.type_error(message));
        }
        let type_name = String::from_utf8_lossy(&column.type_);
        let type_: &[u8] = if column.kind == b"e" { b"text" } else { &column.type_ };
        let fitted = match fit(interp, conn, type_, &value, options)? {
            Ok(fitted) => fitted,
            Err(Unfit::Type(wanted)) => {
                return Err(interp.type_error(format!(
                    "{function}(): Field \"{shown}\" must be of type {wanted}, {type_name} given"
                )));
            }
            Err(Unfit::Value) => {
                let given = interp.to_string(&value)?;
                let given = String::from_utf8_lossy(&given);
                let why = match type_ {
                    b"bool" | b"boolean" => format!("of type bool, invalid PostgreSQL string boolean value \"{given}\" given"),
                    b"cidr" | b"inet" => format!("a valid IPv4 or IPv6 address string, \"{given}\" given"),
                    _ => {
                        interp.notice(format!(
                            "{function}(): String value escaping failed for PostgreSQL '{type_name}' ({shown})"
                        ))?;
                        return Ok(None);
                    }
                };
                return Err(interp.value_error(format!("{function}(): Field \"{shown}\" must be {why}")));
            }
        };
        if matches!(&fitted, Value::String(s) if s.as_slice() == b"NULL") {
            if options & IGNORE_DEFAULT == 0 && column.has_default {
                continue;
            }
            if options & IGNORE_NOT_NULL == 0 && column.not_null {
                interp.notice(format!("{function}(): Detected NULL for 'NOT NULL' field '{shown}'"))?;
                return Ok(None);
            }
        }
        if is_escaped(field) {
            result.set(key.clone(), fitted);
        } else {
            let Some(name) = conn.pq.escape_identifier(field) else {
                interp.notice(format!("{function}(): Escaping field '{shown}' failed"))?;
                return Ok(None);
            };
            result.set(Key::from_bytes(&name), fitted);
        }
    }
    Ok(Some(result))
}

fn flush_leftover(interp: &Interp, function: &str, conn: &Conn) -> Result<()> {
    if conn.pq.set_nonblocking(true) != 0 {
        interp.notice(format!("{function}(): Cannot set connection to nonblocking mode"))?;
        return Ok(());
    }
    let left = conn.discard();
    conn.pq.set_nonblocking(false);
    if left > 0 {
        interp.notice(format!("{function}(): Detected unhandled result(s) in connection"))?;
    }
    Ok(())
}

fn convert_values(interp: &Interp, args: &mut Args) -> Result<Value> {
    let table = table_name(interp, args)?;
    let options = args.int(3);
    if options & !CONVERT_OPTIONS != 0 {
        let why = "must be a valid bit mask of PGSQL_CONV_IGNORE_DEFAULT, PGSQL_CONV_FORCE_NULL, and PGSQL_CONV_IGNORE_NOT_NULL";
        return Err(interp.argument_value_error(args, 3, why));
    }
    let conn = link(interp, args, 0)?;
    let function = &args.function.name;
    flush_leftover(interp, function, &conn)?;
    let values = converted(interp, function, &conn, &table, &args.array(2), options)?;
    Ok(values.map_or(Value::Bool(false), Value::array))
}

/// Appends a table or schema.table, escaped unless it already is.
fn push_table(interp: &Interp, function: &str, conn: &Conn, sql: &mut Vec<u8>, table: &[u8]) -> Result<bool> {
    for (index, part) in table.splitn(2, |&b| b == b'.').enumerate() {
        if index > 0 {
            sql.push(b'.');
        }
        if is_escaped(part) {
            sql.extend_from_slice(part);
        } else if let Some(escaped) = conn.pq.escape_identifier(part) {
            sql.extend_from_slice(&escaped);
        } else {
            let shown = String::from_utf8_lossy(table);
            interp.notice(format!("{function}(): Failed to escape table name '{shown}'"))?;
            return Ok(false);
        }
    }
    Ok(true)
}

/// Appends a value of a statement; false after a notice.
fn push_value(
    interp: &Interp,
    function: &str,
    conn: &Conn,
    sql: &mut Vec<u8>,
    field: &[u8],
    value: &Value,
    options: i64,
) -> Result<bool> {
    match value {
        Value::String(text) if options & ESCAPE != 0 => {
            let Some(escaped) = conn.pq.escape_string(text) else {
                let shown = String::from_utf8_lossy(field);
                interp.notice(format!("{function}(): Failed to escape field '{shown}' value"))?;
                return Ok(false);
            };
            sql.push(b'\'');
            sql.extend_from_slice(&escaped);
            sql.push(b'\'');
        }
        Value::String(text) => sql.extend_from_slice(text),
        Value::Int(number) => sql.extend_from_slice(number.to_string().as_bytes()),
        Value::Float(_) => {
            let text = interp.call_value(&Value::str("sprintf"), vec![Value::str("%.6G"), value.clone()])?;
            sql.extend_from_slice(&interp.to_string(&text)?);
        }
        Value::Null => sql.extend_from_slice(b"NULL"),
        _ => {
            let message = format!("Value must be of type string|int|float|null, {} given", value.type_name());
            return Err(interp.type_error(message));
        }
    }
    Ok(true)
}

/// The name of a field as the script gave it.
fn raw_name(key: &Key) -> &[u8] {
    match key {
        Key::Str(name) => name,
        Key::Int(_) => b"",
    }
}

/// The name of a field as it stands in a statement; `None` after a notice.
fn field_name(interp: &Interp, function: &str, conn: &Conn, key: &Key, options: i64) -> Result<Option<Vec<u8>>> {
    let Key::Str(field) = key else {
        return Err(interp.value_error("Array of values must be an associative array with string keys"));
    };
    if options & ESCAPE == 0 {
        return Ok(Some(field.to_vec()));
    }
    let escaped = conn.pq.escape_identifier(field);
    if escaped.is_none() {
        let shown = String::from_utf8_lossy(field);
        interp.notice(format!("{function}(): Failed to escape field '{shown}'"))?;
    }
    Ok(escaped)
}

/// Appends `a=1,b=2` or, for a condition, `a=1 AND b IS NULL`.
fn push_assignments(
    interp: &Interp,
    function: &str,
    conn: &Conn,
    sql: &mut Vec<u8>,
    values: &Array,
    condition: bool,
    options: i64,
) -> Result<bool> {
    for (index, (key, slot)) in values.iter().enumerate() {
        if index > 0 {
            sql.extend_from_slice(if condition { b" AND " } else { b"," });
        }
        let Some(name) = field_name(interp, function, conn, key, options)? else {
            return Ok(false);
        };
        let value = slot.get();
        sql.extend_from_slice(&name);
        let test = matches!(value, Value::Bool(_)) || matches!(&value, Value::String(s) if s.as_slice() == b"NULL");
        sql.extend_from_slice(if condition && test { b" IS " } else { b"=" });
        if !push_value(interp, function, conn, sql, raw_name(key), &value, options)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The values as they are to be written, converted unless told otherwise.
fn prepared(
    interp: &Interp,
    function: &str,
    conn: &Conn,
    table: &[u8],
    values: std::rc::Rc<Array>,
    options: i64,
) -> Result<Option<std::rc::Rc<Array>>> {
    if options & (NO_CONVERT | ESCAPE) != 0 {
        return Ok(Some(values));
    }
    let found = converted(interp, function, conn, table, &values, options & CONVERT_OPTIONS)?;
    Ok(found.map(std::rc::Rc::new))
}

/// Runs or sends a statement that returns no rows.
fn perform(interp: &Interp, function: &str, conn: &Conn, sql: &[u8], options: i64) -> Result<bool> {
    if options & ASYNC != 0 {
        return Ok(conn.pq.send_query(sql) != 0);
    }
    let done = conn.pq.exec(sql);
    conn.collect(interp, function)?;
    match done {
        Some(done) if done.status() == pq::COMMAND_OK => Ok(true),
        done => {
            let message = done.map_or_else(Vec::new, |d| d.error_message());
            interp.warning([format!("{function}(): ").as_bytes(), &message].concat())?;
            Ok(false)
        }
    }
}

fn insert_statement(
    interp: &Interp,
    function: &str,
    conn: &Conn,
    table: &[u8],
    values: std::rc::Rc<Array>,
    options: i64,
) -> Result<Option<Vec<u8>>> {
    let mut sql = b"INSERT INTO ".to_vec();
    if values.is_empty() {
        if !push_table(interp, function, conn, &mut sql, table)? {
            return Ok(None);
        }
        sql.extend_from_slice(b" DEFAULT VALUES");
        return Ok(Some(sql));
    }
    let Some(values) = prepared(interp, function, conn, table, values, options)? else {
        return Ok(None);
    };
    if !push_table(interp, function, conn, &mut sql, table)? {
        return Ok(None);
    }
    sql.extend_from_slice(b" (");
    let mut names = Vec::new();
    for (key, _) in values.iter() {
        let Some(name) = field_name(interp, function, conn, key, options)? else {
            return Ok(None);
        };
        names.push(name);
    }
    sql.extend_from_slice(&names.join(&b","[..]));
    sql.extend_from_slice(b") VALUES (");
    for (index, (key, slot)) in values.iter().enumerate() {
        if index > 0 {
            sql.push(b',');
        }
        if !push_value(interp, function, conn, &mut sql, raw_name(key), &slot.get(), options)? {
            return Ok(None);
        }
    }
    sql.extend_from_slice(b");");
    Ok(Some(sql))
}

fn insert(interp: &Interp, args: &mut Args) -> Result<Value> {
    let table = table_name(interp, args)?;
    let options = args.int_or(3, EXEC);
    if options & !(CONVERT_OPTIONS | NO_CONVERT | EXEC | ASYNC | STRING | ESCAPE) != 0 {
        let why = "must be a valid bit mask of PGSQL_CONV_IGNORE_DEFAULT, PGSQL_CONV_FORCE_NULL, \
                   PGSQL_CONV_IGNORE_NOT_NULL, PGSQL_DML_NO_CONV, PGSQL_DML_ESCAPE, PGSQL_DML_EXEC, PGSQL_DML_ASYNC, \
                   and PGSQL_DML_STRING";
        return Err(interp.argument_value_error(args, 3, why));
    }
    let conn = link(interp, args, 0)?;
    let function = &args.function.name;
    flush_leftover(interp, function, &conn)?;
    let Some(sql) = insert_statement(interp, function, &conn, &table, args.array(2), options & !EXEC)? else {
        return Ok(Value::Bool(false));
    };
    // Run here, the statement gives a result.
    if options & EXEC != 0 {
        let done = conn.pq.exec(&sql);
        conn.collect(interp, function)?;
        return match done {
            Some(done) if !failed(done.status()) => object(interp, &conn, done),
            _ => {
                conn.warn(interp, function, "Query failed")?;
                Ok(Value::Bool(false))
            }
        };
    }
    // Asked to send without waiting, `pg_insert` waits all the same.
    let sent = options & ASYNC != 0 && perform(interp, function, &conn, &sql, options & CONVERT_OPTIONS)?;
    if !sent && options & STRING == 0 {
        return Ok(Value::Bool(false));
    }
    Ok(if options & STRING != 0 { Value::str(sql) } else { Value::Bool(true) })
}

/// The end of `pg_update` and `pg_delete`.
fn finish(interp: &Interp, function: &str, conn: &Conn, mut sql: Vec<u8>, options: i64) -> Result<Value> {
    sql.push(b';');
    let ran = options & EXEC != 0 && perform(interp, function, conn, &sql, options)?;
    Ok(match (options & STRING != 0, ran) {
        (true, _) => Value::str(sql),
        (false, true) => Value::Bool(true),
        (false, false) => Value::Bool(false),
    })
}

fn update(interp: &Interp, args: &mut Args) -> Result<Value> {
    let table = table_name(interp, args)?;
    let options = args.int_or(4, EXEC);
    if options & !(CONVERT_OPTIONS | NO_CONVERT | EXEC | STRING | ESCAPE) != 0 {
        let why = "must be a valid bit mask of PGSQL_CONV_IGNORE_DEFAULT, PGSQL_CONV_FORCE_NULL, \
                   PGSQL_CONV_IGNORE_NOT_NULL, PGSQL_DML_NO_CONV, PGSQL_DML_ESCAPE, PGSQL_DML_EXEC, \
                   and PGSQL_DML_STRING";
        return Err(interp.argument_value_error(args, 4, why));
    }
    let conn = link(interp, args, 0)?;
    let function = &args.function.name;
    flush_leftover(interp, function, &conn)?;
    let (values, conditions) = (args.array(2), args.array(3));
    if values.is_empty() || conditions.is_empty() {
        return Ok(Value::Bool(false));
    }
    let Some(values) = prepared(interp, function, &conn, &table, values, options)? else {
        return Ok(Value::Bool(false));
    };
    let Some(conditions) = prepared(interp, function, &conn, &table, conditions, options)? else {
        return Ok(Value::Bool(false));
    };
    let mut sql = b"UPDATE ".to_vec();
    if !push_table(interp, function, &conn, &mut sql, &table)? {
        return Ok(Value::Bool(false));
    }
    sql.extend_from_slice(b" SET ");
    if !push_assignments(interp, function, &conn, &mut sql, &values, false, options)? {
        return Ok(Value::Bool(false));
    }
    sql.extend_from_slice(b" WHERE ");
    if !push_assignments(interp, function, &conn, &mut sql, &conditions, true, options)? {
        return Ok(Value::Bool(false));
    }
    finish(interp, function, &conn, sql, options)
}

fn delete(interp: &Interp, args: &mut Args) -> Result<Value> {
    let table = table_name(interp, args)?;
    let options = args.int_or(3, EXEC);
    if options & !(FORCE_NULL | NO_CONVERT | EXEC | STRING | ESCAPE) != 0 {
        let why = "must be a valid bit mask of PGSQL_CONV_FORCE_NULL, PGSQL_DML_NO_CONV, PGSQL_DML_ESCAPE, \
                   PGSQL_DML_EXEC, and PGSQL_DML_STRING";
        return Err(interp.argument_value_error(args, 3, why));
    }
    let conn = link(interp, args, 0)?;
    let function = &args.function.name;
    flush_leftover(interp, function, &conn)?;
    let conditions = args.array(2);
    if conditions.is_empty() {
        return Ok(Value::Bool(false));
    }
    let Some(conditions) = prepared(interp, function, &conn, &table, conditions, options)? else {
        return Ok(Value::Bool(false));
    };
    let mut sql = b"DELETE FROM ".to_vec();
    if !push_table(interp, function, &conn, &mut sql, &table)? {
        return Ok(Value::Bool(false));
    }
    sql.extend_from_slice(b" WHERE ");
    if !push_assignments(interp, function, &conn, &mut sql, &conditions, true, options)? {
        return Ok(Value::Bool(false));
    }
    finish(interp, function, &conn, sql, options)
}

fn select(interp: &Interp, args: &mut Args) -> Result<Value> {
    let table = table_name(interp, args)?;
    let options = args.int_or(3, EXEC);
    if options & !(FORCE_NULL | NO_CONVERT | EXEC | ASYNC | STRING | ESCAPE) != 0 {
        let why = "must be a valid bit mask of PGSQL_CONV_FORCE_NULL, PGSQL_DML_NO_CONV, PGSQL_DML_ESCAPE, \
                   PGSQL_DML_EXEC, PGSQL_DML_ASYNC, and PGSQL_DML_STRING";
        return Err(interp.argument_value_error(args, 3, why));
    }
    let mode = args.int_or(4, ASSOC);
    if mode & (ASSOC | NUM) == 0 {
        return Err(interp.argument_value_error(args, 4, "must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH"));
    }
    let conn = link(interp, args, 0)?;
    let function = &args.function.name;
    flush_leftover(interp, function, &conn)?;
    let mut sql = b"SELECT * FROM ".to_vec();
    let mut conditions = args.array(2);
    if !conditions.is_empty() {
        let Some(found) = prepared(interp, function, &conn, &table, conditions, options)? else {
            return Ok(Value::Bool(false));
        };
        conditions = found;
    }
    if !push_table(interp, function, &conn, &mut sql, &table)? {
        return Ok(Value::Bool(false));
    }
    if !conditions.is_empty() {
        sql.extend_from_slice(b" WHERE ");
        if !push_assignments(interp, function, &conn, &mut sql, &conditions, true, options)? {
            return Ok(Value::Bool(false));
        }
    }
    sql.push(b';');
    let found = conn.pq.exec(&sql);
    conn.collect(interp, function)?;
    let Some(found) = found.filter(|r| r.status() == pq::TUPLES_OK) else {
        let shown = String::from_utf8_lossy(&sql);
        interp.notice(format!("{function}(): Failed to execute '{shown}'"))?;
        return Ok(Value::Bool(false));
    };
    Ok(if options & STRING != 0 { Value::str(sql) } else { Value::array(all_rows(&found, mode)) })
}
