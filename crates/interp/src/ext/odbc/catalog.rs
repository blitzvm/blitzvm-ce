//! The functions that list what a data source holds, each as a result.
//
// A port of `ext/odbc/php_odbc.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Stig Sæther Bakken, Andreas Karajannis, Frank M. Kromann, Daniel
// R. Kalowsky and others.

use super::result::{new_data, wrap};
use super::{connection, optional_path, sql_error};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_odbc::{self as odbc, Catalog};
use blitz_runtime::Value;

/// The names at the arguments `at`: nulls stay none.
fn names(interp: &Interp, args: &Args, at: &[usize]) -> Result<Vec<Option<Vec<u8>>>> {
    at.iter().map(|&index| optional_path(interp, args, index)).collect()
}

fn list(interp: &Interp, args: &mut Args, which: Catalog, call: &str, names: &[Option<Vec<u8>>]) -> Result<Value> {
    let conn = connection(interp, args, 0)?;
    let function = args.function.name.clone();
    let mut statement = match conn.odbc.statement() {
        Ok(statement) => statement,
        Err(odbc::INVALID_HANDLE) => {
            interp.warning(format!("{function}(): SQLAllocStmt error 'Invalid Handle'"))?;
            return Ok(Value::Bool(false));
        }
        Err(_) => {
            sql_error(interp, &function, Some(&conn), conn.odbc.diagnostic(), "SQLAllocStmt")?;
            return Ok(Value::Bool(false));
        }
    };
    let names: Vec<Option<&[u8]>> = names.iter().map(Option::as_deref).collect();
    if statement.catalog(which, &names) == odbc::ERROR {
        sql_error(interp, &function, Some(&conn), statement.diagnostic(1), call)?;
        return Ok(Value::Bool(false));
    }
    let mut data = new_data(conn, statement, false);
    if data.statement.column_count() > 0 {
        data.bind_columns(interp, &function)?;
    }
    wrap(interp, data)
}

/// Access databases find a table's information only without an empty schema.
fn drop_empty_schema(names: &mut [Option<Vec<u8>>]) {
    let has_table = names[2].as_ref().is_some_and(|table| !table.is_empty());
    if has_table && names[1].as_ref().is_some_and(Vec::is_empty) {
        names[1] = None;
    }
}

fn tables(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut given = names(interp, args, &[1, 2, 3, 4])?;
    drop_empty_schema(&mut given);
    list(interp, args, Catalog::Tables, "SQLTables", &given)
}

fn columns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut given = names(interp, args, &[1, 2, 3, 4])?;
    drop_empty_schema(&mut given);
    list(interp, args, Catalog::Columns, "SQLColumns", &given)
}

fn column_privileges(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = names(interp, args, &[1, 2, 3, 4])?;
    list(interp, args, Catalog::ColumnPrivileges, "SQLColumnPrivileges", &given)
}

fn foreign_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = names(interp, args, &[1, 2, 3, 4, 5, 6])?;
    list(interp, args, Catalog::ForeignKeys, "SQLForeignKeys", &given)
}

fn type_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    // SQL_ALL_TYPES is 0.
    let kind = args.int_or(1, 0) as i16;
    list(interp, args, Catalog::TypeInfo(kind), "SQLGetTypeInfo", &[])
}

fn primary_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = names(interp, args, &[1, 2, 3])?;
    list(interp, args, Catalog::PrimaryKeys, "SQLPrimaryKeys", &given)
}

fn procedure_columns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = names(interp, args, &[1, 2, 3, 4])?;
    list(interp, args, Catalog::ProcedureColumns, "SQLProcedureColumns", &given)
}

fn procedures(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = names(interp, args, &[1, 2, 3])?;
    list(interp, args, Catalog::Procedures, "SQLProcedures", &given)
}

fn special_columns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let which = Catalog::SpecialColumns {
        kind: args.int(1) as u16,
        scope: args.int(5) as u16,
        nullable: args.int(6) as u16,
    };
    let given = names(interp, args, &[2, 3, 4])?;
    list(interp, args, which, "SQLSpecialColumns", &given)
}

fn statistics(interp: &Interp, args: &mut Args) -> Result<Value> {
    let which = Catalog::Statistics { unique: args.int(4) as u16, accuracy: args.int(5) as u16 };
    let given = names(interp, args, &[1, 2, 3])?;
    list(interp, args, which, "SQLStatistics", &given)
}

fn table_privileges(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = names(interp, args, &[1, 2, 3])?;
    list(interp, args, Catalog::TablePrivileges, "SQLTablePrivileges", &given)
}

pub(super) fn register(table: &mut Table) {
    table.add("odbc_tables", tables);
    table.add("odbc_columns", columns);
    table.add("odbc_columnprivileges", column_privileges);
    table.add("odbc_foreignkeys", foreign_keys);
    table.add("odbc_gettypeinfo", type_info);
    table.add("odbc_primarykeys", primary_keys);
    table.add("odbc_procedurecolumns", procedure_columns);
    table.add("odbc_procedures", procedures);
    table.add("odbc_specialcolumns", special_columns);
    table.add("odbc_statistics", statistics);
    table.add("odbc_tableprivileges", table_privileges);
}
