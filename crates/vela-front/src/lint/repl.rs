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
    linked: bool,
    globals: Globals,
    symbols: HashMap<String, Callee>,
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
    pub(crate) fn loaded_modules(&self, mut shares: Option<&mut Shares>) -> LoadedModules {
        let mut all = self.loaded.as_deref().cloned().unwrap_or_default();
        if !self.keeps {
            return all;
        }
        for (key, &index) in &self.by_path {
            let unit = &self.units[index];
            if unit.loaded && all.modules.get(key).is_some_and(|known| known.namespace == unit.namespace) {
                continue;
            }
            let mut module = CachedModule::save(unit);
            module.dependencies = unit
                .dependencies()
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
        match &module.exports.iter().find(|(key, _)| key == name)?.1 {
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
            HashSet::new()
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
        let mut new_modules = Vec::new();
        for index in entry + 1..compiler.units.len() {
            let unit = &compiler.units[index];
            if compiler.commonjs_runtime == Some(index) || (unit.path.is_some() && unit.commonjs.is_none()) {
                // The async evaluation plan already schedules dependencies.
                // A synchronous guard must not also invoke those initializers.
                if compiler.graph_awaits(index) {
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
        Ok((scope, compiler.finish_with_jobs((!first).then_some(JOBS))))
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
    cache: Option<std::rc::Rc<cache::Cache>>,
    /// The modules of the program that runs, and of what was compiled since.
    modules: std::cell::RefCell<Arc<LoadedModules>>,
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
}

pub use vela_ir::Shares;

/// Below this, parsing functions again costs more than compiling all of them at once.
const WAITS_FROM: usize = 2048;

impl EvalLoader {
    pub fn new(loader: LoaderConfig, options: Options) -> Self {
        Self {
            loader: loader.into(),
            files: packages::Files::default(),
            options,
            library: std::cell::OnceCell::new(),
            waits_from: WAITS_FROM,
            cache: None,
            modules: Default::default(),
        }
    }

    /// Keeps what `require`d files compile to in `cache`. Not with another [waits_from](
    /// Self::waits_from): that is for comparing what is compiled when.
    pub fn set_cache(&mut self, cache: std::rc::Rc<cache::Cache>) {
        self.cache = (self.waits_from == WAITS_FROM).then_some(cache);
    }

    /// For compiling one of its files again.
    fn without_cache(&self) -> Self {
        Self {
            loader: self.loader.clone(),
            files: packages::Files::default(),
            options: self.options,
            library: self.library.clone(),
            waits_from: self.waits_from,
            cache: None,
            modules: Default::default(),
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
        own.no_addons = loader.no_addons;
        own.preserve_symlinks = loader.preserve_symlinks;
        self.files = packages::Files::default();
    }

    /// Leaves functions until they are called in files from `length` bytes on: 0 for all,
    /// `usize::MAX` for none.
    pub fn waits_from(mut self, length: usize) -> Self {
        self.waits_from = length;
        self
    }

    fn library(&self) -> Option<&'static Library> {
        *self
            .library
            .get_or_init(|| Library::shared().filter(|lib| lib.fits(&self.loader, self.options)))
    }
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
pub enum ScriptKind {
    /// A `vm` script: its `let`, `const` and `class` stay visible to the next script.
    Vm,
    /// Indirect `eval` code (and `Function`'s source): its lexical bindings are its own,
    /// and strict code keeps its `var`s and functions as well.
    IndirectEval,
    /// The one function expression `Function` and its kin make, in parentheses: global code
    /// as well. Its body starts at this byte of the text.
    Function(u32),
}

impl ScriptKind {
    fn is_global_code(self) -> bool {
        self != ScriptKind::Vm
    }
}

/// Refuses parameters or a body that end the function early, or start its body late: the
/// text around them would mean something else than it says.
fn check_function(source: &crate::Source, body_at: u32) -> Result<()> {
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
    script: Option<ScriptKind>,
    referrer: Option<&Path>,
) -> Result<Evaluated> {
    if wrapper && let Some(on_load) = eval.loader.on_load {
        on_load(path);
    }
    let text = sources::unmarked(text.into());
    let Some(cache) = eval.cache.as_ref().filter(|_| wrapper && script.is_none()) else {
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

/// [compile_now], and once more without what its `import("literal")`s ask for if that fails.
fn compile_again(
    path: &Path,
    text: &Arc<str>,
    eval: &EvalLoader,
    wrapper: bool,
    kind: Option<ScriptKind>,
    referrer: Option<&Path>,
) -> Result<(Evaluated, bool)> {
    let mut deferrable = false;
    compile_now(path, text, eval, wrapper, kind, referrer, false, &mut deferrable).or_else(|error| match deferrable {
        true => compile_now(path, text, eval, wrapper, kind, referrer, true, &mut deferrable),
        false => Err(error),
    })
}

/// [compile_eval] without the cache, and whether what it made depends on nothing but the
/// file's path and text, the options and this build: no other module was linked in.
/// `defers`: see `Compiler::defers`; `deferrable` is set when that could make a difference.
#[allow(clippy::too_many_arguments)]
fn compile_now(
    path: &Path,
    text: &Arc<str>,
    eval: &EvalLoader,
    wrapper: bool,
    kind: Option<ScriptKind>,
    referrer: Option<&Path>,
    defers: bool,
    deferrable: &mut bool,
) -> Result<(Evaluated, bool)> {
    let target = target::Target::default();
    let prelude = Prelude::shared()?;
    // A runtime import shares the initialized library with its caller. Only
    // the newly compiled modules need fresh global slots.
    let library = eval.library();
    let mut prelude_globals = eval.prelude_globals()?;
    let file_name = path.file_name().and_then(|name| name.to_str());
    let mut compiler = Compiler {
        defers,
        imports: file_name == Some(IMPORT_EVAL),
        next_global: prelude_globals,
        next_module: 1,
        library,
        library_used: library.is_some(),
        loader: &eval.loader,
        target,
        options: eval.options,
        wait: text.len() >= eval.waits_from,
        ..Default::default()
    };
    compiler.linked_prelude = Some(prelude);
    let asked = kind;
    // A script or eval code, strict or not, may declare a function twice; a module may not.
    let repeats = kind.is_some();
    // Strict indirect eval code keeps every declaration to itself, as module code does.
    let kind = kind.filter(|kind| !kind.is_global_code() || !crate::has_use_strict_directive(text));
    let script = kind.is_some();
    let shape = if wrapper { Shape::Wrapper } else if script { Shape::Script } else { Shape::Eval };
    let mut source = compiler.sources.parse_as(shape, path, text.clone(), None, true)?;
    // It may link to the program's modules, and add to them. A file `require` loads that
    // imports nothing cannot: numbered on its own, its code can be kept for another run.
    let shares = !wrapper || source.imports;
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
    if let Some(ScriptKind::Function(body_at)) = asked {
        check_function(&source, body_at)?;
    }
    // Parsing made a classic script sloppy unless its directive prologue says otherwise.
    source.script = script;
    // Strict eval code has a variable environment of its own: nothing to publish.
    let publishes = script && (kind == Some(ScriptKind::Vm) || source.sloppy);
    let text = source.text.clone();
    if repeats {
        keep_last_functions(&mut source.body);
    }
    // A classic script publishes its bindings after the body. The publish is a `var`
    // declaration, so it does not replace the completion value. `void 0` is decided
    // from the script's own last statement, before that declaration is added.
    if publishes {
        // Hoist before the body so `this.b` sees a function declaration, and so a
        // `var` reads the context property that was already there. `void` keeps this
        // from becoming the completion value.
        let hoist = script_hoist_source(&source.body, kind.is_some_and(ScriptKind::is_global_code));
        if !hoist.is_empty() {
            let mut hoisted: Vec<ast::ModuleItem> = modules::synthesize(&hoist)
                .into_iter()
                .map(ast::ModuleItem::Stmt)
                .collect();
            hoisted.append(&mut source.body);
            source.body = hoisted;
        }
        let publish = script_publish_source(&source.body, kind == Some(ScriptKind::Vm));
        if !publish.is_empty() {
            source.body.extend(
                modules::synthesize(&publish)
                    .into_iter()
                    .map(ast::ModuleItem::Stmt),
            );
        }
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
    let location = if path.is_absolute() {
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
    let entry = compiler.add(None, source, location.parent().map(Path::to_owned));
    *deferrable = compiler.deferrable;
    let entry = entry?;
    // `require()` of an ES module: link the facade (`__esModule` beside a default) before
    // the module runs. A plain `import *` would hand back the namespace without it.
    if file_name == Some(REQUIRE_ESM_EVAL) {
        compiler.link_require_facade(entry);
    }
    compiler.units[entry].path = Some(location);
    compiler.link_and_compile(entry)?;
    compiler.version_set = true;
    let alone = !shares && compiler.units.len() == 1 && compiler.units[entry].created_requires.is_none();
    let shares = shares.then(|| {
        let mut shares = Shares::default();
        *eval.modules.borrow_mut() = Arc::new(compiler.loaded_modules(Some(&mut shares)));
        shares
    });
    let mut left = std::mem::take(&mut compiler.late);
    let entry_id = compiler.units[entry].id.clone();
    let units: Vec<_> = std::mem::take(&mut compiler.units)
        .into_iter()
        .enumerate()
        .filter_map(|(index, unit)| {
            let (globals, names, late) = left.remove(&unit.id)?;
            // Linking rewrites only these in a file `require` loads. Vela's own modules,
            // which may be linked in beside it, are TypeScript.
            let from_text = wrapper
                && index == entry
                && !unit.source.rewritten
                && unit.dynamic.imports.is_empty()
                && unit.dynamic.meta.is_none()
                && unit.created_requires.is_none();
            late::LateUnit::new(unit.source, unit.symbols, globals, names, eval.options, late, from_text)
        })
        .collect();
    let late = (!units.is_empty()).then(|| Box::new(late::LateUnits { units, file: shown.clone() }) as Box<dyn FunctionSource>);
    let mut module = compiler.finish_with_jobs(Some(JOBS));
    for function in &mut module.functions {
        // Those of modules it loads are in files of their own.
        let own = function.name.split_once(':').is_none_or(|(unit, _)| unit == entry_id);
        if own && !function.file.is_empty() {
            function.file = shown.clone();
        }
    }
    Ok((Evaluated { module, prelude_globals, late, file: shown, text, shares }, alone))
}

/// A `var` declaration that copies a classic script's bindings out, without changing
/// the completion value. `var` and `function` become global properties. `let`, `const`
/// and `class` stay lexical, visible to the next script and not as properties.
/// Binds a classic script's `var` and function names on the context before the body.
/// Functions are already initialized when this statement runs.
/// `deletable`: they may be deleted, as eval code's may.
fn script_hoist_source(body: &[ast::ModuleItem], deletable: bool) -> String {
    let statements: Vec<&ast::Stmt> = body
        .iter()
        .filter_map(|item| match item {
            ast::ModuleItem::Stmt(statement) => Some(statement),
            ast::ModuleItem::ModuleDecl(_) => None,
        })
        .collect();
    let mut vars = Vec::new();
    var_names(statements.iter().copied(), &mut vars);
    let mut var_names: Vec<String> = written_names(&vars);
    var_names.sort();
    var_names.dedup();
    let mut functions = Vec::new();
    for statement in &statements {
        if let ast::Stmt::Decl(ast::Decl::Fn(declaration)) = statement {
            functions.push(declaration.ident.sym.to_string());
        }
    }
    functions.sort();
    functions.dedup();
    // Eval code's `let`, `const` and `class` are its own.
    let lexicals: Vec<String> = if deletable { Vec::new() } else { lexical_names(&statements).into_iter().map(|(name, _)| name).collect() };
    if var_names.is_empty() && functions.is_empty() && lexicals.is_empty() {
        return String::new();
    }
    let list = |names: &[String]| {
        let names: Vec<String> = names.iter().map(|name| serde_json_string(name)).collect();
        format!("[{}]", names.join(", "))
    };
    let mut parts = vec![format!("__velaDeclareScript({}, {}, {}, {deletable})", list(&lexicals), list(&functions), list(&var_names))];
    for name in &functions {
        parts.push(format!("__velaScriptFn({}, {name}, {deletable})", serde_json_string(name)));
    }
    for name in &var_names {
        parts.push(format!("{name} = __velaScriptVar({}, {deletable})", serde_json_string(name)));
    }
    format!("void ({});\n", parts.join(", "))
}

/// Drops the top-level functions that a later one of the same name replaces before any
/// code runs.
fn keep_last_functions(body: &mut Vec<ast::ModuleItem>) {
    let mut seen = HashSet::new();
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

/// The names the script itself declares. The compiler's own start with `%`.
fn written_names(vars: &[&ast::Ident]) -> Vec<String> {
    vars.iter().filter(|name| !name.sym.starts_with('%')).map(|name| name.sym.to_string()).collect()
}

/// The names of a script's `let`, `const` and `class`, in its order, and whether each may
/// be assigned.
fn lexical_names(statements: &[&ast::Stmt]) -> Vec<(String, bool)> {
    let mut lexicals = Vec::new();
    for statement in statements {
        match statement {
            ast::Stmt::Decl(ast::Decl::Var(declaration)) if declaration.kind != ast::VarDeclKind::Var && !declaration.declare => {
                let mutable = declaration.kind == ast::VarDeclKind::Let;
                for item in &declaration.decls {
                    if let ast::Pat::Ident(binding) = &item.name
                        && !binding.id.sym.starts_with('%')
                    {
                        lexicals.push((binding.id.sym.to_string(), mutable));
                    }
                }
            }
            ast::Stmt::Decl(ast::Decl::Class(declaration)) if !declaration.declare => {
                lexicals.push((declaration.ident.sym.to_string(), false));
            }
            _ => {}
        }
    }
    lexicals
}

/// With `lexical`, the script's `let`, `const` and `class` too.
fn script_publish_source(body: &[ast::ModuleItem], lexical: bool) -> String {
    let statements: Vec<&ast::Stmt> = body
        .iter()
        .filter_map(|item| match item {
            ast::ModuleItem::Stmt(statement) => Some(statement),
            ast::ModuleItem::ModuleDecl(_) => None,
        })
        .collect();
    let mut vars = Vec::new();
    var_names(statements.iter().copied(), &mut vars);
    let functions = statements.iter().filter_map(|statement| match statement {
        ast::Stmt::Decl(ast::Decl::Fn(declaration)) => Some(declaration.ident.sym.to_string()),
        _ => None,
    });
    let mut var_names: Vec<String> = written_names(&vars);
    var_names.extend(functions);
    var_names.sort();
    var_names.dedup();
    let mut lexicals = if lexical { lexical_names(&statements) } else { Vec::new() };
    lexicals.sort();
    lexicals.dedup();
    if var_names.is_empty() && lexicals.is_empty() {
        return String::new();
    }
    let object = |names: &[String]| {
        let entries: Vec<String> = names
            .iter()
            .map(|name| format!("{}: {}", serde_json_string(name), name))
            .collect();
        format!("{{{}}}", entries.join(", "))
    };
    let lexical_names: Vec<String> = lexicals.iter().map(|(name, _)| name.clone()).collect();
    let mutable = |names: &[(String, bool)]| {
        let entries: Vec<String> = names
            .iter()
            .map(|(name, mutable)| format!("{}: {}", serde_json_string(name), if *mutable { "true" } else { "false" }))
            .collect();
        format!("{{{}}}", entries.join(", "))
    };
    format!(
        "const __velaScriptPublished = __velaPublishScript({}, {}, {});\n",
        object(&var_names),
        object(&lexical_names),
        mutable(&lexicals),
    )
}

fn serde_json_string(name: &str) -> String {
    let mut out = String::from("\"");
    for ch in name.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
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
            subpaths: HashMap::new(),
            exports: HashMap::new(),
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
            let mut used = HashSet::new();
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
                        &mut HashSet::new(),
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
            out.extend(unit.exports.iter().map(|(name, _)| name.clone()));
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
        let Ok(Some(path)) = packages::resolve(&Default::default(), specifier, dir, mode, &conditions, false, false) else {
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
    let Ok(text) = std::fs::read_to_string(&path) else {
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
