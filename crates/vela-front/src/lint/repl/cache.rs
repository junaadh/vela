//! Compiled code kept between runs: one file, a *pack*, for each program, with the code of
//! the files it `require`d and of their functions that ran, and of the modules it imported (see
//! [apart](crate::apart)). What a file compiles to depends on its path and text, this build of
//! Vela and the options (see `compile_now`), and for a module on its package and `tsconfig.json`
//! (see `Sources::around`), so those are what a pack is checked against. It holds nothing that
//! cannot be made again: one that does not fit, or is damaged, is left unread and replaced.
//! A program can have a [directory] of its own in place of the pack.

mod directory;

pub use directory::{Place, System};

use directory::Directory;

use super::{EvalLoader, Evaluated, compile_again, shown};
use crate::apart::Kept;
use rustc_hash::{FxHashMap, FxHasher};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, OnceCell, RefCell};
use std::hash::Hasher;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use vela_ir::{Function, FunctionSource, Module};

const MAGIC: &[u8; 8] = b"VELACOD5";
/// The magic, the build, the checksum of what follows, and the index's length.
const HEADER: usize = 8 + 8 + 8 + 4;
/// Less new code than this is not worth a first pack: small programs leave no files.
const SMALLEST: usize = 64 * 1024;
/// What all packs may take together; the ones used longest ago go first.
const MOST: u64 = 512 * 1024 * 1024;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How the file of a program's machine code ends, which is named as its pack.
pub const MACHINE: &str = "machine";
/// A pack no program used for this long goes.
const UNUSED: Duration = DAY.saturating_mul(14);
/// Between writes of a program that goes on, unless its code doubled.
const PAUSE: Duration = Duration::from_secs(3);

enum Bytes {
    Read(Vec<u8>),
    /// Of the pack in the application this executable is.
    Embedded(&'static [u8]),
}

impl Default for Bytes {
    fn default() -> Self {
        Self::Embedded(&[])
    }
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Read(bytes) => bytes,
            Self::Embedded(bytes) => bytes,
        }
    }
}

/// Bytes of a pack, or ones made in this run.
#[derive(Clone, Default)]
pub(crate) struct Blob {
    of: Arc<Bytes>,
    start: u32,
    end: u32,
}

impl Blob {
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        let end = bytes.len() as u32;
        Self { of: Arc::new(Bytes::Read(bytes)), start: 0, end }
    }

    /// It without the first `length` bytes.
    pub(crate) fn after(&self, length: usize) -> Self {
        Self { of: self.of.clone(), start: self.start + length as u32, end: self.end }
    }

    pub(crate) fn get(&self) -> &[u8] {
        self.of.get(self.start as usize..self.end as usize).unwrap_or_default()
    }
}

/// Which text of a file some code is of.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    hash: u64,
    len: u32,
}

impl Stamp {
    fn of(text: &str) -> Self {
        // Whether `%Name()` is code is not in the text.
        Self { hash: hash(text.as_bytes()) ^ u64::from(crate::natives::allowed()), len: text.len() as u32 }
    }
}

fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = FxHasher::default();
    hasher.write(bytes);
    hasher.finish()
}

/// What a file was loaded as: the same file can be more than one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub(crate) enum Form {
    /// By `require`.
    CommonJs = 0,
    Esm = 1,
    /// A CommonJS module that is the main one, or that an ES module imports.
    LinkedCommonJs = 3,
}

impl Form {
    fn is_esm(self) -> bool {
        matches!(self, Form::Esm)
    }

    /// Node's word for it.
    fn name(self) -> &'static str {
        if self.is_esm() { "ESM" } else { "CommonJS" }
    }
}

/// Which code an entry is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Key {
    pub(crate) form: Form,
    pub(crate) path: String,
    /// See `Unit::query`.
    pub(crate) query: String,
}

impl Key {
    /// Of the file `require` loads from `path`.
    pub(crate) fn required(path: &Path) -> Self {
        Self { form: Form::CommonJs, path: shown(path), query: String::new() }
    }
}

#[derive(Clone)]
struct Entry {
    stamp: Stamp,
    /// Where the file was when this was made, if it is not known to be there still.
    at: Option<String>,
    /// Of a module, what else its code depends on; `None` for a file that is code on its own.
    around: Option<u64>,
    prelude_globals: u32,
    module: Blob,
    /// The texts its functions compiled ahead for calls of `Function` are from, by their numbers.
    made: Vec<Arc<str>>,
    /// The functions compiled when they were first called; `None` when the file left none.
    late: Option<FxHashMap<String, Blob>>,
}

/// An [Entry] in a pack's index: its blobs by their places after it.
#[derive(Serialize, Deserialize)]
struct Indexed {
    key: Key,
    stamp: Stamp,
    at: Option<String>,
    around: Option<u64>,
    prelude_globals: u32,
    module: (u32, u32),
    made: Vec<String>,
    late: Option<Vec<(String, (u32, u32))>>,
}

/// One program's pack, and what this run adds to it, or its directory. Neither at first.
pub struct Cache {
    pack: RefCell<Option<PathBuf>>,
    build: OnceCell<Option<u64>>,
    state: RefCell<State>,
    /// When this run last wrote it, or began.
    written: Cell<Instant>,
    directory: RefCell<Option<Directory>>,
    /// It is the application's, or is to be: on, and written nowhere.
    embedded: Cell<bool>,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            pack: RefCell::default(),
            build: OnceCell::new(),
            state: RefCell::default(),
            written: Cell::new(Instant::now()),
            directory: RefCell::default(),
            embedded: Cell::new(false),
        }
    }
}

#[derive(Default)]
struct State {
    entries: FxHashMap<Key, Entry>,
    /// Bytes of code in the pack as it is on disk, and added since.
    saved: usize,
    added: usize,
}

impl Cache {
    /// Uses the pack in directory `dir` of the program whose main file is `main`. It does not
    /// when this build of Vela cannot be told from others.
    pub fn open(&self, dir: &Path, main: &Path) {
        let (Ok(main), Some(build)) = (std::path::absolute(main), self.build()) else { return };
        let file = dir.join(format!("{:016x}.pack", hash(main.as_os_str().as_encoded_bytes())));
        self.state.replace(std::fs::read(&file).ok().and_then(|bytes| read(Bytes::Read(bytes), Some(build))).unwrap_or_default());
        self.pack.replace(Some(file));
    }

    /// The pack, and what tells this build of Vela from others.
    pub fn pack(&self) -> Option<(PathBuf, u64)> {
        self.pack.borrow().clone().zip(self.build())
    }

    /// Uses `pack`, which [embeddable](Self::embeddable) made in this build of Vela; an empty one
    /// is where an application's begins.
    pub fn embed(&self, pack: &'static [u8]) {
        self.embedded.set(true);
        self.state.replace(read(Bytes::Embedded(pack), None).unwrap_or_default());
    }

    /// All that is kept, as a pack for [embed](Self::embed).
    pub fn embeddable(&self) -> io::Result<Vec<u8>> {
        let mut entries: Vec<_> = self.state.borrow().entries.clone().into_iter().collect();
        entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        packed(0, &entries)
    }

    /// Whether the code of the ES module at `path` is here.
    pub fn has_module(&self, path: &Path) -> bool {
        self.state.borrow().entries.contains_key(&Key { form: Form::Esm, ..Key::required(path) })
    }

    /// Uses the directory `place` for what is compiled from now on, or says why it cannot.
    pub fn use_directory(&self, place: Place) -> Result<(), String> {
        let directory = Directory::open(place, self.build())?;
        self.directory.replace(Some(directory));
        Ok(())
    }

    /// The directory asked for, and the one in it that is used.
    pub fn directory(&self) -> Option<(String, String)> {
        let directory = self.directory.borrow();
        let directory = directory.as_ref()?;
        Some((directory.dir().display().to_string(), directory.path().display().to_string()))
    }

    /// Writes what is new to the directory, if there is one.
    pub fn flush(&self) {
        if let Some(directory) = &mut *self.directory.borrow_mut() {
            directory.persist();
        }
    }

    /// Whether anything is kept.
    pub fn is_on(&self) -> bool {
        self.embedded.get() || self.pack.borrow().is_some() || self.in_directory()
    }

    pub(crate) fn in_directory(&self) -> bool {
        self.directory.borrow().is_some()
    }

    fn build(&self) -> Option<u64> {
        *self.build.get_or_init(build)
    }

    /// What `take` makes of the code of `key`, whose text is `text`, if there is any.
    fn take<T>(&self, key: &Key, text: &str, take: impl FnOnce(&Entry) -> Option<T>) -> Option<T> {
        if let Some(directory) = &mut *self.directory.borrow_mut() {
            let taken = take(directory.find(key, text)?)?;
            directory.accepted(key);
            return Some(taken);
        }
        take(self.state.borrow().entries.get(key).filter(|entry| entry.stamp == Stamp::of(text))?)
    }

    fn insert(&self, key: Key, entry: Entry) {
        match &mut *self.directory.borrow_mut() {
            Some(directory) => directory.keep(&key, entry),
            None => {
                let mut state = self.state.borrow_mut();
                state.added += entry.module.get().len();
                state.entries.insert(key, entry);
            }
        }
    }

    /// Once a day for each program: marks its pack as used, and removes what is not (see
    /// [sweep]) on another thread.
    pub fn sweep(&self) -> Option<std::thread::JoinHandle<()>> {
        let kept = self.pack.borrow().clone()?;
        let pack = std::fs::OpenOptions::new().write(true).open(&kept).ok()?;
        if !older(pack.metadata().ok()?.modified().ok()?, DAY) {
            return None;
        }
        pack.set_modified(SystemTime::now()).ok()?;
        std::thread::Builder::new().name("code cache".into()).spawn(move || sweep(&kept)).ok()
    }

    /// The code of file `path`, whose text is `text`, when it is here.
    pub(super) fn find(self: &Rc<Self>, path: &Path, text: &Arc<str>, eval: &EvalLoader) -> Option<Evaluated> {
        let file = shown(path);
        let key = Key::required(path);
        let stamp = Stamp::of(text);
        let prelude_globals = eval.prelude_globals().ok()?;
        let (functions, waits) = self.take(&key, text, |entry| {
            let fits = entry.around.is_none() && entry.prelude_globals == prelude_globals;
            fits.then(|| Some((functions(entry, &entry.module, text, &file)?, entry.late.is_some())))?
        })?;
        let late = waits.then(|| self.late(path, key, text, stamp, eval, None));
        Some(Evaluated {
            module: Module { functions, ..Module::default() },
            prelude_globals,
            late,
            file,
            text: text.clone(),
            shares: None,
            again: false,
        })
    }

    /// Adds what `path` compiled to, and sees to it that its functions are added as they
    /// are compiled.
    pub(super) fn keep(self: &Rc<Self>, path: &Path, made: &mut Evaluated, eval: &EvalLoader) {
        let of_file = |function: &Function| {
            crate::made::number(&function.name).is_some() || function.source.as_ref().is_none_or(|source| std::ptr::eq(source.text.as_bytes(), made.text.as_bytes()))
        };
        // The texts compiled ahead of `Function` calls, which its functions of them are from.
        let mut texts: Vec<Arc<str>> = Vec::new();
        for function in &made.module.functions {
            if let (Some(number), Some(source)) = (crate::made::number(&function.name), &function.source) {
                texts.resize(texts.len().max(number + 1), "".into());
                texts[number] = String::from_utf8_lossy(source.text.as_bytes()).into();
            }
        }
        // Code under a made-up name may have another one in each run.
        if !made.module.functions.iter().all(of_file) || !crate::files::is_file(path) {
            return;
        }
        let Ok(bytes) = postcard::to_stdvec(&made.module.functions) else { return };
        let stamp = Stamp::of(&made.text);
        let key = Key::required(path);
        let entry = Entry {
            stamp,
            at: None,
            around: None,
            prelude_globals: made.prelude_globals,
            module: Blob::new(bytes),
            made: texts,
            late: made.late.is_some().then(FxHashMap::default),
        };
        self.insert(key.clone(), entry);
        if let Some(live) = made.late.take() {
            made.late = Some(self.late(path, key, &made.text, stamp, eval, Some(live)));
        }
    }

    /// Whether the code of file `path`, whose text is `text`, is here, as `require` loads it.
    pub(crate) fn has(&self, path: &Path, text: &str) -> bool {
        let key = Key::required(path);
        let fits = |entry: &Entry| entry.around.is_none() && entry.stamp == Stamp::of(text);
        match &mut *self.directory.borrow_mut() {
            Some(directory) => directory.find(&key, text).is_some_and(fits),
            None => self.state.borrow().entries.get(&key).is_some_and(fits),
        }
    }

    /// The code of the module `key`, whose text is `text`, when it is here, for a program
    /// whose own globals start at `first_global`. `around`: see `Sources::around`.
    pub(crate) fn module(&self, key: &Key, text: &str, around: u64, first_global: u32) -> Option<Kept> {
        self.take(key, text, |entry| {
            let fits = entry.around == Some(around) && entry.prelude_globals == first_global;
            let mut kept = fits.then(|| Kept::read(&entry.module))??;
            if let Some(at) = &entry.at {
                kept.moved(at, &key.path);
            }
            Some(kept)
        })
    }

    /// Keeps `module`, a module's [Kept::bytes].
    pub(crate) fn keep_module(&self, key: Key, text: &str, around: u64, first_global: u32, module: Blob) {
        if !crate::files::is_file(Path::new(&key.path)) {
            return;
        }
        let entry = Entry { stamp: Stamp::of(text), at: None, around: Some(around), prelude_globals: first_global, module, made: Vec::new(), late: None };
        self.insert(key, entry);
    }

    fn late(
        self: &Rc<Self>,
        path: &Path,
        key: Key,
        text: &Arc<str>,
        stamp: Stamp,
        eval: &EvalLoader,
        live: Option<Box<dyn FunctionSource>>,
    ) -> Box<dyn FunctionSource> {
        Box::new(Stored {
            cache: self.clone(),
            in_directory: self.in_directory(),
            path: path.to_owned(),
            key,
            text: text.clone(),
            stamp,
            eval: eval.without_cache(),
            served: Vec::new(),
            live,
        })
    }

    /// What is to be written, when that is due: at the end of a run (`last`) anything new,
    /// before it not much at a time nor often, since a signal may be what ends the run.
    pub fn save(&self, last: bool) -> Option<Pack> {
        let (file, build) = (self.pack.borrow().clone()?, self.build()?);
        let mut state = self.state.borrow_mut();
        let due = if last && state.saved > 0 {
            state.added > 0
        } else {
            state.added >= SMALLEST && (last || state.added >= state.saved || self.written.get().elapsed() >= PAUSE)
        };
        if !due {
            return None;
        }
        self.written.set(Instant::now());
        state.saved += std::mem::take(&mut state.added);
        Some(Pack { file, build, entries: state.entries.clone().into_iter().collect() })
    }
}

/// The functions of `entry` in `blob`, in the file `file` with text `text`.
fn functions(entry: &Entry, blob: &Blob, text: &Arc<str>, file: &str) -> Option<Vec<Function>> {
    let mut functions: Vec<Function> = postcard::from_bytes(blob.get()).ok()?;
    if let Some(at) = &entry.at {
        moved(&mut functions, at, file);
    }
    for function in &mut functions {
        // One of a `Function` text has its own text, and says where its call is.
        let made = crate::made::number(&function.name).filter(|&number| number < entry.made.len());
        if let Some(source) = &mut function.source {
            let text = made.map_or(text, |number| &entry.made[number]);
            source.text = vela_ir::FileText::Shared(text.clone());
        }
        if made.is_some() {
            if let Some(at) = &entry.at {
                function.file = function.file.replacen(&format!("({at}:"), &format!("({file}:"), 1);
            }
        } else if !function.file.is_empty() {
            file.clone_into(&mut function.file);
        }
    }
    Some(functions)
}

/// Makes the code of the file at `from` that of the one at `to`: the names of its templates, by
/// which a tag gets the same strings each time, are in it.
pub(crate) fn moved(functions: &mut [Function], from: &str, to: &str) {
    let from: Vec<u16> = from.encode_utf16().collect();
    for instruction in functions.iter_mut().flat_map(|function| &mut function.blocks).flat_map(|block| &mut block.instructions) {
        if let vela_ir::Op::ConstString(text) = &mut instruction.op
            && let Some(rest) = text.strip_prefix(&from[..])
            // `:`, the hash of the file's text, `:` and a place in it.
            && rest.first() == Some(&u16::from(b':'))
            && rest[1..].iter().all(|&unit| unit == u16::from(b':') || (u16::from(b'0')..=u16::from(b'9')).contains(&unit))
        {
            *text = to.encode_utf16().chain(rest.iter().copied()).collect();
        }
    }
}

/// What tells this build of Vela from others: the program file itself.
fn build() -> Option<u64> {
    let program = std::env::current_exe().ok()?;
    let meta = program.metadata().ok()?;
    let changed = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    let mut hasher = FxHasher::default();
    hasher.write(program.as_os_str().as_encoded_bytes());
    hasher.write_u64(meta.len());
    hasher.write_u128(changed.as_nanos());
    Some(hasher.finish())
}

/// `build`: what the pack was made by, if that is to be asked. One in the executable is of it.
fn read(bytes: Bytes, build: Option<u64>) -> Option<State> {
    let number = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    if bytes.get(..8)? != MAGIC {
        return None;
    }
    if let Some(build) = build
        && (number(8)? != build || number(16)? != hash(bytes.get(24..)?))
    {
        return None;
    }
    let length = u32::from_le_bytes(bytes.get(24..HEADER)?.try_into().ok()?) as usize;
    let blobs = HEADER.checked_add(length)?;
    let index: Vec<Indexed> = postcard::from_bytes(bytes.get(HEADER..blobs)?).ok()?;
    let saved = bytes.len() - blobs;
    let of = Arc::new(bytes);
    let blob = |(start, end): (u32, u32)| Blob { of: of.clone(), start: start + blobs as u32, end: end + blobs as u32 };
    let entries = index.into_iter().map(|entry| {
        let late = entry.late.map(|late| late.into_iter().map(|(name, at)| (name, blob(at))).collect());
        let Indexed { key, stamp, at, around, prelude_globals, module, made, .. } = entry;
        (key, Entry { stamp, at, around, prelude_globals, module: blob(module), made: made.into_iter().map(Into::into).collect(), late })
    });
    Some(State { entries: entries.collect(), saved, added: 0 })
}

/// A pack to be written, on any thread.
pub struct Pack {
    file: PathBuf,
    build: u64,
    entries: Vec<(Key, Entry)>,
}

impl Pack {
    /// Writes it in place of the one there, without the files that are gone. A reader sees
    /// one or the other, whole.
    pub fn write(mut self) -> io::Result<()> {
        self.entries.retain(|(key, _)| crate::files::is_file(Path::new(&key.path)));
        self.entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        let out = packed(self.build, &self.entries)?;
        let dir = self.file.parent().ok_or(io::ErrorKind::NotFound)?;
        private(std::fs::DirBuilder::new().recursive(true), dir)?;
        let part = self.file.with_extension(format!("{}.part", std::process::id()));
        let written = create(&part, std::fs::OpenOptions::new().create(true).truncate(true)).and_then(|mut file| file.write_all(&out)).and_then(|()| std::fs::rename(&part, &self.file));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        sweep(&self.file);
        written
    }
}

/// The bytes [read] gives `entries` of.
fn packed(build: u64, entries: &[(Key, Entry)]) -> io::Result<Vec<u8>> {
        let mut blobs = Vec::new();
        let mut place = |blob: &Blob| {
            let start = blobs.len() as u32;
            blobs.extend_from_slice(blob.get());
            (start, blobs.len() as u32)
        };
        let index: Vec<Indexed> = entries
            .iter()
            .map(|(key, entry)| Indexed {
                key: key.clone(),
                stamp: entry.stamp,
                at: entry.at.clone(),
                around: entry.around,
                prelude_globals: entry.prelude_globals,
                module: place(&entry.module),
                made: entry.made.iter().map(|text| text.to_string()).collect(),
                late: entry.late.as_ref().map(|late| late.iter().map(|(name, blob)| (name.clone(), place(blob))).collect()),
            })
            .collect();
        let index = postcard::to_stdvec(&index).map_err(io::Error::other)?;
        if HEADER + index.len() + blobs.len() > u32::MAX as usize {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let mut out = Vec::with_capacity(HEADER + index.len() + blobs.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&build.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&(index.len() as u32).to_le_bytes());
        out.extend_from_slice(&index);
        out.extend_from_slice(&blobs);
        let sum = hash(&out[24..]);
        out[16..24].copy_from_slice(&sum.to_le_bytes());
        Ok(out)
}

/// Packs hold a program's code: they are their user's alone.
#[cfg(unix)]
fn private(builder: &mut std::fs::DirBuilder, dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    builder.mode(0o700).create(dir)
}

#[cfg(not(unix))]
fn private(builder: &mut std::fs::DirBuilder, dir: &Path) -> io::Result<()> {
    builder.create(dir)
}

fn create(path: &Path, options: &mut std::fs::OpenOptions) -> io::Result<std::fs::File> {
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.open(path)
}

fn older(time: SystemTime, than: Duration) -> bool {
    time.elapsed().is_ok_and(|age| age > than)
}

/// Removes the packs beside `kept` that are [UNUSED], then the ones used longest ago while
/// all take more than [MOST], and parts a stopped process left.
fn sweep(kept: &Path) {
    let Some(Ok(files)) = kept.parent().map(std::fs::read_dir) else { return };
    let mut packs: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for file in files.flatten() {
        let (path, Ok(meta)) = (file.path(), file.metadata()) else { continue };
        let Ok(changed) = meta.modified() else { continue };
        match path.extension().and_then(|extension| extension.to_str()) {
            // With the machine code of the same program, which is beside it.
            Some("pack") if path == kept || !older(changed, UNUSED) => {
                let machine = path.with_extension(MACHINE).metadata().map_or(0, |meta| meta.len());
                packs.push((changed, meta.len() + machine, path));
            }
            Some(MACHINE) if !path.with_extension("pack").exists() && older(changed, DAY) => {
                let _ = std::fs::remove_file(path);
            }
            Some("part") if !older(changed, DAY) => {}
            Some("pack" | "part") => {
                let _ = std::fs::remove_file(path.with_extension(MACHINE));
                let _ = std::fs::remove_file(path);
            }
            _ => {}
        }
    }
    packs.sort();
    let mut total: u64 = packs.iter().map(|(_, size, _)| size).sum();
    for (_, size, path) in packs {
        if total > MOST && path != kept && std::fs::remove_file(&path).is_ok() {
            let _ = std::fs::remove_file(path.with_extension(MACHINE));
            total -= size;
        }
    }
}

/// The functions a file left for later: from the cache, or compiled and added to it.
struct Stored {
    cache: Rc<Cache>,
    /// Its entry is in the directory, not the pack.
    in_directory: bool,
    path: PathBuf,
    key: Key,
    text: Arc<str>,
    stamp: Stamp,
    eval: EvalLoader,
    /// Those that came from the cache and `live` has not been asked for. The functions inside
    /// them are ones it only knows of once it was.
    served: Vec<String>,
    live: Option<Box<dyn FunctionSource>>,
}

impl Stored {
    fn cached(&self, name: &str) -> Option<Vec<Function>> {
        let (state, directory) = (self.cache.state.borrow(), self.cache.directory.borrow());
        let entry = match self.in_directory {
            true => directory.as_ref()?.entry(&self.key),
            false => state.entries.get(&self.key),
        };
        let entry = entry.filter(|entry| entry.stamp == self.stamp)?;
        functions(entry, entry.late.as_ref()?.get(name)?, &self.text, &self.key.path)
    }

    fn add(&self, name: &str, functions: &[Function]) {
        let (mut state, mut directory) = (self.cache.state.borrow_mut(), self.cache.directory.borrow_mut());
        let State { entries, added, .. } = &mut *state;
        let entry = match (self.in_directory, &mut *directory) {
            (true, Some(directory)) => directory.entry_mut(&self.key, self.stamp),
            (true, None) => None,
            (false, _) => entries.get_mut(&self.key).filter(|entry| entry.stamp == self.stamp),
        };
        let Some(Entry { at, late: Some(late), .. }) = entry else { return };
        let bytes = match at {
            // As the others in it.
            Some(at) => {
                let mut functions = functions.to_vec();
                moved(&mut functions, &self.key.path, at);
                postcard::to_stdvec(&functions)
            }
            None => postcard::to_stdvec(functions),
        };
        let Ok(bytes) = bytes else { return };
        if !self.in_directory {
            *added += bytes.len();
        }
        late.insert(name.to_owned(), Blob::new(bytes));
    }
}

impl FunctionSource for Stored {
    fn compile(&mut self, name: &str) -> Result<Vec<Function>, String> {
        if let Some(functions) = self.cached(name) {
            self.served.push(name.to_owned());
            return Ok(functions);
        }
        if self.live.is_none() {
            let (made, _) = compile_again(&self.path, &self.text, &self.eval, true, None, None).map_err(|error| error.to_string())?;
            self.live = made.late;
        }
        let live = self.live.as_mut().ok_or_else(|| format!("no function `{name}` is left to compile"))?;
        for name in self.served.drain(..) {
            live.compile(&name)?;
        }
        let functions = live.compile(name)?;
        self.add(name, &functions);
        Ok(functions)
    }
}
