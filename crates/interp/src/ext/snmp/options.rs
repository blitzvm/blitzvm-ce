//! The functions that change how the library reads MIB files and prints.
//!
//! Follows `ext/snmp/snmp.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{Globals, c_string, case_name, warning, without_nul};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_netsnmp::{flag, number};
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("snmp_get_quick_print", get_quick_print);
    table.add("snmp_set_quick_print", set_quick_print);
    table.add("snmp_set_enum_print", set_enum_print);
    table.add("snmp_set_mib_option", set_mib_option);
    table.add("snmp_set_string_output_format", set_string_output_format);
    table.add("snmp_set_output_option", set_output_option);
    table.add("snmp_set_oid_output_format", set_oid_output_format);
    table.alias("snmp_set_oid_numeric_print", "snmp_set_oid_output_format");
    table.add("snmp_set_valueretrieval", set_valueretrieval);
    table.add("snmp_get_valueretrieval", get_valueretrieval);
    table.add("snmp_read_mib", read_mib);
    table.add("snmp_init_mib", init_mib);
}

/// The library's number of a case of `Snmp\OidOutput`.
pub fn oid_output_case(name: &[u8]) -> i32 {
    match name {
        b"Suffix" => 1,
        b"Module" => 2,
        b"Full" => 3,
        b"Numeric" => 4,
        b"Ucd" => 5,
        _ => 6,
    }
}

/// The library's number of a case of `Snmp\StringOutput`.
pub fn string_output_case(name: &[u8]) -> i32 {
    match name {
        b"Guess" => 1,
        b"Ascii" => 2,
        _ => 3,
    }
}

fn get_quick_print(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Bool(blitz_netsnmp::flag_of(flag::QUICK_PRINT)))
}

fn set_quick_print(_: &Interp, args: &mut Args) -> Result<Value> {
    blitz_netsnmp::set_flag(flag::QUICK_PRINT, args.bool(0));
    Ok(Value::Bool(true))
}

fn set_enum_print(_: &Interp, args: &mut Args) -> Result<Value> {
    blitz_netsnmp::set_flag(flag::PRINT_NUMERIC_ENUM, args.bool(0));
    Ok(Value::Bool(true))
}

fn set_mib_option(_: &Interp, args: &mut Args) -> Result<Value> {
    let option = match case_name(&args.get(0)).as_slice() {
        b"AllowUnderscores" => flag::MIB_PARSE_LABEL,
        b"CommentTerm" => flag::MIB_COMMENT_TERM,
        _ => flag::MIB_REPLACE,
    };
    blitz_netsnmp::set_flag(option, args.bool(1));
    Ok(Value::Null)
}

fn set_string_output_format(_: &Interp, args: &mut Args) -> Result<Value> {
    blitz_netsnmp::set_number(number::STRING_OUTPUT_FORMAT, string_output_case(&case_name(&args.get(0))));
    Ok(Value::Null)
}

fn set_output_option(_: &Interp, args: &mut Args) -> Result<Value> {
    let option = match case_name(&args.get(0)).as_slice() {
        b"NumericIndex" => flag::DONT_BREAKDOWN_OIDS,
        b"EnumPrint" => flag::PRINT_NUMERIC_ENUM,
        b"EscapeQuotes" => flag::ESCAPE_QUOTES,
        b"QuickPrint" => flag::QUICK_PRINT,
        b"NumericTimeticks" => flag::NUMERIC_TIMETICKS,
        b"HexText" => flag::PRINT_HEX_TEXT,
        b"DontPrintUnits" => flag::DONT_PRINT_UNITS,
        _ => flag::EXTENDED_INDEX,
    };
    blitz_netsnmp::set_flag(option, args.bool(1));
    Ok(Value::Null)
}

fn set_oid_output_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let format = match args.get(0) {
        value @ Value::Object(_) => oid_output_case(&case_name(&value)),
        _ => match args.int(0) {
            format @ 1..=6 => format as i32,
            _ => return Err(interp.argument_value_error(args, 0, "must be a Snmp\\OidOutput constant")),
        },
    };
    blitz_netsnmp::set_number(number::OID_OUTPUT_FORMAT, format);
    Ok(Value::Bool(true))
}

fn set_valueretrieval(interp: &Interp, args: &mut Args) -> Result<Value> {
    let method = args.int(0);
    if !(0..=3).contains(&method) {
        return Err(interp.argument_value_error(
            args,
            0,
            "must be a bitmask of SNMP_VALUE_LIBRARY, SNMP_VALUE_PLAIN, and SNMP_VALUE_OBJECT",
        ));
    }
    interp.state::<Globals>().valueretrieval.set(method);
    Ok(Value::Bool(true))
}

fn get_valueretrieval(interp: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.state::<Globals>().valueretrieval.get()))
}

fn read_mib(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = without_nul(interp, args, 0)?;
    let Err(error) = blitz_netsnmp::read_mib(&c_string(&path)) else { return Ok(Value::Bool(true)) };
    let why = error.to_string();
    let why = why.split(" (os error").next().unwrap_or_default();
    let message = [&b"Error while reading MIB file '"[..], &path, b"': ", why.as_bytes()].concat();
    warning(interp, args, &message)?;
    Ok(Value::Bool(false))
}

fn init_mib(interp: &Interp, args: &mut Args) -> Result<Value> {
    let directories = match args.non_null(0) {
        Some(_) => Some(c_string(&without_nul(interp, args, 0)?)),
        None => None,
    };
    blitz_netsnmp::init_mib(directories.as_deref());
    Ok(Value::Null)
}
