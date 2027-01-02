//! The machine code of Vela's own library, which is the same for every program: made once, and kept
//! in Vela's cache folder for the programs that are built after.

use crate::archive::{Archive, Part, name_of, stamp};
use crate::{Codegen, Processor};
use std::borrow::Cow;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use vela_vm::tier::{Region, everywhere};

/// How many files are kept, the latest: each is of another build of Vela.
const MOST: usize = 4;

/// What a file begins with: [hash] of the rest.
const HASH: usize = 16;

/// The code of all of the library, whose functions `regions` gives when it is not there yet.
/// `None` where it cannot be kept: the caller then makes what it needs.
pub fn library(regions: impl FnOnce() -> Vec<Region>) -> Option<Archive> {
    let folder = vela_sys::fs::own_cache()?.join("native");
    vela_sys::library::own_folder(&folder).ok()?;
    let file = folder.join(format!("{}.code", this_build().ok()?));
    if let Some(archive) = std::fs::read(&file).ok().and_then(read) {
        return Some(archive);
    }
    let (archive, _) = Archive::build_with([], &compile(&regions()), &[])?;
    let mut content = hash(&archive).to_vec();
    content.extend(archive);
    // Without the file the next build makes it again.
    if vela_sys::library::write_whole(&folder, &file, &content).is_ok() {
        remove_old(&folder);
    }
    read(content)
}

fn read(content: Vec<u8>) -> Option<Archive> {
    let (said, archive) = content.split_at_checked(HASH)?;
    if said != hash(archive) {
        return None;
    }
    let content: &'static [u8] = content.leak();
    // SAFETY: `library` wrote what `Archive::build_with` gave, where only this user can, and the
    // hash says that it is unchanged.
    unsafe { Archive::read(&content[HASH..]) }
}

/// The code of each of `regions` that has some, made on all processors but two.
pub fn compile(regions: &[Region]) -> Vec<Part<'static>> {
    let threads = std::thread::available_parallelism().map_or(1, |all| all.get().saturating_sub(2)).clamp(1, regions.len().max(1));
    let next = AtomicUsize::new(0);
    let work = || {
        let mut made = Vec::new();
        let Some(mut codegen) = Codegen::new(Processor::Any) else { return made };
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(region) = regions.get(at) else { return made };
            if let Some(code) = codegen.compile(region, None) {
                made.push((at, (name_of(region), Cow::Owned(code))));
            }
        }
    };
    let mut all: Vec<(usize, Part)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|thread| thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    });
    // The same each time, whichever thread was first.
    all.sort_unstable_by_key(|&(at, _)| at);
    all.into_iter().map(|(_, part)| part).collect()
}

/// What tells the code that this build of Vela makes from any other: the program file, which has
/// the library and the compiler in it, the [stamp], and whether the code is entered
/// [everywhere].
fn this_build() -> io::Result<String> {
    let mut program = std::fs::File::open(std::env::current_exe()?)?;
    let mut hashers = hashers();
    let mut block = vec![0; 1 << 20];
    loop {
        match program.read(&mut block)? {
            0 => break,
            len => hashers.iter_mut().for_each(|hasher| hasher.write(&block[..len])),
        }
    }
    hashers.iter_mut().for_each(|hasher| {
        hasher.write(stamp().as_bytes());
        hasher.write(&[everywhere().into()]);
    });
    Ok(hashers.iter().map(|hasher| format!("{:016x}", hasher.finish())).collect())
}

fn hashers() -> [impl Hasher; 2] {
    [0x4b45_5054, 0x434f_4445].map(|seed| foldhash::quality::FixedState::with_seed(seed).build_hasher())
}

pub(crate) fn hash(content: &[u8]) -> [u8; HASH] {
    let [a, b] = hashers().map(|mut hasher| {
        hasher.write(content);
        hasher.finish().to_le_bytes()
    });
    std::array::from_fn(|at| if at < 8 { a[at] } else { b[at - 8] })
}

/// Removes all but the latest [MOST] files.
fn remove_old(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let files = entries.flatten().filter(|entry| entry.path().extension().is_some_and(|extension| extension == "code"));
    let mut files: Vec<_> = files.filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path()))).collect();
    files.sort_unstable_by(|a, b| b.cmp(a));
    for (_, file) in files.into_iter().skip(MOST) {
        let _ = std::fs::remove_file(file);
    }
}
