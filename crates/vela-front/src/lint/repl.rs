//! Interactive compilation. Each submission is a module with the previous
//! prompt's bindings in scope. Only its new functions have to be lowered.
use crate::*;

mod declarations;
pub mod cache;
pub mod diagnostics;
pub use declarations::Declarations;
pub mod editor;

/// Run the submission's job queues after the editor inspects its completion.
pub const JOBS: &str = "@replJobs";

#[derive(Default)]
pub struct Scope {
    globals: Globals,
    symbols: HashMap<String, Callee>,
    lexical: HashSet<String>,
    modules: Vec<Arc<CachedModule>>,
    next_module: usize,
    next_global: u32,
}

/// A module of a running program or session: its namespace and export bindings point into
/// the heap. CommonJS files share the cache in the loader module itself.
pub(crate) struct CachedModule {
    id: String,
    path: Option<PathBuf>,
    /// See `Unit::query`.
    query: String,
    /// What it imports, by path and query.
    pub(crate) dependencies: Vec<(PathBuf, String)>,
    namespace: Option<Global>,
    top_level_await: bool,
    /// See `Unit::linked`.
    pub(crate) linked: bool,
    globals: Globals,
    symbols: HashMap<String, Callee>,
    /// See `Unit::conflicts`.
    conflicts: Vec<String>,
}

impl CachedModule {
    fn save(unit: &Unit) -> Self {
        // build_namespace has already resolved star exports and aliases.
        let exported = |name: &String| name.starts_with("%export:");
        Self {
            id: unit.id.clone(),
            path: unit.path.clone(),
            query: unit.query.clone(),
            dependencies: Vec::new(),
            top_level_await: unit.source.top_level_await,
            linked: unit.linked,
            namespace: unit.namespace,
            conflicts: unit.conflicts.clone(),
            globals: unit
                .globals
                .iter()
                .filter(|(n, _)| exported(n))
                .map(|(n, g)| (n.clone(), *g))
                .collect(),
            symbols: unit
                .symbols
                .iter()
                .filter(|(n, _)| exported(n))
                .map(|(n, f)| (n.clone(), f.clone()))
                .collect(),
        }
    }

    /// Makes it a unit of `compiler`, to link to: its index.
    pub(crate) fn register(&self, compiler: &mut Compiler) -> usize {
        let index = compiler.units.len();
        if let Some(path) = &self.path {
            compiler.by_path.insert((path.clone(), self.query.clone()), index);
        } else {
            compiler.commonjs_runtime = Some(index);
        }
        let mut unit = Unit {
            id: self.id.clone(),
            path: self.path.clone(),
            query: self.query.clone(),
            loaded: true,
            linked: self.linked,
            namespace: self.namespace,
            globals: self.globals.clone(),
            symbols: self.symbols.clone(),
            conflicts: self.conflicts.clone(),
            source: Source {
                wants_prelude: true,
                top_level_await: self.top_level_await,
                ..Source::default()
            },
            ..Unit::default()
        };
        for local in unit.globals.keys().chain(unit.symbols.keys()) {
            let name = local.strip_prefix("%export:").unwrap();
            unit.exports
                .insert(name.into(), (Export::Local(local.clone()), DUMMY_SP));
        }
        compiler.units.push(unit);
        index
    }
}

/// The modules of a running program that are files, by path and `Unit::query`: code compiled
/// as it runs links to them, and so finds each one's own bindings, run once. Everything such
/// code numbers (modules, globals) follows on from here, so that no two mean the same.
#[derive(Clone, Default)]
pub struct LoadedModules {
    modules: Arc<HashMap<(PathBuf, String), Arc<CachedModule>>>,
    /// See `Compiler::linked_hosts`.
    linked_hosts: Arc<HashSet<String>>,
    next_module: usize,
    next_global: u32,
    /// The first global that is not the program's own.
    first_global: u32,
}

impl std::fmt::Debug for LoadedModules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.modules.keys().map(|(path, query)| format!("{}{query}", path.display()))).finish()
    }
}

impl LoadedModules {
    pub(crate) fn get(&self, key: &(PathBuf, String)) -> Option<Arc<CachedModule>> {
        self.modules.get(key).cloned()
    }
}

impl Compiler<'_> {
    /// The modules there are once this program runs: those it links to, and its own. With
    /// `shares`, what the VM must keep of its own for them.
    pub(crate) fn loaded_modules(&mut self, mut shares: Option<&mut Shares>) -> LoadedModules {
        let mut all = self.loaded.take().map(Arc::unwrap_or_clone).unwrap_or_default();
        if !self.keeps {
            return all;
        }
        for (key, &index) in &self.by_path {
            let unit = &self.units[index];
            if unit.loaded && all.modules.get(key).is_some_and(|known| known.namespace == unit.namespace) {
                continue;
            }
            let mut module = CachedModule::save(unit);
            // The library knows what a `vm` module imports.
            let dependencies = if self.vm_module(index).is_some() { None } else { Some(unit.dependencies()) };
            module.dependencies = dependencies
                .into_iter()
                .flatten()
                .filter_map(|dependency| {
                    let unit = &self.units[dependency];
                    Some((unit.path.clone()?, unit.query.clone()))
                })
                .collect();
            if let Some(shares) = &mut shares {
                shares.functions.push(format!("{}:@init", unit.id));
                shares.functions.extend(module.symbols.values().filter_map(|callee| match callee {
                    Callee::Local(name) => Some(name.clone()),
                    Callee::Host { .. } => None,
                }));
                shares.globals.extend(module.globals.values().chain(&module.namespace).map(|global| global.slot));
            }
            Arc::make_mut(&mut all.modules).insert(key.clone(), Arc::new(module));
        }
        all.next_module = self.next_module;
        all.next_global = self.next_global;
        if shares.is_none() {
            all.linked_hosts = Arc::new(self.linked_hosts.clone());
            all.first_global = self.next_global;
        }
        all
    }
}

pub enum ExportBinding<'a> {
    Slot(u32),
    Function(&'a str),
}

impl Scope {
    /// Keep the bootstrap formatter callable by the host only.
    pub fn take_formatter(&mut self) -> Option<String> {
        self.globals.remove("replInspect");
        self.symbols.remove("replInspect");
        match self.symbols.remove("replFormat")? {
            Callee::Local(id) => Some(id),
            _ => None,
        }
    }

    fn declarations(&self, source: &Source) -> Result<HashSet<String>> {
        let mut lexical = self.lexical.clone();
        let mut check = |id: &ast::Ident, is_lexical: bool| -> Result<()> {
            let name = id.sym.as_str();
            if id.span.is_dummy() || name.starts_with('%') {
                return Ok(());
            }
            if self.lexical.contains(name)
                || (is_lexical && (self.globals.contains_key(name) || self.symbols.contains_key(name)))
            {
                return Err(source.error(
                    Some(id.span),
                    format!("SyntaxError: Identifier '{name}' has already been declared"),
                ));
            }
            if is_lexical {
                lexical.insert(name.to_owned());
            }
            Ok(())
        };
        for item in &source.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => match decl {
                    ast::Decl::Var(var) => {
                        for binding in &var.decls {
                            for id in super::pattern_names(&binding.name) {
                                check(id, var.kind != ast::VarDeclKind::Var)?;
                            }
                        }
                    }
                    ast::Decl::Class(class) => check(&class.ident, true)?,
                    ast::Decl::Fn(function) => check(&function.ident, false)?,
                    _ => {}
                },
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => {
                    for spec in &import.specifiers {
                        check(spec.local(), true)?;
                    }
                }
                _ => {}
            }
        }
        Ok(lexical)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.globals
            .keys()
            .chain(self.symbols.keys())
            .map(String::as_str)
            .filter(|s| !s.starts_with('%'))
    }

    pub fn slot(&self, name: &str) -> Option<u32> {
        self.globals.get(name).map(|g| g.slot)
    }

    pub fn function(&self, name: &str) -> Option<&str> {
        match self.symbols.get(name)? {
            Callee::Local(id) => Some(id),
            _ => None,
        }
    }

    /// Read namespace exports through their immutable binding metadata.
    /// Ordinary object accessors remain off limits to the editor.
    pub fn namespace_export(&self, slot: u32, name: &str) -> Option<ExportBinding<'_>> {
        if let Some(module) = self.modules.iter().find(|module| module.namespace.is_some_and(|global| global.slot == slot)) {
            let local = format!("%export:{name}");
            if let Some(global) = module.globals.get(&local) {
                return Some(ExportBinding::Slot(global.slot));
            }
            return match module.symbols.get(&local)? {
                Callee::Local(id) => Some(ExportBinding::Function(id)),
                _ => None,
            };
        }
        let library = Library::shared()?;
        let module = library.units.iter().find(|unit| unit.namespace == slot)?;
        match &module.exports.get().iter().find(|(key, _)| key == name)?.1 {
            LibraryExport::Global(global) => Some(ExportBinding::Slot(global.slot)),
            LibraryExport::Function(id) => Some(ExportBinding::Function(id)),
            LibraryExport::Namespace(id) => library
                .units
                .iter()
                .find(|unit| &unit.name == id)
                .map(|unit| ExportBinding::Slot(unit.namespace)),
            LibraryExport::Host { .. } => None,
        }
    }

    pub fn global_object(&self) -> Option<u32> {
        Some(Prelude::shared().ok()?.globals.get("globalObject")?.slot)
    }

    pub fn slots(&self) -> u32 {
        self.next_global
    }

    pub fn compile(
        &self,
        path: &Path,
        text: &str,
        loader: LoaderConfig,
        options: Options,
        config: &TargetConfig,
    ) -> Result<(Self, Module)> {
        let dir = path.parent().unwrap_or(Path::new("."));
        let target = target::Target::resolve(dir, config).map_err(|(_, message)| {
            Box::new(CompileError {
                message,
                ..Default::default()
            })
        })?;
        let prelude = Prelude::shared()?;
        let library = Library::shared().filter(|lib| lib.fits(&loader, options));
        let first = self.next_module == 0;
        let mut compiler = Compiler {
            next_global: self
                .next_global
                .max(library.map_or(prelude.next_global, |lib| lib.next_global)),
            next_module: self.next_module,
            library,
            loader: &loader,
            target,
            options,
            ..Default::default()
        };
        if !first {
            compiler.linked_prelude = Some(prelude);
            compiler.library_used = library.is_some();
        }
        let mut source = compiler.sources.parse(path, prepare(text).into(), Some(target), true)?;
        restore_imports(&mut source, text);
        if text.contains("import") || text.contains("require") || text.contains("export") {
            for module in &self.modules {
                module.register(&mut compiler);
            }
        }
        let lexical = if first {
            HashSet::default()
        } else {
            self.declarations(&source)?
        };
        let declaration = matches!(
            source.body.last(),
            Some(ast::ModuleItem::Stmt(ast::Stmt::Decl(_)))
        );
        if text.contains("require") && modules::uses_commonjs(&source.body) {
            let helper = compiler.sources.parse(
                path,
                "import {createRequire} from 'node:module'; const require = createRequire(import.meta.url);"
                    .into(),
                Some(target),
                true,
            )?;
            source.dynamic |= helper.dynamic;
            source.body.splice(..0, helper.body);
        }
        if declaration {
            source.body.extend(
                modules::synthesize("void 0;")
                    .into_iter()
                    .map(ast::ModuleItem::Stmt),
            );
        }
        source.wants_prelude = true;
        let location = if path.is_absolute() {
        path.to_owned()
    } else {
        std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
    };
        let entry = compiler
            .add(None, source, location.parent().map(Path::to_owned))
            .map_err(|mut error| {
                diagnostics::compile_hint(&mut error);
                error
            })?;
        compiler.units[entry].path = Some(location);
        let unit = &mut compiler.units[entry];
        for (name, span) in &unit.requests {
            if matches!(unit.resolved.get(name), Some(Dependency::Host(_)))
                && packages::is_builtin(name)
                && !compiler
                    .loader
                    .hosts
                    .as_ref()
                    .is_some_and(|hosts| hosts.contains(name))
            {
                let code = "ERR_UNKNOWN_BUILTIN_MODULE";
                let message = format!("Built-in module '{name}' is unavailable in Vela");
                if !unit.lazy.contains(name) {
                    return Err(unit.source.error(Some(*span), format!("{message} [{code}]")));
                }
                // A require must throw at its call site and import() must
                // return a rejected promise, so callers can handle either.
                unit.resolved.insert(
                    name.clone(),
                    Dependency::Failed {
                        code,
                        message,
                        type_error: false,
                    },
                );
            }
        }
        let declared = |name: &String| {
            unit.globals.contains_key(name)
                || unit.symbols.contains_key(name)
                || unit.imports.contains_key(name)
        };
        let globals: Vec<_> = self.globals.iter().filter(|(n, _)| !declared(n)).collect();
        let symbols: Vec<_> = self.symbols.iter().filter(|(n, _)| !declared(n)).collect();
        unit.globals
            .extend(globals.into_iter().map(|(n, g)| (n.clone(), *g)));
        unit.symbols
            .extend(symbols.into_iter().map(|(n, f)| (n.clone(), f.clone())));
        if first && compiler.loader.host_sources.contains_key(BOOTSTRAP) {
            compiler.bootstrap = Some(compiler.host_source(BOOTSTRAP)?);
        }
        let mut modules = self.modules.clone();
        let awaits = compiler.graphs_that_await();
        let mut new_modules = Vec::new();
        for index in entry + 1..compiler.units.len() {
            let unit = &compiler.units[index];
            if compiler.commonjs_runtime == Some(index) || (unit.path.is_some() && unit.commonjs.is_none()) {
                // The async evaluation plan already schedules dependencies.
                // A synchronous guard must not also invoke those initializers.
                if awaits[index] {
                    compiler.async_lazy.insert(index);
                }
                compiler.namespace_global(index);
                // Use the compiler's normal once-only initializer for both
                // static and lazy imports, including later submissions.
                compiler.required_modules.insert(index);
                new_modules.push(index);
            }
        }
        compiler.link_and_compile(entry)?;
        for index in new_modules {
            modules.push(Arc::new(CachedModule::save(&compiler.units[index])));
        }
        let unit = &mut compiler.units[entry];
        let scope = Self {
            modules,
            lexical,
            globals: std::mem::take(&mut unit.globals),
            symbols: std::mem::take(&mut unit.symbols),
            next_module: compiler.next_module,
            next_global: compiler.next_global,
        };
        // finish() emits a one-time initialization of the target Node version.
        compiler.version_set = !first;
        Ok((scope, compiler.finish_with_jobs(if first { Jobs::Last } else { Jobs::Apart(JOBS) })))
    }
}

/// What runtime compiles (`eval`, `Function`, a computed `require`) share: how they find
/// modules, and whether the shared [Library] is what that gives. Checking hashes all of
/// the host's sources, so it happens once, not for every file.
pub struct EvalLoader {
    loader: std::rc::Rc<LoaderConfig>,
    files: packages::Files,
    options: Options,
    library: std::cell::OnceCell<Option<&'static Library>>,
    /// Files at least this long leave their functions until they are called.
    waits_from: usize,
    /// Compiled code of earlier runs, for the files `require` loads.
    cache: std::rc::Rc<cache::Cache>,
    /// The modules of the program that runs, and of what was compiled since.
    modules: std::cell::RefCell<Arc<LoadedModules>>,
    /// What hooks gave the code that is compiled now.
    hooked: std::cell::RefCell<Option<Arc<crate::hooked::Hooked>>>,
    /// The file being compiled for `require` is TypeScript.
    typescript: std::cell::Cell<bool>,
}

/// What [compile_eval] makes: `@init` returns the script's completion value.
pub struct Evaluated {
    pub module: Module,
    pub prelude_globals: u32,
    /// The code of the functions that are stubs in `module`, if any is.
    pub late: Option<Box<dyn FunctionSource>>,
    /// What its stack frames call it, and the text they are in.
    pub file: String,
    pub text: Arc<str>,
    /// Its functions and globals that code compiled later may name. `None`: it is numbered
    /// on its own, not after the program's modules ([LoadedModules]).
    pub shares: Option<Shares>,
    /// Running it once more is what compiling its text again and running that is.
    pub again: bool,
}

pub use vela_ir::Shares;

/// Below this, parsing functions again costs more than compiling all of them at once.
const WAITS_FROM: usize = 2048;

impl EvalLoader {
    pub fn new(loader: LoaderConfig, options: Options) -> Self {
        Self {
            files: packages::Files::of(&loader),
            loader: loader.into(),
            options,
            library: std::cell::OnceCell::new(),
            waits_from: WAITS_FROM,
            cache: Default::default(),
            modules: Default::default(),
            hooked: Default::default(),
            typescript: Default::default(),
        }
    }

    /// Compiles a file `require` loads, whose format may be TypeScript's.
    pub fn with_format<T>(&self, format: crate::hooked::Format, compile: impl FnOnce() -> T) -> T {
        let outer = self.typescript.replace(format.typescript());
        let made = compile();
        self.typescript.set(outer);
        made
    }

    /// Compiles with the modules hooks gave: no kept code of a file is theirs.
    pub fn with_hooked<T>(&self, hooked: crate::hooked::Hooked, compile: impl FnOnce() -> T) -> T {
        *self.hooked.borrow_mut() = Some(Arc::new(hooked));
        let made = compile();
        *self.hooked.borrow_mut() = None;
        made
    }

    pub(crate) fn modules(&self) -> Arc<LoadedModules> {
        self.modules.borrow().clone()
    }

    /// Where what files compile to is kept, once it has a place.
    pub fn cache(&self) -> &std::rc::Rc<cache::Cache> {
        &self.cache
    }

    /// The same, if it has one. Not with another [waits_from](Self::waits_from): that is for
    /// comparing what is compiled when.
    fn kept(&self) -> Option<&std::rc::Rc<cache::Cache>> {
        Some(&self.cache).filter(|cache| self.waits_from == WAITS_FROM && cache.is_on() && self.hooked.borrow().is_none())
    }

    /// For compiling one of its files again.
    fn without_cache(&self) -> Self {
        Self {
            loader: self.loader.clone(),
            files: packages::Files::of(&self.loader),
            options: self.options,
            library: self.library.clone(),
            waits_from: self.waits_from,
            cache: Default::default(),
            modules: Default::default(),
            hooked: Default::default(),
            typescript: Default::default(),
        }
    }

    /// The globals code compiled here starts after.
    fn prelude_globals(&self) -> Result<u32> {
        Ok(match self.library() {
            Some(library) => library.next_global,
            None => Prelude::shared()?.next_global,
        })
    }

    /// A program starts, with these modules.
    pub fn starts(&self, modules: &LoadedModules) {
        *self.modules.borrow_mut() = Arc::new(modules.clone());
    }

    pub fn config(&self) -> &LoaderConfig {
        &self.loader
    }

    /// What the program's own resolving has found.
    pub fn files(&self) -> &packages::Files {
        &self.files
    }

    /// Takes the flags of `loader`; what host modules there are stays.
    pub fn set_flags(&mut self, loader: &LoaderConfig) {
        let own = std::rc::Rc::make_mut(&mut self.loader);
        own.on_load = loader.on_load;
        own.conditions.clone_from(&loader.conditions);
        own.expose_internals = loader.expose_internals;
        own.gates = loader.gates;
        own.package_map.clone_from(&loader.package_map);
        own.functions_ahead = loader.functions_ahead;
        own.no_addons = loader.no_addons;
        own.no_require_module = loader.no_require_module;
        own.preserve_symlinks = loader.preserve_symlinks;
        self.files = packages::Files::of(loader);
    }

    /// Leaves functions until they are called in files from `length` bytes on: 0 for all,
    /// `usize::MAX` for none.
    pub fn waits_from(mut self, length: usize) -> Self {
        self.waits_from = length;
        self
    }

    /// See [waits_from](Self::waits_from).
    pub fn waiting_from(&self) -> usize {
        self.waits_from
    }

    fn library(&self) -> Option<&'static Library> {
        *self
            .library
            .get_or_init(|| Library::shared().filter(|lib| lib.fits(&self.loader, self.options)))
    }
}

/// The CommonJS file at `path` as `require` compiles it. `None` when it cannot be read.
pub fn required(path: &Path, eval: &EvalLoader) -> Result<Option<Evaluated>> {
    let Ok(text) = crate::files::read_to_string(path) else { return Ok(None) };
    let typescript = path.extension().is_some_and(|extension| extension == "ts" || extension == "cts" || extension == "tsx");
    let format = if typescript { crate::hooked::Format::CommonJsTypescript } else { crate::hooked::Format::CommonJs };
    eval.with_format(format, || compile_eval(path, &text, eval, true)).map(Some)
}

/// Compiles all of the CommonJS file at `path` as `require` loads it, the functions that would wait
/// for a call too: for the cache to have it.
pub fn compile_required(path: &Path, eval: &EvalLoader) -> Result<()> {
    let Some(made) = required(path, eval)? else { return Ok(()) };
    let Some(mut late) = made.late else { return Ok(()) };
    let stubs = |functions: &[vela_ir::Function]| functions.iter().filter(|function| function.blocks.is_empty()).map(|function| function.name.clone()).collect::<Vec<_>>();
    let mut left = stubs(&made.module.functions);
    while let Some(name) = left.pop() {
        match late.compile(&name) {
            Ok(functions) => left.extend(stubs(&functions)),
            // It says so when it is called.
            Err(_) => continue,
        }
    }
    Ok(())
}

/// Compiles a JavaScript source string for runtime `eval()` / `Function()` / dynamic `require()`.
/// Links against the shared prelude (so all built-ins and globalThis hooks work) and returns
/// `(module, prelude_globals)` where `@init` returns the script's completion value. That is
/// with `wrapper` the function Node runs a CommonJS module in, whose body `text` is.
pub fn compile_eval(
    path: &Path,
    text: &str,
    eval: &EvalLoader,
    wrapper: bool,
) -> Result<Evaluated> {
    compile_eval_script(path, text, eval, wrapper, None, None)
}

/// What a classic script is, for what its declarations do to the global scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScriptKind<'a> {
    /// A `vm` script: its `let`, `const` and `class` stay visible to the next script.
    Vm(Origin),
    /// Indirect `eval` code: that of a direct one which is given nothing.
    IndirectEval,
    /// The code of a direct `eval`: what is visible where it is called, as the call says it,
    /// and what kind the objects names are looked up in there are (see [crate::eval]).
    DirectEval { scope: &'a str, objects: &'a str },
    /// The one function expression `Function` and its kin make, in parentheses: global code
    /// as well. Its body starts at this byte of the text, which is checked.
    Function(u32),
    /// The same for `vm.compileFunction`.
    VmFunction(Option<u32>, Origin),
}

impl ScriptKind<'_> {
    /// Whether `eval` or `Function` made it, and not `vm`.
    pub fn is_eval(self) -> bool {
        !matches!(self, ScriptKind::Vm(_) | ScriptKind::VmFunction(..))
    }

    fn origin(self) -> Origin {
        match self {
            ScriptKind::Vm(origin) | ScriptKind::VmFunction(_, origin) => origin,
            ScriptKind::IndirectEval | ScriptKind::DirectEval { .. } | ScriptKind::Function(_) => Origin::default(),
        }
    }
}

/// The code of the function of `kind` (`function`, `async function*` and so on) that `Function`
/// and its kin make of `params` and `body`, and the byte its body starts at (see
/// [ScriptKind::Function]).
pub fn function_text(kind: &str, params: &str, body: &str) -> (String, u32) {
    let head = format!("({kind} anonymous({params}\n) ");
    let body_at = head.len() as u32;
    (head + "{\n" + body + "\n})", body_at)
}

/// Refuses parameters or a body that end the function early, or start its body late: the
/// text around them would mean something else than it says.
pub(crate) fn check_function(source: &crate::Source, body_at: u32) -> Result<()> {
    use std::cmp::Ordering;
    // The first function in it, which is all there may be.
    let Some(ast::ModuleItem::Stmt(ast::Stmt::Expr(statement))) = source.body.first() else {
        return Err(source.error(None, "SyntaxError: Unexpected token '}'"));
    };
    let mut first = &*statement.expr;
    loop {
        first = match first {
            ast::Expr::Paren(inner) => &inner.expr,
            ast::Expr::Seq(list) => &list.exprs[0],
            ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), .. }) => callee,
            _ => break,
        };
    }
    let (whole, start) = (statement.expr.span(), statement.span.lo.0);
    let place = first.as_fn_expr().and_then(|made| made.function.body.as_ref()).map(|body| (body.span.lo.0 - start).cmp(&body_at));
    let problem = match place {
        Some(Ordering::Equal) if (whole.hi.0 - whole.lo.0) as usize == source.text.len() && matches!(&*statement.expr, ast::Expr::Paren(inner) if inner.expr.is_fn_expr()) => return Ok(()),
        Some(Ordering::Greater) => "Unexpected end of arg string",
        Some(Ordering::Less) => "Arg string terminates parameters early",
        _ => "Unexpected token '}'",
    };
    Err(source.error(None, format!("SyntaxError: {problem}")))
}

/// Like [compile_eval], and with `script` a classic script: its `var` and function
/// declarations become properties of the global object, and its `let`, `const` and
/// `class` bindings stay visible to the next script in the same context. `referrer`: the
/// file whose code gave the text to `eval` or `Function`, which its `import()`s start from.
pub fn compile_eval_script(
    path: &Path,
    text: &str,
    eval: &EvalLoader,
    wrapper: bool,
    script: Option<ScriptKind<'_>>,
    referrer: Option<&Path>,
) -> Result<Evaluated> {
    if wrapper && let Some(on_load) = eval.loader.on_load {
        on_load(path);
    }
    let text = sources::unmarked(text.into());
    let Some(cache) = eval.kept().filter(|_| wrapper && script.is_none()) else {
        return compile_again(path, &text, eval, wrapper, script, referrer).map(|(made, _)| made);
    };
    if let Some(found) = cache.find(path, &text, eval) {
        return Ok(found);
    }
    let (mut made, alone) = compile_again(path, &text, eval, wrapper, script, referrer)?;
    if alone {
        cache.keep(path, &mut made, eval);
    }
    Ok(made)
}

/// What stack frames call `path` (`foo.js`, or `<eval>.js`), and `sourceLine` looks it up by.
fn shown(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned()).display().to_string()
}

/// [compile_now], and once more without the code that was kept if that fails.
fn compile_again(
    path: &Path,
    text: &Arc<str>,
    eval: &EvalLoader,
    wrapper: bool,
    kind: Option<ScriptKind<'_>>,
    referrer: Option<&Path>,
) -> Result<(Evaluated, bool)> {
    attempts(|attempt, again| compile_now(path, text, eval, wrapper, kind, referrer, attempt, again))
}

/// [compile_eval] without the cache, and whether what it made depends on nothing but the
/// file's path and text, the options and this build: no other module was linked in.
#[allow(clippy::too_many_arguments)]
fn compile_now(
    path: &Path,
    text: &Arc<str>,
    eval: &EvalLoader,
    wrapper: bool,
    kind: Option<ScriptKind<'_>>,
    referrer: Option<&Path>,
    attempt: Attempt,
    again: &mut Again,
) -> Result<(Evaluated, bool)> {
    let target = target::Target::default();
    let prelude = Prelude::shared()?;
    // A runtime import shares the initialized library with its caller. Only
    // the newly compiled modules need fresh global slots.
    let library = eval.library();
    let mut prelude_globals = eval.prelude_globals()?;
    let file_name = path.file_name().and_then(|name| name.to_str());
    let origin = kind.map_or_else(Origin::default, ScriptKind::origin);
    let mut compiler = Compiler {
        defers: true,
        fresh: attempt.fresh,
        code: eval.kept().cloned(),
        hooked: eval.hooked.borrow().clone(),
        asks: origin.imports,
        imports: matches!(file_name, Some(IMPORT_EVAL | ENTRY_EVAL)),
        imports_main: file_name == Some(ENTRY_EVAL),
        next_global: prelude_globals,
        next_module: 1,
        library,
        library_used: library.is_some(),
        loader: &eval.loader,
        target,
        options: eval.options,
        wait: text.len() >= eval.waits_from,
        waits_from: Some(eval.waits_from),
        ..Default::default()
    };
    compiler.sources.files = packages::Files::of(&eval.loader);
    compiler.linked_prelude = Some(prelude);
    compiler.version_set = true;
    let asked = kind;
    // A script or eval code, strict or not, may declare a function twice; a module may not.
    let repeats = kind.is_some();
    let given = match kind {
        Some(ScriptKind::DirectEval { scope, objects }) => Some(crate::eval::Given::read(scope, objects)),
        Some(ScriptKind::IndirectEval) => Some(crate::eval::Given::read(crate::eval::GLOBAL, "")),
        _ => None,
    };
    let script = kind.is_some();
    let shape = match kind {
        _ if wrapper => Shape::Wrapper { typescript: eval.typescript.get() },
        _ if let Some(given) = &given => Shape::Direct(given),
        Some(kind) => Shape::Script(crate::desugar::Script { lexical: matches!(kind, ScriptKind::Vm(_)) }),
        None => Shape::Eval,
    };
    // A file `require` loads with `import()`s is kept as modules are, unless its functions wait.
    // They do not when the program asked for it to be kept.
    let asked_for = compiler.code.as_ref().is_some_and(|code| code.in_directory());
    let key = (wrapper && kind.is_none() && (!compiler.wait || asked_for)).then(|| cache::Key::required(path));
    let kept = key.as_ref().and_then(|key| compiler.kept(key, text, 0));
    let mut parsed = match &kept {
        Some(_) => None,
        None => Some(compiler.sources.parse_as(shape, path, text.clone(), None, true)?),
    };
    if let Some(source) = &mut parsed {
        source.origin = origin;
        source.eval = kind.is_some_and(ScriptKind::is_eval);
    }
    // It may link to the program's modules, and add to them. A file `require` loads that
    // imports nothing cannot: numbered on its own, its code can be kept for another run.
    let shares = !wrapper || parsed.as_ref().is_none_or(|source| source.imports);
    if key.is_some() && shares {
        compiler.wait = false;
    }
    if shares {
        let modules = eval.modules.borrow().clone();
        if modules.first_global != 0 {
            prelude_globals = modules.first_global;
            compiler.next_global = modules.next_global;
            compiler.next_module = modules.next_module;
        }
        compiler.linked_hosts = HashSet::clone(&modules.linked_hosts);
        compiler.loaded = Some(modules);
        compiler.keeps = compiler.compiles_later();
    }
    let text = parsed.as_ref().map_or(text, |source| &source.text).clone();
    if let Some(source) = &mut parsed {
        if let Some(ScriptKind::Function(body_at) | ScriptKind::VmFunction(Some(body_at), _)) = asked {
            check_function(source, body_at)?;
        }
        if repeats {
            keep_last_functions(&mut source.body);
        }
        // An empty script completes with `undefined`. A script that ends in a declaration
        // keeps the value before it, which the compiler already tracks.
        if source.body.is_empty() {
            source.body.extend(
                modules::synthesize("void 0;")
                    .into_iter()
                    .map(ast::ModuleItem::Stmt),
            );
        }
        source.wants_prelude = true;
    }
    let imports = parsed.as_ref().is_none_or(|source| source.imports);
    // A template's strings belong to the one text that has it.
    let runs_again = !imports && !text.contains('`') && parsed.as_ref().is_some_and(|source| source.each_run);
    // Only what it imports is looked for from there.
    let location = if path.is_absolute() || !imports {
        path.to_owned()
    } else {
        std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
    };
    // A classic `vm` script's frames name its `filename` as given (`REPL1`,
    // `evalmachine.<anonymous>`), as V8's do.
    let shown = if script { path.display().to_string() } else { shown(path) };
    let referrer = referrer.map(|file| match file.to_str().filter(|file| file.starts_with("file:")) {
        Some(url) => url::Url::parse(url).ok().and_then(|url| crate::modules::file_path(&url)).unwrap_or(location.clone()),
        None => file.to_owned(),
    });
    let location = referrer.unwrap_or(location);
    let base = location.parent().map(Path::to_owned);
    let entry = match (parsed, kept) {
        (Some(source), _) => {
            compiler.keeping = key.filter(|_| shares && compiler.code.is_some()).map(|key| (key, 0));
            compiler.add(None, source, base)
        }
        (None, Some(kept)) => compiler.add_kept_as(None, *kept, path, text.clone(), base),
        (None, None) => unreachable!("parsed when nothing was kept"),
    };
    again.kept = compiler.used_kept;
    let entry = entry?;
    compiler.load_vm_modules()?;
    // `require()` of an ES module: link the facade (`__esModule` beside a default) before
    // the module runs. A plain `import *` would hand back the namespace without it.
    if file_name == Some(REQUIRE_ESM_EVAL) {
        compiler.link_require_facade(entry)?;
    }
    compiler.units[entry].path = Some(location);
    let redeclares = compiler.units[entry].source.redeclares;
    let linked = compiler.link_and_compile(entry);
    again.kept = compiler.used_kept;
    linked.map_err(|mut error| {
        error.module_syntax |= redeclares;
        error
    })?;
    let alone = !shares && compiler.units.len() == 1 && compiler.units[entry].created_requires.is_none();
    let shares = shares.then(|| {
        let mut shares = Shares::default();
        // Added to in place, when nobody else has them.
        eval.modules.take();
        eval.modules.replace(Arc::new(compiler.loaded_modules(Some(&mut shares))));
        shares
    });
    let entry_id = compiler.units[entry].id.clone();
    if let Some(stubs) = compiler.stubs.get_mut(&entry_id) {
        stubs.from_file(&shown);
    }
    let late = compiler.left(|unit| wrapper && unit.id == entry_id, Some((entry_id.clone(), shown.clone())));
    let mut module = compiler.finish_with_jobs(Jobs::None);
    // Nothing else names the code of a script that imports nothing: it is the entry itself.
    if script
        && !imports
        && let Some(entry) = module.functions.pop_if(|entry| matches!(entry.blocks.as_slice(), [block] if matches!(block.instructions.as_slice(), [Instruction { op: Op::Call { .. }, .. }])))
        && let Op::Call { function: name, .. } = &entry.blocks[0].instructions[0].op
    {
        match module.functions.iter_mut().find(|function| function.name == *name) {
            Some(function) => function.name = ENTRY.into(),
            None => module.functions.push(entry),
        }
    }
    for function in &mut module.functions {
        // Those of modules it loads are in files of their own.
        let own = function.name.split_once(':').is_none_or(|(unit, _)| unit == entry_id);
        // One compiled ahead of `Function` texts says where its call is.
        if own && !function.file.is_empty() && crate::made::number(&function.name).is_none() {
            function.file = shown.clone();
        }
    }
    Ok((Evaluated { module, prelude_globals, late, file: shown, text, shares, again: runs_again }, alone))
}

/// Drops the top-level functions that a later one of the same name replaces before any
/// code runs.
fn keep_last_functions(body: &mut Vec<ast::ModuleItem>) {
    let mut seen = HashSet::default();
    let mut keep: Vec<bool> = body
        .iter()
        .rev()
        .map(|item| match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(declaration))) => seen.insert(declaration.ident.sym.clone()),
            _ => true,
        })
        .collect();
    body.retain(|_| keep.pop().unwrap_or(true));
}

/// One editor line. Refresh on the next prompt so installs and edits show up.
pub struct ImportCompletions {
    dir: PathBuf,
    installed: std::cell::OnceCell<Vec<String>>,
    subpaths: HashMap<(String, bool), packages::completion::Subpaths>,
    exports: HashMap<String, Vec<String>>,
}

fn package_dirs(dir: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.')
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "@-_~.".contains(c))
            {
                return None;
            }
            let kind = entry.file_type().ok()?;
            (kind.is_dir() || (kind.is_symlink() && entry.path().is_dir())).then(|| (name, entry.path()))
        })
}

impl ImportCompletions {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            installed: Default::default(),
            subpaths: HashMap::default(),
            exports: HashMap::default(),
        }
    }

    pub fn installed(&self) -> &[String] {
        self.installed.get_or_init(|| {
            let mut names = Vec::new();
            for root in commonjs::node_module_paths(&self.dir) {
                for (name, path) in package_dirs(Path::new(&root)) {
                    if name.starts_with('@') {
                        for (child, _) in package_dirs(&path) {
                            names.push(format!("{name}/{child}"));
                        }
                    } else if !packages::is_builtin(&name) {
                        names.push(name);
                    }
                }
            }
            names.sort();
            names.dedup();
            names
        })
    }

    pub fn directory(&self) -> &Path {
        &self.dir
    }

    pub fn package_names(&mut self, prefix: &str, require: bool) -> &[String] {
        let Some(name) = self
            .installed()
            .iter()
            .find(|name| {
                prefix
                    .strip_prefix(name.as_str())
                    .is_some_and(|tail| tail.starts_with('/'))
            })
            .cloned()
        else {
            return self.installed();
        };
        let package_len = name.len();
        self.subpaths
            .entry((name, require))
            .or_insert_with_key(|(name, _)| {
                let mode = if require {
                    packages::Mode::Require
                } else {
                    packages::Mode::Import
                };
                let module_sync = target::Target::resolve(&self.dir, &TargetConfig::default())
                    .is_ok_and(|target| target.require_module());
                packages::completion::subpaths(&self.dir, name, mode, module_sync)
            })
            .names(package_len, prefix)
    }

    /// Parse a placeholder in the gap so empty lists, comments and aliases
    /// use the same grammar as a submitted import. Only complete the source name.
    pub fn named_imports(&mut self, left: &str, right: &str) -> Option<(String, Vec<String>)> {
        let module = parse(&format!("{left}__vela_completion{right}"))?;
        // parse() uses a fresh source map whose first byte is position 1.
        let cursor = left.len() + 1;
        for item in module.body {
            let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item else {
                continue;
            };
            if import.type_only || !(import.span.lo.0 as usize..import.span.hi.0 as usize).contains(&cursor) {
                continue;
            }
            let mut used = HashSet::default();
            let mut found = false;
            for spec in &import.specifiers {
                if let ast::ImportSpecifier::Named(named) = spec {
                    if named.span.lo.0 as usize == cursor && !named.is_type_only {
                        found = true;
                    } else if let Some(name) = &named.imported {
                        used.insert(export_name(name)?);
                    } else {
                        used.insert(named.local.sym.as_str());
                    }
                }
            }
            if !found {
                return None;
            }
            let specifier = import.src.value.as_str()?;
            let names = self.exports.entry(specifier.to_owned()).or_insert_with(|| {
                let mut names = Vec::new();
                if let Ok(target) = target::Target::resolve(&self.dir, &TargetConfig::default()) {
                    collect_exports(
                        &self.dir,
                        specifier,
                        packages::Mode::Import,
                        target,
                        &mut HashSet::default(),
                        &mut names,
                    );
                }
                names.retain(|name| name != "default");
                names.sort();
                names.dedup();
                names
            });
            return Some((
                specifier.to_owned(),
                names
                    .iter()
                    .filter(|name| !used.contains(name.as_str()))
                    .cloned()
                    .collect(),
            ));
        }
        None
    }
}

fn export_name(name: &ast::ModuleExportName) -> Option<&str> {
    match name {
        ast::ModuleExportName::Ident(id) => Some(id.sym.as_str()),
        ast::ModuleExportName::Str(s) => s.value.as_str(),
    }
}

// Read module metadata without instantiating code. Limit the re-export graph
// and individual source sizes so a completion cannot walk an entire project.
fn collect_exports(
    dir: &Path,
    specifier: &str,
    mode: packages::Mode,
    target: target::Target,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<String>,
) {
    if packages::is_builtin(specifier) {
        let bare = specifier.strip_prefix("node:").unwrap_or(specifier);
        if !bare.starts_with("internal/")
            && let Some(unit) = Library::shared().and_then(|lib| {
                lib.units
                    .iter()
                    .find(|unit| unit.name.strip_prefix("node:") == Some(bare))
            })
        {
            out.extend(unit.exports.get().iter().map(|(name, _)| name.clone()));
        }
        return;
    }
    if seen.len() >= 32 {
        return;
    }
    let path = if specifier.starts_with("./") || specifier.starts_with("../") {
        let Some(modules::Found::Code(path)) = modules::resolve(dir, specifier) else {
            return;
        };
        path
    } else {
        let conditions = packages::conditions(mode, target.require_module(), Default::default());
        let Ok(Some((modules::Found::Code(path), _))) =
            packages::resolve(&Default::default(), specifier, dir, mode, &conditions, false, false)
        else {
            return;
        };
        path
    };
    let Ok(path) = path.canonicalize() else { return };
    if !seen.insert(path.clone())
        || !path.metadata().is_ok_and(|m| m.is_file() && m.len() <= 1_048_576)
        || path.extension().is_some_and(|ext| ext == "node" || ext == "json")
    {
        return;
    }
    let Ok(text) = crate::files::read_to_string(&path) else {
        return;
    };
    let Ok(source) = Source::parse(&path, text.into(), None, true) else {
        return;
    };
    let Some(dir) = path.parent() else { return };
    if source.commonjs {
        let info = commonjs::CommonJs::read(&source.body, &source.text, source.file.start, target.merve_lexer());
        out.extend(info.names);
        for dep in info.reexports {
            collect_exports(dir, &dep, packages::Mode::Require, target, seen, out);
        }
        return;
    }
    for item in source.body {
        match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(list)) => {
                for spec in &list.specifiers {
                    let name = match spec {
                        ast::ExportSpecifier::Named(n) if !n.is_type_only => {
                            n.exported.as_ref().unwrap_or(&n.orig)
                        }
                        ast::ExportSpecifier::Namespace(n) => &n.name,
                        _ => continue,
                    };
                    if let Some(name) = export_name(name) {
                        out.push(name.to_owned());
                    }
                }
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(all)) => {
                if let Some(src) = all.src.value.as_str() {
                    collect_exports(dir, src, packages::Mode::Import, target, seen, out);
                }
            }
            _ => {}
        }
    }
}

pub fn complete_input(text: &str) -> bool {
    parse(text).is_some()
}

fn parse(text: &str) -> Option<ast::Module> {
    parse_with_comments(text, None)
}

fn parse_with_comments(
    text: &str,
    comments: Option<&dyn swc_common::comments::Comments>,
) -> Option<ast::Module> {
    parse_result(text, comments).ok()
}

fn parse_result(
    text: &str,
    comments: Option<&dyn swc_common::comments::Comments>,
) -> std::result::Result<ast::Module, swc_ecma_parser::error::Error> {
    let map = SourceMap::default();
    let file = map.new_source_file(FileName::Anon.into(), text.to_owned());
    let mut errors = Vec::new();
    let module = parse_file_as_module(
        &file,
        Syntax::Typescript(swc_ecma_parser::TsSyntax {
            decorators: true,
            ..Default::default()
        }),
        ast::EsVersion::latest(),
        comments,
        &mut errors,
    );
    // An earlier recoverable error is often more precise than the final
    // failure at a closing delimiter.
    match errors.into_iter().next() {
        Some(error) => Err(error),
        None => module,
    }
}

// TypeScript erases imports used only at later prompts. Restore the
// original value imports, keeping all source spans and type-only erasure.
fn restore_imports(source: &mut Source, text: &str) {
    if !text.contains("import") {
        return;
    }
    let Some(module) = parse(text) else {
        return;
    };
    let mut imports = Vec::new();
    for item in module.body {
        if let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(mut import)) = item
            && !import.type_only
        {
            let side_effect = import.specifiers.is_empty();
            import.specifiers.retain(|spec| !spec.is_type_only());
            if side_effect || !import.specifiers.is_empty() {
                imports.push(ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)));
            }
        }
    }
    if imports.is_empty() {
        return;
    }
    source
        .body
        .retain(|item| !matches!(item, ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(_))));
    source.body.splice(..0, imports);
}

fn prepare(text: &str) -> String {
    if text.trim_start().starts_with('{') && parse(&format!("({text}\n)")).is_some() {
        return format!("({text}\n)");
    }
    text.to_owned()
}

/// A preview is either a data read or a closed expression. Generate only
/// literal data, operators and built-in conversions in the disposable VM.
pub enum Preview {
    Read(Vec<String>),
    Expression(String),
}

fn member_key(prop: &ast::MemberProp) -> Option<String> {
    Some(match prop {
        ast::MemberProp::Ident(key) => key.sym.to_string(),
        ast::MemberProp::Computed(key) => match &*key.expr {
            ast::Expr::Lit(ast::Lit::Num(n)) => n.value.to_string(),
            ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str()?.to_string(),
            _ => return None,
        },
        _ => return None,
    })
}

fn path(expr: &ast::Expr) -> Option<Vec<String>> {
    match expr.unwrap_parens() {
        ast::Expr::Ident(name) => Some(vec![name.sym.to_string()]),
        ast::Expr::Member(member) => {
            let mut names = path(&member.obj)?;
            names.push(member_key(&member.prop)?);
            Some(names)
        }
        _ => None,
    }
}

pub fn preview(scope: &Scope, text: &str, read: impl Fn(&[String]) -> Option<String>) -> Option<Preview> {
    if text.len() > 512 {
        return None;
    }
    let module = parse(&prepare(text))?;
    let [ast::ModuleItem::Stmt(ast::Stmt::Expr(stmt))] = &module.body[..] else {
        return None;
    };
    if let Some(names) = path(&stmt.expr) {
        return Some(Preview::Read(names));
    }
    expression(scope, &stmt.expr, &read).map(Preview::Expression)
}

fn expression(
    scope: &Scope,
    expr: &ast::Expr,
    read: &impl Fn(&[String]) -> Option<String>,
) -> Option<String> {
    use ast::{Expr, Lit};
    let sub = |e: &Expr| expression(scope, e, read);
    Some(match expr.unwrap_parens() {
        Expr::Lit(Lit::Num(n)) => n.value.to_string(),
        Expr::Lit(Lit::Bool(b)) => b.value.to_string(),
        Expr::Lit(Lit::Null(_)) => "null".into(),
        Expr::Lit(Lit::Str(s)) => serde_json::to_string(s.value.as_str()?).ok()?,
        Expr::Ident(_) | Expr::Member(_) => read(&path(expr)?)?,
        Expr::Bin(b) => format!("({} {} {})", sub(&b.left)?, b.op.as_str(), sub(&b.right)?),
        Expr::Unary(u) if u.op != ast::UnaryOp::Delete => format!("({} {})", u.op.as_str(), sub(&u.arg)?),
        Expr::TsAs(a) => sub(&a.expr)?,
        Expr::Call(call) => {
            let ast::Callee::Expr(callee) = &call.callee else {
                return None;
            };
            let Expr::Ident(id) = callee.unwrap_parens() else {
                return None;
            };
            let name = id.sym.as_str();
            // A session binding shadows the corresponding prelude conversion.
            if !matches!(name, "Number" | "Boolean" | "String")
                || scope.globals.contains_key(name)
                || scope.symbols.contains_key(name)
            {
                return None;
            }
            let mut args = Vec::new();
            for arg in &call.args {
                if arg.spread.is_some() {
                    return None;
                }
                args.push(sub(&arg.expr)?);
            }
            format!("{name}({})", args.join(","))
        }
        Expr::Array(a) => {
            let mut items = vec![];
            for item in &a.elems {
                let item = item.as_ref()?;
                if item.spread.is_some() {
                    return None;
                }
                items.push(sub(&item.expr)?);
            }
            format!("[{}]", items.join(","))
        }
        Expr::Object(o) => {
            let mut props = vec![];
            for prop in &o.props {
                let ast::PropOrSpread::Prop(p) = prop else {
                    return None;
                };
                let ast::Prop::KeyValue(pair) = &**p else {
                    return None;
                };
                let key = match &pair.key {
                    ast::PropName::Ident(n) => n.sym.as_str(),
                    ast::PropName::Str(s) => s.value.as_str()?,
                    _ => return None,
                };
                props.push(format!(
                    "{}:{}",
                    serde_json::to_string(key).ok()?,
                    sub(&pair.value)?
                ));
            }
            format!("({{{}}})", props.join(","))
        }
        _ => return None,
    })
}
