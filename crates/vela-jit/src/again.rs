//! The machine code that one run of a program made, for the next: in a file beside its bytecode. What is
//! there is found by what it was made of ([name_of]), so of a program that changed the rest still has
//! its code. None of it is ever needed: without the file the code is made again.

use crate::archive::{Archive, Part, name_of};
use crate::kept::hash;
use crate::worker::Ask;
use crate::{Jit, processor};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use vela_vm::tier::{Region, everywhere};

/// What a file begins with: [hash] of the rest, and [Kept::of].
const HASH: usize = 16;
const HEADER: usize = HASH + 16;
/// The most code that is kept for a program.
const MOST: usize = 64 << 20;
/// How long the end of a program waits for the thread that makes code.
const LONGEST: Duration = Duration::from_millis(50);
/// A program that goes on writes no sooner again.
const PAUSE: Duration = Duration::from_secs(10);

/// The code of one program between its runs.
pub struct Kept {
    file: PathBuf,
    /// What the code is for: this build of Vela, on a processor that can do the same.
    of: [u8; 16],
    there: Option<(Rc<Archive>, &'static [u8])>,
    /// To the thread that makes code, from the first on.
    worker: RefCell<Option<Sender<Ask>>>,
    /// The program is over: no more is made.
    over: Arc<AtomicBool>,
}

impl Kept {
    /// What an earlier run left in `file`, and what this one will. `build` tells this build of Vela
    /// from others.
    pub fn open(file: PathBuf, build: u64) -> Option<Rc<Self>> {
        let of = hash(format!("{build:x} {} {}", processor()?, everywhere()).as_bytes());
        let there = read(&file, of).map(|(archive, bytes)| (Rc::new(archive), bytes));
        Some(Rc::new(Self { file, of, there, worker: RefCell::default(), over: Arc::default() }))
    }

    /// A compiler that begins with the code that is there, and keeps what it makes.
    pub fn jit(self: &Rc<Self>) -> Jit {
        Jit { kept: Some(self.clone()), ..Jit::with(self.there.as_ref().map(|(archive, _)| archive.clone())) }
    }

    /// What the thread that makes code is to keep it with.
    pub(crate) fn keeps(&self, worker: Sender<Ask>) -> (Keeps, Arc<AtomicBool>) {
        *self.worker.borrow_mut() = Some(worker);
        let old = self.there.as_ref().map(|&(_, bytes)| bytes);
        let keeps = Keeps { file: self.file.clone(), of: self.of, old, saved: old.map_or(0, <[u8]>::len), added: 0, written: Instant::now(), made: BTreeMap::new() };
        (keeps, self.over.clone())
    }

    /// The code of a loop was made.
    pub(crate) fn add(&self, region: &Region, code: &[u8]) {
        if let Some(worker) = &*self.worker.borrow() {
            let _ = worker.send(Ask::Keep(name_of(region), code.to_vec()));
        }
    }

    /// Has the file written, where that is worth it: at the end of a run (`last`), or now and then before
    /// it, since a signal may be what ends the run.
    pub fn save(&self, last: bool) -> Option<Saving> {
        let worker = self.worker.borrow();
        let (says, hears) = channel();
        if last {
            self.over.store(true, Ordering::Relaxed);
        }
        worker.as_ref()?.send(Ask::Save(last.then_some(says))).ok()?;
        last.then_some(Saving(hears))
    }
}

/// A file that is being written. The thread says when it comes to that, and is gone when it is done.
pub struct Saving(Receiver<()>);

impl Saving {
    /// Waits until it is written, unless the thread is at a function that takes it long: then it is
    /// not written, as the program is to end.
    pub fn wait(self) {
        if self.0.recv_timeout(LONGEST).is_ok() {
            let _ = self.0.recv();
        }
    }
}

/// What the thread that makes code keeps of it.
pub(crate) struct Keeps {
    file: PathBuf,
    of: [u8; 16],
    /// The archive that is there.
    old: Option<&'static [u8]>,
    /// Bytes of code in the file, and made since it was written.
    saved: usize,
    added: usize,
    written: Instant,
    made: BTreeMap<[u8; 16], Vec<u8>>,
}

impl Keeps {
    pub(crate) fn add(&mut self, region: [u8; 16], code: Vec<u8>) {
        self.added += code.len();
        // The later one knows more.
        self.made.insert(region, code);
    }

    pub(crate) fn save(&mut self, last: bool, stubs: &[u8]) {
        if self.added == 0 || self.added < self.saved / 32 || !last && self.written.elapsed() < PAUSE {
            return;
        }
        self.written = Instant::now();
        self.added = 0;
        if let Some(size) = self.write(stubs) {
            self.saved = size;
        }
    }

    /// Writes all of it: how much that is.
    fn write(&self, stubs: &[u8]) -> Option<usize> {
        // SAFETY: as in `read`, which gave it.
        let there = self.old.and_then(|old| unsafe { Archive::read(old) });
        let mut parts: Vec<Part> = self.made.iter().map(|(&region, code)| (region, Cow::Borrowed(&**code))).collect();
        let size = parts.iter().map(|(_, code)| code.len()).sum::<usize>();
        // Of too much it is the latest that stays.
        if size + self.old.map_or(0, <[u8]>::len) <= MOST
            && let Some(there) = &there
        {
            parts.extend(there.parts().filter(|(region, _)| !self.made.contains_key(region)));
        }
        let content = [&self.of[..], &Archive::of_code(stubs, &parts)?].concat();
        self.to_file(&[&hash(&content)[..], &content].concat()).ok()?;
        Some(content.len())
    }

    fn to_file(&self, content: &[u8]) -> io::Result<()> {
        let folder = self.file.parent().ok_or(io::ErrorKind::InvalidFilename)?;
        vela_sys::library::own_folder(folder)?;
        vela_sys::library::write_whole(folder, &self.file, content)?;
        // As the bytecode beside it: it says what the program does.
        #[cfg(unix)]
        std::fs::set_permissions(&self.file, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        Ok(())
    }
}

/// The name of a region whose code another run can have: what was guessed is of one run alone.
pub(crate) fn lasting(region: &Region) -> Option<[u8; 16]> {
    region.guesses.is_none().then(|| name_of(region))
}

fn read(file: &Path, of: [u8; 16]) -> Option<(Archive, &'static [u8])> {
    let content = std::fs::read(file).ok()?;
    // Nobody else can have written there.
    vela_sys::library::own_folder(file.parent()?).ok()?;
    let (said, rest) = content.split_at_checked(HASH)?;
    if said != hash(rest) || !rest.starts_with(&of) {
        return None;
    }
    let content: &'static [u8] = content.leak();
    let bytes = content.get(HEADER..)?;
    // SAFETY: `Keeps::write` wrote what `Archive::of_code` gave, in this build of Vela and for this
    // processor, where only this user can, and the hash says that it is unchanged.
    Some((unsafe { Archive::read(bytes) }?, bytes))
}
