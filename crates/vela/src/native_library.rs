//! The machine code of Vela's own library for a program that is to run without the interpreter.

use crate::{Error, Reach, Rt, embedded_base};
use std::borrow::Cow;
use std::collections::HashSet;
use vela_vm::Program;

/// The machine code of some of the library's functions, and last the list of them: one that is not
/// on it throws in such an executable, and one that is and has no code is the interpreter's.
#[derive(Default)]
pub struct NativeLibrary {
    pub(crate) functions: Vec<vela_jit::Part<'static>>,
}

impl Rt {
    /// The machine code of those functions of Vela's library that the program of `graph` can run
    /// ([Rt::reach]) and that have some. It is copied from that of the whole library, which is made
    /// the first time one is asked for.
    pub fn native_library(&self, graph: &vela_front::graph::Graph) -> Result<NativeLibrary, Error> {
        // As the program that it is for has its functions ([vela_vm::Vm::set_compiler]).
        vela_vm::tier::enter_everywhere(true);
        let Reach { module, reached, .. } = self.reach(graph)?;
        let names: HashSet<&str> = module.functions.iter().enumerate().filter(|&(at, _)| reached.contains(at)).map(|(_, function)| &*function.name).collect();
        // The library alone: each program has it in the same way.
        let base = embedded_base().ok_or("the library's bytecode does not read")?;
        let program = Program::link_owned(base, vela_ir::Module::default())?;
        let regions = program.library_regions(|name| names.contains(name));
        let list = vela_jit::list_of(&program.library_functions(|name| names.contains(name)));
        let Some(kept) = vela_jit::library(|| program.library_regions(|_| true)) else {
            let mut functions = vela_jit::compile(&regions);
            functions.push(list);
            return Ok(NativeLibrary { functions });
        };
        // What is not there has no code.
        let functions = regions.iter().map(vela_jit::name_of).filter_map(|name| Some((name, Cow::Borrowed(kept.part(&name)?)))).chain([list]).collect();
        Ok(NativeLibrary { functions })
    }
}
