//! `proc_open` and what goes with it. Follows php-src
//! 8.6 ext/standard/proc_open.c (BSD-3-Clause, The PHP Group and
//! Contributors).

use super::open::{check_path, open_with_context};
use super::process::{environment, shell};
use super::socket::{Kind, Socket};
use super::stream::{self, reason, Backend, Stream};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Resource, Value};
use command_fds::{CommandFdExt, FdMapping};
use rustix::process::{waitpid, Pid, WaitOptions, WaitStatus};
use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Stdio};
use std::rc::Rc;

/// What a process resource holds.
struct Process {
    pid: u32,
    command: Vec<u8>,
    /// Kept once the process is seen to have exited.
    exited: Option<WaitStatus>,
    /// Our ends of the pipes, closed before the process is waited for.
    pipes: Vec<Rc<Resource>>,
}

/// A process resource that goes closes its pipes, as PHP's does.
impl Drop for Process {
    fn drop(&mut self) {
        for pipe in &self.pipes {
            if let Ok(mut data) = pipe.data.try_borrow_mut() {
                drop(data.take());
            }
        }
    }
}

pub fn register(table: &mut Table) {
    table.add("proc_open", proc_open);
    table.add("proc_close", proc_close);
    table.add("proc_get_status", proc_get_status);
    table.add("proc_terminate", proc_terminate);
}

/// Our end of a descriptor, and the mode of its stream.
enum Ours {
    None,
    Pipe(Backend, &'static str),
    Socket(OwnedFd),
}

/// What the child gets as one of its descriptors.
struct Descriptor {
    number: i32,
    child: OwnedFd,
    ours: Ours,
}

/// The pseudoterminal that all `pty` descriptors of a call share.
#[derive(Default)]
struct Terminal(Option<(OwnedFd, OwnedFd)>);

impl Terminal {
    /// The end for the child and the end for us.
    fn ends(&mut self) -> io::Result<(OwnedFd, OwnedFd)> {
        if self.0.is_none() {
            use rustix::pty::OpenptFlags;
            let master = rustix::pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC)?;
            rustix::pty::grantpt(&master)?;
            rustix::pty::unlockpt(&master)?;
            let name = rustix::pty::ptsname(&master, Vec::new())?;
            let slave = std::fs::OpenOptions::new().read(true).write(true).open(OsStr::from_bytes(name.as_bytes()))?;
            self.0 = Some((master, slave.into()));
        }
        match &self.0 {
            Some((master, slave)) => Ok((slave.try_clone()?, master.try_clone()?)),
            None => Err(io::Error::other("no terminal")),
        }
    }
}

/// A second handle on one of our own standard streams.
fn standard(number: i32) -> io::Result<OwnedFd> {
    match number {
        0 => io::stdin().as_fd().try_clone_to_owned(),
        1 => io::stdout().as_fd().try_clone_to_owned(),
        _ => io::stderr().as_fd().try_clone_to_owned(),
    }
}

fn made(number: i32, child: impl Into<OwnedFd>, ours: Ours) -> io::Result<Descriptor> {
    Ok(Descriptor { number, child: child.into(), ours })
}

fn pipe_descriptor(number: i32, child_writes: bool) -> io::Result<Descriptor> {
    let (reader, writer) = io::pipe()?;
    if child_writes {
        let ours = Backend::PipeIn(OwnedFd::from(reader).into());
        made(number, writer, Ours::Pipe(ours, "r"))
    } else {
        made(number, reader, Ours::Pipe(Backend::PipeOut(writer), "w"))
    }
}

fn socket_descriptor(number: i32) -> io::Result<Descriptor> {
    let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
    made(number, theirs, Ours::Socket(ours.into()))
}

/// The stream given as a descriptor; `None` after a warning.
fn from_resource(interp: &Interp, number: i32, resource: &Resource) -> Result<Option<io::Result<Descriptor>>> {
    let mut data = resource.data.borrow_mut();
    let Some(stream) = data.as_mut().and_then(|d| d.downcast_mut::<Stream>()) else {
        drop(data);
        return Err(interp.type_error("proc_open(): supplied resource is not a valid stream resource"));
    };
    if stream.is_user() {
        // `_php_stream_cast` flushes, then asks the class for a stream to
        // use in its place; the stream is at work meanwhile.
        stream.user_flush(interp);
        super::userstream::raise(interp)?;
        let cast = stream.user_cast(interp);
        super::userstream::raise(interp)?;
        drop(data);
        return match cast {
            Some(Value::Resource(other)) if !std::ptr::eq(&*other, resource) => from_resource(interp, number, &other),
            _ => {
                interp.warning("proc_open(): Cannot represent a stream of type user-space as a File Descriptor")?;
                Ok(None)
            }
        };
    }
    // What has been received already stays behind.
    let buffered = match &stream.backend {
        Backend::Socket(socket) => socket.buffer.len(),
        _ => 0,
    };
    let given = match &stream.backend {
        Backend::Stdin => Some(standard(0)),
        Backend::Stdout => Some(standard(1)),
        Backend::Stderr => Some(standard(2)),
        Backend::Memory(_) => None,
        _ => stream.descriptor().map(Ok),
    };
    let kind = stream.type_name();
    drop(data);
    if buffered > 0 {
        interp.warning(format!("proc_open(): {buffered} bytes of buffered data lost during stream conversion!"))?;
    }
    let Some(given) = given else {
        interp.warning(format!("proc_open(): Cannot represent a stream of type {kind} as a File Descriptor"))?;
        return Ok(None);
    };
    Ok(Some(given.and_then(|child| made(number, child, Ours::None))))
}

/// Reads an array entry of `$descriptor_spec`; `None` after a warning.
fn from_array(
    interp: &Interp,
    number: i32,
    entry: &Array,
    earlier: &[Descriptor],
    terminal: &mut Terminal,
) -> Result<Option<io::Result<Descriptor>>> {
    let text = |at: i64, what: &str| -> Result<Vec<u8>> {
        match entry.get(&Key::Int(at)) {
            Some(value) => Ok(interp.to_string(&value)?.to_vec()),
            None => Err(interp.value_error(format!("Missing {what}"))),
        }
    };
    let kind = text(0, "handle qualifier")?;
    Ok(Some(match kind.as_slice() {
        b"pipe" => pipe_descriptor(number, text(1, "mode parameter for 'pipe'")?.starts_with(b"w")),
        b"socket" => socket_descriptor(number),
        b"file" => {
            let path = text(1, "file name parameter for 'file'")?;
            let mode = text(2, "mode parameter for 'file'")?;
            let Some(stream) = open_with_context(interp, "proc_open", &path, &mode, false, &Value::Null)? else {
                return Ok(None);
            };
            let Some(child) = stream.descriptor() else {
                let kind = stream.type_name();
                interp.warning(format!("proc_open(): Cannot represent a stream of type {kind} as a File Descriptor"))?;
                return Ok(None);
            };
            made(number, child, Ours::None)
        }
        b"redirect" => {
            let Some(to) = entry.get(&Key::Int(1)) else {
                return Err(interp.value_error("Missing redirection target"));
            };
            let Value::Int(to) = to else {
                return Err(interp.value_error(format!("Redirection target must be of type int, {} given", to.type_name())));
            };
            let to = to as i32;
            match earlier.iter().find(|descriptor| descriptor.number == to) {
                Some(other) => other.child.try_clone(),
                // Without an entry of its own the child has ours.
                None if (0..=2).contains(&to) => standard(to),
                None => {
                    interp.warning(format!("proc_open(): Redirection target {to} not found"))?;
                    return Ok(None);
                }
            }
            .and_then(|child| made(number, child, Ours::None))
        }
        b"null" => std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/null")
            .and_then(|file| made(number, file, Ours::None)),
        b"pty" => terminal.ends().and_then(|(child, ours)| {
            made(number, child, Ours::Pipe(Backend::File(ours.into()), "r+"))
        }),
        other => {
            let name = String::from_utf8_lossy(other);
            interp.warning(format!("proc_open(): {name} is not a valid descriptor spec/mode"))?;
            return Ok(None);
        }
    }))
}

/// The descriptors of `$descriptor_spec`; `None` after a warning.
fn descriptors(interp: &Interp, spec: &Array) -> Result<Option<Vec<Descriptor>>> {
    let mut all = Vec::new();
    let mut terminal = Terminal::default();
    for (key, entry) in spec.iter() {
        let Key::Int(number) = key else {
            return Err(interp.value_error("proc_open(): Argument #2 ($descriptor_spec) must be an integer indexed array"));
        };
        let number = *number as i32;
        let made = match entry.get() {
            Value::Resource(resource) => from_resource(interp, number, &resource)?,
            Value::Array(entry) => from_array(interp, number, &entry, &all, &mut terminal)?,
            _ => {
                return Err(interp.value_error(
                    "proc_open(): Argument #2 ($descriptor_spec) must only contain arrays and streams",
                ));
            }
        };
        match made {
            Some(Ok(descriptor)) => all.push(descriptor),
            Some(Err(e)) => {
                interp.warning(format!("proc_open(): Unable to create descriptor {number}: {}", reason(&e)))?;
                return Ok(None);
            }
            None => return Ok(None),
        }
    }
    Ok(Some(all))
}

/// The command: a line for the shell, or the program and its arguments.
fn command(interp: &Interp, value: &Value) -> Result<(Command, Vec<u8>)> {
    let Value::Array(parts) = value else {
        let line = interp.to_string(value)?;
        check_path(interp, "proc_open", 1, "command", &line)?;
        return Ok((shell(interp, &line), line.to_vec()));
    };
    let mut words = Vec::new();
    for (index, part) in parts.values().enumerate() {
        let word = interp.to_string(&part)?.to_vec();
        if index == 0 && word.is_empty() {
            return Err(interp.value_error("First element must contain a non-empty program name"));
        }
        if word.contains(&0) {
            return Err(interp.value_error(format!("Command array element {} contains a null byte", index + 1)));
        }
        words.push(word);
    }
    let Some((program, arguments)) = words.split_first() else {
        return Err(interp.value_error("proc_open(): Argument #1 ($command) must not be empty"));
    };
    let mut command = Command::new(OsStr::from_bytes(program));
    command.args(arguments.iter().map(|a| OsStr::from_bytes(a)));
    environment(interp, &mut command);
    Ok((command, program.clone()))
}

/// `$env_vars` in place of our environment.
fn set_environment(interp: &Interp, command: &mut Command, variables: &Array) -> Result<()> {
    command.env_clear();
    for (key, value) in variables.iter() {
        let value = interp.to_string(&value.get())?;
        if value.is_empty() {
            continue;
        }
        let (name, value) = match key {
            Key::Int(_) => match value.iter().position(|&b| b == b'=') {
                Some(at) => (value[..at].to_vec(), value[at + 1..].to_vec()),
                None => continue,
            },
            name => (interp.to_string(&name.to_value())?.to_vec(), value.to_vec()),
        };
        command.env(OsStr::from_bytes(&name), OsStr::from_bytes(&value));
    }
    Ok(())
}

fn proc_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (mut command, shown) = command(interp, &args.get(0))?;
    let cwd = match args.non_null(3) {
        Some(cwd) => {
            let cwd = interp.to_string(&cwd)?;
            check_path(interp, "proc_open", 4, "cwd", &cwd)?;
            Some(cwd)
        }
        None => None,
    };
    if let Some(Value::Array(variables)) = args.non_null(4) {
        set_environment(interp, &mut command, &variables)?;
    }
    if let Some(cwd) = cwd {
        command.current_dir(OsStr::from_bytes(&cwd));
    }
    let Some(all) = descriptors(interp, &args.array(1))? else {
        return Ok(Value::Bool(false));
    };
    let mut ours = Vec::new();
    let mut others = Vec::new();
    for Descriptor { number, child, ours: end } in all {
        match number {
            0 => drop(command.stdin(Stdio::from(child))),
            1 => drop(command.stdout(Stdio::from(child))),
            2 => drop(command.stderr(Stdio::from(child))),
            _ => others.push(FdMapping { parent_fd: child, child_fd: number }),
        }
        ours.push((number, end));
    }
    let spawned = match command.fd_mappings(others) {
        Ok(command) => command.spawn(),
        Err(e) => Err(io::Error::other(e)),
    };
    // The command holds the child's ends of the pipes.
    drop(command);
    let child = match spawned {
        Ok(child) => child,
        Err(e) => {
            interp.warning(format!("proc_open(): posix_spawn() failed: {}", reason(&e)))?;
            return Ok(Value::Bool(false));
        }
    };
    let mut ends = Array::new();
    let mut pipes = Vec::new();
    for (number, end) in ours {
        let stream = match end {
            Ours::None => continue,
            Ours::Pipe(backend, mode) => Stream::new(backend, mode, b""),
            Ours::Socket(fd) => {
                let socket = Socket::new(fd, Kind::Generic, Value::Null);
                Stream::new(Backend::Socket(Box::new(socket)), "r+", b"")
            }
        };
        let resource = stream::resource(interp, stream);
        if let Value::Resource(resource) = &resource {
            pipes.push(resource.clone());
        }
        ends.set(Key::Int(i64::from(number)), resource);
    }
    if args.len() > 2 {
        let old = args.cell(2).replace(Value::array(ends));
        drop(old);
    }
    let process = Process { pid: child.id(), command: shown, exited: None, pipes };
    Ok(Value::Resource(interp.new_resource("process", Box::new(process))))
}

fn with_process<T>(interp: &Interp, args: &Args, action: impl FnOnce(&mut Process) -> T) -> Result<T> {
    if let Some(resource) = args.resource(0)
        && let Ok(mut data) = resource.data.try_borrow_mut()
        && let Some(process) = data.as_mut().and_then(|d| d.downcast_mut::<Process>())
    {
        return Ok(action(process));
    }
    Err(interp.type_error(format!(
        "{}(): Argument #1 ($process) must be an open process resource",
        args.function.name
    )))
}

fn pid(number: u32) -> Option<Pid> {
    i32::try_from(number).ok().and_then(Pid::from_raw)
}

impl Process {
    /// `Ok(None)` while the process runs, `Err` when it is gone.
    fn wait(&mut self, options: WaitOptions) -> std::result::Result<Option<WaitStatus>, ()> {
        if let Some(status) = self.exited {
            return Ok(Some(status));
        }
        loop {
            match waitpid(pid(self.pid), options) {
                Ok(found) => {
                    let status = found.map(|(_, status)| status);
                    self.exited = status.filter(|status| status.exited());
                    return Ok(status);
                }
                Err(rustix::io::Errno::INTR) => {}
                Err(_) => return Err(()),
            }
        }
    }
}

fn proc_close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let pipes = with_process(interp, args, |p| std::mem::take(&mut p.pipes))?;
    // A filter may ask while its own pipe is being written.
    if pipes.iter().any(|pipe| pipe.data.try_borrow_mut().is_err()) {
        with_process(interp, args, |p| p.pipes = pipes)?;
        interp.warning("proc_close(): Cannot close the process, as one of its pipes must not be manually closed")?;
        return Ok(Value::Int(-1));
    }
    // Closed first, so that the process does not wait on us.
    for pipe in pipes {
        let old = pipe.data.borrow_mut().take();
        if let Some(mut data) = old
            && let Some(stream) = data.downcast_mut::<Stream>()
        {
            stream.close(interp);
        }
    }
    super::userstream::raise(interp)?;
    let code = with_process(interp, args, |p| match p.wait(WaitOptions::empty()) {
        Ok(Some(status)) => i64::from(status.exit_status().unwrap_or_else(|| status.as_raw() as _)),
        _ => -1,
    })?;
    if let Some(resource) = args.resource(0) {
        let old = resource.data.borrow_mut().take();
        drop(old);
    }
    Ok(Value::Int(code))
}

fn proc_get_status(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_process(interp, args, |p| {
        let found = p.wait(WaitOptions::NOHANG | WaitOptions::UNTRACED);
        let status = found.ok().flatten();
        let exit = status.and_then(|s| s.exit_status());
        let signal = status.and_then(|s| s.terminating_signal());
        let stop = status.and_then(|s| s.stopping_signal());
        let mut out = Array::new();
        out.set_str("command", Value::str(p.command.clone()));
        out.set_str("pid", i64::from(p.pid));
        out.set_str("cached", p.exited.is_some());
        out.set_str("running", found.is_ok() && exit.is_none() && signal.is_none());
        out.set_str("signaled", signal.is_some());
        out.set_str("stopped", stop.is_some());
        out.set_str("exitcode", exit.map_or(-1, i64::from));
        out.set_str("termsig", signal.map_or(0, i64::from));
        out.set_str("stopsig", stop.map_or(0, i64::from));
        Value::array(out)
    })
}

fn proc_terminate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let signal = args.int_or(1, 15);
    let done = with_process(interp, args, |p| {
        let Some(pid) = pid(p.pid).filter(|_| p.exited.is_none()) else {
            return false;
        };
        // Signal 0 only asks whether the process is there.
        if signal == 0 {
            return rustix::process::test_kill_process(pid).is_ok();
        }
        let signal = i32::try_from(signal).ok().and_then(rustix::process::Signal::from_named_raw);
        signal.is_some_and(|signal| rustix::process::kill_process(pid, signal).is_ok())
    })?;
    Ok(Value::Bool(done))
}
