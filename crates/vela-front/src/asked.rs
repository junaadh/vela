//! What a program asks Node's library for: the built-in modules it loads and the globals it
//! reads, over all the modules [crate::graph] finds. What cannot be told from the code is an
//! [Unknown], and then the sets are not complete.

use crate::graph::Graph;
use crate::packages::Files;
use crate::{LoaderConfig, files, javascript, modules, resolve_import, resolve_require, sources, typescript};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use swc_common::{BytePos, FileName, GLOBALS, Mark, SourceMap, Span, Spanned, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_parser::Syntax;
use swc_ecma_visit::{Visit, VisitMutWith, VisitWith};

/// What a program asks for.
#[derive(Debug, Default)]
pub struct Asked {
    /// Built-in modules by specifier with its prefix, "node:fs".
    pub modules: BTreeSet<String>,
    /// Names that are free in the program (not declared in it), which may be globals, and
    /// those read as properties of the global object.
    pub globals: BTreeSet<String>,
    /// Why it could ask for anything. Empty when it is all known.
    pub unknown: Vec<Unknown>,
}

impl Asked {
    /// Whether the program could load a module that is not in [Asked::modules].
    pub fn any_module(&self) -> bool {
        self.unknown.iter().any(|unknown| !unknown.reason.globals_only())
    }

    /// Whether the program could read a global that is not in [Asked::globals].
    pub fn any_global(&self) -> bool {
        !self.unknown.is_empty()
    }
}

/// A place in the program that makes the sets incomplete.
#[derive(Debug)]
pub struct Unknown {
    /// The file it is in.
    pub file: PathBuf,
    /// Its line, from 1.
    pub line: usize,
    /// Its column, from 1.
    pub column: usize,
    /// What the code there does.
    pub reason: Reason,
}

/// What code does that keeps what it asks for from being known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    /// `require` of a name that is computed.
    ComputedRequire,
    /// `import()` of a name that is computed.
    ComputedImport,
    /// A `require` function used as a value.
    RequireValue,
    /// A property of `require`, `module`, `Module` or `process` read by a computed name.
    ComputedMember,
    /// `Module`, `createRequire` or `getBuiltinModule` used as a value.
    LoaderValue,
    /// `Module._load` and other loading of Node's own.
    LoaderInternal,
    /// A change to how modules are found or compiled.
    LoaderHook,
    /// The global object read by a computed name.
    ComputedGlobal,
    /// The global object passed on, spread or enumerated.
    GlobalValue,
    /// `eval` of code that is not in the program, or `eval` used as a value.
    Eval,
    /// `Function` of code that is not in the program, or `Function` used as a value.
    FunctionText,
    /// `node:vm`, `node:repl` or `node:inspector`, which run any code.
    RunsText,
    /// A worker or a child process whose code is not a file that can be told.
    Worker,
    /// `process.binding` of a name that is computed, or used as a value.
    Binding,
    /// A native addon, which can read any global.
    Addon,
    /// `arguments` of a CommonJS module, which has its `require`.
    WrapperArguments,
    /// A file of the program that cannot be read or parsed here.
    Unread,
}

impl Reason {
    /// Whether only the globals are affected: the modules are still all known.
    pub fn globals_only(self) -> bool {
        matches!(self, Reason::ComputedGlobal | Reason::GlobalValue | Reason::Addon)
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Reason::ComputedRequire => "require of a computed name",
            Reason::ComputedImport => "import() of a computed name",
            Reason::RequireValue => "require used as a value",
            Reason::ComputedMember => "a loader's property read by a computed name",
            Reason::LoaderValue => "a loader used as a value",
            Reason::LoaderInternal => "Node's internal loading",
            Reason::LoaderHook => "a loader hook",
            Reason::ComputedGlobal => "a global read by a computed name",
            Reason::GlobalValue => "the global object passed on",
            Reason::Eval => "eval",
            Reason::FunctionText => "a function made from text",
            Reason::RunsText => "a module that runs any code",
            Reason::Worker => "a worker or child process with unknown code",
            Reason::Binding => "process.binding",
            Reason::Addon => "a native addon",
            Reason::WrapperArguments => "arguments of the CommonJS wrapper",
            Reason::Unread => "a file that cannot be read",
        })
    }
}

/// What the program of `graph` asks for, with the modules `loader` loads before it.
pub fn asked(graph: &Graph, loader: &LoaderConfig) -> Asked {
    let mut walk = Walk {
        loader,
        files: Files::of(loader),
        known: HashSet::default(),
        left: Vec::new(),
        asked: Asked::default(),
    };
    for (path, _) in &graph.modules {
        walk.add(path.clone());
    }
    if let Some((first, _)) = graph.modules.first() {
        let from = first.clone();
        for specifier in loader.require.iter().chain(&loader.import) {
            if walk.specifier(&from, specifier, false) == Loaded::Addon {
                walk.asked.unknown.push(Unknown { file: from.clone(), line: 1, column: 1, reason: Reason::Addon });
            }
        }
    }
    while let Some(path) = walk.left.pop() {
        walk.module(&path);
    }
    walk.asked.unknown.sort_by(|a, b| (&a.file, a.line, a.column).cmp(&(&b.file, b.line, b.column)));
    walk.asked
}

struct Walk<'a> {
    loader: &'a LoaderConfig,
    files: Files,
    known: HashSet<PathBuf>,
    left: Vec<PathBuf>,
    asked: Asked,
}

/// What loading a specifier turned out to load.
#[derive(PartialEq, Eq)]
enum Loaded {
    Code,
    /// A module that runs text as code.
    RunsText,
    Addon,
}

impl Walk<'_> {
    fn add(&mut self, path: PathBuf) {
        let code = ["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"];
        let is_code = path.extension().is_none_or(|extension| code.iter().any(|known| extension == *known));
        if is_code && !modules::is_declaration_file(&path) && files::is_file(&path) && self.known.insert(path.clone()) {
            self.left.push(path);
        }
    }

    fn builtin(&mut self, url: &str) -> Loaded {
        self.asked.modules.insert(url.to_owned());
        match url {
            "node:vm" | "node:repl" | "node:inspector" | "node:inspector/promises" => Loaded::RunsText,
            _ => Loaded::Code,
        }
    }

    /// The module at `from` loads `specifier`, by `import` or `require`.
    fn specifier(&mut self, from: &Path, specifier: &str, import: bool) -> Loaded {
        let name = specifier.strip_prefix("node:").unwrap_or(specifier);
        if self.loader.has_builtin(name) {
            return self.builtin(&format!("node:{name}"));
        }
        if specifier.starts_with("node:") || specifier.starts_with("vela:") || self.loader.host_sources.contains_key(specifier) {
            return self.builtin(specifier);
        }
        // One that is not there fails where it is loaded.
        let found = if import {
            match resolve_import(self.loader, &self.files, specifier, &from.display().to_string(), None, None) {
                Ok(url) if url.starts_with("node:") => return self.builtin(&url),
                Ok(url) if url.starts_with("file:") => Some(crate::hooked::key(&url).0),
                _ => None,
            }
        } else {
            let dir = from.parent().unwrap_or(Path::new("/")).display().to_string();
            match resolve_require(self.loader, &self.files, specifier, &dir, None, Some(&from.display().to_string())) {
                Ok(Some(found)) if found.starts_with("node:") => return self.builtin(&found),
                Ok(found) => found.map(PathBuf::from),
                Err(_) => None,
            }
        };
        let Some(path) = found else { return Loaded::Code };
        if path.extension().is_some_and(|extension| extension == "node") {
            return Loaded::Addon;
        }
        self.add(path);
        Loaded::Code
    }

    fn module(&mut self, path: &Path) {
        let unread = |asked: &mut Asked| asked.unknown.push(Unknown { file: path.to_owned(), line: 1, column: 1, reason: Reason::Unread });
        let Ok(text) = files::read_to_string(path) else { return unread(&mut self.asked) };
        let map = SourceMap::default();
        let file = map.new_source_file(FileName::Real(path.to_owned()).into(), sources::unmarked(text.into()).to_string());
        let extension = path.extension().and_then(|extension| extension.to_str());
        let typescript = matches!(extension, Some("ts" | "mts" | "cts" | "tsx"));
        let syntax = if typescript {
            Syntax::Typescript(swc_ecma_parser::TsSyntax { tsx: extension == Some("tsx"), decorators: true, ..Default::default() })
        } else {
            Syntax::Es(swc_ecma_parser::EsSyntax { jsx: extension == Some("jsx"), ..javascript() })
        };
        let as_module = || swc_ecma_parser::parse_file_as_module(&file, syntax, ast::EsVersion::latest(), None, &mut Vec::new());
        let as_commonjs = || {
            swc_ecma_parser::parse_file_as_commonjs(&file, syntax, ast::EsVersion::latest(), None, &mut Vec::new()).map(|script| ast::Module {
                span: script.span,
                body: script.body.into_iter().map(ast::ModuleItem::Stmt).collect(),
                shebang: script.shebang,
            })
        };
        let parsed = match self.files.kind(path) {
            modules::Kind::Module => as_module().map(|module| (module, false)),
            modules::Kind::CommonJs if !typescript => as_commonjs().map(|module| (module, true)),
            _ => match as_module() {
                Ok(module) if modules::has_module_syntax(&module.body) || !modules::top_level_awaits(&module.body).is_empty() => Ok((module, false)),
                _ => as_commonjs().map(|module| (module, true)).or_else(|_| as_module().map(|module| (module, false))),
            },
        };
        let Ok((module, commonjs)) = parsed else { return unread(&mut self.asked) };
        GLOBALS.set(&Default::default(), || {
            let (unresolved, top) = (Mark::new(), Mark::new());
            let mut module = module;
            module.visit_mut_with(&mut swc_ecma_transforms_base::resolver(unresolved, top, typescript));
            if typescript {
                module = typescript::lower(module, (unresolved, top));
                if commonjs && modules::commonjs_typescript(&mut module.body).is_err() {
                    return unread(&mut self.asked);
                }
            }
            let mut reader = Reader {
                walk: self,
                path,
                commonjs,
                unresolved: SyntaxContext::empty().apply_mark(unresolved),
                values: HashMap::default(),
                texts: HashMap::default(),
                symbols: HashSet::default(),
                functions: 0,
                at: None,
            };
            reader.read(&module, &map);
        });
    }
}

/// A value by which a program can ask for something.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Value {
    /// `require`; `own` when it resolves from the file it is in.
    Require { own: bool },
    Global,
    /// A `module` object.
    Module,
    /// `node:module`, its default export.
    ModuleClass,
    CreateRequire,
    Process,
    GetBuiltin,
    Eval,
    Function,
    Threads,
    Worker,
    Children,
    Fork,
    /// `require.extensions`: what compiles each kind of file.
    Extensions,
    /// `process.binding`.
    ProcessBinding,
}

impl Value {
    /// Why a use of it that cannot be followed matters.
    fn escapes(self) -> Option<Reason> {
        match self {
            Value::Require { .. } => Some(Reason::RequireValue),
            Value::Global => Some(Reason::GlobalValue),
            Value::ModuleClass | Value::CreateRequire | Value::GetBuiltin => Some(Reason::LoaderValue),
            Value::Eval => Some(Reason::Eval),
            Value::Function => Some(Reason::FunctionText),
            Value::Worker | Value::Fork => Some(Reason::Worker),
            Value::Extensions => Some(Reason::LoaderHook),
            Value::ProcessBinding => Some(Reason::Binding),
            // What is read from them is found by its name (`x.require`, `x.binding`).
            Value::Module | Value::Process | Value::Threads | Value::Children => None,
        }
    }

    /// The value the built-in module of this name is.
    fn of_module(specifier: &str) -> Option<Value> {
        match specifier.strip_prefix("node:").unwrap_or(specifier) {
            "module" => Some(Value::ModuleClass),
            "process" => Some(Value::Process),
            "worker_threads" => Some(Value::Threads),
            "child_process" => Some(Value::Children),
            _ => None,
        }
    }

    /// The value of its property `name`.
    fn member(self, name: &str) -> Option<Value> {
        match (self, name) {
            (Value::Global, "globalThis" | "global" | "self" | "window") => Some(Value::Global),
            (Value::Global, "process") => Some(Value::Process),
            (Value::Global, "eval") => Some(Value::Eval),
            (Value::Global, "Function") => Some(Value::Function),
            (Value::Global, "Worker") => Some(Value::Worker),
            (Value::Global, "require") => Some(Value::Require { own: false }),
            (Value::Global, "module") => Some(Value::Module),
            (Value::Module, "require") => Some(Value::Require { own: true }),
            (Value::Module, "constructor") => Some(Value::ModuleClass),
            (Value::Require { .. }, "main") => Some(Value::Module),
            (Value::Require { .. }, "extensions") | (Value::ModuleClass, "_extensions") => Some(Value::Extensions),
            (Value::ModuleClass, "Module" | "default") => Some(Value::ModuleClass),
            (Value::ModuleClass, "createRequire") => Some(Value::CreateRequire),
            (Value::Process, "getBuiltinModule") => Some(Value::GetBuiltin),
            (Value::Process, "mainModule") => Some(Value::Module),
            (Value::Process, "binding") => Some(Value::ProcessBinding),
            (Value::Process, "default") => Some(Value::Process),
            (Value::Threads, "Worker") => Some(Value::Worker),
            (Value::Children, "fork") => Some(Value::Fork),
            (Value::Threads | Value::Children, "default") => Some(self),
            _ => None,
        }
    }
}

/// What is done with an expression's value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// Looked at, called, read from, or put in a variable that is followed.
    Seen,
    /// Anything else.
    Passed,
}

/// A name that a computed `require` or `import()` can have.
enum Name {
    Specifier(String),
    /// A file, by its absolute path.
    Path(PathBuf),
}

struct Reader<'a, 'w> {
    walk: &'a mut Walk<'w>,
    path: &'a Path,
    commonjs: bool,
    unresolved: SyntaxContext,
    /// The variables that hold a [Value].
    values: HashMap<ast::Id, Value>,
    /// The `const`s that are a string.
    texts: HashMap<ast::Id, String>,
    /// The `const`s that are a symbol.
    symbols: HashSet<ast::Id>,
    /// How many functions that have their own `arguments` are around.
    functions: u32,
    /// Where all of the code is said to be: that of a string that `eval` is given.
    at: Option<(usize, usize)>,
}

/// The text a property key or a module's export name is.
fn key_name(key: &ast::PropName) -> Option<&str> {
    match key {
        ast::PropName::Ident(name) => Some(&name.sym),
        ast::PropName::Str(text) => text.value.as_str(),
        _ => None,
    }
}

fn unwrapped(mut expr: &ast::Expr) -> &ast::Expr {
    while let ast::Expr::Paren(paren) = expr {
        expr = &paren.expr;
    }
    expr
}

/// `import.meta.name`.
fn is_meta(expr: &ast::Expr, name: &str) -> bool {
    let ast::Expr::Member(member) = unwrapped(expr) else { return false };
    matches!(&*member.obj, ast::Expr::MetaProp(meta) if meta.kind == ast::MetaPropKind::ImportMeta)
        && matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == name)
}

impl Reader<'_, '_> {
    fn read(&mut self, module: &ast::Module, map: &SourceMap) {
        // A variable can be given another one's value that is found after it.
        loop {
            let before = (self.values.len(), self.texts.len(), self.symbols.len());
            module.visit_with(&mut Bindings(self));
            if before == (self.values.len(), self.texts.len(), self.symbols.len()) {
                break;
            }
        }
        let first = self.walk.asked.unknown.len();
        module.visit_with(self);
        // Positions were kept as offsets until the file's lines are at hand.
        for unknown in &mut self.walk.asked.unknown[first..] {
            if unknown.line == 0 {
                let place = map.lookup_char_pos(BytePos(unknown.column as u32));
                unknown.line = place.line;
                unknown.column = place.col.0 + 1;
            }
        }
    }

    fn report(&mut self, span: Span, reason: Reason) {
        let (line, column) = self.at.unwrap_or((0, span.lo.0.max(1) as usize));
        self.walk.asked.unknown.push(Unknown { file: self.path.to_owned(), line, column, reason });
    }

    fn is_free(&self, ident: &ast::Ident) -> bool {
        ident.ctxt == self.unresolved
    }

    /// The property a member expression reads, when it is constant.
    fn property(&self, prop: &ast::MemberProp) -> Option<String> {
        match prop {
            ast::MemberProp::Ident(name) => Some(name.sym.to_string()),
            // A symbol is the name of nothing that is asked for, like a private name.
            ast::MemberProp::Computed(computed) if self.is_symbol(&computed.expr) => Some(String::new()),
            ast::MemberProp::Computed(computed) => self.text(&computed.expr).or_else(|| match unwrapped(&computed.expr) {
                ast::Expr::Lit(ast::Lit::Num(number)) => Some(number.value.to_string()),
                _ => None,
            }),
            ast::MemberProp::PrivateName(_) => Some(String::new()),
        }
    }

    /// Whether `expr` is `Symbol(...)`, `Symbol.for(...)`, `Symbol.name` or a `const` of one.
    fn is_symbol(&self, expr: &ast::Expr) -> bool {
        let is_class = |expr: &ast::Expr| matches!(unwrapped(expr), ast::Expr::Ident(name) if self.is_free(name) && name.sym == "Symbol");
        match unwrapped(expr) {
            ast::Expr::Ident(name) => self.symbols.contains(&name.to_id()),
            ast::Expr::Member(member) => is_class(&member.obj),
            ast::Expr::Call(call) => {
                let ast::Callee::Expr(callee) = &call.callee else { return false };
                is_class(callee) || matches!(unwrapped(callee), ast::Expr::Member(member) if is_class(&member.obj))
            }
            _ => false,
        }
    }

    /// Whether `expr` ends in `.json`: what it names is data, whatever else is in it.
    fn names_json(&self, expr: &ast::Expr) -> bool {
        let ends = |text: &str| text.ends_with(".json");
        if let Some(text) = self.text(expr) {
            return ends(&text);
        }
        match unwrapped(expr) {
            ast::Expr::Bin(sum) if sum.op == ast::BinaryOp::Add => self.names_json(&sum.right),
            ast::Expr::Tpl(template) => template.quasis.last().is_some_and(|last| ends(&last.raw)),
            ast::Expr::Call(call) => {
                let ast::Callee::Expr(callee) = &call.callee else { return false };
                let method = match unwrapped(callee) {
                    ast::Expr::Ident(name) => name.sym.to_string(),
                    ast::Expr::Member(member) => self.property(&member.prop).unwrap_or_default(),
                    _ => return false,
                };
                matches!(&*method, "join" | "resolve") && call.args.last().is_some_and(|last| self.names_json(&last.expr))
            }
            _ => false,
        }
    }

    /// The string `expr` always is.
    fn text(&self, expr: &ast::Expr) -> Option<String> {
        match unwrapped(expr) {
            ast::Expr::Ident(name) => self.texts.get(&name.to_id()).cloned(),
            ast::Expr::Bin(sum) if sum.op == ast::BinaryOp::Add => Some(self.text(&sum.left)? + &self.text(&sum.right)?),
            other => modules::literal(other),
        }
    }

    fn value(&self, expr: &ast::Expr) -> Option<Value> {
        match unwrapped(expr) {
            ast::Expr::Ident(name) if self.is_free(name) => match &*name.sym {
                "require" => Some(Value::Require { own: true }),
                "module" => Some(Value::Module),
                "globalThis" | "global" | "self" | "window" => Some(Value::Global),
                "process" => Some(Value::Process),
                "eval" => Some(Value::Eval),
                "Function" => Some(Value::Function),
                "Worker" => Some(Value::Worker),
                _ => None,
            },
            ast::Expr::Ident(name) => self.values.get(&name.to_id()).copied(),
            ast::Expr::Member(member) => self.value(&member.obj)?.member(&self.property(&member.prop)?),
            ast::Expr::OptChain(chain) => match &*chain.base {
                ast::OptChainBase::Member(member) => self.value(&member.obj)?.member(&self.property(&member.prop)?),
                ast::OptChainBase::Call(_) => None,
            },
            ast::Expr::Call(call) => self.result(call),
            ast::Expr::Bin(bin) => match bin.op {
                ast::BinaryOp::LogicalOr | ast::BinaryOp::NullishCoalescing => self.value(&bin.left).or_else(|| self.value(&bin.right)),
                ast::BinaryOp::LogicalAnd => self.value(&bin.right),
                _ => None,
            },
            ast::Expr::Cond(cond) => self.value(&cond.cons).or_else(|| self.value(&cond.alt)),
            ast::Expr::Assign(assign) => self.value(&assign.right),
            ast::Expr::Seq(seq) => self.value(seq.exprs.last()?),
            ast::Expr::Await(wait) => self.value(&wait.arg),
            _ => None,
        }
    }

    /// The value a call returns.
    fn result(&self, call: &ast::CallExpr) -> Option<Value> {
        let argument = call.args.first().map(|argument| &*argument.expr);
        let callee = match &call.callee {
            ast::Callee::Expr(callee) => callee,
            ast::Callee::Import(_) => return Value::of_module(&self.text(argument?)?),
            ast::Callee::Super(_) => return None,
        };
        // `Function("return this")()`.
        if let ast::Expr::Call(made) = unwrapped(callee)
            && let ast::Callee::Expr(maker) = &made.callee
            && self.value(maker) == Some(Value::Function)
            && let [body] = &made.args[..]
            && self.text(&body.expr).is_some_and(|body| body.trim().trim_end_matches(';') == "return this")
        {
            return Some(Value::Global);
        }
        match self.value(callee)? {
            Value::Require { .. } | Value::GetBuiltin => Value::of_module(&self.text(argument?)?),
            Value::CreateRequire => {
                let own = argument.is_some_and(|base| {
                    is_meta(base, "url") || is_meta(base, "filename") || matches!(unwrapped(base), ast::Expr::Ident(name) if self.is_free(name) && name.sym == "__filename")
                });
                Some(Value::Require { own })
            }
            _ => None,
        }
    }

    /// The names `expr` can be, when each can be told.
    fn names(&self, expr: &ast::Expr) -> Option<Vec<Name>> {
        if let Some(text) = self.text(expr) {
            return Some(vec![Name::Specifier(text)]);
        }
        let folder = || self.path.parent().unwrap_or(Path::new("/"));
        let path = |path: PathBuf| Some(vec![Name::Path(path)]);
        match unwrapped(expr) {
            ast::Expr::Cond(cond) => {
                let mut names = self.names(&cond.cons)?;
                names.extend(self.names(&cond.alt)?);
                Some(names)
            }
            ast::Expr::Ident(name) if self.is_free(name) && name.sym == "__filename" => path(self.path.to_owned()),
            other if is_meta(other, "filename") || is_meta(other, "url") => path(self.path.to_owned()),
            ast::Expr::New(new) => {
                let ast::Expr::Ident(class) = &*new.callee else { return None };
                let [written, base] = new.args.as_deref()? else { return None };
                let written = self.text(&written.expr)?;
                (class.sym == "URL" && self.is_free(class) && is_meta(&base.expr, "url") && modules::is_relative(&written))
                    .then(|| vec![Name::Path(folder().join(written))])
            }
            // `url.href`, and what turns a path into a URL or back.
            ast::Expr::Member(member) if matches!(self.property(&member.prop).as_deref(), Some("href" | "pathname")) => self.names(&member.obj),
            ast::Expr::Bin(sum) if sum.op == ast::BinaryOp::Add && self.is_folder(&sum.left) => {
                path(folder().join(self.text(&sum.right)?.trim_start_matches('/')))
            }
            ast::Expr::Call(call) => {
                let ast::Callee::Expr(callee) = &call.callee else { return None };
                let method = match unwrapped(callee) {
                    ast::Expr::Ident(name) => name.sym.to_string(),
                    ast::Expr::Member(member) => self.property(&member.prop)?,
                    _ => return None,
                };
                let [first, rest @ ..] = &call.args[..] else { return None };
                match &*method {
                    "fileURLToPath" | "pathToFileURL" if rest.is_empty() => self.names(&first.expr),
                    // `require.resolve("x")` is what `"x"` is.
                    "resolve" if rest.is_empty() && matches!(unwrapped(callee), ast::Expr::Member(member) if matches!(self.value(&member.obj), Some(Value::Require { own: true }))) => {
                        self.names(&first.expr)
                    }
                    "join" | "resolve" if self.is_folder(&first.expr) => {
                        let mut whole = folder().to_owned();
                        for part in rest {
                            whole.push(self.text(&part.expr)?);
                        }
                        path(whole)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The folder of the file, as either kind of module has it.
    fn is_folder(&self, expr: &ast::Expr) -> bool {
        matches!(unwrapped(expr), ast::Expr::Ident(name) if self.is_free(name) && name.sym == "__dirname") || is_meta(expr, "dirname")
    }

    /// Code loads what `expr` names; `own` when it resolves from this file.
    fn load(&mut self, expr: &ast::Expr, import: bool, own: bool) {
        let computed = if import { Reason::ComputedImport } else { Reason::ComputedRequire };
        let Some(names) = self.names(expr) else {
            if self.names_json(expr) {
                return;
            }
            // A relative pattern loads files that are part of the program (see [crate::graph]).
            match modules::pattern(expr) {
                Some(parts) if own => {
                    let folder = self.path.parent().unwrap_or(Path::new("/"));
                    for specifier in modules::pattern_files(folder, &parts) {
                        self.walk.add(folder.join(specifier));
                    }
                }
                _ => self.report(expr.span(), computed),
            }
            return;
        };
        for name in names {
            let (specifier, import) = match name {
                Name::Specifier(text) => (text, import),
                // As a `require` of the path finds it.
                Name::Path(path) => (path.display().to_string(), false),
            };
            // Another base finds other files by the same name; the built-ins are the same.
            if !own && !self.walk.loader.is_builtin(&specifier) {
                self.report(expr.span(), computed);
                continue;
            }
            if specifier.starts_with("data:") {
                self.report(expr.span(), computed);
                continue;
            }
            let specifier = specifier.strip_suffix(modules::TEXT).unwrap_or(&specifier);
            let loaded = self.walk.specifier(self.path, specifier, import);
            self.loaded(expr.span(), loaded);
        }
    }

    fn loaded(&mut self, span: Span, loaded: Loaded) {
        match loaded {
            Loaded::Code => {}
            Loaded::RunsText => self.report(span, Reason::RunsText),
            Loaded::Addon => self.report(span, Reason::Addon),
        }
    }

    /// An `import` or `export ... from`.
    fn declared(&mut self, from: &ast::Str) {
        let Some(specifier) = from.value.as_str() else { return };
        if specifier.starts_with("data:") {
            return self.report(from.span, Reason::ComputedImport);
        }
        let loaded = self.walk.specifier(self.path, specifier, true);
        self.loaded(from.span, loaded);
    }

    /// A worker or a child process runs the file `expr` names.
    fn started(&mut self, span: Span, expr: Option<&ast::Expr>) {
        let names = expr.and_then(|expr| self.names(expr));
        // A relative path is from the working directory.
        let files: Option<Vec<PathBuf>> = names.and_then(|names| {
            names
                .into_iter()
                .map(|name| match name {
                    Name::Path(path) => Some(path),
                    Name::Specifier(path) => Some(PathBuf::from(path)).filter(|path| path.is_absolute()),
                })
                .collect()
        });
        match files {
            Some(files) => files.into_iter().for_each(|file| self.walk.add(file)),
            None => self.report(span, Reason::Worker),
        }
    }

    /// Code that `eval` or `Function` is given as a string of the program.
    fn code(&mut self, span: Span, text: &str, reason: Reason) {
        let map = SourceMap::default();
        let file = map.new_source_file(FileName::Anon.into(), text.to_owned());
        let parsed = swc_ecma_parser::parse_file_as_script(&file, Syntax::Es(javascript()), ast::EsVersion::latest(), None, &mut Vec::new());
        let Ok(mut script) = parsed else { return self.report(span, reason) };
        // Its names are the global ones, as far as is known here.
        script.visit_mut_with(&mut swc_ecma_transforms_base::resolver(
            self.unresolved.outer(),
            Mark::new(),
            false,
        ));
        let at = self.at.replace(self.at.unwrap_or((0, span.lo.0.max(1) as usize)));
        script.visit_with(self);
        self.at = at;
    }

    fn expression(&mut self, expr: &ast::Expr, how: Use) {
        match expr {
            ast::Expr::Ident(name) => {
                if self.is_free(name) {
                    self.free(name);
                }
                if how == Use::Passed
                    && let Some(reason) = self.value(expr).and_then(Value::escapes)
                {
                    self.report(name.span, reason);
                }
            }
            ast::Expr::Member(member) => {
                self.member(member, true);
                if how == Use::Passed
                    && let Some(reason) = self.value(expr).and_then(Value::escapes)
                {
                    self.report(member.span, reason);
                }
            }
            ast::Expr::OptChain(chain) => match &*chain.base {
                ast::OptChainBase::Member(member) => self.expression(&ast::Expr::Member(member.clone()), how),
                ast::OptChainBase::Call(call) => {
                    let call = ast::CallExpr {
                        span: call.span,
                        ctxt: call.ctxt,
                        callee: ast::Callee::Expr(call.callee.clone()),
                        args: call.args.clone(),
                        type_args: None,
                    };
                    self.call(&call, how);
                }
            },
            ast::Expr::Call(call) => self.call(call, how),
            ast::Expr::New(new) => {
                let arguments = new.args.as_deref().unwrap_or_default();
                match self.value(&new.callee) {
                    Some(Value::Function) => self.made(new.span, arguments),
                    Some(Value::Worker) => {
                        let text = arguments.get(1).is_some_and(|options| {
                            let ast::Expr::Object(options) = unwrapped(&options.expr) else { return false };
                            options.props.iter().any(|prop| {
                                matches!(prop, ast::PropOrSpread::Prop(prop) if matches!(&**prop, ast::Prop::KeyValue(pair) if key_name(&pair.key) == Some("eval")))
                            })
                        });
                        self.started(new.span, arguments.first().map(|argument| &*argument.expr).filter(|_| !text));
                    }
                    _ => {}
                }
                self.expression(&new.callee, Use::Seen);
                arguments.iter().for_each(|argument| self.expression(&argument.expr, Use::Passed));
            }
            ast::Expr::Paren(paren) => self.expression(&paren.expr, how),
            ast::Expr::Await(wait) => self.expression(&wait.arg, how),
            ast::Expr::Seq(seq) => {
                for (at, expr) in seq.exprs.iter().enumerate() {
                    self.expression(expr, if at + 1 == seq.exprs.len() { how } else { Use::Seen });
                }
            }
            ast::Expr::Cond(cond) => {
                self.expression(&cond.test, Use::Seen);
                self.expression(&cond.cons, how);
                self.expression(&cond.alt, how);
            }
            ast::Expr::Unary(unary) => {
                let seen = matches!(unary.op, ast::UnaryOp::TypeOf | ast::UnaryOp::Bang | ast::UnaryOp::Void | ast::UnaryOp::Delete);
                match unwrapped(&unary.arg) {
                    // Deleting a property reads none.
                    ast::Expr::Member(member) if unary.op == ast::UnaryOp::Delete => self.member(member, false),
                    arg => self.expression(arg, if seen { Use::Seen } else { Use::Passed }),
                }
            }
            ast::Expr::Bin(bin) => {
                use ast::BinaryOp as Op;
                let (left, right) = match bin.op {
                    Op::LogicalOr | Op::NullishCoalescing => (how, how),
                    Op::LogicalAnd => (Use::Seen, how),
                    Op::EqEq | Op::EqEqEq | Op::NotEq | Op::NotEqEq | Op::InstanceOf | Op::In => (Use::Seen, Use::Seen),
                    _ => (Use::Passed, Use::Passed),
                };
                self.expression(&bin.left, left);
                self.expression(&bin.right, right);
            }
            ast::Expr::Assign(assign) => {
                let followed = match &assign.left {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(_)) => true,
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
                        self.written(member);
                        false
                    }
                    ast::AssignTarget::Pat(ast::AssignTargetPat::Object(pattern)) => {
                        self.destructured(&pattern.props, self.value(&assign.right));
                        pattern.visit_with(self);
                        true
                    }
                    other => {
                        other.visit_with(self);
                        false
                    }
                };
                self.expression(&assign.right, if followed { Use::Seen } else { Use::Passed });
            }
            other => other.visit_children_with(self),
        }
    }

    fn free(&mut self, name: &ast::Ident) {
        let wrapper = self.commonjs && matches!(&*name.sym, "require" | "module" | "exports" | "__filename" | "__dirname" | "arguments");
        if self.commonjs && name.sym == "arguments" && self.functions == 0 {
            self.report(name.span, Reason::WrapperArguments);
        }
        if !wrapper && name.sym != "undefined" {
            self.walk.asked.globals.insert(name.sym.to_string());
        }
    }

    /// A member expression; `read` when its property's value is wanted.
    fn member(&mut self, member: &ast::MemberExpr, read: bool) {
        let object = self.value(&member.obj);
        let property = self.property(&member.prop);
        self.expression(&member.obj, Use::Seen);
        if let ast::MemberProp::Computed(computed) = &member.prop {
            self.expression(&computed.expr, Use::Passed);
        }
        if !read {
            return;
        }
        // `f.constructor.constructor` is `Function`.
        if property.as_deref() == Some("constructor")
            && matches!(unwrapped(&member.obj), ast::Expr::Member(inner) if self.property(&inner.prop).as_deref() == Some("constructor"))
        {
            self.report(member.span, Reason::FunctionText);
        }
        let Some(object) = object else { return };
        let Some(property) = property else {
            let reason = match object {
                Value::Global => Reason::ComputedGlobal,
                Value::Require { .. } | Value::Module | Value::ModuleClass | Value::Process => Reason::ComputedMember,
                _ => return,
            };
            return self.report(member.span, reason);
        };
        match (object, &*property) {
            // Called through another function, its argument is not seen.
            (Value::Require { .. } | Value::Eval | Value::CreateRequire | Value::GetBuiltin, "apply" | "call" | "bind") => {
                if let Some(reason) = object.escapes() {
                    self.report(member.span, reason);
                }
            }
            (Value::Global, name) if !name.is_empty() => {
                self.walk.asked.globals.insert(name.to_owned());
            }
            (Value::Process, "_linkedBinding") => self.report(member.span, Reason::Binding),
            (Value::ProcessBinding, "apply" | "call" | "bind") => self.report(member.span, Reason::Binding),
            (Value::Process, "dlopen") => self.report(member.span, Reason::Addon),
            (Value::ModuleClass, "register" | "registerHooks") => self.report(member.span, Reason::LoaderHook),
            (Value::ModuleClass, "_load" | "prototype" | "runMain" | "_preloadModules") | (Value::Module, "_compile" | "load") => {
                self.report(member.span, Reason::LoaderInternal)
            }
            _ => {}
        }
    }

    /// A property is assigned.
    fn written(&mut self, member: &ast::MemberExpr) {
        let object = self.value(&member.obj);
        let property = self.property(&member.prop);
        // The global object takes any name.
        self.member(member, false);
        match (object, property.as_deref()) {
            (Some(Value::Require { .. } | Value::ModuleClass), name) if name != Some("cache") => self.report(member.span, Reason::LoaderHook),
            (Some(Value::Module), Some("require" | "_compile") | None) | (Some(Value::Extensions), _) => {
                self.report(member.span, Reason::LoaderHook)
            }
            _ => {}
        }
    }

    /// `const { a, b: c } = value`.
    fn destructured(&mut self, props: &[ast::ObjectPatProp], value: Option<Value>) {
        let Some(value) = value else { return };
        let span = props.first().map_or_else(Default::default, Spanned::span);
        for prop in props {
            let name = match prop {
                ast::ObjectPatProp::Assign(assign) => Some(assign.key.sym.to_string()),
                ast::ObjectPatProp::KeyValue(pair) => key_name(&pair.key).map(str::to_owned),
                ast::ObjectPatProp::Rest(_) => None,
            };
            let Some(name) = name else {
                if let Some(reason) = value.escapes() {
                    self.report(span, reason);
                }
                continue;
            };
            if value == Value::Global {
                self.walk.asked.globals.insert(name.clone());
            }
            match (value, &*name) {
                (Value::Process, "binding" | "_linkedBinding") => self.report(span, Reason::Binding),
                (Value::Process, "dlopen") => self.report(span, Reason::Addon),
                (Value::ModuleClass, "_load" | "prototype" | "register" | "registerHooks" | "_extensions") => self.report(span, Reason::LoaderInternal),
                _ => {}
            }
        }
    }

    /// `Function(...)` with these arguments.
    fn made(&mut self, span: Span, arguments: &[ast::ExprOrSpread]) {
        let texts: Option<Vec<String>> = arguments.iter().map(|argument| self.text(&argument.expr).filter(|_| argument.spread.is_none())).collect();
        match texts {
            Some(mut texts) => {
                let body = texts.pop().unwrap_or_default();
                self.code(span, &format!("(function ({}) {{
{body}
}})", texts.join(",")), Reason::FunctionText);
            }
            None => self.report(span, Reason::FunctionText),
        }
    }

    fn call(&mut self, call: &ast::CallExpr, how: Use) {
        let argument = call.args.first().map(|argument| &*argument.expr);
        let callee = match &call.callee {
            ast::Callee::Expr(callee) => unwrapped(callee),
            ast::Callee::Import(_) => {
                match argument {
                    Some(argument) => self.load(argument, true, true),
                    None => self.report(call.span, Reason::ComputedImport),
                }
                call.args.iter().for_each(|argument| self.expression(&argument.expr, Use::Passed));
                return;
            }
            ast::Callee::Super(_) => {
                call.args.iter().for_each(|argument| self.expression(&argument.expr, Use::Passed));
                return;
            }
        };
        let value = self.value(callee);
        // By their names, whatever has them: a `module` or `process` passed on.
        let method = match callee {
            ast::Expr::Member(member) => self.property(&member.prop),
            _ => None,
        };
        // `Function.call(this, text)` is `Function(text)`.
        if let ast::Expr::Member(member) = callee
            && self.value(&member.obj) == Some(Value::Function)
            && matches!(method.as_deref(), Some("apply" | "call" | "bind"))
        {
            self.report(call.span, Reason::FunctionText);
        }
        match value {
            Some(Value::Require { own }) => {
                if let Some(argument) = argument {
                    self.load(argument, false, own);
                }
            }
            Some(Value::GetBuiltin) => {
                if let Some(argument) = argument {
                    self.load(argument, false, false);
                }
            }
            Some(Value::CreateRequire) => {}
            Some(Value::ProcessBinding) => match argument.and_then(|argument| self.text(argument)) {
                // The one binding there is holds the constants of these; another name throws
                // (see `process.binding` in the bootstrap).
                Some(name) if name == "constants" => {
                    for module in ["node:os", "node:fs", "node:crypto", "node:zlib"] {
                        self.walk.builtin(module);
                    }
                }
                Some(_) => {}
                None => self.report(call.span, Reason::Binding),
            },
            Some(Value::Eval) => match argument.map(|argument| (self.text(argument), argument)) {
                Some((Some(text), _)) => self.code(call.span, &text, Reason::Eval),
                // What is no string is returned as it is.
                Some((None, argument)) if !matches!(unwrapped(argument), ast::Expr::Lit(_)) => self.report(call.span, Reason::Eval),
                _ => {}
            },
            Some(Value::Function) => self.made(call.span, &call.args),
            Some(Value::Fork) => self.started(call.span, argument),
            _ => {
                if let (Some("require" | "getBuiltinModule"), Some(argument)) = (method.as_deref(), argument) {
                    self.load(argument, false, true);
                }
            }
        }
        // `require.resolve` loads nothing, but what it names is meant to be loaded.
        if let ast::Expr::Member(member) = callee
            && matches!(self.value(&member.obj), Some(Value::Require { own: true }))
            && method.as_deref() == Some("resolve")
            && let Some(specifier) = argument.and_then(|argument| self.text(argument))
        {
            self.walk.specifier(self.path, &specifier, false);
        }
        // A loader that is what a call returns is a value like any other.
        if how == Use::Passed
            && let Some(reason) = self.result(call).and_then(Value::escapes)
        {
            self.report(call.span, reason);
        }
        self.expression(callee, Use::Seen);
        // These put properties on their first argument, or read the one they name.
        let object_method = match callee {
            ast::Expr::Member(member) => matches!(&*member.obj, ast::Expr::Ident(name) if self.is_free(name) && matches!(&*name.sym, "Object" | "Reflect")),
            _ => false,
        };
        let seen = object_method
            && match method.as_deref() {
                Some("defineProperty" | "defineProperties" | "assign" | "setPrototypeOf" | "getPrototypeOf") => true,
                Some("getOwnPropertyDescriptor" | "get" | "has" | "hasOwn") => {
                    let name = call.args.get(1).and_then(|name| self.text(&name.expr));
                    let global = argument.is_some_and(|argument| self.value(argument) == Some(Value::Global));
                    if let Some(name) = name.as_ref().filter(|_| global) {
                        self.walk.asked.globals.insert(name.clone());
                    }
                    name.is_some()
                }
                _ => false,
            };
        // A call of `createRequire` takes a base, not a loader.
        for (at, argument) in call.args.iter().enumerate() {
            let listed = object_method && method.as_deref() == Some("keys") && self.value(&argument.expr) == Some(Value::Extensions);
            let how = if (seen || listed) && at == 0 && argument.spread.is_none() { Use::Seen } else { Use::Passed };
            self.expression(&argument.expr, how);
        }
    }

    /// A variable that holds a value is exported.
    fn exported(&mut self, name: &ast::Ident) {
        if let Some(reason) = self.values.get(&name.to_id()).copied().and_then(Value::escapes) {
            self.report(name.span, reason);
        }
    }
}

impl Visit for Reader<'_, '_> {
    fn visit_expr(&mut self, expr: &ast::Expr) {
        self.expression(expr, Use::Passed);
    }

    fn visit_expr_stmt(&mut self, statement: &ast::ExprStmt) {
        self.expression(&statement.expr, Use::Seen);
    }

    fn visit_if_stmt(&mut self, statement: &ast::IfStmt) {
        self.expression(&statement.test, Use::Seen);
        statement.cons.visit_with(self);
        statement.alt.visit_with(self);
    }

    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        let Some(init) = &declarator.init else { return declarator.name.visit_with(self) };
        match &declarator.name {
            ast::Pat::Ident(_) => self.expression(init, Use::Seen),
            ast::Pat::Object(pattern) => {
                self.destructured(&pattern.props, self.value(init));
                declarator.name.visit_with(self);
                self.expression(init, Use::Seen);
            }
            name => {
                name.visit_with(self);
                self.expression(init, Use::Passed);
            }
        }
    }

    fn visit_simple_assign_target(&mut self, target: &ast::SimpleAssignTarget) {
        match target {
            ast::SimpleAssignTarget::Member(member) => self.written(member),
            other => other.visit_children_with(self),
        }
    }

    fn visit_prop(&mut self, prop: &ast::Prop) {
        if let ast::Prop::Shorthand(name) = prop {
            return self.expression(&ast::Expr::Ident(name.clone()), Use::Passed);
        }
        prop.visit_children_with(self);
    }

    fn visit_function(&mut self, function: &ast::Function) {
        self.functions += 1;
        function.visit_children_with(self);
        self.functions -= 1;
    }

    fn visit_constructor(&mut self, constructor: &ast::Constructor) {
        self.functions += 1;
        constructor.visit_children_with(self);
        self.functions -= 1;
    }

    fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
        if !import.type_only {
            self.declared(&import.src);
        }
    }

    fn visit_named_export(&mut self, export: &ast::NamedExport) {
        if export.type_only {
            return;
        }
        if let Some(from) = &export.src {
            self.declared(from);
            // What a loader's module exports is passed on.
            if from.value.as_str().and_then(Value::of_module) == Some(Value::ModuleClass) {
                self.report(from.span, Reason::LoaderValue);
            }
            return;
        }
        for specifier in &export.specifiers {
            if let ast::ExportSpecifier::Named(named) = specifier
                && let ast::ModuleExportName::Ident(name) = &named.orig
            {
                self.exported(name);
            }
        }
    }

    fn visit_export_all(&mut self, export: &ast::ExportAll) {
        self.declared(&export.src);
        if export.src.value.as_str().and_then(Value::of_module) == Some(Value::ModuleClass) {
            self.report(export.src.span, Reason::LoaderValue);
        }
    }

    fn visit_export_decl(&mut self, export: &ast::ExportDecl) {
        export.visit_children_with(self);
        if let ast::Decl::Var(declaration) = &export.decl {
            for declarator in &declaration.decls {
                if let ast::Pat::Ident(name) = &declarator.name {
                    self.exported(&name.id);
                }
            }
        }
    }

    fn visit_ts_import_equals_decl(&mut self, import: &ast::TsImportEqualsDecl) {
        if let ast::TsModuleRef::TsExternalModuleRef(reference) = &import.module_ref
            && !import.is_type_only
        {
            self.declared(&reference.expr);
        }
    }

    fn visit_jsx_element_name(&mut self, name: &ast::JSXElementName) {
        // `<div>` is no variable.
        match name {
            ast::JSXElementName::Ident(ident) if !ident.sym.starts_with(|first: char| first.is_ascii_lowercase()) => {
                self.expression(&ast::Expr::Ident(ident.clone()), Use::Passed);
            }
            ast::JSXElementName::JSXMemberExpr(member) => member.visit_with(self),
            _ => {}
        }
    }
}

/// Finds the variables that hold a [Value] or a constant string.
struct Bindings<'r, 'a, 'w>(&'r mut Reader<'a, 'w>);

impl Bindings<'_, '_, '_> {
    fn bind(&mut self, id: ast::Id, value: Option<Value>) {
        if let Some(value) = value {
            self.0.values.entry(id).or_insert(value);
        }
    }

    fn pattern(&mut self, pattern: &ast::ObjectPat, value: Value) {
        for prop in &pattern.props {
            match prop {
                ast::ObjectPatProp::Assign(assign) => self.bind(assign.key.to_id(), value.member(&assign.key.sym)),
                ast::ObjectPatProp::KeyValue(pair) => {
                    let Some(value) = key_name(&pair.key).and_then(|name| value.member(name)) else { continue };
                    match &*pair.value {
                        ast::Pat::Ident(name) => self.bind(name.to_id(), Some(value)),
                        ast::Pat::Object(inner) => self.pattern(inner, value),
                        _ => {}
                    }
                }
                ast::ObjectPatProp::Rest(_) => {}
            }
        }
    }
}

impl Visit for Bindings<'_, '_, '_> {
    fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
        if declaration.kind == ast::VarDeclKind::Const {
            for declarator in &declaration.decls {
                let (ast::Pat::Ident(name), Some(init)) = (&declarator.name, &declarator.init) else { continue };
                if let Some(text) = self.0.text(init) {
                    self.0.texts.insert(name.to_id(), text);
                } else if self.0.is_symbol(init) {
                    self.0.symbols.insert(name.to_id());
                }
            }
        }
        declaration.visit_children_with(self);
    }

    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        if let Some(value) = declarator.init.as_ref().and_then(|init| self.0.value(init)) {
            match &declarator.name {
                ast::Pat::Ident(name) => self.bind(name.to_id(), Some(value)),
                ast::Pat::Object(pattern) => self.pattern(pattern, value),
                _ => {}
            }
        }
        declarator.visit_children_with(self);
    }

    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if let Some(value) = self.0.value(&assign.right) {
            match &assign.left {
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => self.bind(name.to_id(), Some(value)),
                ast::AssignTarget::Pat(ast::AssignTargetPat::Object(pattern)) => self.pattern(pattern, value),
                _ => {}
            }
        }
        assign.visit_children_with(self);
    }

    fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
        let Some(module) = import.src.value.as_str().and_then(Value::of_module) else { return };
        for specifier in &import.specifiers {
            match specifier {
                ast::ImportSpecifier::Named(named) => {
                    let imported = match &named.imported {
                        Some(ast::ModuleExportName::Ident(name)) => Some(&*name.sym),
                        Some(ast::ModuleExportName::Str(name)) => name.value.as_str(),
                        None => Some(&*named.local.sym),
                    };
                    let value = imported.and_then(|name| module.member(name));
                    self.bind(named.local.to_id(), value);
                }
                ast::ImportSpecifier::Default(default) => self.bind(default.local.to_id(), Some(module)),
                ast::ImportSpecifier::Namespace(namespace) => self.bind(namespace.local.to_id(), Some(module)),
            }
        }
    }

    fn visit_ts_import_equals_decl(&mut self, import: &ast::TsImportEqualsDecl) {
        if let ast::TsModuleRef::TsExternalModuleRef(reference) = &import.module_ref {
            self.bind(import.id.to_id(), reference.expr.value.as_str().and_then(Value::of_module));
        }
    }
}
