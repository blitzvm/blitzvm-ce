//! Signal handlers, masks and the queue of signals that arrived.
//!
//! A handler may do very little, so it only puts what it was told into a fixed
//! queue, which the interpreter empties between instructions.

use crate::{Result, errno};
use std::os::raw::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::SeqCst};

/// What the system says about a signal.
#[derive(Clone, Copy)]
pub struct SignalInfo {
    pub signal: i32,
    pub error: i32,
    pub code: i32,
    pub process: i64,
    pub user: i64,
    pub status: i64,
    pub user_time: i64,
    pub system_time: i64,
    pub address: i64,
}

const FIELDS: usize = 9;

impl SignalInfo {
    /// Reads the structure for a signal. Which of its fields mean something
    /// depends on the signal; they share their places.
    pub(crate) fn of(signal: i32, info: &libc::siginfo_t) -> SignalInfo {
        // SAFETY: the fields are plain numbers within the structure.
        unsafe {
            SignalInfo {
                signal: if signal == 0 { info.si_signo } else { signal },
                error: info.si_errno,
                code: info.si_code,
                process: i64::from(info.si_pid()),
                user: i64::from(info.si_uid()),
                status: i64::from(info.si_status()),
                user_time: info.si_utime(),
                system_time: info.si_stime(),
                address: info.si_addr() as i64,
            }
        }
    }

    fn fields(&self) -> [i64; FIELDS] {
        [
            i64::from(self.signal),
            i64::from(self.error),
            i64::from(self.code),
            self.process,
            self.user,
            self.status,
            self.user_time,
            self.system_time,
            self.address,
        ]
    }
}

struct Entry {
    filled: AtomicBool,
    fields: [AtomicI64; FIELDS],
}

/// As many as there are signal numbers; more than that waiting are dropped.
const ROOM: usize = 65;

/// Signals belong to the process, and so does this queue.
static QUEUE: [Entry; ROOM] =
    [const { Entry { filled: AtomicBool::new(false), fields: [const { AtomicI64::new(0) }; FIELDS] } }; ROOM];
/// The number of places taken and of places emptied, ever.
static TAKEN: AtomicUsize = AtomicUsize::new(0);
static EMPTIED: AtomicUsize = AtomicUsize::new(0);

/// Whether an arriving signal is to reach its handler between instructions,
/// and whether one is waiting to.
static ASYNCHRONOUS: AtomicBool = AtomicBool::new(false);
static INTERRUPT: AtomicBool = AtomicBool::new(false);

/// Returns what was set before.
pub fn set_asynchronous(on: bool) -> bool {
    ASYNCHRONOUS.swap(on, SeqCst)
}

pub fn asynchronous() -> bool {
    ASYNCHRONOUS.load(SeqCst)
}

/// Whether the handlers are wanted now; asked once per arrival.
pub fn take_interrupt() -> bool {
    INTERRUPT.load(SeqCst) && INTERRUPT.swap(false, SeqCst)
}

/// Has the handlers run again for what is still queued.
pub fn interrupt() {
    if asynchronous() && queued_signals() > 0 {
        INTERRUPT.store(true, SeqCst);
    }
}

/// The handler: only atomic stores, which are allowed here.
extern "C" fn record(signal: c_int, info: *mut libc::siginfo_t, _context: *mut c_void) {
    // SAFETY: the kernel passes a valid structure to a `SA_SIGINFO` handler.
    let Some(info) = (unsafe { info.as_ref() }) else {
        return;
    };
    let place = TAKEN.try_update(SeqCst, SeqCst, |taken| (taken - EMPTIED.load(SeqCst) < ROOM).then_some(taken + 1));
    let Ok(place) = place else {
        return;
    };
    let entry = &QUEUE[place % ROOM];
    for (field, value) in entry.fields.iter().zip(SignalInfo::of(signal, info).fields()) {
        field.store(value, SeqCst);
    }
    entry.filled.store(true, SeqCst);
    if ASYNCHRONOUS.load(SeqCst) {
        INTERRUPT.store(true, SeqCst);
    }
}

/// How many signals wait to be taken.
pub fn queued_signals() -> usize {
    TAKEN.load(SeqCst) - EMPTIED.load(SeqCst)
}

pub fn take_signal() -> Option<SignalInfo> {
    let place = EMPTIED.load(SeqCst);
    let entry = &QUEUE[place % ROOM];
    if !entry.filled.load(SeqCst) {
        return None;
    }
    let [signal, error, code, process, user, status, user_time, system_time, address] =
        std::array::from_fn(|i| entry.fields[i].load(SeqCst));
    entry.filled.store(false, SeqCst);
    EMPTIED.store(place + 1, SeqCst);
    Some(SignalInfo {
        signal: signal as i32,
        error: error as i32,
        code: code as i32,
        process,
        user,
        status,
        user_time,
        system_time,
        address,
    })
}

pub fn forget_signals() {
    while take_signal().is_some() {}
}

#[derive(Clone, Copy)]
pub enum Action {
    Default,
    Ignore,
    /// Put into the queue.
    Queue,
}

/// Says what a signal does. With `restart`, calls it interrupts begin again.
pub fn set_action(signal: i32, action: Action, restart: bool) -> Result<()> {
    // SAFETY: the structure may be all zeros.
    let mut act: libc::sigaction = unsafe { std::mem::zeroed() };
    act.sa_flags = libc::SA_ONSTACK;
    act.sa_sigaction = match action {
        Action::Default => libc::SIG_DFL,
        Action::Ignore => libc::SIG_IGN,
        Action::Queue => {
            act.sa_flags |= libc::SA_SIGINFO;
            // SAFETY: fills the set it is given.
            unsafe { libc::sigfillset(&mut act.sa_mask) };
            record as extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) as usize
        }
    };
    if restart {
        act.sa_flags |= libc::SA_RESTART;
    }
    // SAFETY: a complete action; the handler does only what a handler may.
    if unsafe { libc::sigaction(signal, &act, std::ptr::null_mut()) } < 0 { Err(errno()) } else { Ok(()) }
}

fn set_of(signals: &[i32]) -> Result<libc::sigset_t> {
    // SAFETY: the set may be all zeros and is emptied first.
    let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
    // SAFETY: the set is ours.
    unsafe { libc::sigemptyset(&mut set) };
    for &signal in signals {
        // SAFETY: a number that is no signal is refused.
        if unsafe { libc::sigaddset(&mut set, signal) } != 0 {
            return Err(errno());
        }
    }
    Ok(set)
}

/// `sigprocmask` for the calling thread; returns what was blocked before.
pub fn block(how: i32, signals: &[i32]) -> Result<Vec<i32>> {
    let set = set_of(signals)?;
    let mut old = set_of(&[])?;
    // SAFETY: both sets are complete.
    let error = unsafe { libc::pthread_sigmask(how, &set, &mut old) };
    if error != 0 {
        return Err(error);
    }
    // SAFETY: asks about a complete set.
    Ok((1..=libc::SIGRTMAX()).filter(|&signal| unsafe { libc::sigismember(&old, signal) } == 1).collect())
}

/// Leaves signals to the other threads of the process, for a thread that only
/// waits or watches.
pub fn block_every_signal() {
    // SAFETY: the set may be all zeros and is then filled.
    let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
    // SAFETY: the set is ours, and blocking cannot fail for a valid one.
    unsafe {
        libc::sigfillset(&mut set);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
}

/// Waits for one of the signals, which should be blocked; for at most the
/// time given.
pub fn wait_for_signal(signals: &[i32], limit: Option<(i64, i64)>) -> Result<(i32, SignalInfo)> {
    let set = set_of(signals)?;
    // SAFETY: the structure may be all zeros.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let signal = match limit {
        // SAFETY: a complete set and a place to write.
        None => unsafe { libc::sigwaitinfo(&set, &mut info) },
        Some((seconds, nanoseconds)) => {
            let time = libc::timespec { tv_sec: seconds, tv_nsec: nanoseconds };
            // SAFETY: as above, with a complete time.
            unsafe { libc::sigtimedwait(&set, &mut info, &time) }
        }
    };
    if signal == -1 {
        return Err(errno());
    }
    Ok((signal, SignalInfo::of(0, &info)))
}

/// The first and last real time signal.
pub fn realtime_range() -> (i32, i32) {
    (libc::SIGRTMIN(), libc::SIGRTMAX())
}
