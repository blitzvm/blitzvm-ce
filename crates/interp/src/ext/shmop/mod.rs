//! The shmop extension: shared memory segments as byte arrays, on
//! `blitz-sysvipc`.
//!
//! Behaviour follows php-src ext/shmop/shmop.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use blitz_sysvipc::{IPC_CREAT, IPC_EXCL, shared, strerror};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "shmop",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("shmop.php"),
    constants: "",
    ini: &[],
    owns: |name| name.starts_with("shmop_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// What a `Shmop` object holds; letting go of it detaches the segment.
struct Memory {
    id: i32,
    segment: shared::Segment,
}

fn register(table: &mut Table) {
    table.add("shmop_open", open);
    table.add("shmop_read", read);
    table.add("shmop_write", write);
    table.add("shmop_size", size);
    table.add("shmop_delete", delete);
    table.add("shmop_close", close);
}

fn memory(args: &Args) -> Rc<Memory> {
    args.object(0).as_ref().and_then(Object::internal::<Memory>).expect("a Shmop has its segment")
}

fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Ok(key) = i32::try_from(args.int(0)) else {
        return Err(interp.argument_value_error(args, 0, "is out of range"));
    };
    let mode = args.str(1);
    let invalid_mode = || interp.argument_value_error(args, 1, "must be a valid access mode");
    let [mode] = mode[..] else {
        return Err(invalid_mode());
    };
    let mut flags = args.int(2) as i32;
    let (mut read_only, mut size) = (false, 0);
    match mode {
        b'a' => read_only = true,
        b'c' => {
            flags |= IPC_CREAT;
            size = args.int(3);
        }
        b'n' => {
            flags |= IPC_CREAT | IPC_EXCL;
            size = args.int(3);
        }
        b'w' => {}
        _ => return Err(invalid_mode()),
    }
    if flags & IPC_CREAT != 0 && size < 1 {
        return Err(interp.argument_value_error(args, 3, "must be greater than 0 for the \"c\" and \"n\" access modes"));
    }
    let failed = |what: &str, error: i32| {
        interp.warning(format!("shmop_open(): Unable to {what} \"{}\"", strerror(error)))?;
        Ok(Value::Bool(false))
    };
    let id = match shared::get(key, size as usize, flags) {
        Ok(id) => id,
        Err(error) => return failed("attach or create shared memory segment", error),
    };
    if let Err(error) = shared::size(id) {
        return failed("get shared memory segment information", error);
    }
    let segment = match shared::Segment::attach(id, read_only) {
        Ok(segment) => segment,
        Err(error) => return failed("attach to shared memory segment", error),
    };
    let object = interp.new_internal_object(b"Shmop")?;
    object.set_internal(Rc::new(Memory { id, segment }));
    Ok(Value::Object(object))
}

fn read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let memory = memory(args);
    let size = memory.segment.size() as i64;
    let (start, count) = (args.int(1), args.int(2));
    if start < 0 || start > size {
        return Err(interp.argument_value_error(args, 1, "must be between 0 and the segment size"));
    }
    if count < 0 || start.checked_add(count).is_none_or(|end| end > size) {
        return Err(interp.argument_value_error(args, 2, "is out of range"));
    }
    let count = if count == 0 { size - start } else { count } as usize;
    interp.check_allocation(count)?;
    Ok(Value::str(memory.segment.read(start as usize, count).unwrap_or_default()))
}

fn write(interp: &Interp, args: &mut Args) -> Result<Value> {
    let memory = memory(args);
    if memory.segment.read_only() {
        return Err(interp.error("Read-only segment cannot be written"));
    }
    let data = args.str(1);
    let offset = args.int(2);
    let size = memory.segment.size() as i64;
    if offset < 0 || offset > size {
        return Err(interp.argument_value_error(args, 2, "is out of range"));
    }
    let length = data.len().min((size - offset) as usize);
    memory.segment.write(offset as usize, &data[..length]);
    Ok(Value::Int(length as i64))
}

fn size(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(memory(args).segment.size() as i64))
}

fn delete(interp: &Interp, args: &mut Args) -> Result<Value> {
    if shared::remove(memory(args).id).is_err() {
        interp.warning("shmop_delete(): Can't mark segment for deletion (are you the owner?)")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn close(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Null)
}
