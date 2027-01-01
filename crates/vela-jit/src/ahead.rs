//! Code made ahead of time, found and run. Nothing here makes any, or uses Cranelift: an
//! executable of `--native=only` needs no more of this crate while it runs.

use crate::Archive;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use vela_sys::executable::Executable;
use vela_vm::tier::{Asked, Compiler, Entry, Native, Region, Seen};

/// What functions share, where it can run.
pub(crate) struct Stubs {
    pub(crate) places: Box<[*const u8]>,
    _code: Executable,
}

// SAFETY: the addresses are of memory that only it has and nothing writes.
unsafe impl Send for Stubs {}
// SAFETY: as above.
unsafe impl Sync for Stubs {}

impl Stubs {
    /// Of what [crate::Codegen::stubs] gave.
    pub(crate) fn new(bytes: &[u8]) -> Option<Self> {
        let code = Executable::new(bytes).ok()?;
        let word = |at: &[u8]| Some(u64::from_le_bytes(at.try_into().ok()?) as usize);
        let place = |at: &[u8]| {
            let at = word(at)?;
            bytes.get(at..)?;
            // SAFETY: inside the memory, which has all of the bytes.
            Some(unsafe { code.as_ptr().add(at) })
        };
        // The places end where the first stub starts. What is between for its alignment is a
        // place that nothing asks for.
        let first = word(bytes.get(..8)?)?;
        let places = bytes.get(..first / 8 * 8)?.chunks(8).map(place).collect::<Option<_>>()?;
        Some(Self { places, _code: code })
    }
}

/// The code of a loop.
///
/// # Safety
///
/// [crate::Codegen::compile] made `code`, now or for an archive, of the loop it is used for.
pub(crate) unsafe fn of_loop(code: Executable) -> Native {
    // SAFETY: the bytes are a function of this type.
    let entry = unsafe { std::mem::transmute::<*const u8, Entry>(code.as_ptr()) };
    // SAFETY: the caller's, and `lower` makes what `Native::new` asks for. Moving `code` leaves
    // its mapping where it is.
    unsafe { Native::new(entry, Box::new(code)) }
}

/// The compiler of a [vela_vm::Vm] that makes no code: what is not in the archive stays with the
/// interpreter.
#[derive(Default)]
pub struct Ahead {
    archive: Option<Rc<Archive>>,
    /// What functions share, from the first on.
    stubs: Option<Arc<Stubs>>,
    /// Those that were asked for.
    done: VecDeque<(Asked, Region, Option<Native>)>,
}

impl Ahead {
    pub fn new(archive: Option<Rc<Archive>>) -> Self {
        Self { archive, ..Self::default() }
    }

    /// What the functions of the archive share.
    pub(crate) fn stubs(&mut self) -> Option<Arc<Stubs>> {
        if self.stubs.is_none() {
            self.stubs = Stubs::new(self.archive.as_ref()?.stubs()?).map(Arc::new);
        }
        self.stubs.clone()
    }
}

impl Compiler for Ahead {
    fn compile(&mut self, region: &Region, seen: &Seen) -> Option<Native> {
        // What was made ahead of time guessed, wrongly when it is asked for again.
        if seen.again {
            return None;
        }
        let code = Executable::new(self.archive.as_ref()?.get(region)?).ok()?;
        // SAFETY: the archive has it for this region (see `Archive::read` and `Archive::of_parts`).
        Some(unsafe { of_loop(code) })
    }

    fn has_ahead(&self) -> bool {
        self.archive.is_some()
    }

    fn library(&self) -> Option<&[u8]> {
        self.archive.as_ref()?.library()
    }

    fn ahead(&mut self, region: &Region) -> Option<Native> {
        // What guesses is of one run alone.
        let (code, kept) = self.archive.as_ref().filter(|_| region.guesses.is_none())?.placed(region)?;
        let stubs = self.stubs()?;
        // SAFETY: the archive has the code of this region, a function, there (see `Archive::read`
        // and `Archive::of_parts`), for as long as what is kept.
        Some(unsafe { Native::of_function(stubs.places.as_ptr(), code, Box::new((kept, stubs))) })
    }

    fn ask(&mut self, asked: Asked, region: Region, _now: bool) {
        if let Some(native) = self.ahead(&region) {
            self.done.push_back((asked, region, Some(native)));
        }
    }

    fn finished(&mut self) -> Option<(Asked, Region, Option<Native>)> {
        self.done.pop_front()
    }
}
