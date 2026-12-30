//! Process identity, signals, sessions, times, the system and its limits.

use super::{done, failed, value_error};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

/// The limits `posix_getrlimit()` lists, as PHP names them.
const LIMITS: [(&str, i32); 10] = [
    ("core", 4),
    ("data", 2),
    ("stack", 3),
    ("totalmem", 9),
    ("rss", 5),
    ("maxproc", 6),
    ("memlock", 8),
    ("cpu", 0),
    ("filesize", 1),
    ("openfiles", 7),
];

pub fn register(table: &mut Table) {
    table.add("posix_getpid", |_, _| Ok(Value::Int(blitz_posix::getpid())));
    table.add("posix_getppid", |_, _| Ok(Value::Int(blitz_posix::getppid())));
    table.add("posix_getpgrp", |_, _| Ok(Value::Int(blitz_posix::getpgrp())));
    table.add("posix_setsid", |_, _| Ok(Value::Int(blitz_posix::setsid())));
    table.add("posix_getpgid", getpgid);
    table.add("posix_getsid", getsid);
    table.add("posix_setpgid", setpgid);
    table.add("posix_kill", kill);
    table.add("posix_uname", uname);
    table.add("posix_times", times);
    table.add("posix_getrlimit", getrlimit);
    table.add("posix_setrlimit", setrlimit);
    table.add("posix_sysconf", |_, args| Ok(Value::Int(blitz_posix::sysconf(args.int(0) as i32))));
}

/// A process number has to fit the system's type.
fn process(interp: &Interp, args: &Args, position: usize, lowest: i64) -> Result<i32> {
    let number = args.int(position);
    if number < lowest || number > i64::from(i32::MAX) {
        return Err(value_error(interp, args, position, &format!("must be between {lowest} and {}", i32::MAX)));
    }
    Ok(number as i32)
}

fn getpgid(interp: &Interp, args: &mut Args) -> Result<Value> {
    match blitz_posix::getpgid(args.int(0) as i32) {
        Ok(group) => Ok(Value::Int(group)),
        Err(error) => failed(interp, error),
    }
}

fn getsid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = process(interp, args, 0, 0)?;
    match blitz_posix::getsid(number) {
        Ok(session) => Ok(Value::Int(session)),
        Err(error) => failed(interp, error),
    }
}

fn setpgid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = process(interp, args, 0, 0)?;
    let group = process(interp, args, 1, 0)?;
    done(interp, blitz_posix::setpgid(number, group))
}

fn kill(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = process(interp, args, 0, i64::from(i32::MIN))?;
    done(interp, blitz_posix::kill(number, args.int(1) as i32))
}

fn uname(interp: &Interp, _: &mut Args) -> Result<Value> {
    match blitz_posix::uname() {
        Ok(fields) => {
            let mut out = Array::new();
            for (name, value) in fields {
                out.set_str(name, Value::str(value));
            }
            Ok(Value::array(out))
        }
        Err(error) => failed(interp, error),
    }
}

fn times(interp: &Interp, _: &mut Args) -> Result<Value> {
    match blitz_posix::times() {
        Ok(spent) => {
            let mut out = Array::new();
            for (name, value) in ["ticks", "utime", "stime", "cutime", "cstime"].into_iter().zip(spent) {
                out.set_str(name, value);
            }
            Ok(Value::array(out))
        }
        Err(error) => failed(interp, error),
    }
}

fn shown_limit(limit: Option<u64>) -> Value {
    match limit {
        Some(limit) => Value::Int(limit as i64),
        None => Value::from("unlimited"),
    }
}

fn getrlimit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Array::new();
    if !matches!(args.get(0), Value::Null) {
        return match blitz_posix::getrlimit(args.int(0) as i32) {
            Ok(limits) => {
                for (at, limit) in limits.into_iter().enumerate() {
                    out.set(blitz_runtime::Key::Int(at as i64), shown_limit(limit));
                }
                Ok(Value::array(out))
            }
            Err(error) => failed(interp, error),
        };
    }
    for (name, resource) in LIMITS {
        match blitz_posix::getrlimit(resource) {
            Ok([soft, hard]) => {
                out.set_str(&format!("soft {name}"), shown_limit(soft));
                out.set_str(&format!("hard {name}"), shown_limit(hard));
            }
            Err(error) => return failed(interp, error),
        }
    }
    Ok(Value::array(out))
}

fn setrlimit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (soft, hard) = (args.int(1), args.int(2));
    for (position, limit) in [(1, soft), (2, hard)] {
        if limit < -1 {
            return Err(value_error(interp, args, position, "must be greater or equal to -1"));
        }
    }
    if hard > -1 && soft > hard {
        return Err(value_error(interp, args, 1, &format!("must be lower or equal to {hard}")));
    }
    // -1 is all bits set, which is no limit.
    done(interp, blitz_posix::setrlimit(args.int(0) as i32, soft as u64, hard as u64))
}
