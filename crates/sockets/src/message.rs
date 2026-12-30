//! `sendmsg` and `recvmsg` with their control messages.

use crate::{addr, count, Addr, Result};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::raw::c_void;

/// One control message to send.
pub struct Control {
    pub level: i32,
    pub kind: i32,
    pub data: ControlData,
}

pub enum ControlData {
    Bytes(Vec<u8>),
    /// Descriptors passed over (`SCM_RIGHTS`), when received.
    Descriptors(Vec<OwnedFd>),
}

pub struct Received {
    pub length: usize,
    pub name: Option<Addr>,
    pub parts: Vec<Vec<u8>>,
    pub control: Vec<Control>,
    pub flags: i32,
}

/// The room a control message of `length` data bytes takes.
pub fn cmsg_space(length: usize) -> usize {
    // SAFETY: only computes.
    unsafe { libc::CMSG_SPACE(length as u32) as usize }
}

/// A zeroed buffer aligned for control message headers.
fn control_buffer(length: usize) -> Result<Vec<u64>> {
    let words = length.div_ceil(8);
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(words).map_err(|_| libc::ENOMEM)?;
    buffer.resize(words, 0u64);
    Ok(buffer)
}

pub fn send_message(
    fd: BorrowedFd,
    name: Option<&Addr>,
    parts: &[Vec<u8>],
    control: &[Control],
    flags: i32,
) -> Result<usize> {
    let mut vectors: Vec<libc::iovec> =
        parts.iter().map(|part| libc::iovec { iov_base: part.as_ptr() as *mut c_void, iov_len: part.len() }).collect();
    let data = |c: &Control| match &c.data {
        ControlData::Bytes(bytes) => bytes.clone(),
        ControlData::Descriptors(fds) => fds.iter().flat_map(|fd| fd.as_raw_fd().to_ne_bytes()).collect(),
    };
    let payloads: Vec<Vec<u8>> = control.iter().map(data).collect();
    let total: usize = payloads.iter().map(|p| cmsg_space(p.len())).sum();
    let mut buffer = control_buffer(total)?;
    let raw_name = name.map(Addr::to_raw);
    // SAFETY: the structure is plain data.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    if let Some((raw, length)) = &raw_name {
        message.msg_name = (&raw const *raw) as *mut c_void;
        message.msg_namelen = *length;
    }
    message.msg_iov = vectors.as_mut_ptr();
    message.msg_iovlen = vectors.len() as _;
    if total > 0 {
        message.msg_control = buffer.as_mut_ptr().cast();
        message.msg_controllen = total as _;
    }
    // SAFETY: the buffer was sized for exactly these headers and their data.
    unsafe {
        let mut header = libc::CMSG_FIRSTHDR(&message);
        for (control, payload) in control.iter().zip(&payloads) {
            if header.is_null() {
                break;
            }
            (*header).cmsg_level = control.level;
            (*header).cmsg_type = control.kind;
            (*header).cmsg_len = libc::CMSG_LEN(payload.len() as u32) as _;
            std::ptr::copy_nonoverlapping(payload.as_ptr(), libc::CMSG_DATA(header), payload.len());
            header = libc::CMSG_NXTHDR(&message, header);
        }
    }
    // SAFETY: the name, parts and control buffer live through the call.
    count(unsafe { libc::sendmsg(fd.as_raw_fd(), &message, flags) })
}

pub fn receive_message(
    fd: BorrowedFd,
    want_name: bool,
    lengths: &[usize],
    control_length: usize,
    flags: i32,
) -> Result<Received> {
    let mut parts = Vec::new();
    for &length in lengths {
        let mut part = Vec::new();
        part.try_reserve_exact(length).map_err(|_| libc::ENOMEM)?;
        part.resize(length, 0u8);
        parts.push(part);
    }
    let mut vectors: Vec<libc::iovec> = parts
        .iter_mut()
        .map(|part| libc::iovec { iov_base: part.as_mut_ptr().cast(), iov_len: part.len() })
        .collect();
    let mut buffer = control_buffer(control_length)?;
    let (mut raw, size) = addr::empty();
    // SAFETY: the structure is plain data.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    if want_name {
        message.msg_name = (&raw mut raw).cast();
        message.msg_namelen = size;
    }
    message.msg_iov = vectors.as_mut_ptr();
    message.msg_iovlen = vectors.len() as _;
    message.msg_control = buffer.as_mut_ptr().cast();
    message.msg_controllen = control_length as _;
    // SAFETY: the name, parts and control buffer have the room that is said.
    let length = count(unsafe { libc::recvmsg(fd.as_raw_fd(), &mut message, flags) })?;

    let mut control = Vec::new();
    // SAFETY: the headers are those the kernel wrote into the buffer.
    unsafe {
        let mut header = libc::CMSG_FIRSTHDR(&message);
        while !header.is_null() {
            let start = libc::CMSG_DATA(header);
            let used = (start as usize) - (header as usize);
            let left = buffer.as_ptr() as usize + control_length - start as usize;
            let size = ((*header).cmsg_len as usize).saturating_sub(used).min(left);
            let bytes = std::slice::from_raw_parts(start, size);
            let (level, kind) = ((*header).cmsg_level, (*header).cmsg_type);
            let data = if level == libc::SOL_SOCKET && kind == libc::SCM_RIGHTS {
                // The kernel made these descriptors for this process.
                let fds = bytes.chunks_exact(4).map(|c| OwnedFd::from_raw_fd(i32::from_ne_bytes([c[0], c[1], c[2], c[3]])));
                ControlData::Descriptors(fds.collect())
            } else {
                ControlData::Bytes(bytes.to_vec())
            };
            control.push(Control { level, kind, data });
            header = libc::CMSG_NXTHDR(&message, header);
        }
    }
    let name = (want_name && message.msg_namelen > 0).then(|| Addr::from_raw(&raw, message.msg_namelen));
    let flags = message.msg_flags;
    Ok(Received { length, name, parts, control, flags })
}
