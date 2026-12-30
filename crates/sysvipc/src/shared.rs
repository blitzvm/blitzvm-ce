//! Shared memory segments.

use super::{Result, check, errno};

/// An existing segment of the key, or a new one, as `flags` say.
pub fn get(key: i32, size: usize, flags: i32) -> Result<i32> {
    // SAFETY: the kernel checks all three numbers.
    check(unsafe { libc::shmget(key, size, flags) })
}

pub fn size(id: i32) -> Result<usize> {
    // SAFETY: the structure is plain data that the call fills.
    let mut state: libc::shmid_ds = unsafe { std::mem::zeroed() };
    // SAFETY: the pointer is valid for the call.
    check(unsafe { libc::shmctl(id, libc::IPC_STAT, &mut state) })?;
    Ok(state.shm_segsz)
}

/// Marks the segment to go when its last user lets go of it.
pub fn remove(id: i32) -> Result<()> {
    // SAFETY: `IPC_RMID` takes no structure.
    check(unsafe { libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut()) }).map(drop)
}

/// A segment mapped into this process. Other processes write to it at any
/// time, so its bytes are only ever copied in and out.
pub struct Segment {
    address: *mut u8,
    size: usize,
    read_only: bool,
}

impl Segment {
    pub fn attach(id: i32, read_only: bool) -> Result<Segment> {
        let size = size(id)?;
        let flags = if read_only { libc::SHM_RDONLY } else { 0 };
        // SAFETY: the kernel chooses an unused address.
        let address = unsafe { libc::shmat(id, std::ptr::null(), flags) };
        if address as isize == -1 {
            return Err(errno());
        }
        Ok(Segment { address: address.cast(), size, read_only })
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    fn holds(&self, offset: usize, length: usize) -> bool {
        offset.checked_add(length).is_some_and(|end| end <= self.size)
    }

    /// A copy of the bytes, or none of them if they are not all inside.
    pub fn read(&self, offset: usize, length: usize) -> Option<Vec<u8>> {
        if !self.holds(offset, length) {
            return None;
        }
        let mut out = vec![0; length];
        // SAFETY: the range lies in the mapping, and `out` is that long.
        unsafe { std::ptr::copy(self.address.add(offset), out.as_mut_ptr(), length) };
        Some(out)
    }

    /// Writes the bytes, or nothing if they would not all fit.
    pub fn write(&self, offset: usize, data: &[u8]) -> bool {
        if self.read_only || !self.holds(offset, data.len()) {
            return false;
        }
        // SAFETY: the range lies in the writable mapping.
        unsafe { std::ptr::copy(data.as_ptr(), self.address.add(offset), data.len()) };
        true
    }

    /// Moves bytes inside the segment.
    pub fn copy_within(&self, from: usize, to: usize, length: usize) -> bool {
        if self.read_only || !self.holds(from, length) || !self.holds(to, length) {
            return false;
        }
        // SAFETY: both ranges lie in the mapping; `copy` allows overlap.
        unsafe { std::ptr::copy(self.address.add(from), self.address.add(to), length) };
        true
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        // SAFETY: the address came from `shmat` and is detached once.
        unsafe { libc::shmdt(self.address.cast()) };
    }
}
