//! `fgetcsv` and `fputcsv`. Records are split by the parser of
//! `str_getcsv`; writing follows php_fputcsv (php-src ext/standard/file.c,
//! BSD-3-Clause, The PHP Group and Contributors).

use super::stream::{with_stream, write_resource};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::strings::csv::{fields_array, parse_record, Dialect};
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("fgetcsv", fgetcsv);
    table.add("fputcsv", fputcsv);
}

/// The separator, enclosure and escape arguments, starting at `first`.
fn dialect(interp: &Interp, function: &str, args: &Args, first: usize) -> Result<Dialect> {
    let single = |index: usize, name: &str, default: u8| {
        if index >= args.len() {
            return Ok(default);
        }
        match args.str(index).as_slice() {
            &[c] => Ok(c),
            _ => Err(interp.value_error(format!(
                "{function}(): Argument #{} (${name}) must be a single character",
                index + 1
            ))),
        }
    };
    let delimiter = single(first, "separator", b',')?;
    let enclosure = single(first + 1, "enclosure", b'"')?;
    let escape = if args.len() > first + 2 {
        match args.str(first + 2).as_slice() {
            [] => None,
            &[c] => Some(c),
            _ => {
                return Err(interp.value_error(format!(
                    "{function}(): Argument #{} ($escape) must be empty or a single character",
                    first + 3
                )));
            }
        }
    } else {
        interp.deprecated(format!(
            "{function}(): the $escape parameter must be provided as its default value will change"
        ))?;
        Some(b'\\')
    };
    Ok(Dialect { delimiter, enclosure, escape })
}

fn fgetcsv(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_stream(interp, "fgetcsv", "stream", args.resource(0), |_| ())?;
    let dialect = dialect(interp, "fgetcsv", args, 2)?;
    let length = args.non_null(1).map_or(0, |v| blitz_runtime::convert::to_int(&v));
    if !(0..i64::MAX).contains(&length) {
        return Err(interp.value_error("fgetcsv(): Argument #2 ($length) must be between 0 and 9223372036854775806"));
    }
    // PHP has room for the whole line allocated before it reads one.
    if length > 0 {
        interp.check_allocation((length as usize).saturating_add(1))?;
    }
    let limit = if length == 0 { usize::MAX } else { length as usize };
    let record = with_stream(interp, "fgetcsv", "stream", args.resource(0), |s| {
        // A read error ends the data.
        let first = s.read_line(interp, limit).ok().flatten()?;
        Some(parse_record(&first, &dialect, || s.read_line(interp, usize::MAX).ok().flatten()))
    })?;
    Ok(match record {
        Some(fields) => Value::array(fields_array(fields)),
        None => Value::Bool(false),
    })
}

fn fputcsv(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_stream(interp, "fputcsv", "stream", args.resource(0), |_| ())?;
    let dialect = dialect(interp, "fputcsv", args, 2)?;
    let end_of_line = if args.len() > 5 { args.str(5).to_vec() } else { b"\n".to_vec() };
    let mut line = Vec::new();
    for (index, value) in args.array(1).values().enumerate() {
        if index > 0 {
            line.push(dialect.delimiter);
        }
        let field = interp.to_string(&value)?;
        write_field(&mut line, &field, &dialect);
    }
    line.extend_from_slice(&end_of_line);
    let written = write_resource(interp, "fputcsv", args.resource(0), &line)?;
    Ok(written.map_or(Value::Bool(false), |n| Value::Int(n as i64)))
}

/// A field is enclosed when it holds anything that would be misread.
fn write_field(line: &mut Vec<u8>, field: &[u8], dialect: &Dialect) {
    let special = |b: &u8| {
        *b == dialect.delimiter
            || *b == dialect.enclosure
            || Some(*b) == dialect.escape
            || matches!(b, b'\n' | b'\r' | b'\t' | b' ')
    };
    if !field.iter().any(special) {
        line.extend_from_slice(field);
        return;
    }
    line.push(dialect.enclosure);
    // An enclosure is doubled unless the escape character is before it.
    let mut escaped = false;
    for &b in field {
        if Some(b) == dialect.escape {
            escaped = true;
        } else if !escaped && b == dialect.enclosure {
            line.push(dialect.enclosure);
        } else {
            escaped = false;
        }
        line.push(b);
    }
    line.push(dialect.enclosure);
}
