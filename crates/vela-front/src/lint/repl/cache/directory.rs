//! Node's compile cache (its `src/compile_cache.cc`): a directory with one file for each module,
//! for the program to share with others or ship. The files have Node's names, header and
//! checks; what follows the header is a pack of one entry, checked as any other.

use super::{Entry, Key, Stamp};
use crate::modules;
use rustc_hash::FxHashMap;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

const MAGIC: u32 = 0x8adf_dbb2;
/// Five numbers: [MAGIC], the size of the module's text and of what follows, and their hashes.
const HEADER: usize = 20;

/// Where a compile cache is, and how it is used.
pub struct Place {
    /// As it was asked for.
    pub given: String,
    /// The same from the root, without `.` and `..`.
    pub dir: PathBuf,
    /// The version of Node and the processor: its directories are for one of each.
    pub tag: String,
    /// Whose it is. A `portable` one is anyone's.
    pub user: u32,
    /// Files are known by their places from the directory: both can move.
    pub portable: bool,
    /// Nothing is written.
    pub read_only: bool,
    /// Says on stderr what it does (`NODE_DEBUG_NATIVE=COMPILE_CACHE`).
    pub debug: bool,
    pub system: System,
}

/// What it needs of the system.
#[derive(Clone, Copy)]
pub struct System {
    /// zlib's, from a start.
    pub crc32: fn(u32, &[u8]) -> u32,
    /// Makes a directory and those above it.
    pub mkdir: fn(&Path) -> io::Result<()>,
    /// Whether the program may read a path, or with `true` write it.
    pub allowed: fn(&Path, bool) -> bool,
    /// libuv's words for an error.
    pub describe: fn(&io::Error) -> String,
}

macro_rules! debug {
    ($directory:expr, $($arg:tt)*) => {
        if $directory.place.debug {
            eprint!($($arg)*);
        }
    };
}

pub(super) struct Directory {
    place: Place,
    /// The one in `place.dir` that is for this build.
    path: PathBuf,
    build: u64,
    files: FxHashMap<Key, File>,
}

/// A module the program loaded.
struct File {
    /// What Node calls it: an ES module's URL, a CommonJS module's path.
    name: String,
    /// The key its entry has in the directory.
    key: Key,
    path: PathBuf,
    /// The size and hash of its text.
    text: [u32; 2],
    entry: Option<Entry>,
    /// `entry` has something the directory has not.
    changed: bool,
    /// Said to be written: only what its functions add since is left to.
    flushed: bool,
}

impl File {
    fn kind(&self) -> &'static str {
        self.key.form.name()
    }
}

impl Directory {
    /// `None` for `build`: this build of Vela cannot be told from others.
    pub(super) fn open(place: Place, build: Option<u64>) -> Result<Self, String> {
        let build = build.ok_or("Cannot tell which build of Vela this is")?;
        let mut tag = format!("{}-{:08x}", place.tag, (build ^ (build >> 32)) as u32);
        if !place.portable {
            tag += &format!("-{}", place.user);
        }
        let path = place.dir.join(&tag);
        let made = Self { place, path, build, files: FxHashMap::default() };
        let shown = made.path.display();
        debug!(made, "[compile cache] resolved path {} + {tag} -> {shown}\n", made.place.given);
        for (write, name) in [(true, "write"), (false, "read")] {
            if !(write && made.place.read_only) && !(made.place.system.allowed)(&made.path, write) {
                return Err(format!("Skipping compile cache because {name} permission for {shown} is not granted"));
            }
        }
        if made.place.read_only {
            let found = made.path.is_dir();
            debug!(made, "[compile cache] read-only cache directory {shown}...{}\n", if found { "found" } else { "not found" });
            if !found {
                return Err(format!("Cache directory does not exist (read-only): {shown}"));
            }
        } else {
            let result = (made.place.system.mkdir)(&made.path).map_err(|error| (error.kind(), (made.place.system.describe)(&error)));
            debug!(made, "[compile cache] creating cache directory {shown}...{}\n", result.as_ref().map_or_else(|(_, error)| error.as_str(), |()| "success"));
            if let Err((kind, error)) = result
                && kind != io::ErrorKind::AlreadyExists
            {
                return Err(format!("Cannot create cache directory: {error}"));
            }
        }
        Ok(made)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn dir(&self) -> &Path {
        &self.place.dir
    }

    /// The code of module `key`, whose text is `text`, when it is here.
    pub(super) fn find(&mut self, key: &Key, text: &str) -> Option<&Entry> {
        let code = [text.len() as u32, (self.place.system.crc32)(0, text.as_bytes())];
        if self.files.get(key).is_none_or(|file| file.flushed || file.text != code) {
            let file = self.read(key, code);
            self.files.insert(key.clone(), file);
        }
        // Node's hash is a short one.
        self.files[key].entry.as_ref().filter(|entry| entry.stamp == Stamp::of(text))
    }

    /// The code [Self::find] gave for `key` is what runs.
    pub(super) fn accepted(&self, key: &Key) {
        let file = &self.files[key];
        debug!(self, "[compile cache] V8 code cache for {} {} was accepted, keeping the in-memory entry\n", file.kind(), file.name);
    }

    /// Takes the code `key` was compiled to. [Self::find] had none, or it did not fit.
    pub(super) fn keep(&mut self, key: &Key, entry: Entry) {
        let Some(file) = self.files.get_mut(key) else { return };
        let (was, does) = if file.entry.is_some() { ("rejected", "refreshing") } else { ("not initialized", "initializing") };
        debug!(self, "[compile cache] V8 code cache for {} {} was {was}, ", file.kind(), file.name);
        if self.place.read_only {
            debug!(self, "read-only, not serializing\n");
            return;
        }
        debug!(self, "{does} the in-memory entry\n");
        file.entry = Some(entry);
        file.changed = true;
    }

    /// The entry of `key`, whose functions are compiled as they are called.
    pub(super) fn entry(&self, key: &Key) -> Option<&Entry> {
        self.files.get(key)?.entry.as_ref()
    }

    /// The same, to add one to, if it is of the text `stamp` is of.
    pub(super) fn entry_mut(&mut self, key: &Key, stamp: Stamp) -> Option<&mut Entry> {
        let file = self.files.get_mut(key)?;
        let entry = file.entry.as_mut().filter(|entry| entry.stamp == stamp)?;
        file.changed = true;
        Some(entry)
    }

    fn read(&self, key: &Key, text: [u32; 2]) -> File {
        let mut name = match key.form.is_esm() {
            true => modules::file_url(&key.path),
            false => key.path.clone(),
        };
        name.push_str(&key.query);
        let mut known = Key { path: name.clone(), query: String::new(), ..key.clone() };
        if self.place.portable
            && let Some(relative) = relative(Path::new(&key.path), &self.path)
        {
            debug!(self, "[compile cache] using relative path {relative} from {}\n", self.path.display());
            known = Key { path: relative, ..key.clone() };
        }
        let mut hash = (self.place.system.crc32)(0, &[known.form as u8]);
        for part in [&known.path, &known.query] {
            hash = (self.place.system.crc32)(hash, part.as_bytes());
        }
        let mut file = File { name, key: known, path: self.path.join(format!("{hash:08x}")), text, entry: None, changed: false, flushed: false };
        debug!(self, "[compile cache] reading cache from {} for {} {}...", file.path.display(), file.kind(), file.name);
        match self.checked(&file) {
            Ok(bytes) => {
                debug!(self, " success, size={}\n", bytes.len());
                file.entry = super::read(super::Bytes::Read(bytes), Some(self.build)).and_then(|mut state| state.entries.remove(&file.key));
                if let Some(entry) = &mut file.entry {
                    entry.at.take_if(|at| *at == key.path);
                }
            }
            Err(problem) => debug!(self, "{problem}\n"),
        }
        file
    }

    /// What follows the header of `file`, once that says it is whole and for its text.
    fn checked(&self, file: &File) -> Result<Vec<u8>, String> {
        let failed = |error: io::Error| format!(" {}", (self.place.system.describe)(&error));
        let mut from = std::fs::File::open(&file.path).map_err(failed)?;
        let mut header = Vec::with_capacity(HEADER);
        Read::by_ref(&mut from).take(HEADER as u64).read_to_end(&mut header).map_err(|error| format!("reading header failed, bytes read -1,{}", failed(error)))?;
        if header.len() != HEADER {
            return Err(format!("reading header failed, bytes read {}", header.len()));
        }
        let [magic, size, length, hash, sum] = std::array::from_fn(|at| u32::from_ne_bytes(std::array::from_fn(|byte| header[at * 4 + byte])));
        debug!(self, "[{magic} {size} {length} {hash} {sum}]...");
        let same = |what: &str, expected: u32, actual: u32| match expected == actual {
            true => Ok(()),
            false => Err(format!("{what} mismatch: expected {expected}, actual {actual}")),
        };
        same("magic number", MAGIC, magic)?;
        same("code size", file.text[0], size)?;
        same("code hash", file.text[1], hash)?;
        let mut bytes = Vec::new();
        from.read_to_end(&mut bytes).map_err(failed)?;
        same("cache size", length, bytes.len() as u32)?;
        same("cache hash", sum, (self.place.system.crc32)(0, &bytes))?;
        Ok(bytes)
    }

    /// Writes what is new (Node's `Persist`).
    pub(super) fn persist(&mut self) {
        if self.place.read_only {
            debug!(self, "[compile cache] read-only, skipping persistence\n");
            return;
        }
        let mut files: Vec<_> = std::mem::take(&mut self.files).into_iter().collect();
        files.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        for (key, file) in &mut files {
            match &file.entry {
                Some(entry) if file.changed => {
                    let entry = Entry { at: self.place.portable.then(|| entry.at.clone().unwrap_or_else(|| key.path.clone())), ..entry.clone() };
                    if let Ok(bytes) = super::packed(self.build, &[(file.key.clone(), entry)]) {
                        file.changed = !self.write(file, &bytes);
                    }
                }
                _ if file.flushed => {}
                Some(_) => debug!(self, "[compile cache] skip persisting {} {} because cache was the same\n", file.kind(), file.name),
                None => debug!(self, "[compile cache] skip persisting {} {} because the cache was not initialized\n", file.kind(), file.name),
            }
            file.flushed = true;
        }
        files.retain(|(_, file)| file.entry.is_some());
        self.files = files.into_iter().collect();
        debug!(self, "[compile cache] Clear deserialized cache.\n");
    }

    /// Writes `file` in place of the one there: a reader sees one or the other, whole.
    fn write(&self, file: &File, bytes: &[u8]) -> bool {
        let describe = self.place.system.describe;
        debug!(self, "[compile cache] Creating temporary file for cache of {} ({})...", file.name, file.kind());
        let (part, mut to) = match temporary(&file.path) {
            Ok(made) => made,
            Err(error) => {
                debug!(self, "failed. {}\n", describe(&error));
                return false;
            }
        };
        let shown = part.display();
        let header = [MAGIC, file.text[0], bytes.len() as u32, file.text[1], (self.place.system.crc32)(0, bytes)];
        let [magic, size, length, hash, sum] = header;
        debug!(self, " -> {shown}\n");
        debug!(self, "[compile cache] writing cache for {} {} to temporary file {shown} [{magic} {size} {length} {hash} {sum}]...", file.kind(), file.name);
        let written = to.write_all(&header.map(u32::to_ne_bytes).concat()).and_then(|()| to.write_all(bytes));
        drop(to);
        let renamed = written.and_then(|()| {
            debug!(self, "success\n");
            debug!(self, "[compile cache] Renaming {shown} to {}...", file.path.display());
            std::fs::rename(&part, &file.path)
        });
        match &renamed {
            Ok(()) => debug!(self, "success\n"),
            Err(error) => {
                debug!(self, "failed: {}\n", describe(error));
                let _ = std::fs::remove_file(&part);
            }
        }
        renamed.is_ok()
    }
}

/// A new file beside `path`: its name, a dot and six letters (`mkstemp`).
fn temporary(path: &Path) -> io::Result<(PathBuf, std::fs::File)> {
    use std::hash::{BuildHasher, RandomState};
    loop {
        let mut left = RandomState::new().hash_one(path);
        let letters: String = std::iter::repeat_with(|| {
            let letter = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"[(left % 62) as usize];
            left /= 62;
            char::from(letter)
        })
        .take(6)
        .collect();
        let part = path.with_extension(letters);
        match super::create(&part, std::fs::OpenOptions::new().create_new(true)) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|file| (part, file)),
        }
    }
}

/// `path` from `base`, by their names alone. Both are absolute.
fn relative(path: &Path, base: &Path) -> Option<String> {
    let same = path.components().zip(base.components()).take_while(|(a, b)| a == b).count();
    let up = base.components().skip(same).map(|_| Component::ParentDir);
    let relative: PathBuf = up.chain(path.components().skip(same)).collect();
    (path.is_absolute() && !relative.as_os_str().is_empty()).then(|| relative.display().to_string())
}
