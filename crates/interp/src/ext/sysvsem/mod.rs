//! The sysvsem extension: System V semaphores, on `blitz-sysvipc`.
//!
//! One semaphore of a script is a set of three under its key: the semaphore
//! itself, a count of the processes that use it (the first of them sets its
//! maximum) and a lock around that setting.
//!
//! Behaviour follows php-src ext/sysvsem/sysvsem.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use blitz_sysvipc::semaphore::{self, SEM_UNDO, Step};
use blitz_sysvipc::{EAGAIN, EINTR, IPC_CREAT, IPC_NOWAIT, strerror};
use std::cell::Cell;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "sysvsem",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("sysvsem.php"),
    constants: "",
    ini: &[],
    owns: |name| name.starts_with("sem_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const SEMAPHORE: u16 = 0;
const USAGE: u16 = 1;
const SETTING: u16 = 2;

/// What a `SysvSemaphore` object holds.
struct Semaphore {
    key: i32,
    id: i32,
    /// How often this script holds it; -1 once removed.
    count: Cell<i32>,
    auto_release: bool,
}

impl Drop for Semaphore {
    /// Takes the process off the usage count and releases what it holds.
    fn drop(&mut self) {
        let count = self.count.get();
        if count == -1 || !self.auto_release {
            return;
        }
        let mut steps = vec![Step { number: USAGE, change: -1, flags: SEM_UNDO }];
        if count != 0 {
            steps.push(Step { number: SEMAPHORE, change: count as i16, flags: SEM_UNDO });
        }
        let _ = semaphore::operate(self.id, &steps);
    }
}

fn register(table: &mut Table) {
    table.add("sem_get", get);
    table.add("sem_acquire", acquire);
    table.add("sem_release", release);
    table.add("sem_remove", remove);
}

/// The operation, tried again when a signal interrupts it.
fn operate(id: i32, steps: &[Step]) -> std::result::Result<(), i32> {
    loop {
        match semaphore::operate(id, steps) {
            Err(EINTR) => {}
            done => return done,
        }
    }
}

fn get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key_argument = args.int(0);
    let max_acquire = args.int_or(1, 1) as i32;
    let permissions = args.int_or(2, 0o666) as i32;
    let auto_release = args.len() < 4 || args.bool(3);
    let Ok(key) = i32::try_from(key_argument) else {
        return Err(interp.argument_value_error(args, 0, "is out of range"));
    };
    let warn = |what: &str, error: i32| interp.warning(format!("sem_get(): {what} 0x{key_argument:x}: {}", strerror(error)));
    let id = match semaphore::get(key, 3, permissions | IPC_CREAT) {
        Ok(id) => id,
        Err(error) => {
            warn("Failed for key", error)?;
            return Ok(Value::Bool(false));
        }
    };
    let lock = [
        Step { number: SETTING, change: 0, flags: 0 },
        Step { number: SETTING, change: 1, flags: SEM_UNDO },
        Step { number: USAGE, change: 1, flags: SEM_UNDO },
    ];
    if let Err(error) = operate(id, &lock) {
        warn("Failed acquiring SYSVSEM_SETVAL for key", error)?;
    }
    match semaphore::value(id, i32::from(USAGE)) {
        // The only user sets the maximum.
        Ok(1) => {
            if let Err(error) = semaphore::set_value(id, i32::from(SEMAPHORE), max_acquire) {
                warn("Failed for key", error)?;
            }
        }
        Ok(_) => {}
        Err(error) => warn("Failed for key", error)?,
    }
    if let Err(error) = operate(id, &[Step { number: SETTING, change: -1, flags: SEM_UNDO }]) {
        warn("Failed releasing SYSVSEM_SETVAL for key", error)?;
    }
    let object = interp.new_internal_object(b"SysvSemaphore")?;
    object.set_internal(Rc::new(Semaphore { key, id, count: Cell::new(0), auto_release }));
    Ok(Value::Object(object))
}

fn found(args: &Args) -> Rc<Semaphore> {
    args.object(0).as_ref().and_then(Object::internal::<Semaphore>).expect("a SysvSemaphore has its set")
}

fn acquire(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nowait = args.bool(1);
    step(interp, &found(args), true, nowait)
}

fn release(interp: &Interp, args: &mut Args) -> Result<Value> {
    let semaphore = found(args);
    if semaphore.count.get() == 0 {
        interp.warning(format!("sem_release(): SysV semaphore for key 0x{:x} is not currently acquired", semaphore.key))?;
        return Ok(Value::Bool(false));
    }
    step(interp, &semaphore, false, false)
}

fn step(interp: &Interp, semaphore: &Semaphore, acquire: bool, nowait: bool) -> Result<Value> {
    let change = if acquire { -1 } else { 1 };
    let flags = SEM_UNDO | if nowait { IPC_NOWAIT } else { 0 };
    if let Err(error) = operate(semaphore.id, &[Step { number: SEMAPHORE, change, flags }]) {
        if error != EAGAIN {
            let verb = if acquire { "acquire" } else { "release" };
            interp.warning(format!("sem_{verb}(): Failed to {verb} key 0x{:x}: {}", semaphore.key, strerror(error)))?;
        }
        return Ok(Value::Bool(false));
    }
    semaphore.count.set(semaphore.count.get() - i32::from(change));
    Ok(Value::Bool(true))
}

fn remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    let found = found(args);
    let key = found.key;
    if semaphore::exists(found.id).is_err() {
        interp.warning(format!("sem_remove(): SysV semaphore for key 0x{key:x} does not (any longer) exist"))?;
        return Ok(Value::Bool(false));
    }
    if let Err(error) = semaphore::remove(found.id) {
        interp.warning(format!("sem_remove(): Failed for SysV semaphore for key 0x{key:x}: {}", strerror(error)))?;
        return Ok(Value::Bool(false));
    }
    found.count.set(-1);
    Ok(Value::Bool(true))
}
