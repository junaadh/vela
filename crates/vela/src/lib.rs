//! Embedding API for the Vela prototype.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use vela_host::{Module, Registry};
pub use vela_vm::{Limits, Program, RunError, StackFrame, Stats, Vm};

pub use vela_front::{ENTRY, Options};
pub use vela_vm::{Value, ValueRef};

pub mod diagnostic;

pub type Error = Box<dyn std::error::Error>;

pub struct Rt {
    host: Registry,
    options: Options,
    limits: Limits,
    vm: RefCell<Vm>,
    /// Text of sources given as strings, for showing their code in errors.
    sources: RefCell<HashMap<String, String>>,
}

impl Default for Rt {
    fn default() -> Self {
        Self::new()
    }
}

impl Rt {
    pub fn new() -> Self {
        Self {
            host: Registry::default(),
            options: Options {
                use_type_evidence: true,
            },
            limits: Limits::default(),
            vm: RefCell::new(Vm::new()),
            sources: RefCell::default(),
        }
    }

    pub fn set_options(&mut self, options: Options) {
        self.options = options;
    }

    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    pub fn module(&mut self, name: impl Into<String>) -> Module<'_> {
        self.host.module(name)
    }

    pub fn declaration(&self, module: &str) -> Option<String> {
        self.host.declaration(module)
    }

    pub fn compile_file(&self, path: impl AsRef<Path>) -> Result<vela_ir::Module, Error> {
        vela_front::compile_file(path.as_ref(), self.options).map_err(|error| error as Error)
    }

    pub fn run(&self, path: impl AsRef<Path>) -> Result<Value, Error> {
        self.run_ir(self.compile_file(path)?, vela_front::ENTRY)
    }

    /// `error` as a report, with the code it points at: see [diagnostic::render].
    pub fn render(&self, error: &Error, style: diagnostic::Style) -> String {
        let sources = self.sources.borrow();
        diagnostic::render_with(error.as_ref(), style, &|path| {
            sources
                .get(path)
                .cloned()
                .or_else(|| std::fs::read_to_string(path).ok())
        })
    }

    pub fn run_source(&self, path: impl AsRef<Path>, source: &str) -> Result<Value, Error> {
        self.sources
            .borrow_mut()
            .insert(path.as_ref().display().to_string(), source.to_string());
        let module = vela_front::compile_source(path.as_ref(), source, self.options)
            .map_err(|error| error as Error)?;
        self.run_ir(module, vela_front::ENTRY)
    }

    pub fn run_ir(&self, module: vela_ir::Module, entry: &str) -> Result<Value, Error> {
        let program = Program::new(module)?;
        self.call(&program, entry, &[])
    }

    /// Turns execution counters on or off for later calls. See [Stats].
    pub fn set_counting(&self, on: bool) {
        self.vm.borrow_mut().set_counting(on);
    }

    /// Counters of the most recent call made while counting was on.
    pub fn stats(&self) -> Stats {
        self.vm.borrow().stats()
    }

    /// Collects garbage at every safe point, for testing. See [`Vm::set_gc_stress`].
    pub fn set_gc_stress(&self, on: bool) {
        self.vm.borrow_mut().set_gc_stress(on);
    }

    /// Garbage collections during the most recent call.
    pub fn collections(&self) -> u64 {
        self.vm.borrow().collections()
    }

    pub fn call(&self, program: &Program, entry: &str, args: &[Value]) -> Result<Value, Error> {
        let mut vm = self
            .vm
            .try_borrow_mut()
            .map_err(|_| "re-entrant calls into the runtime are not supported")?;
        Ok(vm.call(program, entry, args, &self.host, self.limits)?)
    }
}
