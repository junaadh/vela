//! The files a compile reads. A host may refuse some, as Node's permission model does.

use std::io;
use std::path::Path;
use std::sync::OnceLock;

/// Whether the program may read a file. One for the process, as what it guards is.
static GUARD: OnceLock<fn(&Path) -> bool> = OnceLock::new();

/// From now on only files `may_read` allows are read. The first guard stays.
pub fn guard_files(may_read: fn(&Path) -> bool) {
    let _ = GUARD.set(may_read);
}

pub(crate) fn guarded() -> bool {
    GUARD.get().is_some()
}

pub(crate) fn may_read(path: &Path) -> bool {
    GUARD.get().is_none_or(|guard| guard(path))
}

pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    if !may_read(path) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    std::fs::read(path)
}

/// The text of a file, unless the program may not read it.
pub fn read_to_string(path: &Path) -> io::Result<String> {
    if !may_read(path) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    std::fs::read_to_string(path)
}
