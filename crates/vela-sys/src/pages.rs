//! Address space reserved at once, with memory behind only the part in use: what Go's
//! runtime does for its heap (`sysReserve`, `sysUnused`, `sysUsed`).

use bytemuck::AnyBitPattern;
use std::io;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut, Range};
use std::ptr::NonNull;

/// A slice that never moves. It starts as zero bytes, and a page of it takes memory once
/// it is written.
pub struct Pages<T: AnyBitPattern> {
    start: NonNull<T>,
    len: usize,
    items: PhantomData<T>,
}

// SAFETY: it owns its mapping, as a `Box<[T]>` owns its memory.
unsafe impl<T: AnyBitPattern + Send> Send for Pages<T> {}
// SAFETY: as above; shared access only reads.
unsafe impl<T: AnyBitPattern + Sync> Sync for Pages<T> {}

impl<T: AnyBitPattern> Default for Pages<T> {
    fn default() -> Self {
        Self { start: NonNull::dangling(), len: 0, items: PhantomData }
    }
}

impl<T: AnyBitPattern> Pages<T> {
    /// Room for `most` items, or as much of it as the system allows, down to `least`.
    pub fn reserve(most: usize, least: usize) -> io::Result<Self> {
        let mut len = most;
        loop {
            match Self::map(len) {
                Err(_) if len / 2 >= least => len /= 2,
                result => return result,
            }
        }
    }

    fn map(len: usize) -> io::Result<Self> {
        let bytes = len.checked_mul(size_of::<T>()).filter(|&bytes| bytes != 0).ok_or(io::ErrorKind::InvalidInput)?;
        let flags = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE;
        // SAFETY: a new private mapping, which replaces none.
        let start = unsafe { libc::mmap(std::ptr::null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0) };
        if start == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        // Page-aligned, which is enough for every type there is here.
        assert!(start.addr().is_multiple_of(align_of::<T>()));
        let start = NonNull::new(start.cast()).ok_or(io::ErrorKind::OutOfMemory)?;
        Ok(Self { start, len, items: PhantomData })
    }

    /// Gives the memory of `range` back to the system. What it holds is lost: call
    /// [Pages::reuse] and write it before reading it again. The range's ends must be page
    /// boundaries; otherwise nothing happens, as when the system refuses.
    pub fn release(&mut self, range: Range<usize>) {
        #[cfg(target_vendor = "apple")]
        self.advise(range, libc::MADV_FREE_REUSABLE);
        #[cfg(not(target_vendor = "apple"))]
        self.advise(range, libc::MADV_DONTNEED);
    }

    /// Tells the system that a released `range` is in use again.
    pub fn reuse(&mut self, range: Range<usize>) {
        #[cfg(target_vendor = "apple")]
        self.advise(range, libc::MADV_FREE_REUSE);
        #[cfg(not(target_vendor = "apple"))]
        let _ = range;
    }

    fn advise(&mut self, range: Range<usize>, advice: libc::c_int) {
        let part = &mut self[range];
        // SAFETY: the range is in this mapping, borrowed for the call. Afterwards it holds
        // its old bytes or zeros, and any bytes are a `T`.
        unsafe { libc::madvise(part.as_mut_ptr().cast(), size_of_val(part), advice) };
    }
}

impl<T: AnyBitPattern> Deref for Pages<T> {
    type Target = [T];

    #[inline(always)]
    fn deref(&self) -> &[T] {
        // SAFETY: the mapping has `len` items, readable from the start, and any bytes are
        // a `T`. Empty: a dangling pointer is fine.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.len) }
    }
}

impl<T: AnyBitPattern> DerefMut for Pages<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as in `deref`, and `self` is borrowed for as long.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.len) }
    }
}

impl<T: AnyBitPattern> Drop for Pages<T> {
    fn drop(&mut self) {
        if self.len != 0 {
            // SAFETY: the mapping `map` made, unmapped once.
            unsafe { libc::munmap(self.start.as_ptr().cast(), self.len * size_of::<T>()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn released_pages_can_be_written_again() {
        let mut pages = Pages::<u64>::reserve(1 << 32, 1 << 20).unwrap();
        assert_eq!(pages[pages.len() - 1], 0);
        pages[..8192].fill(7);
        pages.release(2048..6144);
        pages.reuse(2048..6144);
        pages[2048..6144].fill(9);
        assert_eq!((pages[2047], pages[2048], pages[6143], pages[6144]), (7, 9, 9, 7));
    }

    #[test]
    fn too_much_is_an_error() {
        assert!(Pages::<u64>::reserve(usize::MAX, usize::MAX).is_err());
        assert!(Pages::<u64>::default().is_empty());
    }
}
