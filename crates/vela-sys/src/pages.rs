//! Address space reserved at once, with memory behind only the part in use: what Go's
//! runtime does for its heap (`sysReserve`, `sysUnused`, `sysUsed`).

#[cfg(not(target_family = "wasm"))]
pub use mapped::Pages;
#[cfg(target_family = "wasm")]
pub use owned::Pages;

/// The most items to reserve room for: what a `u32` can index.
pub const MOST: usize = if usize::BITS > 32 { u32::MAX as usize + 1 } else { usize::MAX };

#[cfg(not(target_family = "wasm"))]
mod mapped {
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
        /// Where the address of the items is, for code that reads them. It is set once, by
        /// [Pages::reserve].
        pub const START: usize = std::mem::offset_of!(Self, start);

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

        /// Makes room for `len` items, when what was reserved is not all there can be. Here it
        /// is: whether `len` is within it.
        #[inline]
        pub fn grow(&mut self, len: usize) -> bool {
            len <= self.len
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
}

/// WebAssembly's memory cannot be reserved without being used: here it is a `Vec`, which
/// moves when it grows.
#[cfg(target_family = "wasm")]
mod owned {
    use bytemuck::AnyBitPattern;
    use std::io;
    use std::ops::{Deref, DerefMut, Range};

    /// The least items there is room for.
    const LEAST: usize = 1 << 10;

    pub struct Pages<T: AnyBitPattern>(Vec<T>);

    impl<T: AnyBitPattern> Default for Pages<T> {
        fn default() -> Self {
            Self(Vec::new())
        }
    }

    impl<T: AnyBitPattern> Pages<T> {
        /// As on other systems; no code is made that reads them here.
        pub const START: usize = 0;

        /// Room for a few items: [Pages::grow] makes more.
        pub fn reserve(_most: usize, _least: usize) -> io::Result<Self> {
            let mut pages = Self::default();
            if pages.grow(LEAST) { Ok(pages) } else { Err(io::ErrorKind::OutOfMemory.into()) }
        }

        /// Makes room for `len` items at least: false when there is no memory for them.
        #[cold]
        pub fn grow(&mut self, len: usize) -> bool {
            let have = self.0.len();
            if len <= have {
                return true;
            }
            // Half as much again, so that growing costs little; just enough if that is too much.
            for len in [len.max(have + have / 2), len] {
                if self.0.try_reserve_exact(len - have).is_ok() {
                    self.0.resize(len, T::zeroed());
                    return true;
                }
            }
            false
        }

        /// A module's memory never shrinks: there is nothing to give back.
        pub fn release(&mut self, _range: Range<usize>) {}

        pub fn reuse(&mut self, _range: Range<usize>) {}
    }

    impl<T: AnyBitPattern> Deref for Pages<T> {
        type Target = [T];

        #[inline(always)]
        fn deref(&self) -> &[T] {
            &self.0
        }
    }

    impl<T: AnyBitPattern> DerefMut for Pages<T> {
        #[inline(always)]
        fn deref_mut(&mut self) -> &mut [T] {
            &mut self.0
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
