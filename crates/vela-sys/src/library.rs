//! Libraries of native code, loaded while the program runs.

use crate::embedded::{Entry, inside};
use std::ffi::{CStr, CString, c_void};
use std::io;
use std::path::Path;
use std::ptr::NonNull;

/// A library among the files of the application this executable is, where the system can load it: in
/// a folder of its own that only this user can write to, until this is dropped.
pub struct Unpacked {
    folder: String,
    file: String,
}

impl Unpacked {
    /// `None`: the system has the file at `path` itself.
    pub fn of(path: &str) -> io::Result<Option<Self>> {
        let path = Path::new(path);
        let Some((tree, inner)) = inside(path) else { return Ok(None) };
        let Some((_, Entry::File(content))) = tree.find(inner, true) else { return Err(io::ErrorKind::NotFound.into()) };
        let folder = crate::fs::mkdtemp(&std::env::temp_dir().join("vela-addon-").to_string_lossy())?;
        let copy = Self { file: format!("{folder}/{}", path.file_name().unwrap_or_default().to_string_lossy()), folder };
        std::fs::write(&copy.file, content)?;
        Ok(Some(copy))
    }

    pub fn file(&self) -> &str {
        &self.file
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A loaded library. It stays loaded, as threads of its own may run its code.
#[derive(Clone, Copy)]
pub struct Library(NonNull<c_void>);

impl Library {
    /// Loads the library at `path`, all that it needs found now, or says why the system does not.
    ///
    /// # Safety
    ///
    /// Loading runs the library's constructors.
    pub unsafe fn open(path: &str) -> Result<Self, String> {
        let copy = Unpacked::of(path).map_err(|error| format!("cannot unpack {path}: {error}"))?;
        let name = CString::new(copy.as_ref().map_or(path, Unpacked::file)).map_err(|_| format!("invalid path: {path}"))?;
        // SAFETY: a NUL-terminated path; what loading runs is the caller's to answer for.
        let library = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        NonNull::new(library).map(Self).ok_or_else(|| {
            // SAFETY: it describes the failure just now, as a C string, or is null.
            let why = unsafe {
                let message = libc::dlerror();
                (!message.is_null()).then(|| CStr::from_ptr(message).to_string_lossy().into_owned())
            };
            why.unwrap_or_else(|| format!("cannot open {path}"))
        })
    }

    /// Where the function or variable `name` is.
    pub fn symbol(self, name: &str) -> Option<NonNull<c_void>> {
        let name = CString::new(name).ok()?;
        // SAFETY: a library that stays loaded and a NUL-terminated name.
        NonNull::new(unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) })
    }
}
