//! Libraries of native code, loaded while the program runs.

use crate::embedded::{Entry, inside};
use std::ffi::{CStr, CString, c_void};
use std::io;
use std::path::Path;
use std::ptr::NonNull;

/// A library among the files of the application this executable is, where the system can load it.
///
/// The system checks a file that it has not loaded before, which takes longer than all else at a
/// program's start. So it is kept between runs, by its content, in a folder that only this user can
/// write to; where there is none, it is in one of its own until this is dropped.
pub struct Unpacked {
    file: String,
    /// What goes with this.
    folder: Option<String>,
}

impl Unpacked {
    /// `None`: the system has the file at `path` itself.
    pub fn of(path: &str) -> io::Result<Option<Self>> {
        let path = Path::new(path);
        let Some((tree, inner)) = inside(path) else { return Ok(None) };
        let Some((_, Entry::File(content))) = tree.find(inner, true) else { return Err(io::ErrorKind::NotFound.into()) };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(file) = crate::fs::own_cache().and_then(|caches| kept(&caches.join("libraries"), &name, content).ok()) {
            return Ok(Some(Self { file, folder: None }));
        }
        let folder = crate::fs::mkdtemp(&std::env::temp_dir().join("vela-addon-").to_string_lossy())?;
        let copy = Self { file: format!("{folder}/{name}"), folder: Some(folder) };
        std::fs::write(&copy.file, content)?;
        Ok(Some(copy))
    }

    pub fn file(&self) -> &str {
        &self.file
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Makes `folder` if it is not there. An error when another user could write to it: what is kept
/// there is run.
#[cfg(unix)]
pub fn own_folder(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    let about = std::fs::symlink_metadata(folder)?;
    // SAFETY: it only gives a number.
    let user = unsafe { libc::geteuid() };
    if !about.is_dir() || about.uid() != user || about.mode() & 0o022 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn own_folder(_: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Writes `file`, which is in `folder`, and moves it there whole: another program may be reading it.
pub fn write_whole(folder: &Path, file: &Path, content: &[u8]) -> io::Result<()> {
    let made = crate::fs::mkdtemp(&folder.join("new-").to_string_lossy())?;
    let whole = Path::new(&made).join("whole");
    let done = std::fs::write(&whole, content).and_then(|()| std::fs::rename(&whole, file));
    let _ = std::fs::remove_dir_all(&made);
    done
}

/// The file in `folder` that is `content`, written if it was not there.
#[cfg(unix)]
fn kept(folder: &Path, name: &str, content: &[u8]) -> io::Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    own_folder(folder)?;
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    let file = folder.join(format!("{:016x}-{name}", hasher.finish()));
    let text = file.to_str().ok_or(io::ErrorKind::InvalidFilename)?.to_owned();
    // The name says where to look, and not what is there.
    if std::fs::read(&file).is_ok_and(|there| there == content) {
        return Ok(text);
    }
    write_whole(folder, &file, content).map(|()| text)
}

#[cfg(not(unix))]
fn kept(_: &Path, _: &str, _: &[u8]) -> io::Result<String> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Where `name` is in the executable, or in a library that the process has loaded for all to see.
pub fn in_process(name: &str) -> Option<NonNull<c_void>> {
    let name = CString::new(name).ok()?;
    // SAFETY: a handle the system defines and a NUL-terminated name.
    NonNull::new(unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) })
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
