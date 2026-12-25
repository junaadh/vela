//! Modules that `module.registerHooks` gave: their source, format and what each of their
//! imports resolved to come from hooks, which the compiler does not ask itself. Node's
//! library walks the graph with the hooks first and then hands over all of it.

use crate::{Compiler, CompileError, Dependency, Result, Shape, Source, Sources, modules, packages};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Node's formats that are source text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Module,
    CommonJs,
    Json,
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
            Self::Module | Self::ModuleTypescript => modules::Kind::Module,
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
}

/// Those a program is to be compiled with, by URL.
pub type Hooked = HashMap<String, HookedModule>;

/// What a module is known by that has this URL: its file, or the URL itself, and the query.
fn key(url: &str) -> (PathBuf, String) {
    let end = url.find(['?', '#']).unwrap_or(url.len());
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

/// The static imports of a module with this source, in source order, each with whether it is
/// imported as JSON; `None` for a CommonJS module.
pub fn module_requests(url: &str, format: Format, text: &str) -> Result<Option<Vec<(String, bool)>>> {
    let mut compiler = Compiler::default();
    let source = parse(&mut compiler.sources, url, format, text.into())?;
    if source.commonjs {
        return Ok(None);
    }
    let unit = compiler.declare(source, "0".into())?;
    let requests = unit.requests.into_iter().filter(|(specifier, _)| !unit.lazy.contains(specifier));
    Ok(Some(requests.map(|(specifier, _)| {
        let json = unit.json.contains(&specifier);
        (specifier, json)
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
        let mut known = std::collections::HashSet::new();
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

    fn load_hooked(&mut self, url: &str, module: &HookedModule) -> Result<usize> {
        let key = key(url);
        // One the program has from the file and did not run gives way to this one.
        if let Some(index) = self.by_path.get(&key).copied() {
            return Ok(index);
        }
        let source = parse(&mut self.sources, url, module.format, module.source.clone())?;
        let base = key.0.is_absolute().then(|| key.0.parent().map(PathBuf::from)).flatten();
        self.adding_hooked = Some(url.to_owned());
        self.add(Some(key), source, base)
    }
}
