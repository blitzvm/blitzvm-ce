//! The sqlite3 extension on the SQLite library (`blitz-sqlite`).
//
// A close port of `ext/sqlite3/sqlite3.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Scott MacVicar.

mod database;
mod host;
mod statement;

use crate::builtin::{declared, Builtin, Handler};
use crate::ext::optional::Extension;
use indexmap::IndexMap;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "sqlite3",
    listed: true,
    functions: |_| {},
    methods,
    prelude: include_str!("sqlite3.php"),
    constants: include_str!("constants.tsv"),
    ini: &[("sqlite3.extension_dir", ""), ("sqlite3.defensive", "1")],
    owns: |_| false,
    start: |_| Ok(()),
    // Only the configuration file says where extensions come from.
    alter: |_, name, _| Ok(name != "sqlite3.extension_dir"),
};

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let all: [(&str, &[(&str, Handler)]); 3] = [
        ("SQLite3", database::METHODS),
        ("SQLite3Stmt", statement::METHODS),
        ("SQLite3Result", statement::RESULT_METHODS),
    ];
    for (class, methods) in all {
        for (method, handler) in methods {
            let name = format!("{class}::{method}");
            table.insert(name.clone(), Rc::new(declared(&name, *handler)));
        }
    }
}
