//! The functions that are given PHP source.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("zend_test_compile_to_ast", compile_to_ast);
    table.add("zend_test_compile_string", compile_string);
}

/// The source parsed and written out again.
fn compile_to_ast(interp: &Interp, args: &mut Args) -> Result<Value> {
    let program = blitz_syntax::parse(&args.str(0)).map_err(|error| interp.compile_error(error, b""))?;
    Ok(Value::str(blitz_syntax::unparse(&program.statements)))
}

/// `compile_string` and a run of what it gives. The position says where the
/// scanner begins: at a `#!` line, at the open tag or after it.
fn compile_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let source = args.str(0);
    let name = args.str(1);
    if name.contains(&0) {
        return Err(interp.argument_value_error(args, 1, "must not contain any null bytes"));
    }
    let source = match args.int(2) {
        0 if source.starts_with(b"#!") => {
            let line_end = source.iter().position(|&b| b == b'\n').map_or(source.len(), |at| at + 1);
            source[line_end..].to_vec()
        }
        2 => [b"<?php ".as_slice(), &source].concat(),
        _ => source.to_vec(),
    };
    interp.run_source(&source, &name)?;
    Ok(Value::Null)
}
