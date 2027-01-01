//! The functions of Vela's own library, for code that is made of them once for all programs.
//!
//! A program is lowered after the library ([crate::Base]), which stays as it was: its instructions,
//! operands and numbers are those of every other program. What a program does give another number
//! (strings loaded since, cells, sites) a region names by its order, and [Region::key] does not
//! have it. So a library function is the same region in every program of one build of Vela.

use super::Region;
use crate::api::ErrorKind;
use crate::{Program, RunError, Vm};

impl Program {
    /// Those functions of the base that `which` picks by their name in the [vela_ir::Module] and
    /// that can be compiled, in their order. None for a program whose base was not read from bytes.
    pub fn library_regions(&self, which: impl Fn(&str) -> bool) -> Vec<Region> {
        let picked = self.library_functions(which);
        self.read_all();
        // As when it runs for the first time: nothing is known of what its sites find.
        picked.into_iter().filter_map(|func| Region::of_function(self, &self.sites, self.funcs[func as usize].get(), |_| None)).collect()
    }

    /// The numbers of those functions of the base that `which` picks by their name, in their order.
    pub fn library_functions(&self, which: impl Fn(&str) -> bool) -> Vec<u32> {
        let Some(lazy) = &self.lazy else { return Vec::new() };
        let count = lazy.functions.min(self.funcs.len() as u32);
        let mut picked: Vec<u32> = self.names.iter().filter(|&(name, func)| func < count && which(name)).map(|(_, func)| func).collect();
        picked.sort_unstable();
        picked
    }

    /// What is thrown where the base's function at `pc` would run, which the executable does not have.
    fn not_in_executable(&self, pc: usize) -> Result<RunError, RunError> {
        let func = self.base_func_at(pc)?;
        let name = self.names.iter().find(|&(_, of)| of == func).map_or("(no name)", |(name, _)| name);
        let message = format!("{name} of Vela's library was left out of this executable: when it was built with --native=only, nothing was found that uses it");
        Ok(RunError::Thrown { kind: ErrorKind::Error, message })
    }
}

impl Vm {
    /// Whether the executable has the base's function at `pc`. `None`: it has no code of the library,
    /// whose functions all run as they do elsewhere.
    pub(crate) fn library_has(&self, program: &Program, pc: usize) -> Result<Option<bool>, RunError> {
        let Some(list) = self.tier.as_ref().and_then(|tier| tier.compiler.library()) else { return Ok(None) };
        let func = program.base_func_at(pc)?;
        Ok(Some(list.get(func as usize / 8).is_some_and(|bits| bits >> (func % 8) & 1 != 0)))
    }

    /// Reads the function of the base that starts at `pc` and is not read yet, and gives it the code
    /// that was made for it ahead of time, before its first instruction runs. One that the
    /// executable does not have is an error.
    #[cold]
    #[inline(never)]
    pub(crate) fn read_to_run(&mut self, program: &Program, pc: usize) -> Result<(), RunError> {
        let has = self.library_has(program, pc)?;
        if has == Some(false) {
            return Err(program.not_in_executable(pc)?);
        }
        program.read_function_at(pc)?;
        if has == Some(true) {
            self.first_run(program, pc);
        }
        Ok(())
    }
}
