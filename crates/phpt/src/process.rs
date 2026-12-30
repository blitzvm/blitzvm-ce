//! Running one program with a time limit and collecting what it prints.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// A runaway program is stopped before it fills the disk.
const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;

pub struct Limits<'a> {
    pub time: Duration,
    /// Where the output is collected while the program runs.
    pub capture_file: &'a Path,
}

/// Which standard streams run-tests connects (the CAPTURE_STDIO section).
#[derive(Clone, Copy)]
pub struct Streams {
    pub stdin: bool,
    pub stdout: bool,
    pub stderr: bool,
}

pub const ALL_STREAMS: Streams = Streams { stdin: true, stdout: true, stderr: true };

pub struct Finished {
    /// Standard output and standard error in the order they were written.
    pub output: Vec<u8>,
    pub stopped_by_runner: bool,
    /// It was stopped for saying nothing for too long.
    pub timed_out: bool,
}

pub fn run(
    mut command: Command,
    input: &[u8],
    streams: Streams,
    limits: &Limits,
) -> io::Result<Finished> {
    // Both streams share one file, so their order is kept, and a grandchild
    // that stays alive cannot make the runner wait for the end of a pipe.
    let capture = File::create(limits.capture_file)?;
    let stream_to_file = |wanted: bool| -> io::Result<Stdio> {
        Ok(if wanted { capture.try_clone()?.into() } else { Stdio::null() })
    };
    command.stdout(stream_to_file(streams.stdout)?);
    command.stderr(stream_to_file(streams.stderr)?);
    command.stdin(if streams.stdin { Stdio::piped() } else { Stdio::null() });
    // A group of its own, so that everything the test started can be stopped.
    command.process_group(0);

    let mut child = command.spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        let input = input.to_vec();
        // A thread, because the program may never read its input. The error
        // then (a broken pipe) does not matter.
        thread::spawn(move || pipe.write_all(&input));
    }

    // As in system_with_timeout(), the limit is on the time without output.
    let mut heard = Instant::now();
    let mut length = 0;
    let mut stopped = None;
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let now = capture.metadata()?.len();
        if now != length {
            (length, heard) = (now, Instant::now());
        }
        if heard.elapsed() > limits.time {
            stopped = Some("process timed out");
            timed_out = true;
        } else if length > MAX_OUTPUT_BYTES {
            stopped = Some("too much output");
        }
        if stopped.is_some() {
            kill_group(child.id());
            // In case it moved itself to another group.
            child.kill()?;
            break child.wait()?;
        }
        thread::sleep(Duration::from_millis(2));
    };
    // What the program started and left behind goes with it.
    if stopped.is_none() {
        kill_group(child.id());
    }

    let mut output = fs::read(limits.capture_file)?;
    output.truncate(MAX_OUTPUT_BYTES as usize);
    match stopped {
        Some(reason) => output.extend_from_slice(format!("\n ** ERROR: {reason} **\n").as_bytes()),
        None => append_signal(&mut output, status),
    }
    Ok(Finished { output, stopped_by_runner: stopped.is_some(), timed_out })
}

/// run-tests.php shows a death by signal as "Termsig=N" after the output.
fn append_signal(output: &mut Vec<u8>, status: ExitStatus) {
    let signal = status.signal().or_else(|| match status.code() {
        // A shell reports a signal as 128 + its number.
        Some(code @ 129..=159) => Some(code - 128),
        _ => None,
    });
    if let Some(signal) = signal {
        output.extend_from_slice(format!("\nTermsig={signal}\n").as_bytes());
    }
}

/// Signalling a process group needs unsafe code in Rust, so ask kill(1).
fn kill_group(leader: u32) {
    // Failure means the group is already gone.
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{leader}")])
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str, input: &str, milliseconds: u64, name: &str) -> Finished {
        let capture_file = std::env::temp_dir().join(format!("blitz-phpt-{name}-{}", std::process::id()));
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        let limits = Limits { time: Duration::from_millis(milliseconds), capture_file: &capture_file };
        let finished = run(command, input.as_bytes(), ALL_STREAMS, &limits).unwrap();
        fs::remove_file(capture_file).unwrap();
        finished
    }

    /// The process whose number is the first line of `output` has ended.
    fn assert_gone(output: &[u8]) {
        let first_line = output.split(|&b| b == b'\n').next().unwrap();
        let child = String::from_utf8_lossy(first_line).into_owned();
        // Gone, or dead and not yet collected by whoever inherited it.
        let alive = || {
            let state = fs::read_to_string(format!("/proc/{child}/stat")).unwrap_or_default();
            state.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z'))
        };
        let started = Instant::now();
        while alive() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!alive(), "process {child} outlived the runner");
    }

    #[test]
    fn keeps_the_order_of_both_streams() {
        let finished = shell("cat; echo two >&2; echo three", "one\n", 5000, "order");
        assert_eq!(finished.output, b"one\ntwo\nthree\n");
    }

    #[test]
    fn stops_a_program_and_its_children_at_the_time_limit() {
        let finished = shell("sleep 30 & echo $!; sleep 30", "", 300, "timeout");
        assert!(finished.stopped_by_runner);
        assert_gone(&finished.output);
    }

    #[test]
    fn stops_what_a_finished_program_left_running() {
        let finished = shell("sleep 30 & echo $!", "", 5000, "leftover");
        assert!(!finished.stopped_by_runner);
        assert_gone(&finished.output);
    }

    #[test]
    fn reports_a_signal() {
        let finished = shell("kill -SEGV $$", "", 5000, "signal");
        assert_eq!(finished.output, b"\nTermsig=11\n");
    }
}
