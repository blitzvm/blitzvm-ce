//! The C library's process, user and file calls that ext/posix reaches, with
//! safe faces. An error is the call's `errno`.

use std::ffi::{CStr, CString};
use std::io::Error;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::raw::{c_char, c_int};

pub type Result<T> = std::result::Result<T, i32>;

fn errno() -> i32 {
    Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn check(result: c_int) -> Result<()> {
    if result < 0 { Err(errno()) } else { Ok(()) }
}

/// A call whose `-1` is also a value unless `errno` was set.
fn limit(call: impl FnOnce() -> libc::c_long) -> Result<i64> {
    // SAFETY: the location of `errno` is valid for the calling thread.
    unsafe { *libc::__errno_location() = 0 };
    let value = call();
    if value < 0 && errno() != 0 { Err(errno()) } else { Ok(value) }
}

/// The text of a C string, which may be null.
///
/// # Safety
/// `text` is null or ends in a NUL.
unsafe fn bytes(text: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: as the caller promises.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec())
}

/// A name or path for C, which cannot hold a NUL.
fn text(value: &[u8]) -> Result<CString> {
    CString::new(value).map_err(|_| libc::EINVAL)
}

/// A new descriptor for what `descriptor` is open on, closed in any program
/// this one runs.
pub fn duplicate(descriptor: i32) -> Result<OwnedFd> {
    // SAFETY: `fcntl` with `F_DUPFD_CLOEXEC` takes any number, and fails for
    // one that is not open.
    let new = unsafe { libc::fcntl(descriptor, libc::F_DUPFD_CLOEXEC, 0) };
    if new < 0 {
        return Err(errno());
    }
    // SAFETY: the descriptor has just been made and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(new) })
}

/// Keeps `descriptor` from any program this one runs.
pub fn close_on_exec(descriptor: i32) -> Result<()> {
    // SAFETY: `fcntl` with `F_SETFD` takes any number, and fails for one that
    // is not open.
    match unsafe { libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC) } {
        -1 => Err(errno()),
        _ => Ok(()),
    }
}

/// How the C library names a signal.
pub fn signal_name(signal: i32) -> Vec<u8> {
    // SAFETY: `strsignal` takes any number and returns a string ending in a
    // NUL, which is copied before anything else can replace it.
    unsafe { bytes(libc::strsignal(signal)) }.unwrap_or_default()
}

/// The number every descriptor of this process is below.
pub fn descriptor_limit() -> i64 {
    // SAFETY: `getdtablesize` takes nothing and only reads a limit.
    i64::from(unsafe { libc::getdtablesize() })
}

/// The fields of `struct tm` that `strptime` fills, in the order PHP gives
/// them, and how much of `input` it read. `None` when it does not match.
pub fn strptime(input: &[u8], format: &[u8]) -> Option<([i32; 8], usize)> {
    let until_nul = |s: &[u8]| CString::new(s.split(|&b| b == 0).next().unwrap_or_default()).ok();
    let (input, format) = (until_nul(input)?, until_nul(format)?);
    // SAFETY: `tm` holds only numbers and a pointer, all valid as zero.
    let mut time: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both strings end in a NUL and `time` is writable.
    let rest = unsafe { libc::strptime(input.as_ptr(), format.as_ptr(), &mut time) };
    if rest.is_null() {
        return None;
    }
    let read = rest as usize - input.as_ptr() as usize;
    let fields = [
        time.tm_sec, time.tm_min, time.tm_hour, time.tm_mday, time.tm_mon, time.tm_year, time.tm_wday, time.tm_yday,
    ];
    Some((fields, read))
}

macro_rules! plain {
    ($($name:ident)*) => {$(
        pub fn $name() -> i64 {
            // SAFETY: the call takes nothing and cannot fail.
            i64::from(unsafe { libc::$name() })
        }
    )*};
}

plain!(getpid getppid getuid getgid geteuid getegid getpgrp);

pub fn setsid() -> i64 {
    // SAFETY: takes nothing.
    i64::from(unsafe { libc::setsid() })
}

pub fn getpgid(process: i32) -> Result<i64> {
    // SAFETY: any number may be asked about.
    let group = unsafe { libc::getpgid(process) };
    check(group).map(|()| i64::from(group))
}

pub fn getsid(process: i32) -> Result<i64> {
    // SAFETY: any number may be asked about.
    let session = unsafe { libc::getsid(process) };
    check(session).map(|()| i64::from(session))
}

pub fn kill(process: i32, signal: i32) -> Result<()> {
    // SAFETY: sends a signal; the kernel checks both numbers.
    check(unsafe { libc::kill(process, signal) })
}

pub fn setpgid(process: i32, group: i32) -> Result<()> {
    // SAFETY: the kernel checks both numbers.
    check(unsafe { libc::setpgid(process, group) })
}

macro_rules! set_id {
    ($($name:ident)*) => {$(
        pub fn $name(id: u32) -> Result<()> {
            // SAFETY: the kernel checks the number.
            check(unsafe { libc::$name(id) })
        }
    )*};
}

set_id!(setuid setgid seteuid setegid);

pub struct User {
    pub name: Vec<u8>,
    pub passwd: Vec<u8>,
    pub uid: i64,
    pub gid: i64,
    pub gecos: Vec<u8>,
    pub dir: Vec<u8>,
    pub shell: Vec<u8>,
}

pub struct Group {
    pub name: Vec<u8>,
    pub passwd: Vec<u8>,
    pub members: Vec<Vec<u8>>,
    pub gid: i64,
}

/// Runs a `_r` lookup with a buffer that grows until the entry fits.
fn entry<E, T>(
    call: impl Fn(&mut E, &mut [c_char], &mut *mut E) -> c_int,
    read: impl Fn(&E) -> T,
) -> Result<T> {
    let mut buffer = vec![0 as c_char; 1024];
    loop {
        // SAFETY: the entry is plain data that the call fills.
        let mut found: E = unsafe { std::mem::zeroed() };
        let mut result: *mut E = std::ptr::null_mut();
        match call(&mut found, &mut buffer, &mut result) {
            libc::ERANGE => buffer.resize(buffer.len() * 2, 0),
            0 if !result.is_null() => return Ok(read(&found)),
            error => return Err(error),
        }
    }
}

fn read_user(found: &libc::passwd) -> User {
    // SAFETY: the strings point into the buffer of the lookup, still alive.
    unsafe {
        User {
            name: bytes(found.pw_name).unwrap_or_default(),
            passwd: bytes(found.pw_passwd).unwrap_or_default(),
            uid: i64::from(found.pw_uid),
            gid: i64::from(found.pw_gid),
            gecos: bytes(found.pw_gecos).unwrap_or_default(),
            dir: bytes(found.pw_dir).unwrap_or_default(),
            shell: bytes(found.pw_shell).unwrap_or_default(),
        }
    }
}

fn read_group(found: &libc::group) -> Group {
    let mut members = Vec::new();
    let mut at = found.gr_mem;
    // SAFETY: the member list ends in a null pointer, and all of it lies in
    // the buffer of the lookup, still alive.
    unsafe {
        while !at.is_null() && !at.read_unaligned().is_null() {
            members.push(bytes(at.read_unaligned()).unwrap_or_default());
            at = at.add(1);
        }
        Group {
            name: bytes(found.gr_name).unwrap_or_default(),
            passwd: bytes(found.gr_passwd).unwrap_or_default(),
            members,
            gid: i64::from(found.gr_gid),
        }
    }
}

pub fn user_by_name(name: &[u8]) -> Result<User> {
    let name = text(name)?;
    entry(
        // SAFETY: the pointers and the length are those of live storage.
        |e, b, r| unsafe { libc::getpwnam_r(name.as_ptr(), e, b.as_mut_ptr(), b.len(), r) },
        read_user,
    )
}

pub fn user_by_id(id: u32) -> Result<User> {
    // SAFETY: as above.
    entry(|e, b, r| unsafe { libc::getpwuid_r(id, e, b.as_mut_ptr(), b.len(), r) }, read_user)
}

pub fn group_by_name(name: &[u8]) -> Result<Group> {
    let name = text(name)?;
    entry(
        // SAFETY: as above.
        |e, b, r| unsafe { libc::getgrnam_r(name.as_ptr(), e, b.as_mut_ptr(), b.len(), r) },
        read_group,
    )
}

pub fn group_by_id(id: u32) -> Result<Group> {
    // SAFETY: as above.
    entry(|e, b, r| unsafe { libc::getgrgid_r(id, e, b.as_mut_ptr(), b.len(), r) }, read_group)
}

pub fn groups() -> Result<Vec<i64>> {
    // SAFETY: a size of 0 only asks how many there are.
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    check(count)?;
    let mut list = vec![0 as libc::gid_t; count as usize];
    // SAFETY: the list has room for `count` entries.
    let count = unsafe { libc::getgroups(count, list.as_mut_ptr()) };
    check(count)?;
    list.truncate(count as usize);
    Ok(list.into_iter().map(i64::from).collect())
}

pub fn initgroups(name: &[u8], group: u32) -> Result<()> {
    let name = text(name)?;
    // SAFETY: the name ends in a NUL.
    check(unsafe { libc::initgroups(name.as_ptr(), group) })
}

pub fn login() -> Result<Vec<u8>> {
    // SAFETY: the result is null or a string that lasts until the next call;
    // it is copied at once.
    unsafe { bytes(libc::getlogin()) }.ok_or_else(errno)
}

/// The fields of `uname()` as `(name, value)`.
pub fn uname() -> Result<[(&'static str, Vec<u8>); 6]> {
    // SAFETY: plain data that the call fills with NUL-ended fields.
    unsafe {
        let mut name: libc::utsname = std::mem::zeroed();
        check(libc::uname(&mut name))?;
        let field = |f: &[c_char]| bytes(f.as_ptr()).unwrap_or_default();
        Ok([
            ("sysname", field(&name.sysname)),
            ("nodename", field(&name.nodename)),
            ("release", field(&name.release)),
            ("version", field(&name.version)),
            ("machine", field(&name.machine)),
            ("domainname", field(&name.domainname)),
        ])
    }
}

/// Clock ticks: since some fixed time, then user and system time of this
/// process and of its children.
pub fn times() -> Result<[i64; 5]> {
    // SAFETY: plain data that the call fills.
    unsafe {
        let mut spent: libc::tms = std::mem::zeroed();
        let ticks = libc::times(&mut spent);
        if ticks == -1 {
            return Err(errno());
        }
        Ok([ticks, spent.tms_utime, spent.tms_stime, spent.tms_cutime, spent.tms_cstime])
    }
}

pub fn ttyname(descriptor: i32) -> Result<Vec<u8>> {
    let mut buffer = vec![0 as c_char; 64];
    loop {
        // SAFETY: the pointer and the length are those of the buffer.
        match unsafe { libc::ttyname_r(descriptor, buffer.as_mut_ptr(), buffer.len()) } {
            // SAFETY: the call ended the name with a NUL.
            0 => return Ok(unsafe { bytes(buffer.as_ptr()) }.unwrap_or_default()),
            libc::ERANGE => buffer.resize(buffer.len() * 2, 0),
            error => return Err(error),
        }
    }
}

pub fn isatty(descriptor: i32) -> Result<()> {
    // SAFETY: any number may be asked about.
    if unsafe { libc::isatty(descriptor) } == 1 { Ok(()) } else { Err(errno()) }
}

/// `access()`, or `eaccess()` for the effective ids.
pub fn access(path: &[u8], mode: i32, effective: bool) -> Result<()> {
    let path = text(path)?;
    let flags = if effective { libc::AT_EACCESS } else { 0 };
    // SAFETY: the path ends in a NUL.
    check(unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), mode, flags) })
}

pub fn mkfifo(path: &[u8], mode: u32) -> Result<()> {
    let path = text(path)?;
    // SAFETY: the path ends in a NUL.
    check(unsafe { libc::mkfifo(path.as_ptr(), mode) })
}

pub fn mknod(path: &[u8], mode: u32, major: u32, minor: u32) -> Result<()> {
    let path = text(path)?;
    // SAFETY: the path ends in a NUL.
    check(unsafe { libc::mknod(path.as_ptr(), mode, libc::makedev(major, minor)) })
}

/// The soft and the hard limit; `None` is no limit.
pub fn getrlimit(resource: i32) -> Result<[Option<u64>; 2]> {
    let mut limits = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: the structure is filled by the call; the kernel checks the
    // resource.
    check(unsafe { libc::getrlimit(resource as _, &mut limits) })?;
    Ok([limits.rlim_cur, limits.rlim_max].map(|l| (l != libc::RLIM_INFINITY).then_some(l)))
}

pub fn setrlimit(resource: i32, soft: u64, hard: u64) -> Result<()> {
    let limits = libc::rlimit { rlim_cur: soft, rlim_max: hard };
    // SAFETY: the structure is only read.
    check(unsafe { libc::setrlimit(resource as _, &limits) })
}

pub fn sysconf(name: i32) -> i64 {
    // SAFETY: the library checks the name.
    unsafe { libc::sysconf(name) }
}

pub fn pathconf(path: &[u8], name: i32) -> Result<i64> {
    let path = text(path)?;
    // SAFETY: the path ends in a NUL.
    limit(|| unsafe { libc::pathconf(path.as_ptr(), name) })
}

pub fn fpathconf(descriptor: i32, name: i32) -> Result<i64> {
    // SAFETY: the library checks both numbers.
    limit(|| unsafe { libc::fpathconf(descriptor, name) })
}

pub fn strerror(error: i32) -> Vec<u8> {
    // SAFETY: the result lasts until the next call and is copied at once.
    unsafe { bytes(libc::strerror(error)) }.unwrap_or_default()
}

/// The address in a `sockaddr`: its family, and the text of an internet one.
pub struct SocketAddress {
    pub family: u16,
    pub ip: Option<std::net::IpAddr>,
}

/// One entry of `getifaddrs`: an interface and one of its addresses.
pub struct InterfaceAddress {
    pub name: Vec<u8>,
    pub flags: u32,
    pub address: Option<SocketAddress>,
    pub netmask: Option<SocketAddress>,
    pub broadcast: Option<SocketAddress>,
    pub point_to_point: Option<SocketAddress>,
}

/// # Safety
/// `address` is null or points to a socket address as large as its family says.
unsafe fn socket_address(address: *const libc::sockaddr) -> Option<SocketAddress> {
    if address.is_null() {
        return None;
    }
    // SAFETY: as the caller promises; the casts follow the family.
    unsafe {
        let family = (*address).sa_family;
        let ip = match i32::from(family) {
            libc::AF_INET => {
                let v4 = address.cast::<libc::sockaddr_in>().read_unaligned();
                Some(std::net::Ipv4Addr::from(v4.sin_addr.s_addr.to_ne_bytes()).into())
            }
            libc::AF_INET6 => {
                let v6 = address.cast::<libc::sockaddr_in6>().read_unaligned();
                Some(std::net::Ipv6Addr::from(v6.sin6_addr.s6_addr).into())
            }
            _ => None,
        };
        Some(SocketAddress { family, ip })
    }
}

/// The addresses of the network interfaces.
pub fn interface_addresses() -> Result<Vec<InterfaceAddress>> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: on success the list is valid until `freeifaddrs`.
    check(unsafe { libc::getifaddrs(&mut list) })?;
    let mut found = Vec::new();
    let mut next = list;
    // SAFETY: each entry of the list is valid, its name ends in a NUL and its
    // addresses are null or whole.
    while let Some(entry) = unsafe { next.as_ref() } {
        let flags = entry.ifa_flags;
        // One field holds the broadcast or the other end's address.
        let other = |flag: i32| (flags & flag as u32 != 0).then_some(entry.ifa_ifu);
        unsafe {
            found.push(InterfaceAddress {
                name: bytes(entry.ifa_name).unwrap_or_default(),
                flags,
                address: socket_address(entry.ifa_addr),
                netmask: socket_address(entry.ifa_netmask),
                broadcast: other(libc::IFF_BROADCAST).and_then(|a| socket_address(a)),
                point_to_point: other(libc::IFF_POINTOPOINT).and_then(|a| socket_address(a)),
            });
        }
        next = entry.ifa_next;
    }
    // SAFETY: the list came from `getifaddrs` and nothing borrows it.
    unsafe { libc::freeifaddrs(list) };
    Ok(found)
}

/// Where the kernel keeps the program's command line, which is what `ps` shows.
fn command_line() -> Option<(usize, usize)> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // The fields after the name, which may hold blanks, start at the third;
    // the line's bounds are the 48th and 49th.
    let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace().skip(45);
    let start: usize = fields.next()?.parse().ok()?;
    let end: usize = fields.next()?.parse().ok()?;
    (start != 0 && end > start).then_some((start, end - start))
}

/// Writes `title` over the command line, cut to the room there is, and
/// returns what was written. The program must have copied its arguments
/// already, as `std::env::args_os` does.
pub fn set_process_title(title: &[u8]) -> Option<Vec<u8>> {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITING.lock().ok()?;
    let (start, room) = command_line()?;
    let length = title.len().min(room - 1);
    // SAFETY: the kernel says these `room` bytes of this process hold its
    // arguments, which stay mapped and writable; the lock keeps writers apart.
    unsafe {
        let line = start as *mut u8;
        std::ptr::copy_nonoverlapping(title.as_ptr(), line, length);
        std::ptr::write_bytes(line.add(length), 0, room - length);
    }
    Some(title[..length].to_vec())
}
