//! What a worker process does: a thread reads each connection's request;
//! static files and errors are answered there, and requests for scripts queue
//! for the one thread that runs PHP.

use crate::cli_server::{self, Target};
use crate::http::{self, Fault, Head};
use crate::options::{Mode, Options};
use crate::respond::{log, log_error, Busy, Connection};
use crate::{classic, files, worker};
use blitz_interp::web::Request;
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;

/// A request a script has to answer.
pub struct Job {
    pub head: Head,
    pub peer: SocketAddr,
    pub local: SocketAddr,
    pub connection: Connection,
    pub busy: Busy,
}

/// The parts of a request that every way of serving takes over alike.
pub fn request_of(head: &Head, query_string: Vec<u8>) -> Request {
    Request {
        method: head.method.clone().into_bytes(),
        http11: head.minor >= 1,
        query_string,
        content_type: head.header("content-type").map(<[u8]>::to_vec),
        content_length: head.body.len(),
        cookie: head.header("cookie").map(<[u8]>::to_vec),
        authorization: head.header("authorization").map(<[u8]>::to_vec),
        headers: head.spelled.clone(),
        server: Vec::new(),
        body: head.body.clone(),
    }
}

fn setting(options: &Options, name: &str) -> Option<i64> {
    let given = options.ini.iter().rev().find(|(n, _)| n == name);
    given.map(|(_, value)| blitz_interp::ini::parse_quantity(value))
}

pub fn run(options: Options, listener: TcpListener) -> u8 {
    if options.workers > 1 {
        crate::respond::name_process_in_log();
    }
    // `-d memory_limit=-1` asks for no limit at all.
    if setting(&options, "memory_limit") != Some(-1) {
        blitz_interp::limits::watch_memory();
    }
    let (jobs, queue) = channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let shared = Arc::new(options.clone());
    std::thread::spawn(move || accept(&shared, &listener, &jobs, &waiting));
    match &options.mode {
        Mode::Worker { script } => worker::run(&options, script, queue),
        Mode::Classic => {
            for job in queue {
                classic::answer(&options, job);
            }
            0
        }
        Mode::CliServer { router } => {
            for job in queue {
                cli_server::answer(&options, router.as_deref(), job);
            }
            0
        }
    }
}

fn accept(options: &Arc<Options>, listener: &TcpListener, jobs: &Sender<Job>, waiting: &Arc<AtomicUsize>) {
    loop {
        if waiting.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        let wait = Timespec { tv_sec: 0, tv_nsec: 100_000_000 };
        // An error here shows again in `accept`.
        let _ = poll(&mut [PollFd::new(listener, PollFlags::IN)], Some(&wait));
        if waiting.load(Ordering::SeqCst) > 0 {
            continue;
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                let (options, jobs, waiting) = (options.clone(), jobs.clone(), waiting.clone());
                std::thread::spawn(move || connection(&options, stream, peer, &jobs, &waiting));
            }
            // Another worker took it, or there was none.
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => {
                log_error(&format!("Failed to accept a client (reason: {error})"));
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// The largest request body read into memory. `php -S` refuses what is over
/// `post_max_size`; the others leave that to PHP, within reason.
fn body_limit(options: &Options) -> (usize, usize) {
    let post_max = setting(options, "post_max_size").unwrap_or(8 << 20);
    let post_max = usize::try_from(post_max).ok().filter(|&n| n > 0).unwrap_or(usize::MAX);
    match options.mode {
        Mode::CliServer { .. } => (post_max, post_max),
        _ => (post_max.saturating_mul(4).max(64 << 20), post_max),
    }
}

fn connection(options: &Options, stream: TcpStream, peer: SocketAddr, jobs: &Sender<Job>, waiting: &Arc<AtomicUsize>) {
    let timeout = Some(Duration::from_secs(60));
    let ready = stream.set_nonblocking(false).and_then(|()| stream.set_read_timeout(timeout));
    let ready = ready.and_then(|()| stream.set_write_timeout(timeout)).and_then(|()| stream.set_nodelay(true));
    let (Ok(()), Ok(local)) = (ready, stream.local_addr()) else { return };
    log(&format!("{peer} Accepted"));
    let (limit, post_max_size) = body_limit(options);
    let read = http::read(&stream, limit);
    let connection = |head: &Head, stream| Connection {
        stream,
        peer: peer.to_string(),
        method: head.method.clone(),
        target: head.target.clone(),
        minor: head.minor,
    };
    let head = match read {
        Ok(head) => head,
        Err(Fault::TooLarge(head)) => return files::send_too_large(&connection(&head, stream), post_max_size),
        Err(fault) => {
            match fault {
                Fault::Silent => log(&format!(
                    "{peer} Closed without sending a request; it was probably just an unused speculative preconnection"
                )),
                Fault::Invalid(why) => log_error(&format!("{peer} Invalid request ({why})")),
                Fault::Io | Fault::TooLarge(_) => {}
            }
            return log(&format!("{peer} Closing"));
        }
    };
    let connection = connection(&head, stream);
    if !head.known_method() {
        return files::send_error(&connection, 501, "No such file or directory");
    }
    // What needs no script is answered here.
    let file = match &options.mode {
        Mode::CliServer { router: None } => {
            let target = Target::of(options, &head.target);
            (!target.is_script()).then(|| target.file().map(<[u8]>::to_vec))
        }
        Mode::Classic => classic::file_to_send(options, &head.target),
        _ => None,
    };
    if let Some(file) = file {
        return files::send_file(&connection, file.as_deref());
    }
    let job = Job { head, peer, local, connection, busy: Busy::new(waiting) };
    // The receiver is gone only when the process is ending.
    let _ = jobs.send(job);
}
