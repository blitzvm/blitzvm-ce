//! The ids of the process, and the user and group database.

use super::{done, failed};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_posix::{Group, User};
use blitz_runtime::{Array, Key, Value};

pub fn register(table: &mut Table) {
    table.add("posix_getuid", |_, _| Ok(Value::Int(blitz_posix::getuid())));
    table.add("posix_getgid", |_, _| Ok(Value::Int(blitz_posix::getgid())));
    table.add("posix_geteuid", |_, _| Ok(Value::Int(blitz_posix::geteuid())));
    table.add("posix_getegid", |_, _| Ok(Value::Int(blitz_posix::getegid())));
    table.add("posix_setuid", |i, a| done(i, blitz_posix::setuid(a.int(0) as u32)));
    table.add("posix_setgid", |i, a| done(i, blitz_posix::setgid(a.int(0) as u32)));
    table.add("posix_seteuid", |i, a| done(i, blitz_posix::seteuid(a.int(0) as u32)));
    table.add("posix_setegid", |i, a| done(i, blitz_posix::setegid(a.int(0) as u32)));
    table.add("posix_getgroups", getgroups);
    table.add("posix_initgroups", initgroups);
    table.add("posix_getlogin", getlogin);
    table.add("posix_getpwnam", |i, a| user(i, blitz_posix::user_by_name(&a.str(0))));
    table.add("posix_getpwuid", |i, a| user(i, blitz_posix::user_by_id(a.int(0) as u32)));
    table.add("posix_getgrnam", |i, a| group(i, blitz_posix::group_by_name(&a.str(0))));
    table.add("posix_getgrgid", |i, a| group(i, blitz_posix::group_by_id(a.int(0) as u32)));
}

fn list(values: impl IntoIterator<Item = Value>) -> Value {
    let mut out = Array::new();
    for (at, value) in values.into_iter().enumerate() {
        out.set(Key::Int(at as i64), value);
    }
    Value::array(out)
}

fn getgroups(interp: &Interp, _: &mut Args) -> Result<Value> {
    match blitz_posix::groups() {
        Ok(groups) => Ok(list(groups.into_iter().map(Value::Int))),
        Err(error) => failed(interp, error),
    }
}

fn initgroups(_: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    Ok(Value::Bool(!name.is_empty() && blitz_posix::initgroups(&name, args.int(1) as u32).is_ok()))
}

fn getlogin(interp: &Interp, _: &mut Args) -> Result<Value> {
    match blitz_posix::login() {
        Ok(name) => Ok(Value::str(name)),
        Err(error) => failed(interp, error),
    }
}

fn user(interp: &Interp, found: blitz_posix::Result<User>) -> Result<Value> {
    let user = match found {
        Ok(user) => user,
        Err(error) => return failed(interp, error),
    };
    let mut out = Array::new();
    out.set_str("name", Value::str(user.name));
    out.set_str("passwd", Value::str(user.passwd));
    out.set_str("uid", user.uid);
    out.set_str("gid", user.gid);
    out.set_str("gecos", Value::str(user.gecos));
    out.set_str("dir", Value::str(user.dir));
    out.set_str("shell", Value::str(user.shell));
    Ok(Value::array(out))
}

fn group(interp: &Interp, found: blitz_posix::Result<Group>) -> Result<Value> {
    let group = match found {
        Ok(group) => group,
        Err(error) => return failed(interp, error),
    };
    let mut out = Array::new();
    out.set_str("name", Value::str(group.name));
    out.set_str("passwd", Value::str(group.passwd));
    out.set_str("members", list(group.members.into_iter().map(Value::str)));
    out.set_str("gid", group.gid);
    Ok(Value::array(out))
}
