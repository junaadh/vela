//! Memory with machine code: written once, then only run.

use std::io;
use std::ptr::NonNull;

/// A piece of machine code. It is never writable and executable at the same time.
pub struct Executable {
    start: NonNull<u8>,
    len: usize,
}

// SAFETY: it owns its mapping, which nothing writes after `new`.
unsafe impl Send for Executable {}
// SAFETY: as above.
unsafe impl Sync for Executable {}

impl Executable {
    /// `code` where it can run. An error where the system allows no such memory.
    #[cfg(unix)]
    pub fn new(code: &[u8]) -> io::Result<Self> {
        if code.is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let flags = libc::MAP_PRIVATE | libc::MAP_ANON;
        // SAFETY: a new private mapping, which replaces none.
        let start = unsafe { libc::mmap(std::ptr::null_mut(), code.len(), libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0) };
        if start == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let start = NonNull::new(start.cast::<u8>()).ok_or(io::ErrorKind::OutOfMemory)?;
        let made = Self { start, len: code.len() };
        // SAFETY: the mapping is new, has room for `code`, and is writable until the `mprotect`.
        let done = unsafe {
            start.as_ptr().copy_from_nonoverlapping(code.as_ptr(), code.len());
            libc::mprotect(start.as_ptr().cast(), code.len(), libc::PROT_READ | libc::PROT_EXEC)
        };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        made.synchronize();
        Ok(made)
    }

    #[cfg(not(unix))]
    pub fn new(_code: &[u8]) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Has the processor read the instructions anew, where it does not see writes by itself.
    #[cfg(unix)]
    fn synchronize(&self) {
        #[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
        {
            unsafe extern "C" {
                fn sys_icache_invalidate(start: *mut libc::c_void, len: usize);
            }
            // SAFETY: the range is this mapping.
            unsafe { sys_icache_invalidate(self.start.as_ptr().cast(), self.len) };
        }
        #[cfg(all(target_arch = "aarch64", not(target_vendor = "apple")))]
        {
            unsafe extern "C" {
                fn __clear_cache(start: *mut libc::c_char, end: *mut libc::c_char);
            }
            let start = self.start.as_ptr();
            // SAFETY: as above.
            unsafe { __clear_cache(start.cast(), start.add(self.len).cast()) };
        }
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.start.as_ptr()
    }
}

impl Drop for Executable {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: the mapping `new` made, unmapped once.
        unsafe {
            libc::munmap(self.start.as_ptr().cast(), self.len)
        };
    }
}
