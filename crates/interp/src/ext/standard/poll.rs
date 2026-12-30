//! `Io\Poll`: the descriptors behind the classes of `poll.php`, waited on with
//! epoll or with poll(2). Follows php-src 8.6 main/poll and
//! ext/standard/io_poll.c (BSD-3-Clause, The PHP Group and Contributors, Jakub
//! Zelenka).

use super::file::stream::{self, Stream};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use rustix::event::{epoll, poll, PollFd, PollFlags, Timespec};
use rustix::io::Errno;
use std::cell::{Cell, RefCell};
use std::os::fd::OwnedFd;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("poll.php");

// The bits of `Io\Poll\Event`.
const READ: i64 = 1;
const WRITE: i64 = 2;
const ERROR: i64 = 4;
const HANG_UP: i64 = 8;
const READ_HANG_UP: i64 = 16;
const ONE_SHOT: i64 = 32;
const EDGE_TRIGGERED: i64 = 64;

pub fn register(table: &mut Table) {
    table.add("__poll_context", context);
    table.add("__poll_add", add);
    table.add("__poll_modify", modify);
    table.add("__poll_remove", remove);
    table.add("__poll_open", open);
    table.add("__poll_wait", wait);
    table.add("__poll_buffered", buffered);
    table.add("__poll_usable", usable);
}

/// The state of an `Io\Poll\Context`.
struct Poller {
    /// None: the poll(2) backend.
    epoll: Option<OwnedFd>,
    watches: RefCell<Vec<Rc<Watch>>>,
}

/// One watched descriptor. The stream it came from holds it too, to take it
/// out when it is closed.
pub struct Watch {
    poller: std::rc::Weak<Poller>,
    /// A descriptor of its own for the stream's file; None once retired.
    fd: RefCell<Option<OwnedFd>>,
    key: u64,
    events: Cell<i64>,
    /// The poll(2) backend drops a one-shot that has fired.
    disarmed: Cell<bool>,
}

impl Watch {
    pub fn retire(&self) {
        let Some(fd) = self.fd.borrow_mut().take() else {
            return;
        };
        if let Some(poller) = self.poller.upgrade() {
            if let Some(epoll) = &poller.epoll {
                // It may be gone from the set already.
                let _ = epoll::delete(epoll, &fd);
            }
            poller.watches.borrow_mut().retain(|w| !std::ptr::eq(Rc::as_ptr(w), self));
        }
    }
}

fn object(args: &Args, index: usize) -> Object {
    match args.get(index) {
        Value::Object(object) => object,
        _ => unreachable!("the prelude passes an object"),
    }
}

fn state<T: 'static>(args: &Args, index: usize) -> Option<Rc<T>> {
    object(args, index).internal::<T>()
}

/// `php_poll_errno_to_error`: the codes of `FailedPollOperationException`.
fn code(error: Errno) -> Value {
    Value::Int(match error {
        Errno::NOMEM => 2,
        Errno::INVAL | Errno::BADF => 3,
        Errno::EXIST => 4,
        Errno::NOENT => 5,
        Errno::INTR => 7,
        Errno::ACCESS => 8,
        Errno::MFILE | Errno::NFILE => 9,
        Errno::AGAIN => 10,
        // A file that can not be polled answers EPERM.
        Errno::PERM | Errno::NOSYS | Errno::OPNOTSUPP => 11,
        _ => 1,
    })
}

fn epoll_flags(events: i64) -> epoll::EventFlags {
    use epoll::EventFlags as F;
    [(READ, F::IN), (WRITE, F::OUT), (ERROR, F::ERR), (HANG_UP, F::HUP), (READ_HANG_UP, F::RDHUP), (ONE_SHOT, F::ONESHOT), (EDGE_TRIGGERED, F::ET)]
        .into_iter()
        .filter(|&(bit, _)| events & bit != 0)
        .fold(F::empty(), |all, (_, flag)| all | flag)
}

fn epoll_events(flags: epoll::EventFlags) -> i64 {
    use epoll::EventFlags as F;
    [(READ, F::IN), (WRITE, F::OUT), (ERROR, F::ERR), (HANG_UP, F::HUP), (READ_HANG_UP, F::RDHUP)]
        .into_iter()
        .filter(|&(_, flag)| flags.intersects(flag))
        .fold(0, |all, (bit, _)| all | bit)
}

fn poll_flags(events: i64) -> PollFlags {
    [(READ, PollFlags::IN), (WRITE, PollFlags::OUT), (ERROR, PollFlags::ERR), (HANG_UP, PollFlags::HUP), (READ_HANG_UP, PollFlags::RDHUP)]
        .into_iter()
        .filter(|&(bit, _)| events & bit != 0)
        .fold(PollFlags::empty(), |all, (_, flag)| all | flag)
}

fn poll_events(flags: PollFlags) -> i64 {
    [(READ, PollFlags::IN), (WRITE, PollFlags::OUT), (ERROR, PollFlags::ERR), (HANG_UP, PollFlags::HUP), (READ_HANG_UP, PollFlags::RDHUP)]
        .into_iter()
        .filter(|&(_, flag)| flags.intersects(flag))
        .fold(0, |all, (bit, _)| all | bit)
}

/// `__poll_context(Context $context, bool $epoll)`: 0 or an error code.
fn context(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let epoll = match args.bool(1).then(|| epoll::create(epoll::CreateFlags::CLOEXEC)) {
        Some(Err(error)) => return Ok(code(error)),
        created => created.and_then(|created| created.ok()),
    };
    object(args, 0).set_internal(Rc::new(Poller { epoll, watches: RefCell::default() }));
    Ok(Value::Int(0))
}

/// `__poll_add(Context $context, Watcher $watcher, resource $stream, int $events)`:
/// 0, -1 for a stream that can not be waited on, or an error code.
fn add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(poller) = state::<Poller>(args, 0) else {
        return Ok(Value::Int(3));
    };
    let watcher = object(args, 1);
    let events = args.int(3);
    let key = u64::from(watcher.id() as u32);
    let found = stream::with_stream(interp, "Io\\Poll\\Context::add", "stream", args.resource(2), |stream: &mut Stream| {
        stream.descriptor().map(|fd| {
            let watch = Rc::new(Watch {
                poller: Rc::downgrade(&poller),
                fd: RefCell::new(Some(fd)),
                key,
                events: Cell::new(events),
                disarmed: Cell::new(false),
            });
            stream.watched_by(&watch);
            watch
        })
    });
    let Ok(Some(watch)) = found else {
        return Ok(Value::Int(-1));
    };
    match (&poller.epoll, watch.fd.borrow().as_ref()) {
        (Some(epoll), Some(fd)) => {
            if let Err(error) = epoll::add(epoll, fd, epoll::EventData::new_u64(key), epoll_flags(events)) {
                return Ok(code(error));
            }
        }
        _ if events & EDGE_TRIGGERED != 0 => return Ok(Value::Int(11)),
        _ => {}
    }
    watcher.set_internal(watch.clone());
    poller.watches.borrow_mut().push(watch);
    Ok(Value::Int(0))
}

/// `__poll_modify(Watcher $watcher, int $events)`: 0 or an error code.
fn modify(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let events = args.int(1);
    let Some(watch) = state::<Watch>(args, 0) else {
        return Ok(Value::Int(5));
    };
    let fd = watch.fd.borrow();
    let (Some(poller), Some(fd)) = (watch.poller.upgrade(), fd.as_ref()) else {
        return Ok(Value::Int(5));
    };
    match &poller.epoll {
        Some(epoll) => {
            if let Err(error) = epoll::modify(epoll, fd, epoll::EventData::new_u64(watch.key), epoll_flags(events)) {
                return Ok(code(error));
            }
        }
        None if events & EDGE_TRIGGERED != 0 => return Ok(Value::Int(11)),
        None => {}
    }
    watch.events.set(events);
    watch.disarmed.set(false);
    Ok(Value::Int(0))
}

fn remove(_interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(watch) = state::<Watch>(args, 0) {
        watch.retire();
    }
    Ok(Value::Null)
}

fn open(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(state::<Watch>(args, 0).is_some_and(|watch| watch.fd.borrow().is_some())))
}

/// `__poll_wait(Context $context, ?int $seconds, int $nanoseconds, int $max)`:
/// `[watcher id => events]` in the order they are reported, or an error code.
fn wait(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(poller) = state::<Poller>(args, 0) else {
        return Ok(Value::Int(3));
    };
    let timeout = args.non_null(1).map(|_| Timespec { tv_sec: args.int(1), tv_nsec: args.int(2) as _ });
    let max = usize::try_from(args.int(3)).unwrap_or(1).max(1);
    let watches = poller.watches.borrow().clone();
    let mut ready = Array::new();
    let mut report = |key: u64, events: i64| ready.set(Key::Int(key as i64), Value::Int(events));
    match &poller.epoll {
        Some(epoll) => {
            let mut events: Vec<epoll::Event> = Vec::with_capacity(max.min(watches.len().max(1)));
            if let Err(error) = epoll::wait(epoll, rustix::buffer::spare_capacity(&mut events), timeout.as_ref()) {
                return Ok(code(error));
            }
            for event in events {
                let (flags, data) = (event.flags, event.data);
                report(data.u64(), epoll_events(flags));
            }
        }
        None => {
            let armed: Vec<_> = watches.iter().filter(|w| !w.disarmed.get()).collect();
            let found: Vec<i64> = {
                let descriptors: Vec<_> = armed.iter().map(|w| w.fd.borrow()).collect();
                let mut fds: Vec<PollFd> = armed
                    .iter()
                    .zip(&descriptors)
                    .filter_map(|(watch, fd)| Some(PollFd::new(fd.as_ref()?, poll_flags(watch.events.get()))))
                    .collect();
                if let Err(error) = poll(&mut fds, timeout.as_ref()) {
                    return Ok(code(error));
                }
                fds.iter().map(|fd| poll_events(fd.revents())).collect()
            };
            for (watch, events) in armed.iter().zip(found).filter(|(_, events)| *events != 0).take(max) {
                watch.disarmed.set(watch.events.get() & ONE_SHOT != 0);
                report(watch.key, events);
            }
        }
    }
    Ok(Value::array(ready))
}

/// Whether the stream has read what it has not handed out yet.
fn buffered(interp: &Interp, args: &mut Args) -> Result<Value> {
    let found = stream::with_stream(interp, "Io\\Poll\\Context::wait", "stream", args.resource(0), |s| s.has_unread());
    Ok(Value::Bool(found.unwrap_or(false)))
}

/// Open and not at its end.
fn usable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let found = stream::with_stream(interp, "StreamPollHandle::isValid", "stream", args.resource(0), |s| !s.eof);
    Ok(Value::Bool(found.unwrap_or(false)))
}
