//! Message queues.

use super::{Result, check, errno};
pub use libc::{MSG_EXCEPT, MSG_NOERROR};

/// What `msgctl` tells of a queue.
pub struct State {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
    pub send_time: i64,
    pub receive_time: i64,
    pub change_time: i64,
    pub messages: u64,
    pub bytes: u64,
    pub last_sender: i32,
    pub last_receiver: i32,
}

/// The parts of the state that may be set; `None` leaves one as it is.
#[derive(Default)]
pub struct Change {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub mode: Option<u32>,
    pub bytes: Option<u64>,
}

pub fn get(key: i32, flags: i32) -> Result<i32> {
    // SAFETY: the kernel checks both numbers.
    check(unsafe { libc::msgget(key, flags) })
}

fn raw(id: i32) -> Result<libc::msqid_ds> {
    // SAFETY: the structure is plain data that the call fills.
    let mut state: libc::msqid_ds = unsafe { std::mem::zeroed() };
    // SAFETY: the pointer is valid for the call.
    check(unsafe { libc::msgctl(id, libc::IPC_STAT, &mut state) })?;
    Ok(state)
}

pub fn state(id: i32) -> Result<State> {
    let state = raw(id)?;
    Ok(State {
        uid: state.msg_perm.uid,
        gid: state.msg_perm.gid,
        mode: u32::from(state.msg_perm.mode),
        send_time: state.msg_stime,
        receive_time: state.msg_rtime,
        change_time: state.msg_ctime,
        messages: state.msg_qnum,
        bytes: state.msg_qbytes,
        last_sender: state.msg_lspid,
        last_receiver: state.msg_lrpid,
    })
}

pub fn set(id: i32, change: &Change) -> Result<()> {
    let mut state = raw(id)?;
    if let Some(uid) = change.uid {
        state.msg_perm.uid = uid;
    }
    if let Some(gid) = change.gid {
        state.msg_perm.gid = gid;
    }
    if let Some(mode) = change.mode {
        state.msg_perm.mode = mode as _;
    }
    if let Some(bytes) = change.bytes {
        state.msg_qbytes = bytes;
    }
    // SAFETY: the structure is the one just read.
    check(unsafe { libc::msgctl(id, libc::IPC_SET, &mut state) }).map(drop)
}

pub fn remove(id: i32) -> Result<()> {
    // SAFETY: `IPC_RMID` takes no structure.
    check(unsafe { libc::msgctl(id, libc::IPC_RMID, std::ptr::null_mut()) }).map(drop)
}

/// The type of a message, as wide as C's `long`, before its text.
const HEADER: usize = std::mem::size_of::<libc::c_long>();

/// A buffer for a message of `size` bytes, aligned for the type in front.
fn buffer(size: usize) -> Result<Vec<libc::c_long>> {
    let words = size.div_ceil(HEADER).checked_add(1).ok_or(libc::ENOMEM)?;
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(words).map_err(|_| libc::ENOMEM)?;
    buffer.resize(words, 0);
    Ok(buffer)
}

pub fn send(id: i32, kind: i64, text: &[u8], flags: i32) -> Result<()> {
    let mut message = buffer(text.len())?;
    message[0] = kind;
    // SAFETY: the words after the first hold at least the text.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), message.as_mut_ptr().add(1).cast::<u8>(), text.len()) };
    // SAFETY: the buffer holds the type and `text.len()` bytes.
    check(unsafe { libc::msgsnd(id, message.as_ptr().cast(), text.len(), flags) }).map(drop)
}

/// The type and text of the next message wanted, of at most `size` bytes.
pub fn receive(id: i32, wanted: i64, size: usize, flags: i32) -> Result<(i64, Vec<u8>)> {
    let mut message = buffer(size)?;
    // SAFETY: the buffer holds the type and `size` bytes.
    let length = unsafe { libc::msgrcv(id, message.as_mut_ptr().cast(), size, wanted, flags) };
    let length = usize::try_from(length).map_err(|_| errno())?;
    let mut text = vec![0; length];
    // SAFETY: the call wrote `length <= size` bytes after the type.
    unsafe { std::ptr::copy_nonoverlapping(message.as_ptr().add(1).cast::<u8>(), text.as_mut_ptr(), length) };
    Ok((message[0], text))
}
