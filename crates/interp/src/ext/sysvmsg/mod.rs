//! The sysvmsg extension: System V message queues, on `blitz-sysvipc`.
//!
//! Behaviour follows php-src ext/sysvmsg/sysvmsg.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::ext::standard::serialize;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use blitz_sysvipc::{IPC_CREAT, IPC_EXCL, IPC_NOWAIT, IPC_PRIVATE, queue, strerror};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "sysvmsg",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("sysvmsg.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("msg_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// What a `SysvMessageQueue` object holds.
struct Queue {
    id: i32,
}

/// PHP's flags of `msg_receive()`, the values of the `MSG_*` constants.
const PHP_NOWAIT: i64 = 1;
const PHP_NOERROR: i64 = 2;
const PHP_EXCEPT: i64 = 4;

fn register(table: &mut Table) {
    table.add("msg_get_queue", get_queue);
    table.add("msg_send", send);
    table.add("msg_receive", receive);
    table.add("msg_remove_queue", remove_queue);
    table.add("msg_stat_queue", stat_queue);
    table.add("msg_set_queue", set_queue);
    table.add("msg_queue_exists", queue_exists);
}

fn id(args: &Args) -> i32 {
    args.object(0).as_ref().and_then(Object::internal::<Queue>).expect("a SysvMessageQueue has its id").id
}

fn key(interp: &Interp, args: &Args) -> Result<i32> {
    i32::try_from(args.int(0)).map_err(|_| interp.argument_value_error(args, 0, "is out of range"))
}

fn get_queue(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = key(interp, args)?;
    let permissions = args.int_or(1, 0o666) as i32;
    let existing = if key == IPC_PRIVATE { None } else { queue::get(key, 0).ok() };
    let found = match existing {
        Some(id) => Ok(id),
        None => queue::get(key, IPC_CREAT | IPC_EXCL | permissions),
    };
    match found {
        Ok(id) => {
            let object = interp.new_internal_object(b"SysvMessageQueue")?;
            object.set_internal(Rc::new(Queue { id }));
            Ok(Value::Object(object))
        }
        Err(error) => {
            interp.warning(format!("msg_get_queue(): Failed for key 0x{:x}: {}", args.int(0), strerror(error)))?;
            Ok(Value::Bool(false))
        }
    }
}

fn queue_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = key(interp, args)?;
    Ok(Value::Bool(key != IPC_PRIVATE && queue::get(key, 0).is_ok()))
}

fn remove_queue(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(queue::remove(id(args)).is_ok()))
}

fn stat_queue(_: &Interp, args: &mut Args) -> Result<Value> {
    let Ok(state) = queue::state(id(args)) else {
        return Ok(Value::Bool(false));
    };
    let mut out = Array::new();
    for (name, value) in [
        ("msg_perm.uid", i64::from(state.uid)),
        ("msg_perm.gid", i64::from(state.gid)),
        ("msg_perm.mode", i64::from(state.mode)),
        ("msg_stime", state.send_time),
        ("msg_rtime", state.receive_time),
        ("msg_ctime", state.change_time),
        ("msg_qnum", state.messages as i64),
        ("msg_qbytes", state.bytes as i64),
        ("msg_lspid", i64::from(state.last_sender)),
        ("msg_lrpid", i64::from(state.last_receiver)),
    ] {
        out.set_str(name, Value::Int(value));
    }
    Ok(Value::array(out))
}

fn set_queue(_: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.array(1);
    let number = |name: &str| data.get(&Key::from_bytes(name.as_bytes())).map(|value| blitz_runtime::convert::to_int(&value));
    let change = queue::Change {
        uid: number("msg_perm.uid").map(|n| n as u32),
        gid: number("msg_perm.gid").map(|n| n as u32),
        mode: number("msg_perm.mode").map(|n| n as u32),
        bytes: number("msg_qbytes").map(|n| n as u64),
    };
    Ok(Value::Bool(queue::set(id(args), &change).is_ok()))
}

/// Writes to a by-reference parameter.
fn assign(args: &mut Args, index: usize, value: Value) {
    let cell = args.cell(index);
    let old = cell.replace(value);
    drop(old);
}

fn send(interp: &Interp, args: &mut Args) -> Result<Value> {
    let id = id(args);
    let kind = args.int(1);
    let message = args.get(2);
    let serialized = args.len() < 4 || args.bool(3);
    let blocking = args.len() < 5 || args.bool(4);
    let text = if serialized {
        serialize::serialize_value(interp, &message)?
    } else {
        match &message {
            Value::String(text) => text.to_vec(),
            Value::Int(number) => number.to_string().into_bytes(),
            Value::Bool(truth) => vec![if *truth { b'1' } else { b'0' }],
            Value::Float(number) => format!("{number:.6}").into_bytes(),
            other => {
                return Err(interp.type_error(format!(
                    "msg_send(): Argument #3 ($message) must be of type string|int|float|bool, {} given",
                    other.type_name()
                )));
            }
        }
    };
    match queue::send(id, kind, &text, if blocking { 0 } else { IPC_NOWAIT }) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(error) => {
            interp.warning(format!("msg_send(): msgsnd failed: {}", strerror(error)))?;
            if args.len() > 5 {
                assign(args, 5, Value::Int(i64::from(error)));
            }
            Ok(Value::Bool(false))
        }
    }
}

fn receive(interp: &Interp, args: &mut Args) -> Result<Value> {
    let id = id(args);
    let wanted = args.int(1);
    let size = args.int(3);
    let serialized = args.len() < 6 || args.bool(5);
    let given = args.int_or(6, 0);
    if size <= 0 {
        return Err(interp.argument_value_error(args, 3, "must be greater than 0"));
    }
    let mut flags = 0;
    for (php, system) in [(PHP_EXCEPT, queue::MSG_EXCEPT), (PHP_NOERROR, queue::MSG_NOERROR), (PHP_NOWAIT, IPC_NOWAIT)] {
        if given & php != 0 {
            flags |= system;
        }
    }
    let has_error = args.len() > 7;
    interp.check_allocation(size as usize)?;
    let (kind, text) = match queue::receive(id, wanted, size as usize, flags) {
        Ok(message) => message,
        Err(error) => {
            assign(args, 2, Value::Int(0));
            assign(args, 4, Value::Bool(false));
            if has_error {
                assign(args, 7, Value::Int(i64::from(error)));
            }
            return Ok(Value::Bool(false));
        }
    };
    assign(args, 2, Value::Int(kind));
    if has_error {
        assign(args, 7, Value::Int(0));
    }
    let message = if serialized {
        serialize::unserialize_stored(interp, "msg_receive()", &text)?
    } else {
        Some(Value::str(text))
    };
    let Some(message) = message else {
        interp.warning("msg_receive(): Message corrupted")?;
        assign(args, 4, Value::Bool(false));
        return Ok(Value::Bool(false));
    };
    assign(args, 4, message);
    Ok(Value::Bool(true))
}
