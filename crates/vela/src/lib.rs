//! Embedding API for the Vela prototype.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use vela_host::{Completion, Module, Registry};
pub use vela_host::{
    Array, ArrayBuffer, ArrayExt, Cx, Element, ElementKind, Declarations, ErrorKind, Export, FromJs, Function, HostClass, HostError, HostFn, Interrupter,
    IntoArgs, IntoJs, JsString, JsValue, Kind, Member, MemberKind, Methods, Object, ObjectExt, Persistent, Resolver, Task,
    Throw, Typed, TypedArray,
};
pub use vela_vm::{BigInt, Limits, Program, RunError, StackFrame, Stats, UNSETTLED_TOP_LEVEL_AWAIT, Vm};

pub use vela_front::{ENTRY, LoaderConfig, Options, TargetConfig, lint};
pub use vela_vm::Value;

pub mod diagnostic;

/// `#[vela::object]`, `#[vela::function]`, `#[vela::class]` and `#[vela::methods]`: see the
/// `vela_macros` crate.
pub use vela_macros::{class, function, methods, object};

#[doc(hidden)]
pub use vela_host::__class;

/// The exports of `#[vela::function]`s, for [vela_host::Module::functions]:
/// `rt.module("math").functions(vela::functions![add, geometry::area])?`.
#[macro_export]
macro_rules! functions {
    ($($($segment:ident)::+),* $(,)?) => {
        [$($($segment)::+::export()),*]
    };
}

#[doc(hidden)]
pub mod __derive {
    pub use vela_host::{At, Cx, Declarations, FromJs, IntoJs, JsValue, Throw, expected, located};
    pub use vela_vm::Key;
}

/// What host code usually needs: `use vela::prelude::*;`.
pub mod prelude {
    pub use vela_host::{
        Array, ArrayBuffer, ArrayExt, Cx, ErrorKind, FromJs, Function, Handle, IntoJs, Invocation, JsString, JsValue, Kind,
        NativeFn, Object, ObjectExt,
        Persistent, Resolver, Throw, Typed, TypedArray,
    };
    pub use vela_vm::BigInt;
}
mod event_loop;
pub use event_loop::{Job, Poll, Run};

pub type Error = Box<dyn std::error::Error>;

/// A compile stopped by denied lints; their reports are in `Rt::take_diagnostics`.
#[derive(Debug)]
pub struct LintsDenied {
    pub source: String,
    pub count: usize,
}

impl std::fmt::Display for LintsDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let plural = if self.count == 1 { "" } else { "s" };
        write!(f, "could not compile `{}`: {} denied lint{plural}", self.source, self.count)
    }
}

impl std::error::Error for LintsDenied {}

pub struct Rt {
    host: Registry,
    options: Options,
    lints: lint::LintConfig,
    target: TargetConfig,
    loader: LoaderConfig,
    /// What the lints reported in the last compile.
    diagnostics: RefCell<Vec<lint::Diagnostic>>,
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
        #[allow(unused_mut)] // Without addons or Node's modules, nothing more is registered.
        let mut rt = Self {
            host: Registry::default(),
            options: Options {
                use_type_evidence: true,
            },
            lints: lint::LintConfig::new(),
            target: TargetConfig::new(),
            loader: LoaderConfig::default(),
            diagnostics: RefCell::default(),
            limits: Limits::default(),
            vm: RefCell::new(Vm::new()),
            sources: RefCell::default(),
        };
        #[cfg(feature = "napi")]
        rt.register_addons();
        #[cfg(feature = "node")]
        vela_node::install(&mut rt.host);
        rt
    }

    /// `vela:addons`, which loads native addons (`require` of a `.node` file): Node-API,
    /// from `vela-napi`.
    #[cfg(feature = "napi")]
    fn register_addons(&mut self) {
        self.host
            .module("vela:addons")
            .function("load", |cx: &mut Cx, path: String, global: JsValue, node: f64| {
                vela_napi::load(cx, &path, global, node as u32)
            })
            .expect("vela:addons registers once");
    }

    pub fn set_options(&mut self, options: Options) {
        self.options = options;
    }

    /// Lint levels over each file's `tsconfig.json` and `package.json` (see [lint]).
    pub fn set_lints(&mut self, lints: lint::LintConfig) {
        self.lints = lints;
    }

    /// The Node and TypeScript versions to follow, over each program's `package.json`
    /// (`"vela": { "node": "22" }`); the latest of each by default.
    pub fn set_target(&mut self, target: TargetConfig) {
        self.target = target;
    }

    /// How modules are found: Node's `--conditions` and `--preserve-symlinks` flags.
    pub fn set_loader(&mut self, loader: LoaderConfig) {
        self.loader = loader;
    }

    /// The loader settings with the registered host modules.
    fn loader_config(&self) -> LoaderConfig {
        LoaderConfig {
            hosts: Some(self.host.names()),
            host_sources: self.host.sources(),
            prelude_hosts: Some(self.host.prelude_modules()),
            host_exports: Some(self.host.exports()),
            ..self.loader.clone()
        }
    }

    /// What the lints reported in the last compile, warnings and denied lints; emptied.
    pub fn take_diagnostics(&self) -> Vec<lint::Diagnostic> {
        std::mem::take(&mut self.diagnostics.borrow_mut())
    }

    /// Keeps `compiled`'s reports, and fails when one is a denied lint.
    fn checked(&self, path: &Path, compiled: vela_front::Compiled) -> Result<vela_ir::Module, Error> {
        let denied = compiled.denied();
        *self.diagnostics.borrow_mut() = compiled.diagnostics;
        if denied > 0 {
            return Err(Box::new(LintsDenied {
                source: diagnostic::shown(&path.display().to_string()),
                count: denied,
            }));
        }
        Ok(compiled.module)
    }

    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    pub fn module(&mut self, name: impl Into<String>) -> Module<'_> {
        self.host.module(name)
    }

    /// A module given as TypeScript source (see [`Registry::add_source`]): it sees the
    /// prelude's internals, `primordials` among them, as Node's own library does.
    pub fn add_source(&mut self, name: impl Into<String>, text: impl Into<String>) {
        self.host.add_source(name, text);
    }

    pub fn declaration(&self, module: &str) -> Option<String> {
        self.host.declaration(module)
    }

    pub fn compile_file(&self, path: impl AsRef<Path>) -> Result<vela_ir::Module, Error> {
        let path = path.as_ref();
        let compiled = vela_front::compile(path, None, self.options, &self.lints, &self.target, &self.loader_config())
            .map_err(|error| error as Error)?;
        self.checked(path, compiled)
    }

    /// Runs the program at `path` and its event loop until nothing keeps it alive: its
    /// entry's result, read once the loop is done.
    pub fn run(&self, path: impl AsRef<Path>) -> Result<Value, Error> {
        self.run_ir(self.compile_file(path)?, vela_front::ENTRY)
    }

    /// Compiles `source`, shown as `path`, to [Rt::start] it.
    pub fn load_source(&self, path: impl AsRef<Path>, source: &str) -> Result<Program, Error> {
        Ok(Program::new(self.compile_source(path.as_ref(), source)?)?)
    }

    fn compile_source(&self, path: &Path, source: &str) -> Result<vela_ir::Module, Error> {
        self.sources
            .borrow_mut()
            .insert(path.display().to_string(), source.to_string());
        let compiled = vela_front::compile(path, Some(source), self.options, &self.lints, &self.target, &self.loader_config())
            .map_err(|error| error as Error)?;
        self.checked(path, compiled)
    }

    /// Compiles the program at `path`, to [Rt::start] it.
    pub fn load(&self, path: impl AsRef<Path>) -> Result<Program, Error> {
        Ok(Program::new(self.compile_file(path)?)?)
    }

    /// Runs `program`'s main module and the job queues after it. Its event loop runs
    /// from the [Run]: [Run::run_until_idle], or a turn at a time with [Run::poll].
    pub fn start<'rt>(&'rt self, program: &'rt Program) -> Result<Run<'rt>, Error> {
        Run::start(self, program, vela_front::ENTRY)
    }

    /// A handle that stops the run in progress from another thread (a scoped one, as it
    /// borrows the runtime): see [Interrupter::interrupt].
    pub fn interrupter(&self) -> Interrupter<'_> {
        self.host.interrupter()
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
        let module = self.compile_source(path.as_ref(), source)?;
        self.run_ir(module, vela_front::ENTRY)
    }

    /// Runs `entry` of `module`, then its event loop until nothing keeps it alive.
    pub fn run_ir(&self, module: vela_ir::Module, entry: &str) -> Result<Value, Error> {
        let program = Program::new(module)?;
        let mut run = Run::start(self, &program, entry)?;
        run.run_until_idle()?;
        run.result()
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

    /// Calls `entry` in a fresh heap, without an event loop after it.
    pub fn call(&self, program: &Program, entry: &str, args: &[Value]) -> Result<Value, Error> {
        let mut vm = self
            .vm
            .try_borrow_mut()
            .map_err(|_| "re-entrant calls into the runtime are not supported")?;
        Ok(vm.call(program, entry, args, &self.host, self.limits)?)
    }

    fn vm(&self) -> Result<std::cell::RefMut<'_, Vm>, Error> {
        Ok(self
            .vm
            .try_borrow_mut()
            .map_err(|_| "re-entrant calls into the runtime are not supported")?)
    }
}
