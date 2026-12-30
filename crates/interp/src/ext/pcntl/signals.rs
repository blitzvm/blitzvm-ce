//! Signal handlers, their delivery, the signal mask and waiting for signals.

use super::{Pcntl, failed, keep_error, type_error, value_error, warn};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_pcntl::{Action, SignalInfo};
use blitz_runtime::array::Array;
use blitz_runtime::Value;

pub(super) fn register(table: &mut Table) {
    table.add("pcntl_signal", signal);
    table.add("pcntl_signal_get_handler", get_handler);
    table.add("pcntl_signal_dispatch", dispatch);
    table.add("pcntl_async_signals", async_signals);
    table.add("pcntl_sigprocmask", sigprocmask);
    table.add("pcntl_sigwaitinfo", sigwaitinfo);
    table.add("pcntl_sigtimedwait", sigtimedwait);
}

const SIG_DFL: i64 = 0;
const SIG_IGN: i64 = 1;
const SIGKILL: i64 = 9;
const SIGALRM: i64 = 14;
const SIGSTOP: i64 = 19;
const INVALID: i32 = 22;
const TRY_AGAIN: i32 = 11;

/// One more than the last signal.
fn signal_count() -> i64 {
    i64::from(blitz_pcntl::realtime_range().1) + 1
}

fn signal(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.int(0);
    if number < 1 {
        return Err(value_error(interp, args, 0, "must be greater than or equal to 1"));
    }
    if number >= signal_count() {
        return Err(value_error(interp, args, 0, &format!("must be less than {}", signal_count())));
    }
    let handler = args.get(1);
    let action = match handler {
        Value::Int(SIG_DFL) => Action::Default,
        Value::Int(SIG_IGN) => Action::Ignore,
        Value::Int(_) => {
            return Err(value_error(interp, args, 1, "must be either SIG_DFL or SIG_IGN when an integer value is given"));
        }
        _ if interp.resolve_callable(&handler)?.is_ok() => Action::Queue,
        _ => {
            keep_error(interp, INVALID);
            let message = format!("must be of type callable|int, {} given", handler.type_name());
            return Err(type_error(interp, args, 1, &message));
        }
    };
    if number == SIGKILL || number == SIGSTOP {
        keep_error(interp, INVALID);
        warn(interp, args, "Error assigning signal")?;
        return Ok(Value::Bool(false));
    }
    // An alarm is there to interrupt.
    let restart = args.non_null(2).map_or(number != SIGALRM, |_| args.bool(2));
    if let Err(error) = blitz_pcntl::set_action(number as i32, action, restart) {
        keep_error(interp, error);
        warn(interp, args, "Error assigning signal")?;
        return Ok(Value::Bool(false));
    }
    let old = interp.state::<Pcntl>().handlers.borrow_mut().insert(number as i32, handler);
    drop(old);
    Ok(Value::Bool(true))
}

fn get_handler(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.int(0);
    if number < 1 || number >= signal_count() {
        return Err(value_error(interp, args, 0, &format!("must be between 1 and {}", signal_count() - 1)));
    }
    let handler = interp.state::<Pcntl>().handlers.borrow().get(&(number as i32)).cloned();
    Ok(handler.unwrap_or(Value::Int(SIG_DFL)))
}

fn dispatch(interp: &Interp, _: &mut Args) -> Result<Value> {
    run_handlers(interp, &interp.state::<Pcntl>())?;
    Ok(Value::Bool(true))
}

fn async_signals(interp: &Interp, args: &mut Args) -> Result<Value> {
    // The state is what puts it back when the request ends.
    interp.state::<Pcntl>();
    let before = match args.non_null(0) {
        Some(_) => blitz_pcntl::set_asynchronous(args.bool(0)),
        None => blitz_pcntl::asynchronous(),
    };
    Ok(Value::Bool(before))
}

/// Runs the handlers of the signals that are waiting.
pub(crate) fn dispatch_queued(interp: &Interp) -> Result<()> {
    run_handlers(interp, &interp.state::<Pcntl>())
}

/// Called between instructions: runs the handlers of the signals that have
/// arrived, if the script asked for that.
pub(crate) fn deliver(interp: &Interp) -> Result<()> {
    if !blitz_pcntl::take_interrupt() {
        return Ok(());
    }
    run_handlers(interp, &interp.state::<Pcntl>())
}

fn run_handlers(interp: &Interp, state: &Pcntl) -> Result<()> {
    if state.delivering.replace(true) {
        return Ok(());
    }
    let mut result = Ok(());
    // Those that arrive meanwhile wait for the next time.
    for _ in 0..blitz_pcntl::queued_signals() {
        let Some(info) = blitz_pcntl::take_signal() else {
            break;
        };
        let handler = state.handlers.borrow().get(&info.signal).cloned();
        let Some(handler) = handler.filter(|handler| !matches!(handler, Value::Int(_))) else {
            continue;
        };
        let arguments = vec![Value::Int(info.signal.into()), info_array(info.signal, &info)];
        // A handler that throws leaves the rest for later.
        let blocked = interp.fibers_blocked.replace(true);
        let handled = interp.call_value(&handler, arguments);
        interp.fibers_blocked.set(blocked);
        if let Err(unwind) = handled {
            result = Err(unwind);
            break;
        }
    }
    state.delivering.set(false);
    blitz_pcntl::interrupt();
    result
}

/// What a handler or a waiting call is told about a signal.
pub(super) fn info_array(signal: i32, info: &SignalInfo) -> Value {
    let mut array = Array::new();
    let mut add = |name: &str, value: Value| array.set_str(name, value);
    add("signo", Value::Int(info.signal.into()));
    add("errno", Value::Int(info.error.into()));
    add("code", Value::Int(info.code.into()));
    let (first, last) = blitz_pcntl::realtime_range();
    match signal {
        // SIGCHLD
        17 => {
            add("status", Value::Int(info.status));
            add("utime", Value::Float(info.user_time as f64));
            add("stime", Value::Float(info.system_time as f64));
            add("pid", Value::Int(info.process));
            add("uid", Value::Int(info.user));
        }
        // SIGUSR1, SIGUSR2 and the real time signals
        10 | 12 => {
            add("pid", Value::Int(info.process));
            add("uid", Value::Int(info.user));
        }
        // SIGILL, SIGBUS, SIGFPE, SIGSEGV
        4 | 7 | 8 | 11 => add("addr", Value::Int(info.address)),
        // SIGPOLL: the band lies where the sender would, the descriptor
        // where the status would.
        29 => {
            add("band", Value::Int((info.user << 32) | (info.process & 0xffff_ffff)));
            add("fd", Value::Int(info.status));
        }
        _ if (first..=last).contains(&signal) => {
            add("pid", Value::Int(info.process));
            add("uid", Value::Int(info.user));
        }
        _ => {}
    }
    Value::array(array)
}

/// The signal numbers of an array argument. `None` after a warning.
fn signal_set(interp: &Interp, args: &Args, position: usize, may_be_empty: bool) -> Result<Option<Vec<i32>>> {
    let list = args.array(position);
    if !may_be_empty && list.is_empty() {
        return Err(value_error(interp, args, position, "must not be empty"));
    }
    let mut signals = Vec::new();
    for (_, value) in list.iter() {
        let value = value.get();
        let number = match &value {
            Value::Int(number) => Some(*number),
            Value::Null | Value::Bool(false) => Some(0),
            Value::Bool(true) => Some(1),
            Value::Float(number) => Some(*number as i64),
            Value::String(text) => match blitz_runtime::numeric::parse(text) {
                Some(blitz_runtime::numeric::Number::Int(number)) => Some(number),
                Some(blitz_runtime::numeric::Number::Float(number)) => Some(number as i64),
                None => None,
            },
            _ => None,
        };
        let Some(number) = number else {
            let message = format!("signals must be of type int, {} given", value.type_name());
            return Err(type_error(interp, args, position, &message));
        };
        if number < 1 || number >= signal_count() {
            let message = format!("signals must be between 1 and {}", signal_count() - 1);
            return Err(value_error(interp, args, position, &message));
        }
        signals.push(number as i32);
    }
    Ok(Some(signals))
}

fn sigprocmask(interp: &Interp, args: &mut Args) -> Result<Value> {
    // SIG_BLOCK, SIG_UNBLOCK, SIG_SETMASK
    let how = args.int(0);
    if !(0..=2).contains(&how) {
        return Err(value_error(interp, args, 0, "must be one of SIG_BLOCK, SIG_UNBLOCK, or SIG_SETMASK"));
    }
    let Some(signals) = signal_set(interp, args, 1, how == 2)? else {
        return Ok(Value::Bool(false));
    };
    match blitz_pcntl::block(how as i32, &signals) {
        Ok(old) => {
            if args.len() > 2 {
                let old = Array::from_values(old.into_iter().map(|n| Value::Int(n.into())));
                *args.cell(2).borrow_mut() = Value::array(old);
            }
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, args, error),
    }
}

fn sigwaitinfo(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(signals) = signal_set(interp, args, 0, false)? else {
        return Ok(Value::Bool(false));
    };
    wait_for(interp, args, &signals, None)
}

fn sigtimedwait(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(signals) = signal_set(interp, args, 0, false)? else {
        return Ok(Value::Bool(false));
    };
    let (seconds, nanoseconds) = (args.int(2), args.int(3));
    if seconds < 0 {
        return Err(value_error(interp, args, 2, "must be greater than or equal to 0"));
    }
    if !(0..1_000_000_000).contains(&nanoseconds) {
        return Err(value_error(interp, args, 3, "must be between 0 and 1e9"));
    }
    if seconds == 0 && nanoseconds == 0 {
        return Err(interp.value_error(
            "pcntl_sigtimedwait(): At least one of argument #3 ($seconds) or argument #4 ($nanoseconds) must be greater than 0",
        ));
    }
    wait_for(interp, args, &signals, Some((seconds, nanoseconds)))
}

fn wait_for(interp: &Interp, args: &mut Args, signals: &[i32], limit: Option<(i64, i64)>) -> Result<Value> {
    match blitz_pcntl::wait_for_signal(signals, limit) {
        Ok((number, info)) => {
            if args.len() > 1 {
                *args.cell(1).borrow_mut() = info_array(number, &info);
            }
            Ok(Value::Int(number.into()))
        }
        // Nothing arrived in time.
        Err(TRY_AGAIN) if limit.is_some() => Ok(Value::Bool(false)),
        Err(error) => failed(interp, args, error),
    }
}
