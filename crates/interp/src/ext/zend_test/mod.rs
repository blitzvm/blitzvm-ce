//! The zend_test extension: what PHP's own tests use to reach parts of the
//! engine from a script. Most of it is in `zend_test.php`.
//!
//! Behaviour follows php-src ext/zend_test/test.c (BSD-3-Clause, The PHP Group
//! and Contributors; see THIRD_PARTY_NOTICES.md).

pub mod observer;
mod source;
mod zpp;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::errors::E_WARNING;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};

pub const EXTENSION: Extension = Extension {
    name: "zend_test",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("zend_test.php"),
    constants: "",
    ini: &[
        ("zend_test.limit_copy_file_range", "-1"),
        ("zend_test.not_empty_str_test", "val"),
        ("zend_test.observer.enabled", "0"),
        ("zend_test.observer.execute_internal", "0"),
        ("zend_test.observer.observe_all", "0"),
        ("zend_test.observer.observe_function_names", ""),
        ("zend_test.observer.observe_functions", "0"),
        ("zend_test.observer.observe_includes", "0"),
        ("zend_test.observer.show_init_backtrace", "0"),
        ("zend_test.observer.show_output", "1"),
        ("zend_test.observer.show_return_type", "0"),
        ("zend_test.observer.show_return_value", "0"),
        ("zend_test.print_stderr_mshutdown", "0"),
        ("zend_test.quantity_value", "0"),
        ("zend_test.register_passes", "0"),
        ("zend_test.replace_zend_execute_ex", "0"),
        ("zend_test.str_test", ""),
        ("zend_test.warn_on_startup", "0"),
    ],
    owns: |name| name.starts_with("zend_") || name == "get_open_basedir",
    start,
    // `OnUpdateStrNotEmpty`
    alter: |_, name, value| Ok(name != "zend_test.not_empty_str_test" || !value.is_empty()),
};

/// `OnUpdateZendTestWarnOnStartup`
fn start(interp: &Interp) -> Result<()> {
    let on = |name| interp.ini.get_bool(name);
    if on("zend_test.observer.enabled") || on("zend_test.observer.execute_internal") {
        interp.observer.get_or_init(Default::default);
    }
    if interp.ini.get_bool("zend_test.warn_on_startup") {
        interp.diagnose(E_WARNING, b"Test startup warning from zend_test")?;
    }
    Ok(())
}

fn register(table: &mut Table) {
    zpp::register(table);
    source::register(table);
    table.add("zend_trigger_bailout", |interp, _| Err(interp.fatal("Bailout")));
    table.add("zend_test_callback", callback);
    table.add_helper("__zend_test_parse_post", "body:string:;content_type:string:;length:int:", parse_post);
    table.add("zend_test_zend_ini_parse_quantity", parse_quantity);
    table.add("zend_test_zend_ini_str", |interp, _| Ok(Value::str(interp.ini.get("zend_test.str_test").unwrap_or_default())));
    table.add("zend_test_zstr_init_literal", |_, _| Ok(Value::str(b"foo\0bar".to_vec())));
    table.add("zend_get_current_func_name", current_function_name);
    table.add("zend_call_method_if_exists", call_method_if_exists);
    table.add("zend_test_zend_call_stack_get", call_stack);
}

fn callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.call_value(&args.get(0), Vec::new())?;
    Ok(Value::Null)
}

/// The `$_POST` and `$_FILES` of a body, for `zend_test_handle_post_data`.
fn parse_post(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = usize::try_from(args.int(2)).unwrap_or(0);
    let (post, files) = crate::web::input::parse_given(interp, &args.str(1), &args.str(0), length)?;
    Ok(Value::array(Array::from_values([Value::array(post), Value::array(files)])))
}

fn parse_quantity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (number, wrong) = crate::quantity::quantity(&args.str(0));
    if let Some(wrong) = wrong {
        interp.diagnose(E_WARNING, wrong.as_bytes())?;
    }
    Ok(Value::Int(number))
}

/// The function the call is written in, `Class::method` for a method.
fn current_function_name(interp: &Interp, _: &mut Args) -> Result<Value> {
    let stack = interp.stack.borrow();
    // The last entry is this function's own.
    let caller = stack.len().checked_sub(2).map(|at| &stack[at]);
    let name = match caller {
        Some(entry) => match &entry.class {
            Some((class, _)) => [class.as_slice(), b"::", entry.function.as_slice()].concat(),
            None => entry.function.to_vec(),
        },
        None => b"main".to_vec(),
    };
    Ok(Value::str(name))
}

/// `zend_call_method_if_exists`: null where the method cannot be called.
fn call_method_if_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut callable = Array::new();
    callable.set(Key::Int(0), args.get(0));
    callable.set(Key::Int(1), args.get(1));
    let callable = Value::array(callable);
    if interp.resolve_callable(&callable)?.is_err() {
        return Ok(Value::Null);
    }
    interp.call_value(&callable, args.rest(2))
}

fn call_stack(interp: &Interp, _: &mut Args) -> Result<Value> {
    let (base, max_size, position) = interp.call_stack();
    let mut result = Array::new();
    for (key, address) in [
        ("base", base),
        ("max_size", max_size),
        ("position", position),
        ("EG(stack_limit)", base.saturating_sub(max_size)),
    ] {
        result.set(Key::from_bytes(key.as_bytes()), Value::str(format!("{address:#x}").into_bytes()));
    }
    Ok(Value::array(result))
}
