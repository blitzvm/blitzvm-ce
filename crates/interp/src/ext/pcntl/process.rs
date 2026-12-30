//! Copying and replacing the process, its children, priority, processors and
//! namespaces.

use super::{keep_error, type_error, value_error, warn};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::array::Array;
use blitz_runtime::{Key, Value};

pub(super) fn register(table: &mut Table) {
    table.add("pcntl_fork", fork);
    table.add("pcntl_exec", exec);
    table.add("pcntl_alarm", alarm);
    table.add("pcntl_wait", wait);
    table.add("pcntl_waitpid", waitpid);
    table.add("pcntl_waitid", waitid);
    table.add("pcntl_wifexited", |_, args| Ok(Value::Bool(blitz_pcntl::WIFEXITED(args.int(0) as i32))));
    table.add("pcntl_wifstopped", |_, args| Ok(Value::Bool(blitz_pcntl::WIFSTOPPED(args.int(0) as i32))));
    table.add("pcntl_wifsignaled", |_, args| Ok(Value::Bool(blitz_pcntl::WIFSIGNALED(args.int(0) as i32))));
    table.add("pcntl_wifcontinued", |_, args| Ok(Value::Bool(blitz_pcntl::WIFCONTINUED(args.int(0) as i32))));
    table.add("pcntl_wexitstatus", |_, args| Ok(Value::Int(blitz_pcntl::WEXITSTATUS(args.int(0) as i32).into())));
    table.add("pcntl_wtermsig", |_, args| Ok(Value::Int(blitz_pcntl::WTERMSIG(args.int(0) as i32).into())));
    table.add("pcntl_wstopsig", |_, args| Ok(Value::Int(blitz_pcntl::WSTOPSIG(args.int(0) as i32).into())));
    table.add("pcntl_getpriority", getpriority);
    table.add("pcntl_setpriority", setpriority);
    table.add("pcntl_getcpuaffinity", getcpuaffinity);
    table.add("pcntl_setcpuaffinity", setcpuaffinity);
    table.add("pcntl_getcpu", |_, _| Ok(Value::Int(blitz_pcntl::processor().into())));
    table.add("pcntl_setns", setns);
    table.add("pcntl_unshare", unshare);
}

fn fork(interp: &Interp, args: &mut Args) -> Result<Value> {
    match blitz_pcntl::fork() {
        Ok(child) => Ok(Value::Int(child.into())),
        Err(error) => {
            keep_error(interp, error);
            let reason = match error {
                11 => ": Reached the maximum limit of number of processes",
                12 => ": Insufficient memory",
                38 => ": Unimplemented",
                9 => ": File descriptor concurrency issue",
                _ => "",
            };
            warn(interp, args, format_args!("Error {error}{reason}"))?;
            Ok(Value::Int(-1))
        }
    }
}

fn alarm(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Ok(seconds) = u32::try_from(args.int(0)) else {
        return Err(value_error(interp, args, 0, &format!("must be between 0 and {}", u32::MAX)));
    };
    Ok(Value::Int(blitz_pcntl::alarm(seconds).into()))
}

fn exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0).to_vec();
    let mut arguments = vec![path.clone()];
    if args.len() > 1 {
        let list = args.array(1);
        if !list.is_list() {
            return Err(value_error(interp, args, 1, "must be a list array"));
        }
        for (_, value) in list.iter() {
            let text = interp.to_string(&value.get())?.to_vec();
            if text.contains(&0) {
                return Err(value_error(interp, args, 1, "individual argument must not contain null bytes"));
            }
            arguments.push(text);
        }
    }
    let environment = if args.len() > 2 {
        let mut pairs = Vec::new();
        for (key, value) in args.array(2).iter() {
            let value = interp.to_string(&value.get())?.to_vec();
            if value.contains(&0) {
                return Err(value_error(interp, args, 2, "value for environment variable must not contain null bytes"));
            }
            let name = match key {
                Key::Int(number) => number.to_string().into_bytes(),
                Key::Str(name) => name.to_vec(),
            };
            if name.contains(&0) {
                return Err(value_error(interp, args, 2, "name for environment variable must not contain null bytes"));
            }
            pairs.push([&name[..], b"=", &value].concat());
        }
        Some(pairs)
    } else {
        None
    };
    let error = blitz_pcntl::execute(&path, &arguments, environment.as_deref());
    keep_error(interp, error);
    let text = blitz_pcntl::error_text(error);
    warn(interp, args, format_args!("Error has occurred: (errno {error}) {}", String::from_utf8_lossy(&text)))?;
    Ok(Value::Bool(false))
}

fn usage_array(used: Option<blitz_pcntl::Usage>) -> Value {
    let mut array = Array::new();
    for (name, value) in used.into_iter().flatten() {
        array.set_str(name, value);
    }
    Value::array(array)
}

fn wait(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = args.int(1) as i32;
    wait_for(interp, args, -1, 0, options, 2)
}

fn waitpid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (process, options) = (args.int(0) as i32, args.int(2) as i32);
    wait_for(interp, args, process, 1, options, 3)
}

fn wait_for(interp: &Interp, args: &mut Args, process: i32, status_at: usize, options: i32, usage_at: usize) -> Result<Value> {
    let status_cell = args.cell(status_at);
    let status = interp.cast(blitz_syntax::ast::CastKind::Int, status_cell.borrow().clone())?;
    let status = match status {
        Value::Int(status) => status as i32,
        _ => 0,
    };
    let usage_cell = (args.len() > usage_at).then(|| args.cell(usage_at));
    if let Some(cell) = &usage_cell {
        *cell.borrow_mut() = usage_array(None);
    }
    let (child, status) = match blitz_pcntl::wait(process, status, options) {
        Ok((child, status, used)) => {
            if let (Some(cell), Some(used)) = (&usage_cell, used) {
                *cell.borrow_mut() = usage_array(Some(used));
            }
            (child, status)
        }
        Err(error) => {
            keep_error(interp, error);
            (-1, status)
        }
    };
    *status_cell.borrow_mut() = Value::Int(status.into());
    Ok(Value::Int(child.into()))
}

/// `P_ALL` and `WEXITED`.
const ALL_CHILDREN: i64 = 0;
const EXITED: i64 = 4;

fn waitid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let kind = if args.len() > 0 { args.int(0) } else { ALL_CHILDREN };
    let id = args.non_null(1).map_or(0, |_| args.int(1));
    let options = if args.len() > 3 { args.int(3) } else { EXITED };
    let info_cell = (args.len() > 2).then(|| args.cell(2));
    let usage_cell = (args.len() > 4).then(|| args.cell(4));
    if let Some(cell) = &usage_cell {
        *cell.borrow_mut() = usage_array(None);
    }
    match blitz_pcntl::wait_id(kind as i32, id, options as i32) {
        Ok((info, used)) => {
            if let Some(cell) = usage_cell {
                *cell.borrow_mut() = usage_array(Some(used));
            }
            if let Some(cell) = info_cell {
                *cell.borrow_mut() = super::signals::info_array(info.signal, &info);
            }
            Ok(Value::Bool(true))
        }
        Err(error) => {
            keep_error(interp, error);
            Ok(Value::Bool(false))
        }
    }
}

const NO_PROCESS: i32 = 3;
const NOT_PERMITTED: i32 = 1;
const NO_ACCESS: i32 = 13;
const INVALID: i32 = 22;

fn getpriority(interp: &Interp, args: &mut Args) -> Result<Value> {
    let id = args.non_null(0).map_or(0, |_| args.int(0));
    let kind = if args.len() > 1 { args.int(1) } else { 0 };
    match blitz_pcntl::priority(kind as i32, id) {
        Ok(priority) => Ok(Value::Int(priority.into())),
        Err(error) => {
            keep_error(interp, error);
            match error {
                NO_PROCESS => warn(interp, args, format_args!("Error {error}: No process was located using the given parameters"))?,
                INVALID => return Err(value_error(interp, args, 1, "must be one of PRIO_PGRP, PRIO_USER, or PRIO_PROCESS")),
                _ => warn(interp, args, format_args!("Unknown error {error} has occurred"))?,
            }
            Ok(Value::Bool(false))
        }
    }
}

fn setpriority(interp: &Interp, args: &mut Args) -> Result<Value> {
    let priority = args.int(0);
    let id = args.non_null(1).map_or(0, |_| args.int(1));
    let kind = if args.len() > 2 { args.int(2) } else { 0 };
    let Err(error) = blitz_pcntl::set_priority(kind as i32, id, priority as i32) else {
        return Ok(Value::Bool(true));
    };
    keep_error(interp, error);
    match error {
        NO_PROCESS => warn(interp, args, format_args!("Error {error}: No process was located using the given parameters"))?,
        INVALID => return Err(value_error(interp, args, 2, "must be one of PRIO_PGRP, PRIO_USER, or PRIO_PROCESS")),
        NOT_PERMITTED => warn(interp, args, format_args!("Error {error}: A process was located, but neither its effective nor real user ID matched the effective user ID of the caller"))?,
        NO_ACCESS => warn(interp, args, format_args!("Error {error}: Only a super user may attempt to increase the process priority"))?,
        _ => warn(interp, args, format_args!("Unknown error {error} has occurred"))?,
    }
    Ok(Value::Bool(false))
}

/// What both affinity calls say of a failure; `invalid` is their own.
fn affinity_failed(interp: &Interp, args: &Args, error: i32, id: i64) -> Result<Option<Value>> {
    keep_error(interp, error);
    match error {
        NO_PROCESS => return Err(value_error(interp, args, 0, &format!("invalid process ({id})"))),
        NOT_PERMITTED => warn(interp, args, "Calling process not having the proper privileges")?,
        INVALID => return Ok(None),
        _ => warn(interp, args, format_args!("Error {error}"))?,
    }
    Ok(Some(Value::Bool(false)))
}

fn getcpuaffinity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let id = args.non_null(0).map_or(0, |_| args.int(0));
    match blitz_pcntl::affinity(id as i32) {
        Ok(processors) => Ok(Value::array(Array::from_values(processors.into_iter().map(|cpu| Value::Int(cpu as i64))))),
        Err(error) => match affinity_failed(interp, args, error, id)? {
            Some(answer) => Ok(answer),
            None => Err(interp.value_error("invalid cpu affinity mask size")),
        },
    }
}

fn setcpuaffinity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let id = args.non_null(0).map_or(0, |_| args.int(0));
    let wanted = args.array(1);
    if wanted.is_empty() {
        return Err(value_error(interp, args, 1, "must not be empty"));
    }
    let count = blitz_pcntl::processors() as i64;
    let mut processors = Vec::new();
    for (_, value) in wanted.iter() {
        let cpu = match value.get() {
            Value::Int(cpu) => cpu,
            // A string that would be an integer key.
            Value::String(text) => match Key::from_bytes(&text) {
                Key::Int(cpu) => cpu,
                Key::Str(_) => {
                    let message = format!("cpu id invalid value ({})", String::from_utf8_lossy(&text));
                    return Err(value_error(interp, args, 1, &message));
                }
            },
            other => {
                let message = format!("value must be of type int|string, {} given", other.type_name());
                return Err(type_error(interp, args, 1, &message));
            }
        };
        if cpu < 0 || cpu >= count {
            let message = format!("cpu id must be between 0 and {} ({cpu})", count - 1);
            return Err(value_error(interp, args, 1, &message));
        }
        processors.push(cpu as usize);
    }
    match blitz_pcntl::set_affinity(id as i32, &processors) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(error) => match affinity_failed(interp, args, error, id)? {
            Some(answer) => Ok(answer),
            None => Err(value_error(interp, args, 1, "invalid cpu affinity mask size or unmapped cpu id(s)")),
        },
    }
}

/// `CLONE_NEWNET`.
const NETWORK_NAMESPACE: i64 = 0x4000_0000;

fn setns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let id = args.non_null(0).map_or_else(|| i64::from(std::process::id()), |_| args.int(0));
    let kind = if args.len() > 1 { args.int(1) } else { NETWORK_NAMESPACE };
    let process = match blitz_pcntl::open_process(id as i32) {
        Ok(process) => process,
        Err(error) => {
            keep_error(interp, error);
            let reason = match error {
                INVALID | NO_PROCESS => return Err(value_error(interp, args, 0, &format!("is not a valid process ({id})"))),
                23 => ": File descriptors per-process limit reached",
                19 => ": Anonymous inode fs unsupported",
                12 => ": Insufficient memory for pidfd_open",
                _ => "",
            };
            warn(interp, args, format_args!("Error {error}{reason}"))?;
            return Ok(Value::Bool(false));
        }
    };
    let Err(error) = blitz_pcntl::set_namespace(process, kind as i32) else {
        return Ok(Value::Bool(true));
    };
    keep_error(interp, error);
    let reason = match error {
        NO_PROCESS => return Err(value_error(interp, args, 0, &format!("process no longer available ({id})"))),
        INVALID => return Err(value_error(interp, args, 1, &format!("is an invalid nstype ({kind})"))),
        NOT_PERMITTED => ": No required capability for this process",
        _ => "",
    };
    warn(interp, args, format_args!("Error {error}{reason}"))?;
    Ok(Value::Bool(false))
}

fn unshare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Err(error) = blitz_pcntl::unshare(args.int(0) as i32) else {
        return Ok(Value::Bool(true));
    };
    keep_error(interp, error);
    match error {
        INVALID => return Err(value_error(interp, args, 0, "must be a combination of CLONE_* flags, or at least one flag is unsupported by the kernel")),
        12 => warn(interp, args, format_args!("Error {error}: Insufficient memory for unshare"))?,
        NOT_PERMITTED => warn(interp, args, format_args!("Error {error}: No privilege to use these flags"))?,
        28 => warn(interp, args, format_args!("Error {error}: Reached the maximum nesting limit for one of the specified namespaces"))?,
        87 => warn(interp, args, format_args!("Error {error}: Reached the maximum nesting limit for the user namespace"))?,
        _ => warn(interp, args, format_args!("Unknown error {error} has occurred"))?,
    }
    Ok(Value::Bool(false))
}
