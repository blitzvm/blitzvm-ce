//! The sysvshm extension: serialized values under numbered keys in a shared
//! memory segment, laid out as PHP lays them out, so that both can read one.
//!
//! Behaviour follows php-src ext/sysvshm (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod layout;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::ext::standard::serialize;
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use blitz_sysvipc::{IPC_CREAT, IPC_EXCL, shared, strerror};
use std::cell::RefCell;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "sysvshm",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("sysvshm.php"),
    constants: "",
    ini: &[],
    owns: |name| name.starts_with("shm_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// What a `SysvSharedMemory` object holds; no segment once detached.
struct Memory {
    key: i32,
    id: i32,
    segment: RefCell<Option<shared::Segment>>,
}

/// The size of a new segment without `sysvshm.init_mem` in php.ini.
const DEFAULT_SIZE: i64 = 10000;

fn register(table: &mut Table) {
    table.add("shm_attach", attach);
    table.add("shm_detach", detach);
    table.add("shm_remove", remove);
    table.add("shm_put_var", put_var);
    table.add("shm_get_var", get_var);
    table.add("shm_has_var", has_var);
    table.add("shm_remove_var", remove_var);
}

fn attach(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key_argument = args.int(0);
    let Ok(key) = i32::try_from(key_argument) else {
        return Err(interp.argument_value_error(args, 0, "is out of range"));
    };
    let init_size = if interp.ini.get("sysvshm.init_mem").is_some() { interp.ini.get_int("sysvshm.init_mem") } else { DEFAULT_SIZE };
    let size = args.non_null(1).map_or(init_size, |_| args.int(1));
    let flags = args.int_or(2, 0o666) as i32;
    if size < 1 {
        return Err(interp.argument_value_error(args, 1, "must be greater than 0"));
    }
    let failed = |why: &str| {
        interp.warning(format!("shm_attach(): Failed for key 0x{key_argument:x}: {why}"))?;
        Ok(Value::Bool(false))
    };
    let (id, created) = match shared::get(key, 0, 0) {
        Ok(id) => (id, false),
        Err(_) if size < layout::HEAD as i64 => return failed("memorysize too small"),
        Err(_) => match shared::get(key, size as usize, flags | IPC_CREAT | IPC_EXCL) {
            Ok(id) => (id, true),
            Err(error) => return failed(&strerror(error)),
        },
    };
    let discard = || {
        if created {
            let _ = shared::remove(id);
        }
    };
    let segment = match shared::Segment::attach(id, false) {
        Ok(segment) => segment,
        Err(error) => {
            discard();
            return failed(&strerror(error));
        }
    };
    if segment.size() < layout::HEAD {
        discard();
        return failed("segment too small");
    }
    layout::initialize(&segment);
    let object = interp.new_internal_object(b"SysvSharedMemory")?;
    object.set_internal(Rc::new(Memory { key, id, segment: RefCell::new(Some(segment)) }));
    Ok(Value::Object(object))
}

fn memory(args: &Args) -> Rc<Memory> {
    args.object(0).as_ref().and_then(Object::internal::<Memory>).expect("a SysvSharedMemory has its segment")
}

/// Runs `work` on the segment of the object given first, if it is attached.
fn with_segment<T>(interp: &Interp, args: &Args, work: impl FnOnce(&shared::Segment) -> T) -> Result<T> {
    let memory = memory(args);
    let segment = memory.segment.borrow();
    match &*segment {
        Some(segment) => Ok(work(segment)),
        None => Err(interp.error("Shared memory block has already been destroyed")),
    }
}

fn detach(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_segment(interp, args, |_| ())?;
    memory(args).segment.borrow_mut().take();
    Ok(Value::Bool(true))
}

fn remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_segment(interp, args, |_| ())?;
    let memory = memory(args);
    if let Err(error) = shared::remove(memory.id) {
        interp.warning(format!("shm_remove(): Failed for key 0x{:x}, id {}: {}", memory.key, memory.id, strerror(error)))?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn put_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_segment(interp, args, |_| ())?;
    let data = serialize::serialize_value(interp, &args.get(2))?;
    let key = args.int(1);
    let memory = memory(args);
    let stored = memory.segment.borrow().as_ref().map(|segment| layout::put(segment, key, &data));
    let Some(stored) = stored else {
        return Err(interp.error("Shared memory block has been destroyed by the serialization function"));
    };
    if !stored {
        interp.warning("shm_put_var(): Not enough shared memory left")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn missing(interp: &Interp, args: &Args) -> Result<Value> {
    interp.warning(format!("{}(): Variable key {} doesn't exist", args.function.name, args.int(1)))?;
    Ok(Value::Bool(false))
}

fn get_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = args.int(1);
    let data = with_segment(interp, args, |segment| layout::find(segment, key).map(|at| layout::data(segment, at)))?;
    let Some(data) = data else {
        return missing(interp, args);
    };
    let value = match data {
        Some(data) => serialize::unserialize_stored(interp, "shm_get_var()", &data)?,
        None => None,
    };
    match value {
        Some(value) => Ok(value),
        None => {
            interp.warning("shm_get_var(): Variable data in shared memory is corrupted")?;
            Ok(Value::Bool(false))
        }
    }
}

fn has_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = args.int(1);
    with_segment(interp, args, |segment| Value::Bool(layout::find(segment, key).is_some()))
}

fn remove_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = args.int(1);
    let removed = with_segment(interp, args, |segment| layout::find(segment, key).map(|at| layout::remove(segment, at)))?;
    match removed {
        Some(()) => Ok(Value::Bool(true)),
        None => missing(interp, args),
    }
}
