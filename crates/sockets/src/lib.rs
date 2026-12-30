//! The C library's socket calls that ext/sockets reaches, with safe faces. An
//! error is the call's `errno`.

mod addr;
mod message;
mod names;

pub use addr::Addr;
pub use message::{cmsg_space, receive_message, send_message, Control, ControlData, Received};
pub use names::{
    interface_address, interface_index, interface_name, interface_of_address, parse_ip4, parse_ip6, resolve,
    AddressInfo,
};

use std::ffi::CStr;
use std::io::Error;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::raw::{c_int, c_void};

pub type Result<T> = std::result::Result<T, i32>;

pub(crate) fn errno() -> i32 {
    Error::last_os_error().raw_os_error().unwrap_or(0)
}

pub(crate) fn check(result: c_int) -> Result<()> {
    if result < 0 { Err(errno()) } else { Ok(()) }
}

fn count(result: isize) -> Result<usize> {
    usize::try_from(result).map_err(|_| errno())
}

fn owned(fd: c_int) -> Result<OwnedFd> {
    check(fd)?;
    // SAFETY: the descriptor was just made and nothing else has it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub fn strerror(error: i32) -> Vec<u8> {
    // SAFETY: the text is valid until the next call, and is copied here.
    unsafe { CStr::from_ptr(libc::strerror(error)) }.to_bytes().to_vec()
}

pub fn socket(domain: i32, kind: i32, protocol: i32) -> Result<OwnedFd> {
    // SAFETY: any numbers may be passed.
    owned(unsafe { libc::socket(domain, kind, protocol) })
}

pub fn socketpair(domain: i32, kind: i32, protocol: i32) -> Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as c_int; 2];
    // SAFETY: there is room for two descriptors.
    check(unsafe { libc::socketpair(domain, kind, protocol, fds.as_mut_ptr()) })?;
    Ok((owned(fds[0])?, owned(fds[1])?))
}

pub fn bind(fd: BorrowedFd, address: &Addr) -> Result<()> {
    let (raw, length) = address.to_raw();
    // SAFETY: the address is as long as is said.
    check(unsafe { libc::bind(fd.as_raw_fd(), (&raw const raw).cast(), length) })
}

pub fn connect(fd: BorrowedFd, address: &Addr) -> Result<()> {
    let (raw, length) = address.to_raw();
    // SAFETY: the address is as long as is said.
    check(unsafe { libc::connect(fd.as_raw_fd(), (&raw const raw).cast(), length) })
}

pub fn listen(fd: BorrowedFd, backlog: i32) -> Result<()> {
    // SAFETY: any numbers may be passed.
    check(unsafe { libc::listen(fd.as_raw_fd(), backlog) })
}

pub fn accept(fd: BorrowedFd, flags: i32) -> Result<(OwnedFd, Addr)> {
    let (mut raw, mut length) = addr::empty();
    // SAFETY: the address has room for `length` bytes.
    let accepted = unsafe { libc::accept4(fd.as_raw_fd(), (&raw mut raw).cast(), &mut length, flags) };
    Ok((owned(accepted)?, Addr::from_raw(&raw, length)))
}

pub fn send(fd: BorrowedFd, data: &[u8], flags: i32) -> Result<usize> {
    // SAFETY: the data is as long as is said.
    count(unsafe { libc::send(fd.as_raw_fd(), data.as_ptr().cast(), data.len(), flags) })
}

pub fn write(fd: BorrowedFd, data: &[u8]) -> Result<usize> {
    // SAFETY: the data is as long as is said.
    count(unsafe { libc::write(fd.as_raw_fd(), data.as_ptr().cast(), data.len()) })
}

/// A buffer of `length` bytes, if there is memory for it.
fn buffer(length: usize) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(length).map_err(|_| libc::ENOMEM)?;
    buffer.resize(length, 0);
    Ok(buffer)
}

/// The bytes received and the count the call gave, which is larger for a
/// datagram cut short under `MSG_TRUNC`.
pub fn recv(fd: BorrowedFd, length: usize, flags: i32) -> Result<(Vec<u8>, usize)> {
    let mut data = buffer(length)?;
    // SAFETY: there is room for `length` bytes.
    let got = count(unsafe { libc::recv(fd.as_raw_fd(), data.as_mut_ptr().cast(), length, flags) })?;
    data.truncate(got);
    Ok((data, got))
}

pub fn recvfrom(fd: BorrowedFd, length: usize, flags: i32) -> Result<(Vec<u8>, usize, Addr)> {
    let mut data = buffer(length)?;
    let (mut raw, mut size) = addr::empty();
    // SAFETY: both buffers have the room that is said.
    let got = count(unsafe {
        libc::recvfrom(fd.as_raw_fd(), data.as_mut_ptr().cast(), length, flags, (&raw mut raw).cast(), &mut size)
    })?;
    data.truncate(got);
    Ok((data, got, Addr::from_raw(&raw, size)))
}

pub fn sendto(fd: BorrowedFd, data: &[u8], flags: i32, address: &Addr) -> Result<usize> {
    let (raw, length) = address.to_raw();
    // SAFETY: the data and the address are as long as is said.
    count(unsafe {
        libc::sendto(fd.as_raw_fd(), data.as_ptr().cast(), data.len(), flags, (&raw const raw).cast(), length)
    })
}

pub fn getsockname(fd: BorrowedFd) -> Result<Addr> {
    let (mut raw, mut length) = addr::empty();
    // SAFETY: the address has room for `length` bytes.
    check(unsafe { libc::getsockname(fd.as_raw_fd(), (&raw mut raw).cast(), &mut length) })?;
    Ok(Addr::from_raw(&raw, length))
}

pub fn getpeername(fd: BorrowedFd) -> Result<Addr> {
    let (mut raw, mut length) = addr::empty();
    // SAFETY: the address has room for `length` bytes.
    check(unsafe { libc::getpeername(fd.as_raw_fd(), (&raw mut raw).cast(), &mut length) })?;
    Ok(Addr::from_raw(&raw, length))
}

/// The value of an option in at most `length` bytes, as many as were filled.
pub fn getsockopt(fd: BorrowedFd, level: i32, name: i32, length: usize) -> Result<Vec<u8>> {
    let mut value = buffer(length)?;
    let mut size = length as libc::socklen_t;
    // SAFETY: there is room for `size` bytes.
    check(unsafe { libc::getsockopt(fd.as_raw_fd(), level, name, value.as_mut_ptr().cast::<c_void>(), &mut size) })?;
    value.truncate(size as usize);
    Ok(value)
}

pub fn setsockopt(fd: BorrowedFd, level: i32, name: i32, value: &[u8]) -> Result<()> {
    // SAFETY: the value is as long as is said.
    check(unsafe {
        libc::setsockopt(fd.as_raw_fd(), level, name, value.as_ptr().cast(), value.len() as libc::socklen_t)
    })
}

/// Attaches the program that picks a socket of a reuseport group by the
/// processor or queue a packet came on (`what` is `SKF_AD_*`).
pub fn attach_reuseport_filter(fd: BorrowedFd, what: u32) -> Result<()> {
    const SKF_AD_OFF: i32 = -0x1000;
    let step = |code: u32, k: u32| libc::sock_filter { code: code as u16, jt: 0, jf: 0, k };
    let mut filter = [
        step(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, (SKF_AD_OFF as u32).wrapping_add(what)),
        step(libc::BPF_RET | libc::BPF_A, 0),
    ];
    let program = libc::sock_fprog { len: 2, filter: filter.as_mut_ptr() };
    // SAFETY: the program and its two instructions live through the call.
    check(unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_ATTACH_REUSEPORT_CBPF,
            (&raw const program).cast(),
            size_of_val(&program) as libc::socklen_t,
        )
    })
}

pub fn is_nonblocking(fd: BorrowedFd) -> Result<bool> {
    // SAFETY: only reads the flags.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    check(flags)?;
    Ok(flags & libc::O_NONBLOCK != 0)
}

pub fn set_nonblocking(fd: BorrowedFd, nonblocking: bool) -> Result<()> {
    // SAFETY: only reads the flags.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    check(flags)?;
    let flags = if nonblocking { flags | libc::O_NONBLOCK } else { flags & !libc::O_NONBLOCK };
    // SAFETY: sets the flags just read.
    check(unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags) })
}

pub fn shutdown(fd: BorrowedFd, how: i32) -> Result<()> {
    // SAFETY: any numbers may be passed.
    check(unsafe { libc::shutdown(fd.as_raw_fd(), how) })
}

/// Whether the next byte to read is the one sent out of band.
pub fn at_mark(fd: BorrowedFd) -> Result<bool> {
    const SIOCATMARK: libc::c_ulong = 0x8905;
    let mut mark: c_int = 0;
    // SAFETY: the call writes one int.
    check(unsafe { libc::ioctl(fd.as_raw_fd(), SIOCATMARK as _, &mut mark) })?;
    Ok(mark != 0)
}

/// Whether the descriptor is a socket.
pub fn is_socket(fd: BorrowedFd) -> Result<bool> {
    // SAFETY: `stat` is plain data, filled by the call.
    let mut status: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: the structure is the one asked for.
    check(unsafe { libc::fstat(fd.as_raw_fd(), &mut status) })?;
    Ok(status.st_mode & libc::S_IFMT == libc::S_IFSOCK)
}

/// The descriptors to watch, to read, to write and for urgent data.
#[derive(Default)]
pub struct Watch {
    pub read: Vec<RawFd>,
    pub write: Vec<RawFd>,
    pub except: Vec<RawFd>,
}

/// `select`: what of `watch` is ready, and how many. Descriptors must be below
/// `FD_SETSIZE`.
pub fn select(watch: &Watch, timeout: Option<(i64, i64)>) -> Result<(i32, Watch)> {
    let lists = [&watch.read, &watch.write, &watch.except];
    let highest = lists.iter().flat_map(|list| list.iter()).copied().max().unwrap_or(0);
    if lists.iter().flat_map(|list| list.iter()).any(|&fd| fd < 0 || fd as usize >= libc::FD_SETSIZE) {
        return Err(libc::EBADF);
    }
    let mut sets = lists.map(|list| {
        // SAFETY: `fd_set` is an array of bits.
        let mut set: libc::fd_set = unsafe { std::mem::zeroed() };
        for &fd in list {
            // SAFETY: the descriptor was checked to be in range.
            unsafe { libc::FD_SET(fd, &mut set) };
        }
        set
    });
    let mut time = timeout.map(|(seconds, micros)| libc::timeval { tv_sec: seconds as _, tv_usec: micros as _ });
    let [read, write, except] = &mut sets;
    let time = time.as_mut().map_or(std::ptr::null_mut(), |time| time as *mut _);
    // SAFETY: the sets and the time are valid for the call.
    let ready = unsafe { libc::select(highest + 1, read, write, except, time) };
    check(ready)?;
    let [read, write, except] = [0, 1, 2].map(|i| {
        // SAFETY: each descriptor was put in the set above.
        lists[i].iter().copied().filter(|&fd| unsafe { libc::FD_ISSET(fd, &sets[i]) }).collect()
    });
    Ok((ready, Watch { read, write, except }))
}
