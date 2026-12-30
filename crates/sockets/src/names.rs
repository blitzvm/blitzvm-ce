//! Host names, addresses and network interfaces.

use crate::{errno, Addr, Result};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};

unsafe extern "C" {
    fn inet_pton(family: c_int, text: *const c_char, out: *mut u8) -> c_int;
}

fn parse<const N: usize>(family: i32, text: &[u8]) -> Option<[u8; N]> {
    let text = CString::new(text).ok()?;
    let mut out = [0u8; N];
    // SAFETY: the buffer has the size the family needs (4 or 16).
    (unsafe { inet_pton(family, text.as_ptr(), out.as_mut_ptr()) } == 1).then_some(out)
}

/// An address written as dotted numbers.
pub fn parse_ip4(text: &[u8]) -> Option<[u8; 4]> {
    parse(libc::AF_INET, text)
}

pub fn parse_ip6(text: &[u8]) -> Option<[u8; 16]> {
    parse(libc::AF_INET6, text)
}

/// One answer of `getaddrinfo`.
#[derive(Clone)]
pub struct AddressInfo {
    pub flags: i32,
    pub family: i32,
    pub socktype: i32,
    pub protocol: i32,
    pub address: Addr,
    pub canonical_name: Option<Vec<u8>>,
}

/// `getaddrinfo`; the error is its `EAI_*` code.
pub fn resolve(
    host: &[u8],
    service: Option<&[u8]>,
    flags: i32,
    family: i32,
    socktype: i32,
    protocol: i32,
) -> std::result::Result<Vec<AddressInfo>, i32> {
    let host = CString::new(host).map_err(|_| libc::EAI_NONAME)?;
    let service = service.map(CString::new).transpose().map_err(|_| libc::EAI_NONAME)?;
    // SAFETY: the structure is plain data.
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_flags = flags;
    hints.ai_family = family;
    hints.ai_socktype = socktype;
    hints.ai_protocol = protocol;
    let mut list = std::ptr::null_mut();
    let service = service.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
    // SAFETY: the strings and hints live through the call.
    let code = unsafe { libc::getaddrinfo(host.as_ptr(), service, &hints, &mut list) };
    if code != 0 {
        return Err(code);
    }
    let mut out = Vec::new();
    let mut at = list;
    while !at.is_null() {
        // SAFETY: the list is the one `getaddrinfo` made and is not yet freed.
        let info = unsafe { &*at };
        let (mut raw, _) = crate::addr::empty();
        let length = (info.ai_addrlen as usize).min(size_of::<libc::sockaddr_storage>());
        // SAFETY: `ai_addr` holds `ai_addrlen` bytes.
        unsafe { std::ptr::copy_nonoverlapping(info.ai_addr.cast::<u8>(), (&raw mut raw).cast::<u8>(), length) };
        // SAFETY: the name, if any, ends in a zero.
        let name = (!info.ai_canonname.is_null())
            .then(|| unsafe { CStr::from_ptr(info.ai_canonname) }.to_bytes().to_vec());
        out.push(AddressInfo {
            flags: info.ai_flags,
            family: info.ai_family,
            socktype: info.ai_socktype,
            protocol: info.ai_protocol,
            address: Addr::from_raw(&raw, length as libc::socklen_t),
            canonical_name: name,
        });
        at = info.ai_next;
    }
    // SAFETY: the list is freed once.
    unsafe { libc::freeaddrinfo(list) };
    Ok(out)
}

pub fn interface_index(name: &[u8]) -> Option<u32> {
    let name = CString::new(name).ok()?;
    // SAFETY: the name ends in a zero.
    let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
    (index != 0).then_some(index)
}

pub fn interface_name(index: u32) -> Result<Vec<u8>> {
    let mut name = [0 as c_char; libc::IF_NAMESIZE];
    // SAFETY: the buffer has the size the call needs.
    if unsafe { libc::if_indextoname(index, name.as_mut_ptr()) }.is_null() {
        return Err(errno());
    }
    // SAFETY: the call ended the name with a zero.
    Ok(unsafe { CStr::from_ptr(name.as_ptr()) }.to_bytes().to_vec())
}

/// The IPv4 addresses of the interfaces.
fn interface_addresses() -> Result<Vec<(Vec<u8>, [u8; 4])>> {
    let mut list = std::ptr::null_mut();
    // SAFETY: the call writes the list's head.
    crate::check(unsafe { libc::getifaddrs(&mut list) })?;
    let mut out = Vec::new();
    let mut at = list;
    while !at.is_null() {
        // SAFETY: an entry of the list, not yet freed.
        let entry = unsafe { &*at };
        // SAFETY: the address, if any, starts with its family.
        if !entry.ifa_addr.is_null() && i32::from(unsafe { (*entry.ifa_addr).sa_family }) == libc::AF_INET {
            // SAFETY: an address of this family is a `sockaddr_in`.
            let address = unsafe { &*entry.ifa_addr.cast::<libc::sockaddr_in>() };
            // SAFETY: the name ends in a zero.
            let name = unsafe { CStr::from_ptr(entry.ifa_name) }.to_bytes().to_vec();
            out.push((name, address.sin_addr.s_addr.to_ne_bytes()));
        }
        at = entry.ifa_next;
    }
    // SAFETY: the list is freed once.
    unsafe { libc::freeifaddrs(list) };
    Ok(out)
}

/// The IPv4 address of the interface with this name.
pub fn interface_address(name: &[u8]) -> Result<Option<[u8; 4]>> {
    Ok(interface_addresses()?.into_iter().find(|(of, _)| of == name).map(|(_, address)| address))
}

/// The index of the interface that has this IPv4 address.
pub fn interface_of_address(address: [u8; 4]) -> Result<Option<u32>> {
    let found = interface_addresses()?.into_iter().find(|(_, of)| *of == address);
    Ok(found.and_then(|(name, _)| interface_index(&name)))
}
