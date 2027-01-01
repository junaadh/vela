//! Machine code for Vela's hot loops, by Cranelift.
//!
//! [Codegen] turns a [Region] into bytes that run anywhere in memory: the code calls nothing and
//! names no address. So there is one compiler for two uses: [Jit] puts the bytes where they
//! can run as soon as the interpreter finds a loop hot, and an [Archive] keeps them, made ahead
//! of time, until it does.

mod archive;
mod foreign;
mod kinds;
mod functions;
mod lower;
mod stubs;
mod tight;
mod worker;
mod webs;

pub use archive::{Archive, name_of, stamp};
pub use foreign::Functions;

use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::{Context, control::ControlPlane, isa::OwnedTargetIsa};
use cranelift_frontend::FunctionBuilderContext;
use vela_sys::executable::Executable;
use std::collections::VecDeque;
use std::sync::Arc;
use vela_vm::tier::{Asked, Compiler, Entry, Native, Region, Seen};

/// The processor code is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processor {
    /// This one, with all it can do.
    This,
    /// Any of its architecture: what is made ahead of time runs elsewhere.
    Any,
}

/// Compiles regions.
pub struct Codegen {
    isa: OwnedTargetIsa,
    context: Context,
    builder: FunctionBuilderContext,
}

impl Codegen {
    /// `None` on an architecture there is no code for.
    pub fn new(processor: Processor) -> Option<Self> {
        let mut flags = settings::builder();
        for (name, value) in [("opt_level", "speed"), ("unwind_info", "false"), ("enable_verifier", if cfg!(debug_assertions) { "true" } else { "false" })] {
            flags.set(name, value).ok()?;
        }
        let isa = cranelift_native::builder_with_options(processor == Processor::This).ok()?;
        let isa = isa.finish(settings::Flags::new(flags)).ok()?;
        Some(Self { isa, context: Context::new(), builder: FunctionBuilderContext::new() })
    }

    /// The code of `region`: a function as [Entry] says. Without `seen`, ahead of time, what its
    /// slots will have is guessed.
    pub fn compile(&mut self, region: &Region, seen: Option<&Seen>) -> Option<Vec<u8>> {
        if region.function.is_some() {
            return self.function(region);
        }
        self.context.clear();
        let webs = webs::Webs::of(region)?;
        lower::lower(&webs, &kinds::Kinds::of(&webs, seen), &*self.isa, &mut self.context.func, &mut self.builder);
        self.bytes()
    }

    fn bytes(&mut self) -> Option<Vec<u8>> {
        let code = self.context.compile(&*self.isa, &mut ControlPlane::default()).ok()?;
        // It would not run just anywhere.
        code.buffer.relocs().is_empty().then(|| code.buffer.data().to_vec())
    }

    fn function(&mut self, region: &Region) -> Option<Vec<u8>> {
        self.context.clear();
        match &region.guesses {
            Some(guesses) => tight::lower(region, guesses, &*self.isa, &mut self.context.func)?,
            None => functions::lower(region, &*self.isa, &mut self.context.func, &mut self.builder)?,
        }
        self.bytes()
    }

    /// What the code of all functions goes to ([stubs]): where each is, then all of them.
    pub fn stubs(&mut self) -> Option<Vec<u8>> {
        let mut all = vec![0; stubs::WRITTEN.len() * 8];
        for (at, stub) in stubs::WRITTEN.into_iter().enumerate() {
            self.context.clear();
            stubs::write(stub, &*self.isa, &mut self.context.func, &mut self.builder);
            let code = self.bytes()?;
            all.resize(all.len().next_multiple_of(ALIGNED), 0);
            let start = all.len() as u64;
            all[at * 8..][..8].copy_from_slice(&start.to_le_bytes());
            all.extend(code);
        }
        Some(all)
    }
}

/// At what multiples code may start.
const ALIGNED: usize = 16;

/// What functions share, where it can run.
struct Stubs {
    places: Box<[*const u8]>,
    _code: Executable,
}

// SAFETY: the addresses are of memory that only it has and nothing writes.
unsafe impl Send for Stubs {}
// SAFETY: as above.
unsafe impl Sync for Stubs {}

impl Stubs {
    fn new(bytes: &[u8]) -> Option<Self> {
        let code = Executable::new(bytes).ok()?;
        let place = |at: &[u8]| {
            let at = u64::from_le_bytes(at.try_into().ok()?) as usize;
            bytes.get(at..)?;
            // SAFETY: inside the memory, which has all of the bytes.
            Some(unsafe { code.as_ptr().add(at) })
        };
        let places = bytes.get(..stubs::WRITTEN.len() * 8)?.chunks(8).map(place).collect::<Option<_>>()?;
        Some(Self { places, _code: code })
    }
}

/// The compiler of a [vela_vm::Vm]: takes a loop's code from the archive when it is there, and
/// makes it otherwise.
#[derive(Default)]
pub struct Jit {
    /// Made when first needed: most programs are over before that.
    codegen: Option<Codegen>,
    archive: Option<Archive>,
    /// Whether loops not in the archive are left to the interpreter.
    only_archive: bool,
    /// What functions share, from the first on.
    stubs: Option<Arc<Stubs>>,
    /// Makes functions, from the first on.
    worker: Option<worker::Worker>,
    /// Those that are made.
    done: VecDeque<(Asked, Region, Option<Native>)>,
}

impl Jit {
    /// One that looks in `archive` first.
    pub fn with_archive(archive: Archive) -> Self {
        Self { archive: Some(archive), ..Self::default() }
    }

    /// Makes no code: what is not in the archive stays with the interpreter.
    pub fn only_archive(mut self) -> Self {
        self.only_archive = true;
        self
    }

    /// Has `made` where they can run, all in one place.
    fn place(&mut self, made: Vec<(Asked, Region, Option<Vec<u8>>)>) {
        let mut all = Vec::new();
        let starts: Vec<Option<usize>> = made
            .iter()
            .map(|(.., code)| {
                let code = code.as_ref()?;
                all.resize(all.len().next_multiple_of(ALIGNED), 0);
                all.extend(code);
                Some(all.len() - code.len())
            })
            .collect();
        let memory = Executable::new(&all).ok().map(Arc::new).zip(self.stubs.clone());
        for ((asked, region, code), start) in made.into_iter().zip(starts) {
            let native = code.and(start).zip(memory.clone()).map(|(start, (memory, stubs))| {
                // SAFETY: `Codegen` made both, now or for the archive, and the memory has the
                // function from `start` on for as long as it is kept.
                unsafe { Native::of_function(stubs.places.as_ptr(), memory.as_ptr().add(start), Box::new((memory, stubs))) }
            });
            self.done.push_back((asked, region, native));
        }
    }

    fn code(&mut self, region: &Region, seen: &Seen) -> Option<Executable> {
        // What was made ahead of time guessed, wrongly when it is asked for again.
        if !seen.again
            && let Some(code) = self.archive.as_ref().and_then(|archive| archive.get(region)) {
            return Executable::new(code).ok();
        }
        if self.only_archive {
            return None;
        }
        if self.codegen.is_none() {
            self.codegen = Codegen::new(Processor::This);
        }
        Executable::new(&self.codegen.as_mut()?.compile(region, Some(seen))?).ok()
    }
}

impl Compiler for Jit {
    fn compile(&mut self, region: &Region, seen: &Seen) -> Option<Native> {
        let code = self.code(region, seen)?;
        // SAFETY: the bytes are a function of this type: `Codegen` made them, now or for the
        // archive (see `Archive::read`).
        let entry = unsafe { std::mem::transmute::<*const u8, Entry>(code.as_ptr()) };
        // SAFETY: the code is this region's, and `lower` makes what `Native::new` asks for.
        // Moving `code` leaves its mapping where it is.
        Some(unsafe { Native::new(entry, Box::new(code)) })
    }

    fn has_ahead(&self) -> bool {
        self.archive.is_some()
    }

    fn ahead(&mut self, region: &Region) -> Option<Native> {
        let archive = self.archive.as_ref()?;
        let (code, kept) = archive.placed(region)?;
        if self.stubs.is_none() {
            self.stubs = Stubs::new(archive.stubs()?).map(Arc::new);
        }
        let stubs = self.stubs.clone()?;
        // SAFETY: the archive has the code of this region, a function, there (see `Archive::read`
        // and `Archive::of_parts`), for as long as what is kept.
        Some(unsafe { Native::of_function(stubs.places.as_ptr(), code, Box::new((kept, stubs))) })
    }

    fn ask(&mut self, asked: Asked, region: Region, now: bool) {
        // What guesses is of this run alone.
        let archive = self.archive.as_ref().filter(|_| region.guesses.is_none());
        if let Some((code, stubs)) = archive.and_then(|archive| Some((archive.get(&region)?, archive.stubs()?))) {
            if self.stubs.is_none() {
                self.stubs = Stubs::new(stubs).map(Arc::new);
            }
            return self.place(vec![(asked, region, Some(code.to_vec()))]);
        }
        if self.only_archive {
            return;
        }
        if now {
            if self.codegen.is_none() {
                self.codegen = Codegen::new(Processor::This);
            }
            if self.stubs.is_none() {
                self.stubs = self.codegen.as_mut().and_then(Codegen::stubs).and_then(|stubs| Stubs::new(&stubs)).map(Arc::new);
            }
            let code = self.codegen.as_mut().and_then(|codegen| codegen.compile(&region, None));
            return self.place(vec![(asked, region, code)]);
        }
        if self.worker.is_none() {
            self.worker = worker::Worker::new();
        }
        if let Some(worker) = &mut self.worker {
            worker.ask(asked, region);
        }
    }

    fn finished(&mut self) -> Option<(Asked, Region, Option<Native>)> {
        if self.done.is_empty()
            && let Some(worker) = &mut self.worker
            && let Some(made) = worker.made()
        {
            if self.stubs.is_none() {
                self.stubs = worker.stubs().and_then(|stubs| Stubs::new(&stubs)).map(Arc::new);
            }
            self.place(made);
        }
        self.done.pop_front()
    }
}
