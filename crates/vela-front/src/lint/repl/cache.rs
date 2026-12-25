//! Compiled code kept between runs: one file, a *pack*, for each program, with the code of
//! the files it `require`d and of their functions that ran, and of the modules it imported (see
//! [apart](crate::apart)). What a file compiles to depends on its path and text, this build of
//! Vela and the options (see `compile_now`), and for a module on its package and `tsconfig.json`
//! (see `Sources::around`), so those are what a pack is checked against. It holds nothing that
//! cannot be made again: one that does not fit, or is damaged, is left unread and replaced.

use super::{EvalLoader, Evaluated, compile_again, shown};
use crate::Options;
use crate::apart::Kept;
use rustc_hash::{FxHashMap, FxHasher};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::hash::Hasher;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use vela_ir::{Function, FunctionSource, Module};

const MAGIC: &[u8; 8] = b"VELACOD2";
/// The magic, the build, the checksum of what follows, and the index's length.
const HEADER: usize = 8 + 8 + 8 + 4;
/// Less new code than this is not worth a first pack: small programs leave no files.
const SMALLEST: usize = 64 * 1024;
/// What all packs may take together; the ones used longest ago go first.
const MOST: u64 = 512 * 1024 * 1024;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// A pack no program used for this long goes.
const UNUSED: Duration = DAY.saturating_mul(14);
/// Between writes of a program that goes on, unless its code doubled.
const PAUSE: Duration = Duration::from_secs(3);

/// Bytes of a pack, or ones made in this run.
#[derive(Clone)]
struct Blob {
    of: Arc<Vec<u8>>,
    start: u32,
    end: u32,
}

impl Blob {
    fn new(bytes: Vec<u8>) -> Self {
        let end = bytes.len() as u32;
        Self { of: Arc::new(bytes), start: 0, end }
    }

    fn get(&self) -> &[u8] {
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
        Self { hash: hash(text.as_bytes()), len: text.len() as u32 }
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
    /// Of a module, what else its code depends on; `None` for a file that is code on its own.
    around: Option<u64>,
    prelude_globals: u32,
    module: Blob,
    /// The functions compiled when they were first called; `None` when the file left none.
    late: Option<FxHashMap<String, Blob>>,
}

/// An [Entry] in a pack's index: its blobs by their places after it.
#[derive(Serialize, Deserialize)]
struct Indexed {
    key: Key,
    stamp: Stamp,
    around: Option<u64>,
    prelude_globals: u32,
    module: (u32, u32),
    late: Option<Vec<(String, (u32, u32))>>,
}

/// One program's pack, and what this run adds to it.
pub struct Cache {
    file: PathBuf,
    build: u64,
    state: RefCell<State>,
    /// When this run last wrote it, or began.
    written: Cell<Instant>,
}

#[derive(Default)]
struct State {
    entries: FxHashMap<Key, Entry>,
    /// Bytes of code in the pack as it is on disk, and added since.
    saved: usize,
    added: usize,
}

impl Cache {
    /// The pack in directory `dir` of the program whose main file is `main`. `None` when this
    /// build of Vela cannot be told from others.
    pub fn open(dir: &Path, main: &Path, options: Options) -> Option<Self> {
        let main = std::path::absolute(main).ok()?;
        let build = build(options)?;
        let file = dir.join(format!("{:016x}.pack", hash(main.as_os_str().as_encoded_bytes())));
        let state = std::fs::read(&file).ok().and_then(|bytes| read(bytes, build)).unwrap_or_default();
        Some(Self { file, build, state: RefCell::new(state), written: Cell::new(Instant::now()) })
    }

    /// Once a day for each program: marks its pack as used, and removes what is not (see
    /// [sweep]) on another thread.
    pub fn sweep(&self) -> Option<std::thread::JoinHandle<()>> {
        let pack = std::fs::OpenOptions::new().write(true).open(&self.file).ok()?;
        if !older(pack.metadata().ok()?.modified().ok()?, DAY) {
            return None;
        }
        pack.set_modified(SystemTime::now()).ok()?;
        let kept = self.file.clone();
        std::thread::Builder::new().name("code cache".into()).spawn(move || sweep(&kept)).ok()
    }

    /// The code of file `path`, whose text is `text`, when it is here.
    pub(super) fn find(self: &Rc<Self>, path: &Path, text: &Arc<str>, eval: &EvalLoader) -> Option<Evaluated> {
        let file = shown(path);
        let key = Key::required(path);
        let stamp = Stamp::of(text);
        let (functions, prelude_globals, waits) = {
            let state = self.state.borrow();
            let entry = state.entries.get(&key).filter(|entry| entry.stamp == stamp && entry.around.is_none())?;
            (functions(&entry.module, text, &file)?, entry.prelude_globals, entry.late.is_some())
        };
        if prelude_globals != eval.prelude_globals().ok()? {
            return None;
        }
        let late = waits.then(|| self.late(path, key, text, stamp, eval, None));
        Some(Evaluated {
            module: Module { functions, ..Module::default() },
            prelude_globals,
            late,
            file,
            text: text.clone(),
            shares: None,
        })
    }

    /// Adds what `path` compiled to, and sees to it that its functions are added as they
    /// are compiled.
    pub(super) fn keep(self: &Rc<Self>, path: &Path, made: &mut Evaluated, eval: &EvalLoader) {
        let of_file = |function: &Function| function.source.as_ref().is_none_or(|source| std::ptr::eq(source.text.as_bytes(), made.text.as_bytes()));
        // Code under a made-up name may have another one in each run.
        if !made.module.functions.iter().all(of_file) || !path.is_file() {
            return;
        }
        let Ok(bytes) = postcard::to_stdvec(&made.module.functions) else { return };
        let stamp = Stamp::of(&made.text);
        let key = Key::required(path);
        let entry = Entry {
            stamp,
            around: None,
            prelude_globals: made.prelude_globals,
            module: Blob::new(bytes),
            late: made.late.is_some().then(FxHashMap::default),
        };
        let mut state = self.state.borrow_mut();
        state.added += entry.module.get().len();
        state.entries.insert(key.clone(), entry);
        if let Some(live) = made.late.take() {
            made.late = Some(self.late(path, key, &made.text, stamp, eval, Some(live)));
        }
    }

    /// Whether the code of file `path`, whose text is `text`, is here, as `require` loads it.
    pub(crate) fn has(&self, path: &Path, text: &str) -> bool {
        let state = self.state.borrow();
        state.entries.get(&Key::required(path)).is_some_and(|entry| entry.around.is_none() && entry.stamp == Stamp::of(text))
    }

    /// The code of the module `key`, whose text is `text`, when it is here, for a program
    /// whose own globals start at `first_global`. `around`: see `Sources::around`.
    pub(crate) fn module(&self, key: &Key, text: &str, around: u64, first_global: u32) -> Option<Kept> {
        let state = self.state.borrow();
        let entry = state.entries.get(key)?;
        let fits = entry.around == Some(around) && entry.prelude_globals == first_global && entry.stamp == Stamp::of(text);
        fits.then(|| postcard::from_bytes(entry.module.get()).ok())?
    }

    pub(crate) fn keep_module(&self, key: Key, text: &str, around: u64, first_global: u32, made: &Kept) {
        if !Path::new(&key.path).is_file() {
            return;
        }
        let Ok(bytes) = postcard::to_stdvec(made) else { return };
        let mut state = self.state.borrow_mut();
        state.added += bytes.len();
        let entry = Entry { stamp: Stamp::of(text), around: Some(around), prelude_globals: first_global, module: Blob::new(bytes), late: None };
        state.entries.insert(key, entry);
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
        Some(Pack { file: self.file.clone(), build: self.build, entries: state.entries.clone().into_iter().collect() })
    }
}

/// The functions of `blob`, in the file `file` with text `text`.
fn functions(blob: &Blob, text: &Arc<str>, file: &str) -> Option<Vec<Function>> {
    let mut functions: Vec<Function> = postcard::from_bytes(blob.get()).ok()?;
    for function in &mut functions {
        if let Some(source) = &mut function.source {
            source.text = vela_ir::FileText::Shared(text.clone());
        }
        if !function.file.is_empty() {
            file.clone_into(&mut function.file);
        }
    }
    Some(functions)
}

/// What tells this build of Vela, with these options, from others: the program file itself.
fn build(options: Options) -> Option<u64> {
    let program = std::env::current_exe().ok()?;
    let meta = program.metadata().ok()?;
    let changed = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    let mut hasher = FxHasher::default();
    hasher.write(program.as_os_str().as_encoded_bytes());
    hasher.write_u64(meta.len());
    hasher.write_u128(changed.as_nanos());
    hasher.write_u8(u8::from(options.use_type_evidence));
    Some(hasher.finish())
}

fn read(bytes: Vec<u8>, build: u64) -> Option<State> {
    let number = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    if bytes.get(..8)? != MAGIC || number(8)? != build || number(16)? != hash(bytes.get(24..)?) {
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
        let Indexed { key, stamp, around, prelude_globals, module, .. } = entry;
        (key, Entry { stamp, around, prelude_globals, module: blob(module), late })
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
        self.entries.retain(|(key, _)| Path::new(&key.path).is_file());
        self.entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        let mut blobs = Vec::new();
        let mut place = |blob: &Blob| {
            let start = blobs.len() as u32;
            blobs.extend_from_slice(blob.get());
            (start, blobs.len() as u32)
        };
        let index: Vec<Indexed> = self
            .entries
            .iter()
            .map(|(key, entry)| Indexed {
                key: key.clone(),
                stamp: entry.stamp,
                around: entry.around,
                prelude_globals: entry.prelude_globals,
                module: place(&entry.module),
                late: entry.late.as_ref().map(|late| late.iter().map(|(name, blob)| (name.clone(), place(blob))).collect()),
            })
            .collect();
        let index = postcard::to_stdvec(&index).map_err(io::Error::other)?;
        if HEADER + index.len() + blobs.len() > u32::MAX as usize {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let mut out = Vec::with_capacity(HEADER + index.len() + blobs.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.build.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&(index.len() as u32).to_le_bytes());
        out.extend_from_slice(&index);
        out.extend_from_slice(&blobs);
        let sum = hash(&out[24..]);
        out[16..24].copy_from_slice(&sum.to_le_bytes());

        let dir = self.file.parent().ok_or(io::ErrorKind::NotFound)?;
        private(std::fs::DirBuilder::new().recursive(true), dir)?;
        let part = self.file.with_extension(format!("{}.part", std::process::id()));
        let written = create(&part).and_then(|mut file| file.write_all(&out)).and_then(|()| std::fs::rename(&part, &self.file));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        sweep(&self.file);
        written
    }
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

fn create(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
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
            Some("pack") if path == kept || !older(changed, UNUSED) => packs.push((changed, meta.len(), path)),
            Some("part") if !older(changed, DAY) => {}
            Some("pack" | "part") => {
                let _ = std::fs::remove_file(path);
            }
            _ => {}
        }
    }
    packs.sort();
    let mut total: u64 = packs.iter().map(|(_, size, _)| size).sum();
    for (_, size, path) in packs {
        if total > MOST && path != kept && std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

/// The functions a file left for later: from the cache, or compiled and added to it.
struct Stored {
    cache: Rc<Cache>,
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
        let state = self.cache.state.borrow();
        let entry = state.entries.get(&self.key).filter(|entry| entry.stamp == self.stamp)?;
        functions(entry.late.as_ref()?.get(name)?, &self.text, &self.key.path)
    }

    fn add(&self, name: &str, functions: &[Function]) {
        let Ok(bytes) = postcard::to_stdvec(functions) else { return };
        let mut state = self.cache.state.borrow_mut();
        let Some(late) = state
            .entries
            .get_mut(&self.key)
            .filter(|entry| entry.stamp == self.stamp)
            .and_then(|entry| entry.late.as_mut())
        else {
            return;
        };
        let added = bytes.len();
        late.insert(name.to_owned(), Blob::new(bytes));
        state.added += added;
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
