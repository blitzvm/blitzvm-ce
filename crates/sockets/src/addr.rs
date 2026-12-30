//! Socket addresses as values.

use std::os::raw::c_char;

#[derive(Clone, Debug)]
pub enum Addr {
    V4 { ip: [u8; 4], port: u16 },
    V6 { ip: [u8; 16], port: u16, flow: u32, scope: u32 },
    /// The bytes of the path; an abstract name starts with a zero.
    Unix(Vec<u8>),
    Packet { index: u32 },
    /// An address of another family, or none at all (family 0).
    Other(u16),
}

pub(crate) fn empty() -> (libc::sockaddr_storage, libc::socklen_t) {
    // SAFETY: the structure is plain data.
    (unsafe { std::mem::zeroed() }, size_of::<libc::sockaddr_storage>() as libc::socklen_t)
}

/// Puts the address of one family into the storage.
fn store<T>(value: T, length: usize) -> (libc::sockaddr_storage, libc::socklen_t) {
    let (mut storage, _) = empty();
    const { assert!(size_of::<T>() <= size_of::<libc::sockaddr_storage>()) };
    // SAFETY: the storage is large and aligned enough for any address.
    unsafe { (&raw mut storage).cast::<T>().write(value) };
    (storage, length as libc::socklen_t)
}

/// Reads the address of one family out of the storage.
fn view<T>(storage: &libc::sockaddr_storage) -> &T {
    const { assert!(size_of::<T>() <= size_of::<libc::sockaddr_storage>()) };
    // SAFETY: the storage is large and aligned enough, and every bit pattern
    // of an address structure is a value of it.
    unsafe { &*(&raw const *storage).cast::<T>() }
}

impl Addr {
    /// The bytes of the whole `sockaddr_storage`, as some options take it.
    pub fn storage_bytes(&self) -> Vec<u8> {
        let (raw, _) = self.to_raw();
        // SAFETY: the structure was zeroed before it was filled.
        unsafe { std::slice::from_raw_parts((&raw const raw).cast::<u8>(), size_of_val(&raw)) }.to_vec()
    }

    /// The family the address is of.
    pub fn family(&self) -> i32 {
        match self {
            Addr::V4 { .. } => libc::AF_INET,
            Addr::V6 { .. } => libc::AF_INET6,
            Addr::Unix(_) => libc::AF_UNIX,
            Addr::Packet { .. } => libc::AF_PACKET,
            Addr::Other(family) => i32::from(*family),
        }
    }

    pub(crate) fn to_raw(&self) -> (libc::sockaddr_storage, libc::socklen_t) {
        match self {
            Addr::V4 { ip, port } => {
                // SAFETY: the structure is plain data.
                let mut raw: libc::sockaddr_in = unsafe { std::mem::zeroed() };
                raw.sin_family = libc::AF_INET as _;
                raw.sin_port = port.to_be();
                raw.sin_addr.s_addr = u32::from_ne_bytes(*ip);
                store(raw, size_of::<libc::sockaddr_in>())
            }
            Addr::V6 { ip, port, flow, scope } => {
                // SAFETY: the structure is plain data.
                let mut raw: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
                raw.sin6_family = libc::AF_INET6 as _;
                raw.sin6_port = port.to_be();
                raw.sin6_flowinfo = *flow;
                raw.sin6_addr.s6_addr = *ip;
                raw.sin6_scope_id = *scope;
                store(raw, size_of::<libc::sockaddr_in6>())
            }
            Addr::Unix(path) => {
                // SAFETY: the structure is plain data.
                let mut raw: libc::sockaddr_un = unsafe { std::mem::zeroed() };
                raw.sun_family = libc::AF_UNIX as _;
                let length = path.len().min(raw.sun_path.len());
                for (to, &from) in raw.sun_path.iter_mut().zip(path) {
                    *to = from as c_char;
                }
                store(raw, std::mem::offset_of!(libc::sockaddr_un, sun_path) + length)
            }
            Addr::Packet { index } => {
                // SAFETY: the structure is plain data.
                let mut raw: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
                raw.sll_family = libc::AF_PACKET as _;
                raw.sll_ifindex = *index as i32;
                store(raw, size_of::<libc::sockaddr_ll>())
            }
            Addr::Other(family) => {
                let (mut storage, _) = empty();
                storage.ss_family = *family;
                (storage, size_of::<libc::sockaddr>() as libc::socklen_t)
            }
        }
    }

    pub(crate) fn from_raw(raw: &libc::sockaddr_storage, length: libc::socklen_t) -> Addr {
        if (length as usize) < size_of::<libc::sa_family_t>() {
            return Addr::Other(0);
        }
        match i32::from(raw.ss_family) {
            libc::AF_INET => {
                let raw = view::<libc::sockaddr_in>(raw);
                Addr::V4 { ip: raw.sin_addr.s_addr.to_ne_bytes(), port: u16::from_be(raw.sin_port) }
            }
            libc::AF_INET6 => {
                let raw = view::<libc::sockaddr_in6>(raw);
                Addr::V6 {
                    ip: raw.sin6_addr.s6_addr,
                    port: u16::from_be(raw.sin6_port),
                    flow: raw.sin6_flowinfo,
                    scope: raw.sin6_scope_id,
                }
            }
            libc::AF_UNIX => {
                let start = std::mem::offset_of!(libc::sockaddr_un, sun_path);
                let raw = view::<libc::sockaddr_un>(raw);
                let length = (length as usize).saturating_sub(start).min(raw.sun_path.len());
                Addr::Unix(raw.sun_path[..length].iter().map(|&b| b as u8).collect())
            }
            libc::AF_PACKET => Addr::Packet { index: view::<libc::sockaddr_ll>(raw).sll_ifindex as u32 },
            _ => Addr::Other(raw.ss_family),
        }
    }
}
