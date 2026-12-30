//! A unit as text, for `--dump` and for the tests: one instruction a line.

use crate::bytecode::{Function, Unit};
use blitz_runtime::Value;
use std::fmt::Write;

pub fn dump(unit: &Unit) -> String {
    let mut out = String::new();
    dump_function(&mut out, "{main}", &unit.main);
    for function in &unit.functions {
        let name = function.decl.as_ref().map(|d| String::from_utf8_lossy(&d.full_name).into_owned());
        out.push('\n');
        dump_function(&mut out, &name.unwrap_or_default(), function);
    }
    out
}

fn scalar(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("float {f:?}"),
        Value::String(s) => format!("{:?}", String::from_utf8_lossy(s)),
        _ => value.type_name().to_string(),
    }
}

fn dump_function(out: &mut String, name: &str, function: &Function) {
    let _ = writeln!(out, "function {name}: {} temporaries", function.temporaries);
    for (i, variable) in function.variables.iter().enumerate() {
        let _ = writeln!(out, "  V{i} = ${}", String::from_utf8_lossy(variable));
    }
    for (i, constant) in function.constants.iter().enumerate() {
        let _ = writeln!(out, "  constant {i} = {}", scalar(constant));
    }
    for (i, name) in function.names.iter().enumerate() {
        let _ = writeln!(out, "  name {i} = {}", String::from_utf8_lossy(&name.resolved));
    }
    for (i, (instruction, line)) in function.instructions.iter().zip(&function.lines).enumerate() {
        let _ = writeln!(out, "  {i:04} L{line:<4} {instruction:?}");
    }
}
