//! The C library's process control and signal calls that ext/pcntl reaches,
//! with safe faces. An error is the call's `errno`.

mod signals;

pub use signals::{
    Action, SignalInfo, asynchronous, block, block_every_signal, forget_signals, interrupt, queued_signals,
    realtime_range, set_action, set_asynchronous, take_interrupt, take_signal, wait_for_signal,
};

use std::ffi::{CStr, CString};
use std::io::Error;
use std::os::raw::{c_char, c_int};

pub use libc::{WEXITSTATUS, WIFCONTINUED, WIFEXITED, WIFSIGNALED, WIFSTOPPED, WSTOPSIG, WTERMSIG};

pub type Result<T> = std::result::Result<T, i32>;

fn errno() -> i32 {
    Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn clear_errno() {
    // SAFETY: the location of `errno` is valid for the calling thread.
    unsafe { *libc::__errno_location() = 0 };
}

fn check(result: c_int) -> Result<c_int> {
    if result < 0 { Err(errno()) } else { Ok(result) }
}

/// Copies the process. The child has the calling thread only; 0 is returned
/// there, the child's number to the parent.
pub fn fork() -> Result<i32> {
    // SAFETY: the C library keeps its own locks usable in the child; what the
    // caller does there is ordinary code of this single-threaded interpreter.
    check(unsafe { libc::fork() })
}

/// What a finished child used, in the order PHP lists it.
pub type Usage = [(&'static str, i64); 17];

fn usage(used: &libc::rusage) -> Usage {
    [
        ("ru_oublock", used.ru_oublock),
        ("ru_inblock", used.ru_inblock),
        ("ru_msgsnd", used.ru_msgsnd),
        ("ru_msgrcv", used.ru_msgrcv),
        ("ru_maxrss", used.ru_maxrss),
        ("ru_ixrss", used.ru_ixrss),
        ("ru_idrss", used.ru_idrss),
        ("ru_minflt", used.ru_minflt),
        ("ru_majflt", used.ru_majflt),
        ("ru_nsignals", used.ru_nsignals),
        ("ru_nvcsw", used.ru_nvcsw),
        ("ru_nivcsw", used.ru_nivcsw),
        ("ru_nswap", used.ru_nswap),
        ("ru_utime.tv_usec", used.ru_utime.tv_usec),
        ("ru_utime.tv_sec", used.ru_utime.tv_sec),
        ("ru_stime.tv_usec", used.ru_stime.tv_usec),
        ("ru_stime.tv_sec", used.ru_stime.tv_sec),
    ]
}

/// `wait4`: the child's number (0 if none has changed and `WNOHANG` was
/// given), its status and what it used. `status` is returned as it came when
/// there is nothing to report.
pub fn wait(process: i32, mut status: i32, options: i32) -> Result<(i32, i32, Option<Usage>)> {
    // SAFETY: the structure is plain numbers and may be all zeros.
    let mut used: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: both places are ours to write.
    let child = check(unsafe { libc::wait4(process, &mut status, options, &mut used) })?;
    Ok((child, status, (child > 0).then(|| usage(&used))))
}

/// `waitid`, with what the child used.
pub fn wait_id(kind: i32, id: i64, options: i32) -> Result<(SignalInfo, Usage)> {
    // SAFETY: both structures may be all zeros.
    let (mut info, mut used): (libc::siginfo_t, libc::rusage) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    // The C library's `waitid` drops the usage; the system call gives it.
    // SAFETY: both places are ours to write.
    let result = unsafe { libc::syscall(libc::SYS_waitid, kind, id, &mut info, options, &mut used) };
    if result == -1 {
        return Err(errno());
    }
    Ok((SignalInfo::of(libc::SIGCHLD, &info), usage(&used)))
}

/// Replaces the program. Returns only when that failed. No string may hold a
/// NUL.
pub fn execute(path: &[u8], args: &[Vec<u8>], environment: Option<&[Vec<u8>]>) -> i32 {
    let strings = |list: &[Vec<u8>]| list.iter().map(|s| CString::new(s.as_slice())).collect::<std::result::Result<Vec<_>, _>>();
    let pointers = |list: &[CString]| -> Vec<*const c_char> {
        list.iter().map(|s| s.as_ptr()).chain([std::ptr::null()]).collect()
    };
    let (Ok(path), Ok(args)) = (CString::new(path), strings(args)) else {
        return libc::EINVAL;
    };
    let args_pointers = pointers(&args);
    match environment {
        Some(environment) => {
            let Ok(environment) = strings(environment) else {
                return libc::EINVAL;
            };
            // SAFETY: NUL-terminated strings in null-terminated lists, all alive.
            unsafe { libc::execve(path.as_ptr(), args_pointers.as_ptr(), pointers(&environment).as_ptr()) };
        }
        // SAFETY: as above.
        None => unsafe {
            libc::execv(path.as_ptr(), args_pointers.as_ptr());
        },
    }
    errno()
}

pub fn alarm(seconds: u32) -> u32 {
    // SAFETY: any number of seconds may be asked for.
    unsafe { libc::alarm(seconds) }
}

pub fn priority(kind: i32, id: i64) -> Result<i32> {
    clear_errno();
    // SAFETY: any numbers may be asked about.
    let value = unsafe { libc::getpriority(kind as libc::__priority_which_t, id as libc::id_t) };
    match errno() {
        0 => Ok(value),
        error => Err(error),
    }
}

pub fn set_priority(kind: i32, id: i64, value: i32) -> Result<()> {
    // SAFETY: any numbers may be given.
    check(unsafe { libc::setpriority(kind as libc::__priority_which_t, id as libc::id_t, value) }).map(|_| ())
}

/// The processors the system is configured with.
pub fn processors() -> usize {
    // SAFETY: a query of the system's configuration.
    usize::try_from(unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) }).unwrap_or(1)
}

/// The processors a process may run on.
pub fn affinity(process: i32) -> Result<Vec<usize>> {
    // SAFETY: the set is plain bits and may be all zeros.
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    // SAFETY: the set has the size given.
    check(unsafe { libc::sched_getaffinity(process, size_of::<libc::cpu_set_t>(), &mut set) })?;
    let limit = processors().min(libc::CPU_SETSIZE as usize);
    // SAFETY: the numbers are within the set.
    Ok((0..limit).filter(|&cpu| unsafe { libc::CPU_ISSET(cpu, &set) }).collect())
}

pub fn set_affinity(process: i32, processors: &[usize]) -> Result<()> {
    // SAFETY: the set is plain bits and may be all zeros.
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    for &cpu in processors {
        if cpu < libc::CPU_SETSIZE as usize {
            // SAFETY: the number is within the set.
            unsafe { libc::CPU_SET(cpu, &mut set) };
        }
    }
    // SAFETY: the set has the size given.
    check(unsafe { libc::sched_setaffinity(process, size_of::<libc::cpu_set_t>(), &set) }).map(|_| ())
}

/// The processor this is running on.
pub fn processor() -> i32 {
    // SAFETY: takes nothing.
    unsafe { libc::sched_getcpu() }
}

/// A descriptor that stands for a process.
pub fn open_process(process: i32) -> Result<std::os::fd::OwnedFd> {
    // SAFETY: any number may be asked for.
    let result = unsafe { libc::syscall(libc::SYS_pidfd_open, process, 0) };
    if result == -1 {
        return Err(errno());
    }
    // SAFETY: a descriptor just opened, which nothing else owns.
    Ok(unsafe { std::os::fd::FromRawFd::from_raw_fd(result as c_int) })
}

/// Moves into namespaces of the process behind the descriptor.
pub fn set_namespace(process: std::os::fd::OwnedFd, kind: i32) -> Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: an open descriptor.
    check(unsafe { libc::setns(process.as_raw_fd(), kind) }).map(|_| ())
}

pub fn unshare(flags: i32) -> Result<()> {
    // SAFETY: any flags may be given; the kernel refuses what it does not know.
    check(unsafe { libc::unshare(flags) }).map(|_| ())
}

/// The system's words for an error number.
pub fn error_text(error: i32) -> Vec<u8> {
    // SAFETY: the text is valid until the next call on this thread.
    unsafe { CStr::from_ptr(libc::strerror(error)) }.to_bytes().to_vec()
}
