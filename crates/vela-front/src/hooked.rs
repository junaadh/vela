//! Modules that `module.registerHooks` gave: their source, format and what each of their
//! imports resolved to come from hooks, which the compiler does not ask itself. Node's
//! library walks the graph with the hooks first and then hands over all of it.

use crate::{Compiler, CompileError, Dependency, Origin, Result, Shape, Source, Sources, modules, packages};
use swc_ecma_ast as ast;
use rustc_hash::FxHashMap as HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Node's formats that are source text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Module,
    CommonJs,
    Json,
    Text,
    ModuleTypescript,
    CommonJsTypescript,
    /// JavaScript or TypeScript whose file says neither: Node looks for module syntax.
    Detect,
    DetectTypescript,
}

impl Format {
    /// By the name Node has for it.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "module" => Self::Module,
            "commonjs" => Self::CommonJs,
            "json" => Self::Json,
            "text" => Self::Text,
            "module-typescript" => Self::ModuleTypescript,
            "commonjs-typescript" => Self::CommonJsTypescript,
            "" => Self::Detect,
            "typescript" => Self::DetectTypescript,
            _ => return None,
        })
    }

    pub(crate) fn typescript(self) -> bool {
        matches!(self, Self::ModuleTypescript | Self::CommonJsTypescript | Self::DetectTypescript)
    }

    pub(crate) fn kind(self) -> modules::Kind {
        match self {
            Self::Module | Self::ModuleTypescript | Self::Text => modules::Kind::Module,
            Self::CommonJs | Self::CommonJsTypescript | Self::Json => modules::Kind::CommonJs,
            Self::Detect | Self::DetectTypescript => modules::Kind::Detect,
        }
    }
}

/// One of them.
#[derive(Debug)]
pub struct HookedModule {
    pub format: Format,
    pub source: Arc<str>,
    /// The URL each specifier it imports resolved to.
    pub imports: HashMap<String, String>,
    /// Of `vm`: what stack frames call it, and where its text says it is.
    pub vm: Option<(String, Origin)>,
}

/// One import of a module, as V8 tells of it (`ModuleRequest`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Request {
    pub specifier: String,
    /// By key, in order.
    pub attributes: Vec<(String, String)>,
    /// See [phase].
    pub phase: u8,
}

/// The phase of an import, as Node numbers it: `kSourcePhase`, `kDeferPhase` and `kEvaluationPhase`.
pub(crate) fn phase(phase: ast::ImportPhase) -> u8 {
    match phase {
        ast::ImportPhase::Source => 1,
        ast::ImportPhase::Defer => 2,
        ast::ImportPhase::Evaluation => 3,
    }
}

/// What each module a `vm` module's code imports is called while it is compiled: one specifier
/// may stand for several modules, by its attributes. `at`: the place of the request.
fn request_name(specifier: &str, at: usize) -> String {
    format!("{specifier}{REQUEST}{at}")
}

const REQUEST: &str = "\0request:";

/// The specifier that the code has: [REQUEST] or the like may follow it.
pub(crate) fn written(specifier: &str) -> &str {
    specifier.split_once('\0').map_or(specifier, |(written, _)| written)
}

/// The imports in the code of a `vm` module, each once, in order. The code asks for each by
/// its [request_name] from then on.
fn take_requests(body: &mut [ast::ModuleItem]) -> Vec<Request> {
    let mut requests: Vec<Request> = Vec::new();
    for item in body {
        let ast::ModuleItem::ModuleDecl(declaration) = item else { continue };
        let (from, with, asked) = match declaration {
            ast::ModuleDecl::Import(import) => (Some(&mut import.src), &mut import.with, import.phase),
            ast::ModuleDecl::ExportNamed(export) => (export.src.as_mut(), &mut export.with, ast::ImportPhase::Evaluation),
            ast::ModuleDecl::ExportAll(export) => (Some(&mut export.src), &mut export.with, ast::ImportPhase::Evaluation),
            _ => continue,
        };
        let Some(from) = from else { continue };
        let mut attributes: Vec<(String, String)> = with.take().into_iter().flat_map(|with| with.props).filter_map(|prop| {
            let ast::PropOrSpread::Prop(prop) = prop else { return None };
            let ast::Prop::KeyValue(pair) = *prop else { return None };
            let key = match pair.key {
                ast::PropName::Ident(name) => name.sym.to_string(),
                ast::PropName::Str(name) => name.value.to_string_lossy().into_owned(),
                _ => return None,
            };
            let ast::Expr::Lit(ast::Lit::Str(value)) = *pair.value else { return None };
            Some((key, value.value.to_string_lossy().into_owned()))
        }).collect();
        attributes.sort_unstable();
        let request = Request { specifier: from.value.to_string_lossy().into_owned(), attributes, phase: phase(asked) };
        let at = requests.iter().position(|known| *known == request).unwrap_or(requests.len());
        from.value = request_name(&request.specifier, at).into();
        from.raw = None;
        if at == requests.len() {
            requests.push(request);
        }
    }
    requests
}

/// What `vm.SourceTextModule` asks of a module's code: its imports, and whether it awaits at its
/// top level. An error is the one V8 has when it compiles it.
/// `gates`: what the program's flags turn on.
pub fn vm_module(gates: packages::Gates, name: &str, origin: Origin, text: &str) -> Result<(Vec<Request>, bool)> {
    let mut compiler = Compiler::default();
    let named = |mut error: Box<CompileError>| {
        error.source = name.into();
        error
    };
    let mut source = parse(&mut compiler.sources, "vm:0", Format::Module, text.into()).map_err(named)?;
    source.name = name.into();
    source.origin = origin;
    if !gates.has(packages::Gates::DEFER) {
        source.refuse_defer(&modules::Dynamic::default())?;
    }
    let awaits = source.top_level_await;
    let requests = take_requests(&mut source.body);
    compiler.declare(source, "0".into())?;
    Ok((requests, awaits))
}

/// Those a program is to be compiled with, by URL.
pub type Hooked = HashMap<String, HookedModule>;

/// What a module is known by that has this URL: its file, or the URL itself, and the query.
pub(crate) fn key(url: &str) -> (PathBuf, String) {
    let end = url.find(['?', '#', '\0']).unwrap_or(url.len());
    let file = url.starts_with("file:").then(|| url::Url::parse(&url[..end]).ok()).flatten();
    match file.and_then(|file| modules::file_path(&file)) {
        // Evaluated code: its file has an extension that its URL does not show.
        Some(path) if path.ends_with(modules::EVALUATED) => (path.with_file_name(format!("{}.mjs", modules::EVALUATED)), url[end..].to_owned()),
        Some(path) => (path, url[end..].to_owned()),
        None => (url.into(), String::new()),
    }
}

fn parse(sources: &mut Sources, url: &str, format: Format, text: Arc<str>) -> Result<Source> {
    sources.parse_as(Shape::Given(format), &key(url).0, text, None, true)
}

/// The static imports of a module with this source, in source order, each with the type it is
/// imported as; `None` for a CommonJS module.
pub fn module_requests(url: &str, format: Format, text: &str) -> Result<Option<Vec<(String, modules::Attribute)>>> {
    if format == Format::Text {
        return Ok(Some(Vec::new()));
    }
    let mut compiler = Compiler::default();
    let source = parse(&mut compiler.sources, url, format, text.into())?;
    if source.commonjs {
        return Ok(None);
    }
    let unit = compiler.declare(source, "0".into())?;
    let requests = unit.requests.into_iter().filter(|(specifier, _)| !unit.lazy.contains(specifier));
    Ok(Some(requests.map(|(specifier, _)| {
        // Deferred, it is loaded all the same.
        let asked = specifier.strip_suffix(modules::DEFER).unwrap_or(&specifier);
        if let Some(written) = asked.strip_suffix(modules::TEXT) {
            return (written.to_owned(), modules::Attribute::Text);
        }
        let kind = if unit.json.contains(asked) { modules::Attribute::Json } else { modules::Attribute::Implicit };
        (asked.to_owned(), kind)
    }).collect()))
}

/// Where an ES module with this source awaits at its top level: each line and column, from 1, and
/// the text of the line.
pub fn top_level_awaits(url: &str, format: Format, text: &str) -> Result<Vec<(usize, usize, String)>> {
    let mut compiler = Compiler::default();
    let source = parse(&mut compiler.sources, url, format, text.into())?;
    Ok(source.awaits.iter().map(|&at| {
        let at = (at.0 - source.file.start.0) as usize;
        let start = source.text[..at].rfind('\n').map_or(0, |end| end + 1);
        let line = source.text[..at].matches('\n').count() + 1;
        let text = source.text[start..].lines().next().unwrap_or_default();
        (line, source.text[start..at].encode_utf16().count() + 1, text.to_owned())
    }).collect())
}

/// The `package.json` that governs the file at `path`, and its `"type"`.
pub fn package_scope(path: &str) -> Option<(String, Option<String>)> {
    let manifest = modules::package_file(std::path::Path::new(path).parent())?;
    Some((manifest.display().to_string(), modules::package_field(&manifest, "type")))
}

impl crate::lint::repl::EvalLoader {
    /// Whether the running program imports the module with this URL before it runs. Others it
    /// has may be compiled ahead for an `import()` that did not happen yet.
    pub fn has_module(&self, url: &str) -> bool {
        self.modules().get(&key(url)).is_some_and(|module| module.linked)
    }

    /// The names an ES module can import from the CommonJS file at `path`, and from those it
    /// re-exports.
    pub fn commonjs_names(&self, path: &str) -> Vec<String> {
        let (mut seen, mut names) = Default::default();
        let directory = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("/"));
        crate::deferred_names(self.config(), self.files(), Default::default(), path, directory, &mut seen, &mut names);
        let mut known = rustc_hash::FxHashSet::default();
        names.retain(|name| known.insert(name.clone()));
        names
    }
}

impl Compiler<'_> {
    /// What import `specifier` of unit `index` is, when hooks gave that unit or the unit is
    /// the code that asks for one they gave.
    pub(crate) fn hooked_dependency(&mut self, index: usize, specifier: &str) -> Result<Option<Dependency>> {
        let Some(hooked) = self.hooked.clone() else { return Ok(None) };
        let unit = &self.units[index];
        let url = match unit.hooked.as_ref().and_then(|url| hooked.get(url)) {
            // Asked of the hooks when it runs.
            Some(_) if unit.lazy.contains(specifier) => return Ok(Some(Dependency::Missing)),
            Some(module) => match module.imports.get(specifier) {
                Some(url) => url.clone(),
                None => return Ok(None),
            },
            None if index == 0 && (hooked.contains_key(specifier) || specifier.contains(':')) => specifier.to_owned(),
            None => return Ok(None),
        };
        if let Some(module) = hooked.get(&url) {
            return Ok(Some(Dependency::Module(self.load_hooked(&url, module)?)));
        }
        let known = key(&url);
        if let Some(index) = self.by_path.get(&known).copied().or_else(|| self.link_loaded(&known)) {
            return Ok(Some(Dependency::Module(index)));
        }
        let name = url.strip_prefix("node:").unwrap_or(&url);
        // `node:test` has no name without `node:`.
        if !packages::BUILTINS.contains(&name) && !self.loader.host_sources.contains_key(&url) {
            return Err(Box::new(CompileError { source: url.clone(), message: format!("the hooks gave no module {url}"), ..Default::default() }));
        }
        let name = format!("node:{name}");
        if !self.loader.host_sources.contains_key(&name) {
            return Ok(Some(Dependency::Host(name)));
        }
        let name = self.builtin_facade(index, specifier, &name)?.unwrap_or(name);
        Ok(Some(Dependency::Module(self.host_source(&name)?)))
    }

    /// Loads the modules `vm` gave, for which nothing else in the program asks.
    pub(crate) fn load_vm_modules(&mut self) -> Result<()> {
        let Some(hooked) = self.hooked.clone() else { return Ok(()) };
        let mut given: Vec<_> = hooked.iter().filter(|(_, module)| module.vm.is_some()).collect();
        given.sort_unstable_by_key(|(url, _)| *url);
        for (url, module) in given {
            self.load_hooked(url, module)?;
        }
        Ok(())
    }

    fn load_hooked(&mut self, url: &str, module: &HookedModule) -> Result<usize> {
        let key = key(url);
        // One the program has from the file and did not run gives way to this one.
        if let Some(index) = self.by_path.get(&key).copied() {
            return Ok(index);
        }
        let mut source = parse(&mut self.sources, url, module.format, module.source.clone())?;
        if let Some((name, origin)) = &module.vm {
            source.name.clone_from(name);
            source.origin = *origin;
            take_requests(&mut source.body);
        }
        let base = key.0.is_absolute().then(|| key.0.parent().map(PathBuf::from)).flatten();
        self.adding_hooked = Some(url.to_owned());
        self.add(Some(key), source, base)
    }
}
