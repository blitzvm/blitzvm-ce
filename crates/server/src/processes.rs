//! Each worker is a process of its own, so that what PHP has per process
//! (the working folder, the environment, the umask) is per worker too, and a
//! script that brings a process down takes one request with it. The listening
//! socket is handed to the workers as their standard input.

use crate::handover::{self, Settings};
use crate::options::{self, Mode, Options};
use std::ffi::OsString;
use std::net::TcpListener;
use std::os::fd::{AsFd, OwnedFd};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::Duration;

/// The first argument of a worker process.
const AS_WORKER: &str = "--as-worker-process";

/// A worker that ends with this says the others would fare no better.
pub const GIVE_UP: u8 = 70;

/// `blitz-core serve ...`; returns the exit status. `settings` come before
/// those of `args` and reach the workers without being on their command lines.
pub fn serve(args: Vec<OsString>, settings: Settings) -> ExitCode {
    let as_worker = args.first().is_some_and(|a| a == AS_WORKER);
    // A worker is given the descriptor its settings are read from.
    let settings = match as_worker {
        false => Ok(settings),
        true => {
            let descriptor = args.get(1).and_then(|a| a.to_str()?.parse::<i32>().ok());
            descriptor.ok_or(std::io::ErrorKind::InvalidInput.into()).and_then(handover::receive)
        }
    };
    let Ok(settings) = settings else {
        return ExitCode::from(GIVE_UP);
    };
    let mut options = match options::parse(args.iter().skip(if as_worker { 2 } else { 0 }).cloned()) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(1);
        }
    };
    crate::respond::be_quiet(options.quiet);
    if as_worker {
        options.ini.splice(0..0, settings);
        work(options)
    } else {
        supervise(&options, args, &settings)
    }
}

fn work(options: Options) -> ExitCode {
    let listener = std::io::stdin().as_fd().try_clone_to_owned().map(TcpListener::from);
    let Ok(listener) = listener else {
        return ExitCode::from(GIVE_UP);
    };
    // Goes when the process that started it is gone.
    let parent = std::os::unix::process::parent_id();
    std::thread::spawn(move || {
        while std::os::unix::process::parent_id() == parent {
            std::thread::sleep(Duration::from_millis(100));
        }
        blitz_interp::web::remove_all_uploads();
        std::process::exit(0);
    });
    ExitCode::from(crate::listen::run(options, listener))
}

fn start(listener: &TcpListener, args: &[OsString], settings: &Settings) -> std::io::Result<Child> {
    let socket: OwnedFd = listener.as_fd().try_clone_to_owned()?;
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("serve").arg(AS_WORKER).stdin(Stdio::from(socket));
    // The descriptor's number goes between `AS_WORKER` and `args`.
    handover::spawn(&mut command, args, settings)
}

fn supervise(options: &Options, args: Vec<OsString>, settings: &Settings) -> ExitCode {
    let address = (options.host.as_str(), options.port);
    // An IPv6 address is shown in brackets.
    let host = match options.host.contains(':') {
        true => format!("[{}]", options.host),
        false => options.host.clone(),
    };
    let shown = format!("{host}:{}", options.port);
    let listener = match TcpListener::bind(address) {
        Ok(listener) => listener,
        Err(error) => {
            // The system's words alone, without Rust's "(os error N)".
            let reason = error.to_string();
            let reason = reason.split(" (os error ").next().unwrap_or_default();
            crate::respond::log_error(&format!("Failed to listen on {shown} (reason: {reason})"));
            return ExitCode::from(1);
        }
    };
    // Port 0 asks for any free port.
    let port = listener.local_addr().map_or(options.port, |a| a.port());
    let shown = format!("{host}:{port}");
    let mut args = args;
    if options.port == 0 {
        args.extend(["--port".into(), port.to_string().into()]);
    }
    if listener.set_nonblocking(true).is_err() {
        return ExitCode::from(1);
    }
    // php_cli_server_startup_workers
    if matches!(options.mode, Mode::CliServer { .. }) && options::workers_asked().is_some_and(|n| n <= 1) {
        eprintln!("number of workers must be larger than 1");
    }
    crate::respond::log_process(&format!("PHP 8.6.1 Development Server (http://{shown}) started"));
    let mut workers = Vec::new();
    for _ in 0..options.workers {
        match start(&listener, &args, settings) {
            Ok(child) => workers.push(child),
            Err(error) => {
                eprintln!("Cannot start a worker process: {error}");
                return ExitCode::from(1);
            }
        }
    }
    loop {
        std::thread::sleep(Duration::from_millis(100));
        for worker in &mut workers {
            let Ok(Some(status)) = worker.try_wait() else { continue };
            if status.code() == Some(i32::from(GIVE_UP)) {
                return ExitCode::from(1);
            }
            crate::respond::log(&format!("Worker process {} ended ({status}), starting another", worker.id()));
            match start(&listener, &args, settings) {
                Ok(child) => *worker = child,
                Err(_) => return ExitCode::from(1),
            }
        }
    }
}
