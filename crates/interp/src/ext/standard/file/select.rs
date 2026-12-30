//! `stream_select` and `stream_set_blocking`. Follows php-src 8.6
//! ext/standard/streamsfuncs.c (BSD-3-Clause, The PHP Group and Contributors).

use super::errors;
use super::stream::{self, Backend, Stream};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub fn register(table: &mut Table) {
    table.add("stream_select", stream_select);
    table.add("stream_set_blocking", stream_set_blocking);
    table.alias("socket_set_blocking", "stream_set_blocking");
}

/// One stream of a list: which list, under which key, and what to wait on.
struct Watched {
    list: usize,
    key: Key,
    value: Value,
    descriptor: OwnedFd,
    buffered: bool,
}

/// Waits until one of the streams is ready, at most for the time given, and
/// leaves the ready ones in the arrays.
fn stream_select(interp: &Interp, args: &mut Args) -> Result<Value> {
    let lists: Vec<Option<Rc<Array>>> = (0..3)
        .map(|i| match args.get(i) {
            Value::Array(list) => Some(list),
            _ => None,
        })
        .collect();
    let mut watched = Vec::new();
    // What all the casting reports comes after it, as one operation's.
    errors::begin(interp)?;
    let cast = lists.iter().enumerate().try_for_each(|(i, list)| {
        for (key, slot) in list.iter().flat_map(|l| l.iter()) {
            let value = slot.get();
            if let Some((descriptor, buffered)) = descriptor(interp, &value)? {
                watched.push(Watched { list: i, key: key.clone(), value, descriptor, buffered });
            }
        }
        Ok(())
    });
    errors::end(interp, &args.get(5))?;
    cast?;
    if watched.is_empty() {
        return Err(interp.value_error("No stream arrays were passed"));
    }
    let number = |index: usize| args.non_null(index).map(|v| blitz_runtime::convert::to_int(&v));
    let (seconds, microseconds) = (number(3), number(4));
    if seconds.is_none() && microseconds.is_some_and(|micros| micros != 0) {
        return Err(interp.value_error(
            "stream_select(): Argument #5 ($microseconds) must be null when argument #4 ($seconds) is null",
        ));
    }
    let timeout = match seconds {
        Some(seconds) => {
            let micros = microseconds.unwrap_or(0);
            for (position, name, value) in [(4, "seconds", seconds), (5, "microseconds", micros)] {
                if value < 0 {
                    return Err(interp.value_error(format!(
                        "stream_select(): Argument #{position} (${name}) must be greater than or equal to 0"
                    )));
                }
            }
            Some(Duration::from_secs(seconds as u64).saturating_add(Duration::from_micros(micros as u64)))
        }
        None => None,
    };
    // What has been received already is ready without asking.
    let buffered = |w: &Watched| w.list == 0 && w.buffered;
    let ready: Vec<bool> = if watched.iter().any(buffered) {
        watched.iter().map(buffered).collect()
    } else {
        match wait(&watched, timeout) {
            Ok(ready) => ready,
            Err(e) => {
                let e = std::io::Error::from(e);
                interp.warning(format!(
                    "stream_select(): Unable to select [{}]: {}",
                    e.raw_os_error().unwrap_or(0),
                    stream::reason(&e)
                ))?;
                return Ok(Value::Bool(false));
            }
        }
    };
    let mut found = [Array::new(), Array::new(), Array::new()];
    let mut count = 0;
    for (watched, ready) in watched.iter().zip(ready) {
        if ready {
            found[watched.list].set(watched.key.clone(), watched.value.clone());
            count += 1;
        }
    }
    for (i, (list, kept)) in lists.iter().zip(found).enumerate() {
        if list.is_some() {
            let old = args.cell(i).replace(Value::array(kept));
            drop(old);
        }
    }
    Ok(Value::Int(count))
}

fn wait(watched: &[Watched], timeout: Option<Duration>) -> rustix::io::Result<Vec<bool>> {
    let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
    let mut fds: Vec<PollFd> = watched
        .iter()
        .map(|w| PollFd::new(&w.descriptor, [PollFlags::IN, PollFlags::OUT, PollFlags::PRI][w.list]))
        .collect();
    let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
    let left = left.map(|d| Timespec { tv_sec: d.as_secs() as i64, tv_nsec: i64::from(d.subsec_nanos()) as _ });
    poll(&mut fds, left.as_ref())?;
    // An end of input or an error leaves a stream ready, as for `select`.
    let gone = [PollFlags::HUP | PollFlags::ERR, PollFlags::ERR, PollFlags::empty()];
    Ok(watched
        .iter()
        .zip(&fds)
        .map(|(w, fd)| fd.revents().intersects(fd_events(w.list) | gone[w.list]))
        .collect())
}

fn fd_events(list: usize) -> PollFlags {
    [PollFlags::IN, PollFlags::OUT, PollFlags::PRI][list]
}

/// What `stream_select` watches for a stream, and whether there is something
/// to read already; `None` after a warning when there is nothing to watch.
fn descriptor(interp: &Interp, value: &Value) -> Result<Option<(OwnedFd, bool)>> {
    let Value::Resource(resource) = value else {
        return Err(interp.type_error("stream_select(): supplied argument is not a valid stream resource"));
    };
    let resource = resource.clone();
    // A wrapper class names the stream to wait on in its place.
    let mut context = None;
    let cast = stream::borrowed(interp, "stream_select", "read", Some(resource.clone()), |s| {
        context = s.context.clone();
        s.user_class().map(|class| (class, s.user_cast(interp)))
    });
    super::userstream::raise(interp)?;
    if let Ok(Some((class, cast))) = cast {
        let found = match cast {
            Some(Value::Resource(other)) if Rc::ptr_eq(&other, &resource) => {
                interp.warning(format!("stream_select(): {class}::stream_cast must not return itself"))?;
                None
            }
            Some(other) => descriptor(interp, &other)?,
            None => None,
        };
        let context = context.map_or(Value::Null, Value::Resource);
        if found.is_none() {
            let message = "Cannot represent a stream of type user-space as a select()able descriptor".to_string();
            errors::report(interp, &context, "CastNotSupported", "user-space", "stream_select", message, true)?;
        }
        return Ok(found);
    }
    let found = stream::with_stream(interp, "stream_select", "read", Some(resource), |s: &mut Stream| {
        let buffered = s.has_buffered();
        s.descriptor().map(|fd| (fd, buffered)).ok_or_else(|| s.type_name())
    })?;
    match found {
        Ok(found) => Ok(Some(found)),
        Err(kind) => {
            interp.warning(format!(
                "stream_select(): Cannot represent a stream of type {kind} as a select()able descriptor"
            ))?;
            Ok(None)
        }
    }
}

fn stream_set_blocking(interp: &Interp, args: &mut Args) -> Result<Value> {
    let blocking = args.bool(1);
    let done = stream::with_stream(interp, &args.function.name, "stream", args.resource(0), |s| {
        match &mut s.backend {
            Backend::Socket(socket) => return socket.set_blocking(blocking),
            Backend::PipeIn(pipe) => return rustix::io::ioctl_fionbio(pipe, !blocking).is_ok(),
            _ => {}
        }
        // STREAM_OPTION_BLOCKING
        !s.is_user() || s.user_option(interp, 1, i64::from(blocking), Value::Null)
    })?;
    Ok(Value::Bool(done))
}
