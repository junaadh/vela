//! The files a compile reads: the system's, and those of the application this executable is (see
//! [vela_sys::embedded]). A host may refuse some, as Node's permission model does.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

thread_local! {
    /// What was there of all that was looked for, while [seen] asks.
    static SEEN: RefCell<Option<BTreeSet<PathBuf>>> = const { RefCell::new(None) };
    /// What is read in place of files, by their paths without links.
    static STAND_INS: RefCell<BTreeMap<PathBuf, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// Runs `look`: what it makes, and the system's files and folders that it found.
pub(crate) fn seen<T>(look: impl FnOnce() -> T) -> (T, BTreeSet<PathBuf>) {
    let outer = SEEN.replace(Some(BTreeSet::new()));
    let made = look();
    (made, SEEN.replace(outer).unwrap_or_default())
}

fn see(path: &Path) {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen
            && !seen.contains(path)
        {
            seen.insert(path.to_owned());
        }
    });
}

/// From now on this thread reads `text` for the file `path`, which is there: a build puts what calls a
/// library's machine code in place of its TypeScript.
pub fn stand_in(path: PathBuf, text: String) {
    STAND_INS.with_borrow_mut(|all| all.insert(path, text));
}

/// What stands in for the file `path`.
pub fn stands_in(path: &Path) -> Option<String> {
    STAND_INS.with_borrow(|all| all.get(path).cloned())
}

/// Whether the program may read a file. One for the process, as what it guards is.
static GUARD: OnceLock<fn(&Path) -> bool> = OnceLock::new();

/// From now on only files `may_read` allows are read. The first guard stays.
pub fn guard_files(may_read: fn(&Path) -> bool) {
    let _ = GUARD.set(may_read);
}

pub(crate) fn guarded() -> bool {
    GUARD.get().is_some()
}

/// The application's own files are always its to read.
pub(crate) fn may_read(path: &Path) -> bool {
    GUARD.get().is_none_or(|guard| own::is_inside(path) || guard(path))
}

pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    if !may_read(path) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    match own::read(path) {
        Some(found) => found.map(<[u8]>::to_vec),
        None => match stands_in(path) {
            Some(text) => Ok(text.into_bytes()),
            None => std::fs::read(path),
        }
        .inspect(|_| see(path)),
    }
}

/// The text of a file, unless the program may not read it.
pub fn read_to_string(path: &Path) -> io::Result<String> {
    if !may_read(path) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    match own::read(path) {
        Some(found) => std::str::from_utf8(found?).map(str::to_owned).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        None => stands_in(path).map_or_else(|| std::fs::read_to_string(path), Ok).inspect(|_| see(path)),
    }
}

pub(crate) fn is_file(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    own::kind(path).unwrap_or_else(|| kind(path)) == Some(Kind::File)
}

pub(crate) fn is_dir(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    own::kind(path).unwrap_or_else(|| kind(path)) == Some(Kind::Folder)
}

/// The folder `path` is in. The application's own files are in none: what is looked for further and
/// further up is not looked for in the system.
pub(crate) fn above(path: &Path) -> Option<&Path> {
    path.parent().filter(|_| !own::is_root(path))
}

/// `path` and all folders [above] it.
pub(crate) fn ancestors(path: &Path) -> impl Iterator<Item = &Path> {
    std::iter::successors(Some(path), |path| above(path))
}

/// How many bytes a file has.
pub(crate) fn length(path: &Path) -> io::Result<usize> {
    match own::read(path) {
        Some(found) => found.map(<[u8]>::len),
        None => match stands_in(path) {
            Some(text) => Ok(text.len()),
            None => Ok(path.metadata()?.len() as usize),
        },
    }
}

/// `path` without links, `.` and `..`.
pub(crate) fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    real(path).unwrap_or_else(|| path.canonicalize())
}

/// [canonicalize] of one of the application's own files; `None` for the system's.
pub(crate) fn real(path: &Path) -> Option<io::Result<PathBuf>> {
    own::real(path)
}

/// What is in a folder, by name, and whether each is a folder.
pub(crate) fn list(folder: &Path) -> io::Result<Vec<(String, bool)>> {
    if let Some(names) = own::list(folder) {
        return Ok(names?.iter().map(|name| (name.to_string(), is_dir(folder.join(name)))).collect());
    }
    let entries = std::fs::read_dir(folder)?.flatten();
    let mut found: Vec<_> = entries.map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path().is_dir())).collect();
    found.sort();
    Ok(found)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Folder,
}

fn kind(path: &Path) -> Option<Kind> {
    let kind = path.metadata().ok()?.file_type();
    see(path);
    if kind.is_file() {
        Some(Kind::File)
    } else {
        kind.is_dir().then_some(Kind::Folder)
    }
}

/// The application's own files. The outer `None` of each: the path is not theirs.
#[cfg(not(target_family = "wasm"))]
mod own {
    use super::Kind;
    use std::io;
    use std::path::{Path, PathBuf};
    use vela_sys::embedded::{Entry, ROOT, inside};

    fn find(path: &Path) -> Option<io::Result<(String, Entry<'static>)>> {
        let (tree, path) = inside(path)?;
        Some(tree.find(path, true).ok_or_else(|| io::ErrorKind::NotFound.into()))
    }

    pub fn is_inside(path: &Path) -> bool {
        inside(path).is_some()
    }

    pub fn is_root(path: &Path) -> bool {
        inside(path).is_some_and(|(_, path)| path.as_os_str().is_empty())
    }

    pub fn kind(path: &Path) -> Option<Option<Kind>> {
        Some(match find(path)? {
            Ok((_, Entry::File(_))) => Some(Kind::File),
            Ok((_, Entry::Folder(_))) => Some(Kind::Folder),
            _ => None,
        })
    }

    pub fn read(path: &Path) -> Option<io::Result<&'static [u8]>> {
        Some(find(path)?.and_then(|(_, entry)| match entry {
            Entry::File(content) => Ok(content),
            _ => Err(io::ErrorKind::IsADirectory.into()),
        }))
    }

    pub fn real(path: &Path) -> Option<io::Result<PathBuf>> {
        Some(find(path)?.map(|(path, _)| if path.is_empty() { ROOT.into() } else { Path::new(ROOT).join(path) }))
    }

    pub fn list(path: &Path) -> Option<io::Result<&'static [&'static str]>> {
        Some(find(path)?.and_then(|(_, entry)| match entry {
            Entry::Folder(names) => Ok(names),
            _ => Err(io::ErrorKind::NotADirectory.into()),
        }))
    }
}

#[cfg(target_family = "wasm")]
mod own {
    use super::Kind;
    use std::io;
    use std::path::{Path, PathBuf};

    pub fn is_inside(_: &Path) -> bool {
        false
    }

    pub fn is_root(_: &Path) -> bool {
        false
    }

    pub fn kind(_: &Path) -> Option<Option<Kind>> {
        None
    }

    pub fn read(_: &Path) -> Option<io::Result<&'static [u8]>> {
        None
    }

    pub fn real(_: &Path) -> Option<io::Result<PathBuf>> {
        None
    }

    pub fn list(_: &Path) -> Option<io::Result<&'static [&'static str]>> {
        None
    }
}
