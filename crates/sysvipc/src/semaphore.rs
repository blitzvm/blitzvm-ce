//! Sets of semaphores.

use super::{Result, check};
pub use libc::SEM_UNDO;

/// One step of an operation on a set.
#[derive(Clone, Copy)]
pub struct Step {
    pub number: u16,
    pub change: i16,
    pub flags: i32,
}

pub fn get(key: i32, count: i32, flags: i32) -> Result<i32> {
    // SAFETY: the kernel checks all three numbers.
    check(unsafe { libc::semget(key, count, flags) })
}

/// All the steps at once, or none.
pub fn operate(id: i32, steps: &[Step]) -> Result<()> {
    let mut operations: Vec<libc::sembuf> = steps
        .iter()
        .map(|step| libc::sembuf { sem_num: step.number, sem_op: step.change, sem_flg: step.flags as i16 })
        .collect();
    // SAFETY: the pointer and the count describe the vector.
    check(unsafe { libc::semop(id, operations.as_mut_ptr(), operations.len()) }).map(drop)
}

pub fn value(id: i32, number: i32) -> Result<i32> {
    // SAFETY: `GETVAL` takes no fourth argument.
    check(unsafe { libc::semctl(id, number, libc::GETVAL) })
}

pub fn set_value(id: i32, number: i32, value: i32) -> Result<()> {
    // SAFETY: `SETVAL` reads an `int` of the union, which is how it is passed.
    check(unsafe { libc::semctl(id, number, libc::SETVAL, value) }).map(drop)
}

/// Whether the set is there and may be read.
pub fn exists(id: i32) -> Result<()> {
    // SAFETY: the structure is plain data that the call fills.
    let mut state: libc::semid_ds = unsafe { std::mem::zeroed() };
    // SAFETY: `IPC_STAT` takes a pointer to it.
    check(unsafe { libc::semctl(id, 0, libc::IPC_STAT, &mut state as *mut libc::semid_ds) }).map(drop)
}

pub fn remove(id: i32) -> Result<()> {
    // SAFETY: `IPC_RMID` takes no fourth argument.
    check(unsafe { libc::semctl(id, 0, libc::IPC_RMID) }).map(drop)
}
