//! Machine code for Vela's hot loops, by Cranelift.
//!
//! [Codegen] turns a [Region] into bytes that run anywhere in memory: the code names no address,
//! and what it calls it finds by what it is given. So there is one compiler for two uses: [Jit] puts the bytes where they
//! can run as soon as the interpreter finds a loop hot, and an [Archive] keeps them, made ahead
//! of time, until it does. [Ahead] only finds and runs what an archive has: it is all that a
//! program needs whose code was all made ahead. Without the feature `compile` there is no more than
//! that, and no Cranelift.

#[cfg(feature = "compile")]
mod again;
mod ahead;
mod archive;
#[cfg(feature = "compile")]
mod foreign;
#[cfg(feature = "compile")]
mod kept;
#[cfg(feature = "compile")]
mod kinds;
#[cfg(feature = "compile")]
mod functions;
mod library;
#[cfg(feature = "compile")]
mod lower;
#[cfg(feature = "compile")]
mod stubs;
#[cfg(feature = "compile")]
mod tight;
#[cfg(feature = "compile")]
mod typed;
#[cfg(feature = "compile")]
mod worker;
#[cfg(feature = "compile")]
mod webs;

pub use archive::{Archive, Part, list_of, name_of, stamp};
#[cfg(feature = "compile")]
pub use again::Kept;
#[cfg(feature = "compile")]
pub use kept::{compile, library};
pub use library::Functions;
pub use ahead::Ahead;

#[cfg(feature = "compile")]
use ahead::{Stubs, of_loop};
#[cfg(feature = "compile")]
use cranelift_codegen::settings::{self, Configurable};
#[cfg(feature = "compile")]
use cranelift_codegen::{Context, control::ControlPlane, isa::OwnedTargetIsa};
#[cfg(feature = "compile")]
use cranelift_frontend::FunctionBuilderContext;
#[cfg(feature = "compile")]
use vela_sys::executable::Executable;
#[cfg(feature = "compile")]
use std::collections::VecDeque;
#[cfg(feature = "compile")]
use std::rc::Rc;
#[cfg(feature = "compile")]
use std::sync::Arc;
#[cfg(feature = "compile")]
use vela_vm::tier::{Asked, Compiler, Native, Region, Seen};

/// The processor code is for.
#[cfg(feature = "compile")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processor {
    /// This one, with all it can do.
    This,
    /// Any of its architecture: what is made ahead of time runs elsewhere.
    Any,
}

/// Compiles regions.
#[cfg(feature = "compile")]
pub struct Codegen {
    isa: OwnedTargetIsa,
    context: Context,
    builder: FunctionBuilderContext,
}

#[cfg(feature = "compile")]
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
        // For tests: code that is made wrongly is told of, and not run.
        if std::env::var_os("VELA_JIT_VERIFY").is_some()
            && let Err(errors) = self.context.verify(&*self.isa)
        {
            eprintln!("VELA_JIT_VERIFY: {errors}");
            return None;
        }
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
        let code = self.bytes()?;
        // One that takes more of the thread's stack than calls look ahead for is not made.
        let frame = self.context.compiled_code()?.buffer.frame_layout()?.frame_to_fp_offset;
        (frame as usize <= vela_vm::tier::LARGEST).then_some(code)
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

/// What tells this processor from others that code could be for: all that the compiler makes use of.
#[cfg(feature = "compile")]
pub(crate) fn processor() -> Option<String> {
    let isa = cranelift_native::builder().ok()?.finish(settings::Flags::new(settings::builder())).ok()?;
    let can: Vec<String> = isa.isa_flags().iter().map(ToString::to_string).collect();
    Some(format!("{} {}", isa.triple(), can.join(" ")))
}

/// At what multiples code may start.
#[cfg(feature = "compile")]
const ALIGNED: usize = 16;

/// The compiler of a [vela_vm::Vm]: takes a loop's code from the archive when it is there, and
/// makes it otherwise.
#[cfg(feature = "compile")]
#[derive(Default)]
pub struct Jit {
    /// Made when first needed: most programs are over before that.
    codegen: Option<Codegen>,
    /// What is taken from the archive.
    ahead: Ahead,
    /// What functions share, from the first on that is made here.
    stubs: Option<Arc<Stubs>>,
    /// Makes functions, from the first on.
    worker: Option<worker::Worker>,
    /// Those that are made.
    done: VecDeque<(Asked, Region, Option<Native>)>,
    /// Where what is made here is kept for the next run.
    kept: Option<Rc<Kept>>,
}

#[cfg(feature = "compile")]
impl Jit {
    /// One that looks in `archive` first.
    pub fn new(archive: Option<Rc<Archive>>) -> Self {
        Self::with(archive)
    }

    pub(crate) fn with(archive: Option<Rc<Archive>>) -> Self {
        Self { ahead: Ahead::new(archive), ..Self::default() }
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
        if self.codegen.is_none() {
            self.codegen = Codegen::new(Processor::This);
        }
        let code = self.codegen.as_mut()?.compile(region, Some(seen))?;
        if let Some(kept) = &self.kept {
            kept.add(region, &code);
        }
        Executable::new(&code).ok()
    }
}

#[cfg(feature = "compile")]
impl Compiler for Jit {
    fn compile(&mut self, region: &Region, seen: &Seen) -> Option<Native> {
        if let Some(native) = self.ahead.compile(region, seen) {
            return Some(native);
        }
        let code = self.code(region, seen)?;
        // SAFETY: `Codegen` made it, of this region.
        Some(unsafe { of_loop(code) })
    }

    fn has_ahead(&self) -> bool {
        self.ahead.has_ahead()
    }

    fn library(&self) -> Option<&[u8]> {
        self.ahead.library()
    }

    fn ahead(&mut self, region: &Region) -> Option<Native> {
        self.ahead.ahead(region)
    }

    fn ask(&mut self, asked: Asked, region: Region, now: bool) {
        if let Some(native) = self.ahead.ahead(&region) {
            return self.done.push_back((asked, region, Some(native)));
        }
        if now {
            if self.codegen.is_none() {
                self.codegen = Codegen::new(Processor::This);
            }
            if self.stubs.is_none() {
                // One set of them for all functions of a program.
                let made = || self.codegen.as_mut().and_then(Codegen::stubs).and_then(|stubs| Stubs::new(&stubs)).map(Arc::new);
                self.stubs = self.ahead.stubs().or_else(made);
            }
            let code = self.codegen.as_mut().and_then(|codegen| codegen.compile(&region, None));
            return self.place(vec![(asked, region, code)]);
        }
        if self.worker.is_none() {
            self.worker = worker::Worker::new(self.kept.as_deref());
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
                self.stubs = self.ahead.stubs().or_else(|| worker.stubs().and_then(|stubs| Stubs::new(&stubs)).map(Arc::new));
            }
            self.place(made);
        }
        self.done.pop_front()
    }
}
