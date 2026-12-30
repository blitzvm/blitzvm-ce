//! What `standard` tells about the system and the engine: the script's owner,
//! disk space, the system log and the open resources.
//!
//! Follows `main/php_syslog.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use std::io::Write;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::check_path;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::cell::RefCell;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixDatagram;

pub fn register(table: &mut Table) {
    table.add("zend_version", zend_version);
    table.add("get_current_user", get_current_user);
    table.add("disk_free_space", disk_free_space);
    table.alias("diskfreespace", "disk_free_space");
    table.add("disk_total_space", disk_total_space);
    table.add("openlog", openlog);
    table.add("syslog", syslog);
    table.add("closelog", closelog);
    table.add("get_resources", get_resources);
}

fn zend_version(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::from("4.6.1"))
}

/// The name of the user who owns the script.
fn get_current_user(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let script = interp.file.borrow().clone();
    let owner = std::fs::metadata(std::ffi::OsStr::from_bytes(&script)).map(|m| m.uid());
    let users = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let name = owner.ok().and_then(|uid| {
        users.lines().find_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            (fields.nth(1)?.parse() == Ok(uid)).then_some(name)
        })
    });
    Ok(Value::from(name.unwrap_or("")))
}

fn disk_space(interp: &Interp, args: &Args, count: fn(&rustix::fs::StatVfs) -> u64) -> Result<Value> {
    let path = args.str(0);
    check_path(interp, &args.function.name, 1, "directory", &path)?;
    // PHP names the expanded path in the warning.
    let written = match super::file::basedir::restricted(interp) {
        true => super::file::basedir::resolve(&path),
        false => None,
    };
    let written = written.map_or_else(|| path.to_vec(), |full| full.into_os_string().into_vec());
    let Some(full) = super::file::basedir::checked(interp, &args.function.name, &written)? else {
        return Ok(Value::Bool(false));
    };
    match rustix::fs::statvfs(std::ffi::OsStr::from_bytes(&full)) {
        Ok(disk) => Ok(Value::Float(count(&disk) as f64 * disk.f_frsize as f64)),
        Err(error) => {
            let text = std::io::Error::from(error).to_string();
            let text = text.split(" (os error").next().unwrap_or_default();
            interp.warning(format!("{}(): {text}", args.function.name))?;
            Ok(Value::Bool(false))
        }
    }
}

fn disk_free_space(interp: &Interp, args: &mut Args) -> Result<Value> {
    disk_space(interp, args, |disk| disk.f_bavail)
}

fn disk_total_space(interp: &Interp, args: &mut Args) -> Result<Value> {
    disk_space(interp, args, |disk| disk.f_blocks)
}

/// What `openlog` set: the name and facility messages are logged with.
#[derive(Default)]
struct Log {
    opened: RefCell<Option<(Vec<u8>, i64, i64)>>,
    /// Connected to the system's log from the first message to `closelog` or
    /// the end of the script.
    socket: RefCell<Option<UnixDatagram>>,
}

fn openlog(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.str(0).contains(&0) {
        return Err(interp.value_error("openlog(): Argument #1 ($prefix) must not contain any null bytes"));
    }
    let options = args.int(1);
    *interp.state::<Log>().opened.borrow_mut() = Some((args.str(0).to_vec(), args.int(2), options));
    Ok(Value::Bool(true))
}

fn closelog(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let log = interp.state::<Log>();
    log.opened.borrow_mut().take();
    log.socket.borrow_mut().take();
    Ok(Value::Bool(true))
}

/// Sends the message to the system's log socket; without one it is lost, as
/// with C's `syslog`.
fn syslog(interp: &Interp, args: &mut Args) -> Result<Value> {
    const USER: i64 = 8;
    let state = interp.state::<Log>();
    let (name, facility, options) = state.opened.borrow().clone().unwrap_or_else(|| (b"php".to_vec(), USER, 0));
    let priority = args.int(0);
    // A priority may name its own facility.
    let priority = if priority & !7 == 0 { priority | facility } else { priority };
    let filter = interp.ini.get("syslog.filter").unwrap_or_default();
    for line in syslog_lines(&args.str(1), &filter) {
        let message = [format!("<{priority}>").as_bytes(), &name, b": ", &line].concat();
        let mut socket = state.socket.borrow_mut();
        if socket.is_none() {
            *socket = UnixDatagram::unbound().ok().filter(|socket| socket.connect("/dev/log").is_ok());
        }
        if let Some(socket) = &*socket {
            let _ = socket.send(&message);
        }
        // `LOG_PERROR`
        if options & 0x20 != 0 {
            let _ = std::io::stderr().write_all(&[&name[..], b": ", &line, b"\n"].concat());
        }
    }
    Ok(Value::Bool(true))
}

/// The messages logged for one call, as `syslog.filter` has them: one per
/// line, control characters written out.
fn syslog_lines(message: &[u8], filter: &[u8]) -> Vec<Vec<u8>> {
    if filter == b"raw" {
        return vec![message.to_vec()];
    }
    let mut lines = vec![Vec::new()];
    for &byte in message {
        let line = lines.last_mut().expect("there is a line");
        match byte {
            b'\n' => lines.push(Vec::new()),
            b' '..=b'~' => line.push(byte),
            0x80.. if filter != b"ascii" => line.push(byte),
            _ if filter == b"all" => line.push(byte),
            _ => line.extend_from_slice(format!("\\x{byte:02x}").as_bytes()),
        }
    }
    lines.retain(|line| !line.is_empty());
    lines
}

fn get_resources(interp: &Interp, args: &mut Args) -> Result<Value> {
    let wanted = args.non_null(0).map(|_| args.str(0));
    let mut open = Vec::new();
    for name in ["STDIN", "STDOUT", "STDERR"] {
        if let Some(Value::Resource(resource)) = interp.constants.borrow().get(name.as_bytes()) {
            open.push(resource.clone());
        }
    }
    open.extend(interp.resources.borrow().iter().filter_map(std::rc::Weak::upgrade));
    let mut list = Array::new();
    for resource in open {
        let kind = if resource.is_closed() { "Unknown" } else { resource.kind };
        if wanted.as_ref().is_none_or(|w| w.as_slice() == kind.as_bytes()) {
            list.set(Key::Int(resource.id), Value::Resource(resource));
        }
    }
    Ok(Value::array(list))
}
