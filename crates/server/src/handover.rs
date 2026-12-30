//! Settings that are not for other users to see: what `-S` read from php.ini
//! files, passwords included. A command line is shown to everyone on the
//! machine, so each worker is handed them through a pipe.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::process::{Child, Command};

pub type Settings = Vec<(String, Vec<u8>)>;

/// Starts a worker that reads `settings`. To `command` are added the number
/// of the descriptor to read and then `args`.
pub fn spawn(command: &mut Command, args: &[OsString], settings: &Settings) -> io::Result<Child> {
    let (reader, writer) = io::pipe()?;
    // Unlike the pipe's own end, a duplicate is passed on to the program run.
    let inherited: OwnedFd = rustix::io::dup(&reader)?;
    let child = command.arg(inherited.as_raw_fd().to_string()).args(args).spawn()?;
    drop((reader, inherited));
    // A worker that ends before it has read is seen to by the supervisor.
    let _ = send(writer, settings);
    Ok(child)
}

/// Each name and each value after its length.
fn send(mut pipe: PipeWriter, settings: &Settings) -> io::Result<()> {
    let mut all = Vec::new();
    for (name, value) in settings {
        for part in [name.as_bytes(), value] {
            all.extend((part.len() as u64).to_le_bytes());
            all.extend_from_slice(part);
        }
    }
    pipe.write_all(&all)
}

/// Reads what `spawn` sent, in the worker.
pub fn receive(descriptor: i32) -> io::Result<Settings> {
    let own = blitz_posix::duplicate(descriptor).map_err(io::Error::from_raw_os_error)?;
    blitz_posix::close_on_exec(descriptor).map_err(io::Error::from_raw_os_error)?;
    let mut all = Vec::new();
    File::from(own).read_to_end(&mut all)?;
    let mut rest = all.as_slice();
    let mut part = || {
        let (length, after) = rest.split_first_chunk::<8>()?;
        let (bytes, after) = after.split_at_checked(usize::try_from(u64::from_le_bytes(*length)).ok()?)?;
        rest = after;
        Some(bytes.to_vec())
    };
    let mut settings = Settings::new();
    while let (Some(name), Some(value)) = (part(), part()) {
        settings.push((String::from_utf8_lossy(&name).into_owned(), value));
    }
    Ok(settings)
}
