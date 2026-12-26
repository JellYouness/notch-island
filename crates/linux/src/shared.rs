//! Pixels that the display reads directly out of our memory.

use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, ftruncate, memfd_create};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::ptr::null_mut;

pub struct Shared {
    file: OwnedFd,
    start: *mut u32,
    /// In pixels.
    length: usize,
}

impl Shared {
    pub fn new(length: usize) -> rustix::io::Result<Self> {
        let length = length.max(1);
        let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let file = memfd_create("jazeera-notch", flags)?;
        ftruncate(&file, length as u64 * 4)?;
        // So the display need not fear that the memory goes away under it.
        let _ = fcntl_add_seals(&file, SealFlags::SHRINK);
        let access = ProtFlags::READ | ProtFlags::WRITE;
        // SAFETY: a new mapping of a file that is as long as this and cannot shrink.
        let start = unsafe { mmap(null_mut(), length * 4, access, MapFlags::SHARED, &file, 0)? };
        Ok(Self {
            file,
            start: start.cast(),
            length,
        })
    }

    pub fn length(&self) -> usize {
        self.length
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: mapped for this long, and lent out only once at a time. The display
        // only reads it, and only after it was told to.
        unsafe { std::slice::from_raw_parts_mut(self.start, self.length) }
    }

    /// Whether a sheet of this many pixels fits, without wasting much.
    pub fn suits(&self, pixels: usize) -> bool {
        pixels <= self.length && self.length <= pixels * 2 + 4096
    }
}

impl AsFd for Shared {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: undoes the mapping made above. Nothing borrows it any more.
        unsafe {
            let _ = munmap(self.start.cast(), self.length * 4);
        }
    }
}
