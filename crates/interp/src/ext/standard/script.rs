//! What a script can ask about itself, its configuration and its connection.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::os::unix::fs::MetadataExt;

pub fn register(table: &mut Table) {
    table.add("get_cfg_var", get_cfg_var);
    table.add("set_time_limit", set_time_limit);
    table.add("ignore_user_abort", ignore_user_abort);
    table.add("connection_aborted", connection_aborted);
    table.add("connection_status", connection_status);
    table.add("getmyuid", getmyuid);
    table.add("getmygid", getmygid);
    table.add("getmyinode", getmyinode);
    table.add("getlastmod", getlastmod);
    table.add("sys_getloadavg", sys_getloadavg);
}

/// The value the setting had when the script started; there is no php.ini, so
/// only `-d` and the defaults of the command line set one.
fn get_cfg_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    // `php_ini_parser_cb`: `name[key]=value` lines gather into an array.
    let mut entries = Array::new();
    for (key, value) in interp.ini.configured_entries(&name) {
        let value = Value::str(value.to_vec());
        if key.is_empty() {
            entries.push(value);
        } else {
            entries.set(Key::from_bytes(key.as_bytes()), value);
        }
    }
    if !entries.is_empty() {
        return Ok(Value::array(entries));
    }
    Ok(interp.ini.configured(&name).map_or(Value::Bool(false), Value::str))
}

/// The time counts from here; a script on the command line has no limit to
/// begin with.
fn set_time_limit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seconds = args.int(0);
    interp.ini.set("max_execution_time", seconds.to_string().into_bytes());
    interp.restart_time_limit();
    Ok(Value::Bool(true))
}

fn ignore_user_abort(interp: &Interp, args: &mut Args) -> Result<Value> {
    let old = interp.ini.get_int("ignore_user_abort");
    if args.non_null(0).is_some() {
        let value = if args.bool(0) { "1" } else { "0" };
        interp.ini.set("ignore_user_abort", value.into());
    }
    Ok(Value::Int(old))
}

fn connection_aborted(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(interp.aborted.get())))
}

fn connection_status(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(interp.aborted.get())))
}

/// Something about the file of the script that was started.
fn of_script(interp: &Interp, field: impl FnOnce(&std::fs::Metadata) -> i64) -> Value {
    // The whole name, which holds after a `chdir` (`sapi_get_stat`).
    let script = interp.path_translated.borrow().clone();
    std::fs::metadata(crate::include::os_path(&script))
        .map_or(Value::Bool(false), |metadata| Value::Int(field(&metadata)))
}

fn getmyuid(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(of_script(interp, |m| i64::from(m.uid())))
}

fn getmygid(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(of_script(interp, |m| i64::from(m.gid())))
}

fn getmyinode(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(of_script(interp, |m| m.ino() as i64))
}

fn getlastmod(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(of_script(interp, |m| m.mtime()))
}

fn sys_getloadavg(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let text = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let loads: Vec<Value> = text.split_whitespace().take(3).filter_map(|n| n.parse().ok()).map(Value::Float).collect();
    Ok(if loads.len() == 3 { Value::array(Array::from_values(loads)) } else { Value::Bool(false) })
}
