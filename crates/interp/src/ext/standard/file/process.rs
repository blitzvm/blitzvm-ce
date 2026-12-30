//! Other programs, the environment, and the clock.
//!
//! Follows `ext/standard/exec.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::stream::{self, reason, with_stream, Backend, Stream};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What `putenv` changed: a new value, or `None` for a removed variable. The
/// process environment itself stays as it is (changing it is unsafe).
#[derive(Default)]
struct Environment(RefCell<BTreeMap<Vec<u8>, Option<Vec<u8>>>>);

/// What `putenv` has changed, for a worker to put back after a request.
pub(crate) fn save(interp: &Interp) -> BTreeMap<Vec<u8>, Option<Vec<u8>>> {
    interp.state::<Environment>().0.borrow().clone()
}

pub(crate) fn put_back(interp: &Interp, saved: BTreeMap<Vec<u8>, Option<Vec<u8>>>) {
    interp.state::<Environment>().0.replace(saved);
}

pub fn register(table: &mut Table) {
    table.add("getenv", getenv);
    table.add("putenv", putenv);
    table.add("sleep", sleep);
    table.add("usleep", usleep);
    table.add("time_nanosleep", time_nanosleep);
    table.add("time_sleep_until", time_sleep_until);
    table.add("time", time);
    table.add("microtime", microtime);
    table.add("hrtime", hrtime);
    table.add("php_uname", php_uname);
    table.add("gethostname", gethostname);
    table.add("getmypid", getmypid);
    table.add("cli_set_process_title", cli_set_process_title);
    table.add("cli_get_process_title", cli_get_process_title);
    table.add("getrusage", getrusage);
    table.add("proc_nice", proc_nice);
    table.add("dl", dl);
    table.add("strptime", strptime);
    table.add("memory_get_usage", memory_get_usage);
    table.add("memory_get_peak_usage", memory_get_peak_usage);
    table.add("memory_reset_peak_usage", memory_reset_peak_usage);
    table.add("php_ini_loaded_file", php_ini_loaded_file);
    table.add("php_ini_scanned_files", php_ini_scanned_files);
    table.add("exec", exec);
    table.add("shell_exec", shell_exec);
    table.add("system", system);
    table.add("passthru", passthru);
    table.add("popen", popen);
    table.add("pclose", pclose);
    table.add("escapeshellarg", escapeshellarg);
    table.add("escapeshellcmd", escapeshellcmd);
}

fn getenv(interp: &Interp, args: &mut Args) -> Result<Value> {
    let changes = interp.state::<Environment>();
    let changes = changes.0.borrow();
    let Some(name) = args.non_null(0) else {
        let mut all: BTreeMap<Vec<u8>, Vec<u8>> =
            std::env::vars_os().map(|(k, v)| (k.into_vec(), v.into_vec())).collect();
        for (name, value) in changes.iter() {
            match value {
                Some(value) => all.insert(name.clone(), value.clone()),
                None => all.remove(name),
            };
        }
        let mut array = Array::new();
        for (name, value) in all {
            array.set(blitz_runtime::Key::from_bytes(&name), Value::str(value));
        }
        return Ok(Value::array(array));
    };
    let name = interp.to_string(&name)?;
    if name.contains(&0) {
        return Err(interp.value_error("getenv(): Argument #1 ($name) must not contain any null bytes"));
    }
    let value = match changes.get(name.as_slice()) {
        Some(value) => value.clone(),
        None if name.contains(&0) || name.contains(&b'=') || name.is_empty() => None,
        None => std::env::var_os(OsStr::from_bytes(&name)).map(OsStringExt::into_vec),
    };
    Ok(value.map_or(Value::Bool(false), Value::str))
}

/// A variable of the environment as `getenv` sees it.
pub(crate) fn environment_value(interp: &Interp, name: &[u8]) -> Option<Vec<u8>> {
    match interp.state::<Environment>().0.borrow().get(name) {
        Some(value) => value.clone(),
        None if name.contains(&0) || name.contains(&b'=') || name.is_empty() => None,
        None => std::env::var_os(OsStr::from_bytes(name)).map(OsStringExt::into_vec),
    }
}

fn putenv(interp: &Interp, args: &mut Args) -> Result<Value> {
    let setting = args.str(0);
    if setting.contains(&0) {
        return Err(interp.value_error("putenv(): Argument #1 ($assignment) must not contain any null bytes"));
    }
    if setting.is_empty() || setting[0] == b'=' {
        return Err(interp.value_error("putenv(): Argument #1 ($assignment) must have a valid syntax"));
    }
    let (name, value) = match setting.iter().position(|&b| b == b'=') {
        Some(equals) => (&setting[..equals], Some(setting[equals + 1..].to_vec())),
        None => (&setting[..], None),
    };
    interp.state::<Environment>().0.borrow_mut().insert(name.to_vec(), value);
    Ok(Value::Bool(true))
}

fn sleep(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seconds = args.int(0);
    if !(0..=i64::from(u32::MAX)).contains(&seconds) {
        return Err(interp.value_error("sleep(): Argument #1 ($seconds) must be between 0 and 4294967295"));
    }
    // The seconds that were left when a signal ended the sleep.
    let left = sleep_for(Duration::from_secs(seconds as u64));
    Ok(Value::Int(left.map_or(0, |left| left.as_secs() as i64 + i64::from(left.subsec_nanos() >= 500_000_000))))
}

fn usleep(interp: &Interp, args: &mut Args) -> Result<Value> {
    let microseconds = args.int(0);
    if !(0..=i64::from(u32::MAX)).contains(&microseconds) {
        return Err(interp.value_error("usleep(): Argument #1 ($microseconds) must be between 0 and 4294967295"));
    }
    sleep_for(Duration::from_micros(microseconds as u64));
    Ok(Value::Null)
}

fn time_nanosleep(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (seconds, nanoseconds) = (args.int(0), args.int(1));
    let negative = |position: u8, name: &str| {
        interp.value_error(format!("time_nanosleep(): Argument #{position} (${name}) must be greater than or equal to 0"))
    };
    if seconds < 0 {
        return Err(negative(1, "seconds"));
    }
    if nanoseconds < 0 {
        return Err(negative(2, "nanoseconds"));
    }
    if nanoseconds > 999_999_999 {
        return Err(interp.value_error("Nanoseconds was not in the range 0 to 999 999 999 or seconds was negative"));
    }
    let Some(left) = sleep_for(Duration::new(seconds as u64, nanoseconds as u32)) else {
        return Ok(Value::Bool(true));
    };
    let mut array = Array::new();
    array.set_str("seconds", left.as_secs() as i64);
    array.set_str("nanoseconds", i64::from(left.subsec_nanos()));
    Ok(Value::array(array))
}

fn time_sleep_until(interp: &Interp, args: &mut Args) -> Result<Value> {
    let wanted = args.float(0);
    // In nanoseconds it has to fit in 64 bits.
    let last = u64::MAX / 1_000_000_000;
    if !(wanted >= 0.0 && wanted <= last as f64) {
        return Err(interp.value_error(&format!(
            "time_sleep_until(): Argument #1 ($timestamp) must be between 0 and {last}"
        )));
    }
    let now = since_epoch().as_secs_f64();
    let wait = Duration::try_from_secs_f64(wanted - now);
    let Ok(wait) = wait else {
        interp.warning("time_sleep_until(): Argument #1 ($timestamp) must be greater than or equal to the current time")?;
        return Ok(Value::Bool(false));
    };
    // A signal does not shorten this one.
    let mut left = Some(wait);
    while let Some(wait) = left {
        left = sleep_for(wait);
        interp.deliver_signals()?;
    }
    Ok(Value::Bool(true))
}

/// Sleeps; a signal with a handler ends it early, and then what was left is
/// returned.
fn sleep_for(time: Duration) -> Option<Duration> {
    let wanted = rustix::time::Timespec { tv_sec: time.as_secs().try_into().unwrap_or(i64::MAX), tv_nsec: time.subsec_nanos().into() };
    match rustix::thread::nanosleep(&wanted) {
        rustix::thread::NanosleepRelativeResult::Interrupted(left) => {
            Some(Duration::new(left.tv_sec.max(0) as u64, left.tv_nsec.max(0) as u32))
        }
        _ => None,
    }
}

fn since_epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn time(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(since_epoch().as_secs() as i64))
}

fn microtime(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let now = since_epoch();
    let seconds = now.as_secs();
    let micros = now.subsec_micros();
    Ok(if args.bool(0) {
        Value::Float(seconds as f64 + f64::from(micros) / 1e6)
    } else {
        // "0.12345600 1700000000"
        Value::from(format!("0.{micros:06}00 {seconds}").as_str())
    })
}

/// When `hrtime` was first asked.
struct Clock(Instant);

impl Default for Clock {
    fn default() -> Clock {
        Clock(Instant::now())
    }
}

/// A clock that only goes forward, from an arbitrary start.
fn hrtime(interp: &Interp, args: &mut Args) -> Result<Value> {
    let elapsed = interp.state::<Clock>().0.elapsed() + Duration::from_secs(1);
    Ok(if args.bool(0) {
        Value::Int(elapsed.as_nanos() as i64)
    } else {
        Value::array(Array::from_values([
            Value::Int(elapsed.as_secs() as i64),
            Value::Int(i64::from(elapsed.subsec_nanos())),
        ]))
    })
}

fn kernel(name: &str) -> String {
    let text = std::fs::read_to_string(format!("/proc/sys/kernel/{name}")).unwrap_or_default();
    text.trim_end().to_string()
}

fn php_uname(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = if args.len() > 0 { args.str(0).to_vec() } else { b"a".to_vec() };
    let &[mode] = mode.as_slice() else {
        return Err(interp.value_error("php_uname(): Argument #1 ($mode) must be a single character"));
    };
    let text = match mode {
        b's' => kernel("ostype"),
        b'n' => kernel("hostname"),
        b'r' => kernel("osrelease"),
        b'v' => kernel("version"),
        b'm' => std::env::consts::ARCH.to_string(),
        b'a' => {
            let parts = [kernel("ostype"), kernel("hostname"), kernel("osrelease"), kernel("version")];
            format!("{} {}", parts.join(" "), std::env::consts::ARCH)
        }
        _ => {
            return Err(interp.value_error(
                "php_uname(): Argument #1 ($mode) must be one of \"a\", \"m\", \"n\", \"r\", \"s\", or \"v\"",
            ));
        }
    };
    Ok(Value::from(text.as_str()))
}

fn gethostname(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::from(kernel("hostname").as_str()))
}

/// The title given with `cli_set_process_title`.
#[derive(Default)]
struct ProcessTitle(RefCell<Vec<u8>>);

/// The title can be no longer than the command line the program was started
/// with.
fn cli_set_process_title(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(written) = blitz_posix::set_process_title(&args.str(0)) else {
        interp.warning("cli_set_process_title(): Process title is not available on this platform")?;
        return Ok(Value::Bool(false));
    };
    *interp.state::<ProcessTitle>().0.borrow_mut() = written;
    Ok(Value::Bool(true))
}

fn cli_get_process_title(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::str(interp.state::<ProcessTitle>().0.borrow().clone()))
}

fn getmypid(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(std::process::id())))
}

/// What the system accounts to this process, as Linux tells it in `/proc`;
/// what it does not count is 0, as in PHP there. Children are not asked for.
fn proc_nice(interp: &Interp, args: &mut Args) -> Result<Value> {
    if rustix::process::nice(args.int(0) as i32).is_err() {
        interp.warning("proc_nice(): Only a super user may attempt to increase the priority of a process")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

/// Nothing can be loaded at run time, as in a PHP built without that.
fn dl(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    if name.contains(&0) {
        return Err(interp.value_error("dl(): Argument #1 ($extension_filename) must not contain any null bytes"));
    }
    let shown = String::from_utf8_lossy(&name);
    interp.warning(if !interp.ini.get_bool("enable_dl") {
        "dl(): Dynamically loaded extensions aren't enabled".to_string()
    } else if name.len() >= 4096 {
        "dl(): Filename exceeds the maximum allowed length of 4096 characters".to_string()
    } else if name.contains(&b'/') {
        // `php_load_extension`
        "dl(): Temporary module name should contain only filename".to_string()
    } else {
        format!("dl(): Cannot dynamically load {shown} - dynamic modules are not supported")
    })?;
    Ok(Value::Bool(false))
}

fn strptime(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let input = args.str(0);
    let Some((fields, read)) = blitz_posix::strptime(&input, &args.str(1)) else {
        return Ok(Value::Bool(false));
    };
    const NAMES: [&str; 8] = ["tm_sec", "tm_min", "tm_hour", "tm_mday", "tm_mon", "tm_year", "tm_wday", "tm_yday"];
    let mut time = Array::new();
    for (name, field) in NAMES.iter().zip(fields) {
        time.set(Key::from(*name), Value::Int(i64::from(field)));
    }
    let rest = input.get(read..).unwrap_or_default().split(|&b| b == 0).next().unwrap_or_default();
    time.set(Key::from("unparsed"), Value::str(rest));
    Ok(Value::array(time))
}

fn getrusage(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    // The fields after the name, which may hold spaces; `state` is the first.
    let fields: Vec<&str> = stat.rsplit_once(')').map_or("", |(_, rest)| rest).split_whitespace().collect();
    let field = |at: usize| fields.get(at).and_then(|f| f.parse::<i64>().ok()).unwrap_or(0);
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let counted = |name: &str| {
        let line = status.lines().find_map(|l| l.strip_prefix(name)).unwrap_or_default();
        line.split_whitespace().next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(0)
    };
    // Times are in ticks of a hundredth of a second.
    let (user, system) = (field(11), field(12));
    let mut usage = Array::new();
    for (name, value) in [
        ("ru_oublock", 0),
        ("ru_inblock", 0),
        ("ru_msgsnd", 0),
        ("ru_msgrcv", 0),
        ("ru_maxrss", counted("VmHWM:")),
        ("ru_ixrss", 0),
        ("ru_idrss", 0),
        ("ru_minflt", field(7)),
        ("ru_majflt", field(9)),
        ("ru_nsignals", 0),
        ("ru_nvcsw", counted("voluntary_ctxt_switches:")),
        ("ru_nivcsw", counted("nonvoluntary_ctxt_switches:")),
        ("ru_nswap", 0),
        ("ru_utime.tv_usec", user % 100 * 10_000),
        ("ru_utime.tv_sec", user / 100),
        ("ru_stime.tv_usec", system % 100 * 10_000),
        ("ru_stime.tv_sec", system / 100),
    ] {
        usage.set_str(name, value);
    }
    Ok(Value::array(usage))
}

/// With `$real_usage` PHP counts what its allocator has taken from the
/// system, which it does in chunks of 2 MiB.
fn memory_get_usage(interp: &Interp, args: &mut Args) -> Result<Value> {
    const CHUNK: usize = 2 * 1024 * 1024;
    let used = interp.memory_usage();
    let shown = if args.bool(0) { used.next_multiple_of(CHUNK) } else { used };
    Ok(Value::Int(shown as i64))
}

fn memory_get_peak_usage(interp: &Interp, args: &mut Args) -> Result<Value> {
    const CHUNK: usize = 2 * 1024 * 1024;
    let used = interp.peak_memory_usage();
    let shown = if args.bool(0) { used.next_multiple_of(CHUNK) } else { used };
    Ok(Value::Int(shown as i64))
}

/// No ini file is read.
/// The settings files the run was started with.
#[derive(Default)]
struct IniFiles {
    loaded: RefCell<Option<Vec<u8>>>,
    scanned: RefCell<Vec<Vec<u8>>>,
}

impl Interp {
    pub fn set_ini_files(&self, loaded: Option<Vec<u8>>, scanned: Vec<Vec<u8>>) {
        let files = self.state::<IniFiles>();
        files.loaded.replace(loaded);
        files.scanned.replace(scanned);
    }
}

fn php_ini_loaded_file(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let files = interp.state::<IniFiles>();
    let loaded = files.loaded.borrow();
    Ok(loaded.as_ref().map_or(Value::Bool(false), |name| Value::str(name.clone())))
}

fn php_ini_scanned_files(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let files = interp.state::<IniFiles>();
    let scanned = files.scanned.borrow();
    if scanned.is_empty() {
        return Ok(Value::Bool(false));
    }
    let mut list = scanned.join(&b",\n"[..]);
    list.push(b'\n');
    Ok(Value::str(list))
}

fn memory_reset_peak_usage(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    blitz_memory::reset_peak();
    Ok(Value::Null)
}

/// `/bin/sh -c command` with the environment `putenv` made.
pub fn shell(interp: &Interp, command: &[u8]) -> Command {
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(OsStr::from_bytes(command));
    environment(interp, &mut shell);
    shell
}

/// Makes the changes of `putenv` for a program to be started.
pub fn environment(interp: &Interp, command: &mut Command) {
    for (name, value) in interp.state::<Environment>().0.borrow().iter() {
        match value {
            Some(value) => command.env(OsStr::from_bytes(name), OsStr::from_bytes(value)),
            None => command.env_remove(OsStr::from_bytes(name)),
        };
    }
}

fn check_command(interp: &Interp, function: &str, command: &[u8]) -> Result<()> {
    if command.is_empty() {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($command) must not be empty")));
    }
    if command.contains(&0) {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($command) must not contain any null bytes")));
    }
    Ok(())
}

/// Runs a command and gives what it printed and its exit status.
fn run(interp: &Interp, args: &Args) -> Result<Option<(Vec<u8>, i64)>> {
    let function = &args.function.name;
    let command = args.str(0);
    check_command(interp, function, &command)?;
    let output = shell(interp, &command).stdin(Stdio::inherit()).stderr(Stdio::inherit()).output();
    match output {
        Ok(output) => Ok(Some((output.stdout, i64::from(output.status.code().unwrap_or(-1))))),
        Err(e) => {
            interp.warning(format!("{function}(): Unable to fork [{}]: {}", String::from_utf8_lossy(&command), reason(&e)))?;
            Ok(None)
        }
    }
}

/// The lines of the output, without trailing white space.
fn lines(output: &[u8]) -> Vec<&[u8]> {
    output
        .split_inclusive(|&b| b == b'\n')
        .map(|line| &line[..line.iter().rposition(|b| !b.is_ascii_whitespace()).map_or(0, |i| i + 1)])
        .collect()
}

fn store(args: &mut Args, index: usize, value: Value) {
    if args.len() > index {
        let old = args.cell(index).replace(value);
        drop(old);
    }
}

fn exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some((output, status)) = run(interp, args)? else {
        return Ok(Value::Bool(false));
    };
    let lines = lines(&output);
    if args.len() > 1 {
        // The lines are added to what the array already holds.
        let cell = args.cell(1);
        let mut array = match &*cell.borrow() {
            Value::Array(a) => (**a).clone(),
            _ => Array::new(),
        };
        for line in &lines {
            array.push(Value::str(*line));
        }
        let old = cell.replace(Value::array(array));
        drop(old);
    }
    store(args, 2, Value::Int(status));
    Ok(Value::str(lines.last().copied().unwrap_or_default()))
}

fn shell_exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match run(interp, args)? {
        Some((output, _)) if !output.is_empty() => Value::str(output),
        Some(_) => Value::Null,
        None => Value::Bool(false),
    })
}

fn system(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some((output, status)) = run(interp, args)? else {
        return Ok(Value::Bool(false));
    };
    interp.echo(&output)?;
    store(args, 1, Value::Int(status));
    Ok(Value::str(lines(&output).last().copied().unwrap_or_default()))
}

fn passthru(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some((output, status)) = run(interp, args)? else {
        return Ok(Value::Bool(false));
    };
    interp.echo(&output)?;
    store(args, 1, Value::Int(status));
    Ok(Value::Null)
}

fn popen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let command = args.str(0);
    let mode = args.str(1);
    check_command(interp, "popen", &command)?;
    let reads = match mode.as_slice() {
        b"r" | b"rb" => true,
        b"w" | b"wb" => false,
        _ => {
            return Err(interp.value_error(
                "popen(): Argument #2 ($mode) must be one of \"r\", \"rb\", \"w\", or \"wb\"",
            ));
        }
    };
    let mut shell = shell(interp, &command);
    if reads {
        shell.stdout(Stdio::piped());
    } else {
        shell.stdin(Stdio::piped());
    }
    Ok(match shell.spawn() {
        Ok(child) => {
            // The mode stays as it was written, and a pipe has no URI.
            stream::resource(interp, Stream::new(Backend::Process(child), &String::from_utf8_lossy(&mode), b""))
        }
        Err(e) => {
            interp.warning(format!("popen({},{}): {}", String::from_utf8_lossy(&command), String::from_utf8_lossy(&mode), reason(&e)))?;
            Value::Bool(false)
        }
    })
}

fn pclose(interp: &Interp, args: &mut Args) -> Result<Value> {
    let resource = args.resource(0);
    if super::stream::refuses_close(interp, "pclose", &resource)? {
        return Ok(Value::Int(-1));
    }
    let status = with_stream(interp, "pclose", "handle", resource.clone(), |s| {
        // What the write filters hold goes down the pipe first.
        s.close_filters(interp);
        match &mut s.backend {
            Backend::Process(child) => {
                // Closing the pipe lets the child finish.
                drop(child.stdin.take());
                drop(child.stdout.take());
                child.wait().map_or(-1, |status| i64::from(status.code().unwrap_or(-1)))
            }
            // Only a process leaves a status.
            _ => 0,
        }
    })?;
    let mut status = status;
    if let Some(resource) = resource {
        let old = resource.data.borrow_mut().take();
        // Any other stream is closed as `fclose` closes it, and says -1 when
        // that fails.
        if let Some(mut data) = old
            && let Some(stream) = data.downcast_mut::<Stream>()
            && matches!(stream.backend, Backend::Device(_))
            && !stream.close(interp)
        {
            status = -1;
        }
    }
    Ok(Value::Int(status))
}

fn utf8_ctype(interp: &Interp) -> bool {
    crate::ext::standard::strings::utf8_ctype(interp)
}

/// The longest command line there is: `sysconf(_SC_ARG_MAX)` under Linux's
/// default stack limit of 8 MiB.
const COMMAND_MAX: usize = 2 * 1024 * 1024;

/// ext/standard/exec.c refuses what cannot fit a command line.
fn check_command_length(interp: &Interp, what: &str, length: usize, most: usize) -> Result<()> {
    if length <= most {
        return Ok(());
    }
    Err(interp.value_error(format!("{what} exceeds the allowed length of {COMMAND_MAX} bytes")))
}

fn escapeshellarg(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    super::open::check_path(interp, "escapeshellarg", 1, "arg", &text)?;
    check_command_length(interp, "Argument", text.len(), COMMAND_MAX - 3)?;
    let mut out = vec![b'\''];
    // The end of the last multibyte character, which is not split.
    let mut kept = 0;
    for (start, character) in characters(&text, utf8_ctype(interp)) {
        if character.len() > 1 {
            out.extend_from_slice(character);
            kept = out.len();
        } else if text[start] == b'\'' {
            if out.len() != kept {
                split_digit(&mut out);
            }
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(text[start]);
        }
    }
    if out.len() != kept {
        split_digit(&mut out);
    }
    out.push(b'\'');
    Ok(Value::str(out))
}

fn escapeshellcmd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    super::open::check_path(interp, "escapeshellcmd", 1, "command", &text)?;
    check_command_length(interp, "Command", text.len(), COMMAND_MAX - 3)?;
    let escaped = escaped_command(&text, utf8_ctype(interp));
    check_command_length(interp, "Escaped command", escaped.len(), COMMAND_MAX + 1)?;
    Ok(Value::str(escaped))
}

/// The characters of `text` with their positions. In a UTF-8 locale the bytes
/// that are no part of a character are left out.
fn characters(text: &[u8], utf8: bool) -> Vec<(usize, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    if !utf8 {
        return (0..text.len()).map(|i| (i, &text[i..=i])).collect();
    }
    for chunk in text.utf8_chunks() {
        for (start, character) in chunk.valid().char_indices() {
            let start = at + start;
            out.push((start, &text[start..start + character.len_utf8()]));
        }
        at += chunk.valid().len() + chunk.invalid().len();
    }
    out
}

/// Puts a quoted empty string between a high byte and a digit: in GB18030
/// they can start one character.
fn split_digit(out: &mut Vec<u8>) {
    if let [.., lead, digit] = out[..]
        && lead >= 0x80
        && digit.is_ascii_digit()
    {
        out.splice(out.len() - 1..out.len() - 1, *b"''");
    }
}

/// A command line with what a shell would read escaped.
pub(crate) fn escaped_command(text: &[u8], utf8: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    // Keeps a high byte from taking the next one into its character.
    let sync = |out: &mut Vec<u8>, quote: u8| {
        if out.last().is_some_and(|&last| last >= 0x80) {
            out.extend_from_slice(&[quote, quote]);
        }
    };
    // Quotes are escaped only when they have no partner.
    let mut open_quote: Option<u8> = None;
    for (i, character) in characters(text, utf8) {
        if character.len() > 1 {
            out.extend_from_slice(character);
            continue;
        }
        let b = text[i];
        if b.is_ascii_digit() {
            sync(&mut out, open_quote.unwrap_or(b'\''));
        }
        let escape = match b {
            b'"' | b'\'' => {
                if open_quote == Some(b) {
                    open_quote = None;
                    false
                } else if open_quote.is_none() && text[i + 1..].contains(&b) {
                    open_quote = Some(b);
                    false
                } else {
                    true
                }
            }
            _ => b"#&;`|*?~<>^()[]{}$\\\x0a\xff".contains(&b),
        };
        if escape {
            sync(&mut out, open_quote.unwrap_or(b'\''));
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}
