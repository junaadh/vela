//! Machine code for Vela's hot loops, by Cranelift.
//!
//! [Codegen] turns a [Region] into bytes that run anywhere in memory: the code calls nothing and
//! names no address. So there is one compiler for two uses: [Jit] puts the bytes where they
//! can run as soon as the interpreter finds a loop hot, and an [Archive] keeps them, made ahead
//! of time, until it does.

mod archive;
mod kinds;
mod lower;
mod webs;

pub use archive::Archive;

use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::{Context, control::ControlPlane, isa::OwnedTargetIsa};
use cranelift_frontend::FunctionBuilderContext;
use vela_sys::executable::Executable;
use vela_vm::tier::{Compiler, Entry, Native, Region, Seen};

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
        self.context.clear();
        let webs = webs::Webs::of(region)?;
        lower::lower(&webs, &kinds::Kinds::of(&webs, seen), &*self.isa, &mut self.context.func, &mut self.builder);
        let code = self.context.compile(&*self.isa, &mut ControlPlane::default()).ok()?;
        // It would not run just anywhere.
        code.buffer.relocs().is_empty().then(|| code.buffer.data().to_vec())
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
}
