//! Bytes with more than one owner: a WebAssembly memory that an `ArrayBuffer` shows, or
//! memory an addon keeps.

use std::any::Any;
use std::ptr::NonNull;
use std::sync::Arc;

/// A view of bytes that `owner` keeps in place.
pub struct Region {
    start: NonNull<u8>,
    len: usize,
    owner: Arc<dyn Any + Send + Sync>,
}

impl Region {
    /// `None` when `start` is null. It may have any alignment, as what an addon gives.
    ///
    /// # Safety
    ///
    /// The `len` bytes at `start` are initialized, readable and writable for as long as
    /// `owner` lives. Whoever else uses them does so only while no slice of this region
    /// is borrowed: a program and the WebAssembly code or addon it calls take turns.
    pub unsafe fn new(start: *mut u8, len: usize, owner: Arc<dyn Any + Send + Sync>) -> Option<Self> {
        let start = NonNull::new(start)?;
        Some(Self { start, len, owner })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Who keeps the bytes in place, if that is a `T`.
    pub fn owner<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.owner.clone().downcast().ok()
    }

    #[inline]
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `new`'s contract.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.len) }
    }

    #[inline]
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: `new`'s contract.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.len) }
    }
}

#[cfg(not(target_family = "wasm"))]
pub use growable::Growable;

#[cfg(not(target_family = "wasm"))]
mod growable {
    use super::Region;
    use std::io;
    use std::ptr::NonNull;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Address space for bytes that grow in place. What is past the length cannot be touched,
    /// so code that checks no bounds faults there.
    pub struct Growable {
        start: NonNull<u8>,
        reserved: usize,
        most: usize,
        len: AtomicUsize,
    }

    // SAFETY: it owns its mapping, and only hands out its address.
    unsafe impl Send for Growable {}
    // SAFETY: as above; the length is atomic, and growing twice at once is harmless.
    unsafe impl Sync for Growable {}

    impl Growable {
        /// `len` zero bytes that can grow to `most`, then `guard` bytes that never can be used.
        pub fn new(len: usize, most: usize, guard: usize) -> io::Result<Self> {
            let most = most.max(len);
            let reserved = most.checked_add(guard).filter(|&all| all != 0).ok_or(io::ErrorKind::InvalidInput)?;
            let flags = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE;
            // SAFETY: a new private mapping, which replaces none.
            let start = unsafe { libc::mmap(std::ptr::null_mut(), reserved, libc::PROT_NONE, flags, -1, 0) };
            if start == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            let start = NonNull::new(start.cast()).ok_or(io::ErrorKind::OutOfMemory)?;
            let bytes = Self { start, reserved, most, len: AtomicUsize::new(0) };
            bytes.grow(len)?;
            Ok(bytes)
        }

        /// Makes the first `len` bytes usable; the new ones are zero. It never shrinks.
        pub fn grow(&self, len: usize) -> io::Result<()> {
            if len > self.most {
                return Err(io::ErrorKind::OutOfMemory.into());
            }
            if len > self.len() {
                // SAFETY: within this mapping. The system rounds the end up to a page.
                let done = unsafe { libc::mprotect(self.start.as_ptr().cast(), len, libc::PROT_READ | libc::PROT_WRITE) };
                if done != 0 {
                    return Err(io::Error::last_os_error());
                }
                self.len.fetch_max(len, Ordering::AcqRel);
            }
            Ok(())
        }

        pub fn len(&self) -> usize {
            self.len.load(Ordering::Acquire)
        }

        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }

        /// The most bytes it can grow to.
        pub fn most(&self) -> usize {
            self.most
        }

        pub fn as_ptr(&self) -> *mut u8 {
            self.start.as_ptr()
        }

        /// The bytes usable now, as a region that keeps the mapping.
        ///
        /// # Safety
        ///
        /// As for [Region::new]: the region's holder and everyone else take turns.
        pub unsafe fn region(self: &Arc<Self>) -> Option<Region> {
            // SAFETY: the mapping holds `len` bytes, which `self` keeps; the rest is the caller's.
            unsafe { Region::new(self.as_ptr(), self.len(), self.clone()) }
        }
    }

    impl Drop for Growable {
        fn drop(&mut self) {
            // SAFETY: the mapping `new` made, unmapped once.
            unsafe { libc::munmap(self.start.as_ptr().cast(), self.reserved) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_outlives_its_memory_and_sees_its_writes() {
        let memory = Arc::new(Growable::new(1 << 16, 1 << 20, 1 << 16).unwrap());
        // SAFETY: only this test uses the bytes, one slice at a time.
        let (mut first, second) = unsafe { (memory.region().unwrap(), memory.region().unwrap()) };
        first.bytes_mut()[7] = 9;
        assert_eq!((second.bytes()[7], second.len()), (9, 1 << 16));
        drop(memory);
        assert_eq!(first.bytes()[7], 9);
    }

    #[test]
    fn it_grows_in_place_and_not_past_its_most() {
        let memory = Arc::new(Growable::new(0, 1 << 20, 0).unwrap());
        assert!(memory.is_empty());
        let start = memory.as_ptr();
        memory.grow(1 << 20).unwrap();
        // SAFETY: as above.
        let region = unsafe { memory.region().unwrap() };
        assert_eq!((memory.as_ptr(), region.bytes()[(1 << 20) - 1]), (start, 0));
        assert!(memory.grow((1 << 20) + 1).is_err());
        memory.grow(1).unwrap();
        assert_eq!(memory.len(), 1 << 20);
    }

    #[test]
    fn a_region_is_somewhere() {
        let words = Arc::new([0u64; 2]);
        let start = words.as_ptr().cast::<u8>().cast_mut();
        // SAFETY: the bytes are never read.
        unsafe {
            assert_eq!(Region::new(start.wrapping_add(1), 1, words.clone()).map(|region| region.len()), Some(1));
            assert!(Region::new(std::ptr::null_mut(), 0, words).is_none());
        }
    }
}
