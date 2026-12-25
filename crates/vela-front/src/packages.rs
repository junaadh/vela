//! Bare specifiers as Node resolves them: packages in `node_modules` (and a package's
//! own name), their `package.json` `exports` and `main`, and `imports` (`#name`).
//! `import` and `require` differ: `import` takes the file `exports` or a subpath
//! names exactly, `require` also tries `.js`, `.json`, `.node` and `index` files.
//! Errors carry Node's codes and messages.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use swc_ecma_ast as ast;

use crate::modules;

pub(crate) mod completion;
pub(crate) mod map;

/// How modules are found, as Node's flags set it.
#[derive(Clone, Debug, Default)]
pub struct LoaderConfig {
    /// Notify the watch supervisor about files as the loader opens them.
    pub on_load: Option<fn(&Path)>,
    /// Command-line preloads, resolved from the working directory.
    pub require: Vec<String>,
    pub import: Vec<String>,
    /// `--experimental-loader`: the bootstrap's host starts hooks after `require`.
    pub hooks: bool,
    /// Allow application imports of Node internal modules.
    pub expose_internals: bool,
    /// The flags given that have built-ins of their own ([`GATED`]).
    pub gates: Gates,
    /// `--conditions`: more conditions `exports` and `imports` match.
    pub conditions: Vec<String>,
    /// `--no-addons`: `node-addons` is not a condition they match.
    pub no_addons: bool,
    /// `--no-require-module`: `require` of an ES module throws, and `module-sync` is no condition.
    pub no_require_module: bool,
    /// `--experimental-package-map`: the file that says which packages there are.
    pub package_map: Option<PathBuf>,
    /// `--preserve-symlinks`: a module is known by the path it was found at, not the
    /// file a symbolic link leads to.
    pub preserve_symlinks: bool,
    /// `--preserve-symlinks-main`: the same for the entry.
    pub preserve_symlinks_main: bool,
    /// The host modules registered, when known: an `import` of a bare name that is
    /// neither a package nor one of these is `ERR_MODULE_NOT_FOUND`.
    pub hosts: Option<Vec<String>>,
    /// Host modules that are TypeScript source over the host's functions, by name
    /// (classes are): an import of the name loads the source, in which an import of the
    /// same name is the host's functions. With each, a number another text would not have.
    pub host_sources: std::collections::BTreeMap<String, (std::borrow::Cow<'static, str>, u64)>,
    /// The host modules that need the prelude, when known: those with async functions,
    /// whose promises are the prelude's, or with `ArrayBuffer`s or typed arrays in their
    /// types. Importing one brings it in. Unknown (`None`): every host module does.
    pub prelude_hosts: Option<std::collections::BTreeSet<String>>,
    /// Each host module's exports, when known: `import * as m` and `import("m")` of a host
    /// module make a namespace object of them. Unknown (`None`): neither is possible.
    pub host_exports: Option<std::collections::BTreeMap<String, Vec<String>>>,
}

/// Node's defaults, with no host modules.
static DEFAULT_LOADER: LoaderConfig = LoaderConfig {
    on_load: None,
    require: Vec::new(),
    import: Vec::new(),
    hooks: false,
    expose_internals: false,
    gates: Gates(0),
    conditions: Vec::new(),
    no_addons: false,
    no_require_module: false,
    package_map: None,
    preserve_symlinks: false,
    preserve_symlinks_main: false,
    hosts: None,
    host_sources: std::collections::BTreeMap::new(),
    prelude_hosts: None,
    host_exports: None,
};

impl Default for &LoaderConfig {
    fn default() -> Self {
        &DEFAULT_LOADER
    }
}

/// What resolving has found on disk. As in Node, it is kept for as long as the program runs,
/// whatever becomes of the files; what was missing is looked for again.
#[derive(Default)]
pub struct Files {
    manifests: RefCell<HashMap<PathBuf, Rc<Manifest>>>,
    /// The file each path leads to (Node's `realpathCache`).
    real: RefCell<HashMap<PathBuf, PathBuf>>,
    /// What `require` found, by directory and specifier (Node's `Module._pathCache`).
    required: RefCell<HashMap<String, HashMap<String, String>>>,
    /// `LoaderConfig::package_map`, and what it says once a package is looked for.
    package_map: Option<PathBuf>,
    packages: OnceCell<map::PackageMap>,
}

/// What Node warns of as it looks for modules: the warning's type, code and message.
pub type Notice = (&'static str, Option<&'static str>, String);

thread_local! {
    static NOTICES: RefCell<Vec<Notice>> = const { RefCell::new(Vec::new()) };
    /// Whether the use of a package map was warned of.
    static MAP_USED: Cell<bool> = const { Cell::new(false) };
}

fn notice(kind: &'static str, code: Option<&'static str>, message: String) {
    NOTICES.with_borrow_mut(|notices| notices.push((kind, code, message)));
}

/// The warnings since the last call.
pub fn take_notices() -> Vec<Notice> {
    NOTICES.take()
}

impl Files {
    pub(crate) fn of(loader: &LoaderConfig) -> Self {
        Self { package_map: loader.package_map.clone(), ..Self::default() }
    }

    /// The package map, when there is to be one.
    fn package_map(&self) -> Result<Option<&map::PackageMap>, Problem> {
        let Some(path) = &self.package_map else { return Ok(None) };
        if self.packages.get().is_none() {
            if !MAP_USED.replace(true) {
                notice("ExperimentalWarning", None, "Package maps is an experimental feature and might change at any time".into());
            }
            // What is wrong with it is said once: from then on it names no package, as in Node.
            let (map, problem) = match map::PackageMap::load(path) {
                Ok(map) => (map, None),
                Err(problem) => (map::PackageMap::empty(path), Some(problem)),
            };
            self.packages.get_or_init(|| map);
            if let Some(problem) = problem {
                return Err(problem);
            }
        }
        Ok(self.packages.get())
    }

    /// The `package.json` in `dir`, if there is one.
    fn manifest(&self, dir: &Path) -> Result<Option<Rc<Manifest>>, Problem> {
        if let Some(found) = self.manifests.borrow().get(dir) {
            return Ok(Some(found.clone()));
        }
        let found = manifest(dir)?.map(Rc::new);
        if let Some(found) = &found {
            self.manifests.borrow_mut().insert(dir.to_path_buf(), found.clone());
        }
        Ok(found)
    }

    /// [module_path], or `path` itself where that fails.
    pub(crate) fn module_path(&self, path: PathBuf, preserve: bool) -> PathBuf {
        if preserve {
            return module_path(&path, preserve).unwrap_or(path);
        }
        if let Some(real) = self.real.borrow().get(&path) {
            return real.clone();
        }
        let Ok(real) = module_path(&path, preserve) else { return path };
        self.real.borrow_mut().insert(path, real.clone());
        real
    }

    /// What `require(specifier)` in `dir` finds: what it found before, else what `find` does.
    pub(crate) fn required<E>(
        &self,
        dir: &str,
        specifier: &str,
        find: impl FnOnce() -> Result<Option<String>, E>,
    ) -> Result<Option<String>, E> {
        if let Some(found) = self.required.borrow().get(dir).and_then(|here| here.get(specifier)) {
            return Ok(Some(found.clone()));
        }
        let Some(found) = find()? else { return Ok(None) };
        // Node resolves `#name` and a package's own name anew each time.
        let own = || {
            let (name, _) = split_package(specifier)?;
            Some(self.scope(Path::new(dir)).ok()??.name.as_deref() == Some(name))
        };
        if !specifier.starts_with('#') && own() != Some(true) {
            self.required.borrow_mut().entry(dir.into()).or_default().insert(specifier.into(), found.clone());
        }
        Ok(Some(found))
    }

    /// The format its package gives the `.js` file at `path`.
    pub fn format(&self, path: &Path) -> crate::hooked::Format {
        use crate::hooked::Format;
        let governs = path.parent().filter(|_| path.extension().is_some_and(|extension| extension == "js"));
        match governs.and_then(|dir| self.scope(dir).ok().flatten()).map(|manifest| manifest.kind) {
            Some(modules::Kind::Module) => Format::Module,
            Some(modules::Kind::CommonJs) => Format::CommonJs,
            _ => Format::Detect,
        }
    }

    /// Whether the `package.json` that governs `dir` has `imports`.
    pub(crate) fn has_imports(&self, dir: &Path) -> bool {
        self.scope(dir).ok().flatten().is_some_and(|manifest| manifest.imports.is_some())
    }

    /// The `package.json` that governs `dir`: the nearest one, not looking past a
    /// `node_modules` directory.
    fn scope(&self, dir: &Path) -> Result<Option<Rc<Manifest>>, Problem> {
        for here in dir.ancestors() {
            if here.file_name().is_some_and(|name| name == "node_modules") {
                return Ok(None);
            }
            if let Some(found) = self.manifest(here)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
}

/// `path` as Node knows a module: the file its symbolic links lead to, or with
/// `preserve`, the path itself made absolute (`.` and `..` removed).
pub(crate) fn module_path(path: &Path, preserve: bool) -> std::io::Result<PathBuf> {
    if !preserve {
        return path.canonicalize();
    }
    let clean = absolute(path)?;
    if clean.is_file() || clean.is_dir() {
        Ok(clean)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "No such file or directory",
        ))
    }
}

/// `path` from the working directory, without `.` and `..`.
fn absolute(path: &Path) -> std::io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut clean = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other),
        }
    }
    Ok(clean)
}

/// How the specifier is loaded.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Mode {
    Import,
    Require,
}

/// Where a message has the importing file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Naming {
    /// After it, from `import` only.
    Import,
    /// After it, from `require` too.
    Both,
    /// Within it.
    Within,
    Never,
}

/// A resolution error as Node throws it. Node names the importing file inside the
/// message: it goes between `message` and `suffix`.
#[derive(Clone, Debug)]
pub(crate) struct Problem {
    pub code: &'static str,
    pub message: String,
    pub suffix: String,
    /// Thrown as a `TypeError` (else an `Error`).
    pub type_error: bool,
    pub naming: Naming,
    /// More than Node says, for a compile error: what to do about it.
    pub help: Option<String>,
    /// Of the file that is not there (the error's `url`).
    pub url: Option<String>,
    /// The package whose file `require` did not find (the error's `path`).
    pub path: Option<String>,
    /// Of a package map that cannot be read.
    pub cause: Option<map::Cause>,
}

impl Problem {
    pub(crate) fn new(code: &'static str, message: String) -> Problem {
        Problem {
            code,
            message,
            suffix: String::new(),
            type_error: false,
            naming: Naming::Import,
            help: None,
            url: None,
            path: None,
            cause: None,
        }
    }

    /// The message, as `import` (`Mode::Import`) or `require` throws it from `parent`.
    pub(crate) fn text(&self, mode: Mode, parent: &Path) -> String {
        let Self { message, suffix, .. } = self;
        let parent = parent.display();
        match self.naming {
            Naming::Within => format!("{message}{parent}{suffix}"),
            Naming::Import | Naming::Both if mode == Mode::Import || self.naming == Naming::Both => {
                format!("{message} imported from {parent}{suffix}")
            }
            _ => format!("{message}{suffix}"),
        }
    }
}

/// Node's built-in modules: these names never resolve to a package.
pub(crate) const BUILTINS: &[&str] = &[
    "_http_agent",
    "_http_client",
    "_http_common",
    "_http_incoming",
    "_http_outgoing",
    "_http_server",
    "_tls_common",
    "_tls_wrap",
    "assert",
    "assert/strict",
    "async_hooks",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "constants",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "dns/promises",
    "domain",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "inspector",
    "inspector/promises",
    "module",
    "net",
    "os",
    "path",
    "path/posix",
    "path/win32",
    "perf_hooks",
    "process",
    "punycode",
    "querystring",
    "readline",
    "readline/promises",
    "repl",
    "stream",
    "stream/consumers",
    "stream/promises",
    "stream/web",
    "string_decoder",
    "sys",
    "timers",
    "timers/promises",
    "tls",
    "trace_events",
    "tty",
    "url",
    "util",
    "util/types",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
];

/// The flags some built-ins are ones only with, as a set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gates(u8);

impl Gates {
    /// `--experimental-stream-iter`.
    pub const STREAM_ITER: Self = Self(1);
    /// `--experimental-vfs`.
    pub const VFS: Self = Self(2);
    /// `--experimental-vm-modules`: what `node:vm` exports with it.
    pub const VM_MODULES: Self = Self(4);
    /// `--experimental-bench`.
    pub const BENCH: Self = Self(8);
    pub(crate) const ALL: Self = Self(u8::MAX);

    /// These, with `gate` too when its flag was `given`.
    #[must_use]
    pub const fn with(self, gate: Self, given: bool) -> Self {
        if given { Self(self.0 | gate.0) } else { self }
    }

    pub(crate) const fn has(self, gate: Self) -> bool {
        self.0 & gate.0 != 0
    }
}

/// Node's built-ins behind a flag: the name, the flag, and whether the bare name is the
/// built-in too (`node:vfs` has the `node:` prefix only, as `node:test`).
const GATED: &[(&str, Gates, bool)] = &[
    ("bench", Gates::BENCH, false),
    ("bench/reporters", Gates::BENCH, false),
    ("stream/iter", Gates::STREAM_ITER, true),
    ("vfs", Gates::VFS, false),
    ("zlib/iter", Gates::STREAM_ITER, true),
];

impl LoaderConfig {
    /// Whether a built-in, one behind a flag only with it, has the bare name `name`.
    pub(crate) fn has_builtin(&self, name: &str) -> bool {
        BUILTINS.contains(&name) || GATED.iter().any(|&(gated, gate, bare)| bare && gated == name && self.gates.has(gate))
    }

    /// As [`is_builtin`], with the ones behind a flag.
    pub(crate) fn is_builtin(&self, specifier: &str) -> bool {
        specifier.starts_with("node:") || self.has_builtin(specifier)
    }

    /// A built-in behind a flag, asked for without it: as if there were no such built-in.
    pub(crate) fn withholds(&self, specifier: &str) -> bool {
        specifier
            .strip_prefix("node:")
            .is_some_and(|name| GATED.iter().any(|&(gated, gate, _)| gated == name && !self.gates.has(gate)))
    }
}

/// `fs`, `node:fs`, `node:test`: a Node built-in, which a package cannot shadow.
pub(crate) fn is_builtin(specifier: &str) -> bool {
    specifier.starts_with("node:") || BUILTINS.contains(&specifier)
}

/// The package bare `specifier` is in: `@scope/name` of `@scope/name/file`.
pub(crate) fn package_name(specifier: &str) -> &str {
    let segments = if specifier.starts_with('@') { 2 } else { 1 };
    specifier.match_indices('/').nth(segments - 1).map_or(specifier, |(end, _)| &specifier[..end])
}

/// The conditions `exports` and `imports` match, as Node and `loader`'s flags set them.
pub(crate) fn conditions(mode: Mode, module_sync: bool, loader: &LoaderConfig) -> Vec<&str> {
    let mut conditions = vec![
        "node",
        match mode {
            Mode::Import => "import",
            Mode::Require => "require",
        },
    ];
    if !loader.no_addons {
        conditions.push("node-addons");
    }
    if module_sync && !loader.no_require_module {
        conditions.push("module-sync");
    }
    conditions.extend(loader.conditions.iter().map(String::as_str));
    conditions
}

/// The file bare (or `#`) `specifier` names from a module in `dir`, its symbolic links
/// resolved; `None` when no package by that name is installed.
pub(crate) fn resolve(
    files: &Files,
    specifier: &str,
    dir: &Path,
    mode: Mode,
    conditions: &[&str],
    preserve_symlinks: bool,
    probe_extensions: bool,
) -> Result<Option<(modules::Found, String)>, Problem> {
    let resolver = Resolver { files, mode, conditions, probe_extensions };
    // `require` finds a package named so where the `package.json` has no `imports`.
    let found = if specifier.starts_with('#') && (mode == Mode::Import || files.has_imports(dir)) {
        match resolver.imports(specifier, dir)? {
            Imported::Builtin(name) => return Ok(Some((modules::Found::Builtin(name), String::new()))),
            Imported::File(place) => Some(place),
        }
    } else {
        resolver.package(specifier, dir)?
    };
    Ok(found.map(|place| {
        // `require` knows a file by its path alone.
        let query = if mode == Mode::Import { place.query } else { String::new() };
        (modules::Found::Code(files.module_path(place.path, preserve_symlinks)), query)
    }))
}

/// A `package.json` value.
#[derive(Clone, Debug)]
enum Json {
    Null,
    Bool,
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn from_expr(expr: &ast::Expr) -> Option<Json> {
        Some(match expr {
            ast::Expr::Paren(inner) => return Json::from_expr(&inner.expr),
            ast::Expr::Lit(ast::Lit::Null(_)) => Json::Null,
            ast::Expr::Lit(ast::Lit::Bool(_)) => Json::Bool,
            ast::Expr::Lit(ast::Lit::Num(n)) => Json::Num(n.value),
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::Minus => {
                match Json::from_expr(&unary.arg)? {
                    Json::Num(n) => Json::Num(-n),
                    _ => return None,
                }
            }
            ast::Expr::Lit(ast::Lit::Str(text)) => {
                Json::Str(text.value.to_string_lossy().into_owned())
            }
            ast::Expr::Array(array) => Json::Arr(
                array
                    .elems
                    .iter()
                    .map(|item| Json::from_expr(&item.as_ref()?.expr))
                    .collect::<Option<_>>()?,
            ),
            ast::Expr::Object(object) => {
                let mut pairs: Vec<(String, Json)> = Vec::new();
                for prop in &object.props {
                    let ast::PropOrSpread::Prop(prop) = prop else {
                        return None;
                    };
                    let ast::Prop::KeyValue(pair) = &**prop else {
                        return None;
                    };
                    let key = match &pair.key {
                        ast::PropName::Str(key) => key.value.to_string_lossy().into_owned(),
                        ast::PropName::Computed(computed) => match &*computed.expr {
                            ast::Expr::Lit(ast::Lit::Str(key)) => {
                                key.value.to_string_lossy().into_owned()
                            }
                            _ => return None,
                        },
                        _ => return None,
                    };
                    let value = Json::from_expr(&pair.value)?;
                    // A repeated key keeps its first place and its last value, as
                    // `JSON.parse` gives it.
                    match pairs.iter_mut().find(|(name, _)| *name == key) {
                        Some(slot) => slot.1 = value,
                        None => pairs.push((key, value)),
                    }
                }
                Json::Obj(pairs)
            }
            _ => return None,
        })
    }

    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn string(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    /// `JSON.stringify`, for messages that quote a target.
    fn stringify(&self) -> String {
        match self {
            Json::Null => "null".into(),
            Json::Bool => "true".into(),
            Json::Num(n) if n.fract() == 0.0 && n.abs() < 1e21 => format!("{}", *n as i64),
            Json::Num(n) => n.to_string(),
            Json::Str(text) => modules::quote(text),
            Json::Arr(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(Json::stringify)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Json::Obj(pairs) => format!(
                "{{{}}}",
                pairs
                    .iter()
                    .map(|(key, value)| format!("{}:{}", modules::quote(key), value.stringify()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
}

/// A `package.json`: where it is and the fields resolution reads.
struct Manifest {
    /// What its `"type"` says of a `.js` file.
    kind: modules::Kind,
    path: PathBuf,
    dir: PathBuf,
    name: Option<String>,
    main: Option<String>,
    tsconfig: Option<String>,
    exports: Option<Json>,
    imports: Option<Json>,
}

/// The `package.json` in `dir`, if there is one.
fn manifest(dir: &Path) -> Result<Option<Manifest>, Problem> {
    let path = dir.join("package.json");
    let Ok(text) = crate::files::read_to_string(&path) else {
        return Ok(None);
    };
    let json = modules::json_value(&text)
        .and_then(|expr| Json::from_expr(&expr))
        .filter(|json| matches!(json, Json::Obj(_)))
        .ok_or_else(|| {
            Problem::new(
                "ERR_INVALID_PACKAGE_CONFIG",
                format!("Invalid package config {}.", path.display()),
            )
        })?;
    let field = |name: &str| json.get(name).and_then(Json::string).map(str::to_string);
    let present = |name: &str| {
        json.get(name)
            .filter(|value| !matches!(value, Json::Null))
            .cloned()
    };
    Ok(Some(Manifest {
        kind: match json.get("type").and_then(Json::string) {
            Some("module") => modules::Kind::Module,
            Some("commonjs") => modules::Kind::CommonJs,
            _ => modules::Kind::Detect,
        },
        name: field("name"),
        main: field("main"),
        tsconfig: field("tsconfig"),
        exports: present("exports"),
        imports: present("imports"),
        dir: dir.to_path_buf(),
        path,
    }))
}

pub(crate) fn tsconfig_entry(dir: &Path) -> Option<String> {
    manifest(dir).ok()??.tsconfig
}

/// What a target in `exports` or `imports` gave.
enum Target {
    /// No condition matched: the next entry is tried.
    Unmatched,
    /// `null`: not exported.
    Excluded,
    File(Place),
    /// Of `imports` only.
    Builtin(String),
}

/// What `#name` stands for.
enum Imported {
    File(Place),
    Builtin(String),
}

/// A file, and the query and fragment (`?a#b`) of the URL that named it.
pub(crate) struct Place {
    pub path: PathBuf,
    pub query: String,
}

impl From<PathBuf> for Place {
    fn from(path: PathBuf) -> Self {
        Self { path, query: String::new() }
    }
}

struct Resolver<'a> {
    files: &'a Files,
    probe_extensions: bool,
    mode: Mode,
    conditions: &'a [&'a str],
}

impl Resolver<'_> {
    /// `name` or `name/sub/path`, `@scope/name` or `@scope/name/sub/path`.
    fn package(&self, specifier: &str, dir: &Path) -> Result<Option<Place>, Problem> {
        if let Some(map) = self.files.package_map()? {
            let (name, subpath) = map::split(specifier);
            // Code from the command line is in `.`.
            let dir = absolute(dir).unwrap_or_else(|_| dir.into());
            return match (map.find(specifier, name, &dir)?, self.mode) {
                (Some(package), _) => self.installed(package, &subpath).map_err(|problem| match problem.code {
                    // Node's `require` tells its search the file here, and not for `node_modules`.
                    "ERR_PACKAGE_PATH_NOT_EXPORTED" | "ERR_INVALID_PACKAGE_TARGET" => Problem { naming: Naming::Both, ..problem },
                    _ => problem,
                }),
                (None, Mode::Import) => Err(Problem::new("ERR_MODULE_NOT_FOUND", format!("Cannot find package '{specifier}'"))),
                (None, Mode::Require) => Ok(None),
            };
        }
        let Some((name, subpath)) = split_package(specifier) else {
            return match self.mode {
                // LOAD_NODE_MODULES still tries the literal file/directory
                // when the request cannot name a package with exports (e.g.
                // a generated client under node_modules/.prisma).
                Mode::Require if specifier.is_empty() => Ok(None),
                Mode::Require => {
                    for here in module_roots(dir) {
                        if let Some(path) = file_or_directory(self.files, &here.join(specifier))? {
                            return Ok(Some(path.into()));
                        }
                    }
                    Ok(None)
                }
                Mode::Import => {
                    let mut problem = Problem::new(
                        "ERR_INVALID_MODULE_SPECIFIER",
                        format!(
                            "Invalid module {} is not a valid package name",
                            modules::quote(specifier)
                        ),
                    );
                    problem.type_error = true;
                    Err(problem)
                }
            };
        };
        // A package may import itself by name, through its `exports`.
        if let Some(scope) = self.files.scope(dir)?
            && scope.name.as_deref() == Some(name)
            && let Some(exports) = &scope.exports
        {
            return self
                .exports(&scope, exports, &subpath)
                .and_then(|place| self.finish(place, &scope.path))
                .map(Some);
        }
        for modules_dir in module_roots(dir) {
            let package_dir = modules_dir.join(name);
            // Most folders above have no `node_modules`: one look instead of one for each name
            // the package could have there.
            if !(if self.mode == Mode::Import { &package_dir } else { &modules_dir }).is_dir() {
                continue;
            }
            if let Some(place) = self.installed(&package_dir, &subpath)? {
                return Ok(Some(place));
            }
        }
        Ok(None)
    }

    /// `subpath` (`.` or `./x`) of the package in `package_dir`; `None` when `require` finds nothing.
    fn installed(&self, package_dir: &Path, subpath: &str) -> Result<Option<Place>, Problem> {
        let found = self.files.manifest(package_dir)?;
        if let Some(found) = &found
            && let Some(exports) = &found.exports
        {
            return self
                .exports(found, exports, subpath)
                .and_then(|place| self.finish(place, &found.dir))
                .map(Some);
        }
        match self.mode {
            Mode::Import => {
                if subpath == "." {
                    return legacy_main(package_dir, found.as_deref()).map(|path| Some(path.into()));
                }
                // TypeScript node and bundler resolution probe extensions for
                // legacy deep imports. Never bypass an exports map.
                let target = &subpath[2..];
                if self.probe_extensions && let Some(modules::Found::Code(path)) = modules::resolve(package_dir, target) {
                    return Ok(Some(path.into()));
                }
                self.finish(modules::package_target(package_dir, target, false)?, package_dir).map(Some)
            }
            Mode::Require => {
                let target = subpath.strip_prefix("./").map_or_else(|| package_dir.to_path_buf(), |rest| package_dir.join(rest));
                Ok(file_or_directory(self.files, &target)?.map(Place::from))
            }
        }
    }

    /// A file `exports` or `imports` named must exist; `import` takes no directory. `package`:
    /// what `require` gives as the error's `path`.
    fn finish(&self, place: Place, package: &Path) -> Result<Place, Problem> {
        if place.path.is_file() {
            return Ok(place);
        }
        let Place { path, query } = place;
        let url = || Some(crate::modules::file_url(&path.display().to_string()) + &query);
        // What `require` would have found, which `import` must be given exactly.
        let suggestion = || {
            file_or_directory(self.files, &path).ok().flatten().map(|found| {
                format!(
                    "`import` takes a file's exact name, extension included: {}",
                    found.display()
                )
            })
        };
        if self.mode == Mode::Import && path.is_dir() {
            let mut problem = Problem::new(
                "ERR_UNSUPPORTED_DIR_IMPORT",
                format!(
                    "Directory import '{}' is not supported resolving ES modules",
                    path.display()
                ),
            );
            problem.help = suggestion();
            problem.url = url();
            return Err(problem);
        }
        Err(match self.mode {
            Mode::Import => Problem {
                help: suggestion(),
                url: url(),
                ..Problem::new(
                    "ERR_MODULE_NOT_FOUND",
                    format!("Cannot find module '{}'", path.display()),
                )
            },
            Mode::Require => Problem {
                path: Some(package.display().to_string()),
                ..Problem::new("MODULE_NOT_FOUND", format!("Cannot find module '{}'", path.display()))
            },
        })
    }

    /// `subpath` (`.` or `./x`) through a package's `exports`.
    fn exports(
        &self,
        package: &Manifest,
        exports: &Json,
        subpath: &str,
    ) -> Result<Place, Problem> {
        let sugar = match exports {
            Json::Str(_) | Json::Arr(_) => true,
            Json::Obj(pairs) => {
                let dotted = pairs.iter().filter(|(key, _)| key.starts_with('.')).count();
                if dotted != 0 && dotted != pairs.len() {
                    return Err(Problem::new(
                        "ERR_INVALID_PACKAGE_CONFIG",
                        format!(
                            "Invalid package config {}. \"exports\" cannot contain some keys starting with '.' and some not. The exports object must either be an object of package subpath keys or an object of main entry condition name keys only.",
                            package.path.display()
                        ),
                    ));
                }
                !pairs.is_empty() && dotted == 0
            }
            _ => false,
        };
        let not_exported = || {
            let message = if subpath == "." {
                format!("No \"exports\" main defined in {}", package.path.display())
            } else {
                format!(
                    "Package subpath '{subpath}' is not defined by \"exports\" in {}",
                    package.path.display()
                )
            };
            let mut problem = Problem::new("ERR_PACKAGE_PATH_NOT_EXPORTED", message);
            problem.help = Some(exported_help(package, exports));
            problem
        };
        if subpath == "." {
            let main = if sugar {
                Some(exports)
            } else {
                exports.get(".")
            };
            if let Some(main) = main
                && let Target::File(path) = self.target(package, main, None, false, ".")?
            {
                return Ok(path);
            }
            return Err(not_exported());
        }
        if !sugar
            && let Json::Obj(map) = exports
            && let Target::File(path) = self.mapped(package, map, subpath, false)?
        {
            return Ok(path);
        }
        Err(not_exported())
    }

    /// `#name` through the `imports` of the package governing `dir`.
    fn imports(&self, specifier: &str, dir: &Path) -> Result<Imported, Problem> {
        if specifier == "#" || specifier.ends_with('/') {
            let mut problem = Problem::new(
                "ERR_INVALID_MODULE_SPECIFIER",
                format!(
                    "Invalid module {} is not a valid internal imports specifier name",
                    modules::quote(specifier)
                ),
            );
            problem.type_error = true;
            problem.naming = Naming::Both;
            return Err(problem);
        }
        let scope = self.files.scope(dir)?;
        if let Some(package) = &scope
            && let Some(Json::Obj(map)) = &package.imports
        {
            match self.mapped(package, map, specifier, true)? {
                Target::File(place) => return self.finish(place, &package.path).map(Imported::File),
                Target::Builtin(name) => return Ok(Imported::Builtin(name)),
                Target::Unmatched | Target::Excluded => {}
            }
        }
        let place = scope
            .as_ref()
            .map(|package| format!(" in package {}", package.path.display()))
            .unwrap_or_default();
        let mut problem = Problem::new(
            "ERR_PACKAGE_IMPORT_NOT_DEFINED",
            format!(
                "Package import specifier {} is not defined{place}",
                modules::quote(specifier)
            ),
        );
        problem.type_error = true;
        problem.naming = Naming::Both;
        problem.help = Some(match &scope {
            Some(package) => match &package.imports {
                Some(Json::Obj(map)) if !map.is_empty() => format!(
                    "`imports` in {} defines {}",
                    package.path.display(),
                    map.iter()
                        .map(|(key, _)| format!("`{key}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                _ => format!("{} has no `imports` field", package.path.display()),
            },
            None => "no `package.json` governs this file, so `#` specifiers name nothing".into(),
        });
        Err(problem)
    }

    /// `key` in an `exports` or `imports` map: exactly, else the pattern (`./x/*.js`)
    /// with the longest prefix.
    fn mapped(
        &self,
        package: &Manifest,
        map: &[(String, Json)],
        key: &str,
        imports: bool,
    ) -> Result<Target, Problem> {
        if !key.contains('*')
            && !key.ends_with('/')
            && let Some((_, target)) = map.iter().find(|(name, _)| name == key)
        {
            return self.target(package, target, None, imports, key);
        }
        let mut best: Option<(&str, &Json, &str)> = None;
        for (pattern, target) in map {
            let Some(star) = pattern.find('*') else {
                continue;
            };
            if pattern.rfind('*') != Some(star) {
                continue;
            }
            let (base, trailer) = (&pattern[..star], &pattern[star + 1..]);
            if key.starts_with(base)
                && key.len() >= pattern.len()
                && key.ends_with(trailer)
                && best.is_none_or(|(current, ..)| pattern_order(current, pattern))
            {
                best = Some((pattern, target, &key[star..key.len() - trailer.len()]));
            }
        }
        match best {
            Some((pattern, target, matched)) => {
                self.target(package, target, Some(matched), imports, pattern)
            }
            None => Ok(Target::Unmatched),
        }
    }

    /// One target: a path (`*` replaced by `matched`), conditions, fallbacks or `null`.
    fn target(
        &self,
        package: &Manifest,
        target: &Json,
        matched: Option<&str>,
        imports: bool,
        key: &str,
    ) -> Result<Target, Problem> {
        match target {
            Json::Str(text) => {
                if !text.starts_with("./") {
                    if imports
                        && !text.starts_with("../")
                        && !text.starts_with('/')
                        && (!text.contains(':') || text.starts_with("node:"))
                    {
                        let specifier = match matched {
                            Some(matched) => text.replace('*', matched),
                            None => text.clone(),
                        };
                        if is_builtin(&specifier) {
                            return Ok(Target::Builtin(specifier));
                        }
                        return match self.package(&specifier, &package.dir)? {
                            Some(place) => Ok(Target::File(place)),
                            None => Err(Problem::new(
                                "ERR_MODULE_NOT_FOUND",
                                format!("Cannot find package '{}'", package_name(&specifier)),
                            )),
                        };
                    }
                    return Err(invalid_target(package, target, imports, key));
                }
                if bad_segments(&text[2..]) {
                    return Err(invalid_target(package, target, imports, key));
                }
                let path = match matched {
                    Some(matched) => {
                        if bad_segments(matched) {
                            let resolved = key.replacen('*', matched, 1);
                            let mut problem = Problem::new(
                                "ERR_INVALID_MODULE_SPECIFIER",
                                format!(
                                    "Invalid module {} request is not a valid match in pattern {} for the {} resolution of {}",
                                    modules::quote(&resolved),
                                    modules::quote(key),
                                    modules::quote(if imports { "imports" } else { "exports" }),
                                    package.path.display()
                                ),
                            );
                            problem.type_error = true;
                            return Err(problem);
                        }
                        text.replace('*', matched)
                    }
                    None => text.clone(),
                };
                modules::package_target(&package.dir, &path[2..], self.mode == Mode::Require).map(Target::File)
            }
            Json::Obj(pairs) => {
                for (condition, value) in pairs {
                    if condition.parse::<u32>().is_ok() {
                        return Err(Problem::new(
                            "ERR_INVALID_PACKAGE_CONFIG",
                            format!(
                                "Invalid package config {}. \"exports\" cannot contain numeric property keys.",
                                package.path.display()
                            ),
                        ));
                    }
                    if condition == "default" || self.conditions.contains(&condition.as_str()) {
                        match self.target(package, value, matched, imports, key)? {
                            Target::Unmatched => continue,
                            found => return Ok(found),
                        }
                    }
                }
                Ok(Target::Unmatched)
            }
            Json::Arr(items) => {
                if items.is_empty() {
                    return Ok(Target::Excluded);
                }
                let mut last = Ok(Target::Unmatched);
                for item in items {
                    match self.target(package, item, matched, imports, key) {
                        Err(problem) if problem.code == "ERR_INVALID_PACKAGE_TARGET" => {
                            last = Err(problem)
                        }
                        Err(problem) => return Err(problem),
                        Ok(Target::Unmatched) => {}
                        Ok(Target::Excluded) => last = Ok(Target::Excluded),
                        Ok(found) => return Ok(found),
                    }
                }
                last
            }
            Json::Null => Ok(Target::Excluded),
            _ => Err(invalid_target(package, target, imports, key)),
        }
    }
}

/// Whether pattern `next` beats `current`: a longer part before `*`, then the longer key.
fn pattern_order(current: &str, next: &str) -> bool {
    let base = |key: &str| key.find('*').map_or(key.len(), |star| star + 1);
    match base(next).cmp(&base(current)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => next.len() > current.len(),
    }
}

fn invalid_target(package: &Manifest, target: &Json, imports: bool, key: &str) -> Problem {
    let relative = !imports
        && target
            .string()
            .is_some_and(|text| !text.is_empty() && !text.starts_with("./"));
    let message = if key == "." {
        format!(
            "Invalid \"exports\" main target {} defined in the package config {}",
            target.stringify(),
            package.path.display()
        )
    } else {
        format!(
            "Invalid {} target {} defined for '{key}' in the package config {}",
            modules::quote(if imports { "imports" } else { "exports" }),
            target.stringify(),
            package.path.display()
        )
    };
    let mut problem = Problem::new("ERR_INVALID_PACKAGE_TARGET", message);
    if relative {
        problem.suffix = "; targets must start with \"./\"".into();
    }
    problem.help = Some(if imports {
        "an `imports` target is a path inside the package (`./x.js`) or a package name".into()
    } else {
        "an `exports` target is a path inside the package, starting `./`, without `.`, `..` or `node_modules` segments".into()
    });
    problem
}

/// What a package's `exports` makes importable, for an error naming a subpath it does not.
fn exported_help(package: &Manifest, exports: &Json) -> String {
    let name = package.name.as_deref().unwrap_or("the package");
    let keys: Vec<String> = match exports {
        Json::Obj(pairs) if pairs.iter().any(|(key, _)| key.starts_with('.')) => pairs
            .iter()
            .filter(|(_, target)| !matches!(target, Json::Null))
            .map(|(key, _)| {
                let shown = key.strip_prefix('.').unwrap_or(key);
                format!("'{name}{shown}'")
            })
            .collect(),
        _ => vec![format!("'{name}'")],
    };
    if keys.is_empty() {
        return format!("'{name}' exports nothing");
    }
    format!("'{name}' exports {}", keys.join(", "))
}

/// A path segment no target may have: `.`, `..` or `node_modules` (empty ones Node only
/// warns about).
fn bad_segments(path: &str) -> bool {
    path.split(['/', '\\']).any(|segment| {
        let segment = segment.to_ascii_lowercase().replace("%2e", ".");
        segment == "." || segment == ".." || segment == "node_modules"
    })
}

pub(crate) fn module_roots(dir: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    dir.ancestors()
        .filter(|here| !here.file_name().is_some_and(|name| name == "node_modules"))
        .map(|here| here.join("node_modules"))
}

/// The package name and the subpath (`.` or `./rest`) of a bare specifier; `None` when
/// it is not a valid name.
fn split_package(specifier: &str) -> Option<(&str, String)> {
    let mut end = specifier.find('/');
    if specifier.starts_with('@') {
        let first = end?;
        end = specifier[first + 1..].find('/').map(|at| first + 1 + at);
    }
    let name = end.map_or(specifier, |end| &specifier[..end]);
    if name.is_empty() || name.starts_with('.') || name.contains(['%', '\\']) {
        return None;
    }
    Some((
        name,
        format!(".{}", end.map_or("", |end| &specifier[end..])),
    ))
}

/// `import` of a package without `exports`: its `main` (with `.js`, `.json`, `.node`
/// or an `index` file), else its `index.js`.
fn legacy_main(dir: &Path, manifest: Option<&Manifest>) -> Result<PathBuf, Problem> {
    let mut candidates = Vec::new();
    if let Some(main) = manifest.and_then(|manifest| manifest.main.as_deref()) {
        let main = dir.join(main);
        candidates.push(main.clone());
        for extension in [".js", ".json", ".node"] {
            candidates.push(with_suffix(&main, extension));
        }
        for index in ["index.js", "index.json", "index.node"] {
            candidates.push(main.join(index));
        }
    }
    for index in ["index.js", "index.json", "index.node"] {
        candidates.push(dir.join(index));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            Problem::new(
                "ERR_MODULE_NOT_FOUND",
                format!("Cannot find package '{}/'", dir.display()),
            )
        })
}

/// Relative CommonJS paths consult package.json main before index files.
pub(crate) fn relative_require(files: &Files, dir: &Path, specifier: &str) -> Option<modules::Found> {
    let target = dir.join(specifier);
    let found = if specifier.ends_with('/') || matches!(specifier, "." | "..") {
        as_directory(files, &target)
    } else {
        file_or_directory(files, &target)
    };
    let guessed = || {
        // `require` never tries `.mjs`.
        modules::resolve(dir, specifier)
            .filter(|found| !matches!(found, modules::Found::Code(path) if path.extension().is_some_and(|extension| extension == "mjs")))
    };
    found.ok()?.map(modules::Found::Code).or_else(guessed)
}

/// `require`'s `LOAD_AS_FILE` then `LOAD_AS_DIRECTORY`.
fn file_or_directory(files: &Files, target: &Path) -> Result<Option<PathBuf>, Problem> {
    if let Some(found) = as_file(target) {
        return Ok(Some(found));
    }
    as_directory(files, target)
}

fn as_directory(files: &Files, target: &Path) -> Result<Option<PathBuf>, Problem> {
    if !target.is_dir() {
        return Ok(None);
    }
    if let Some(manifest) = files.manifest(target)?
        && let Some(main) = &manifest.main
    {
        let main = target.join(main);
        if let Some(found) = as_file(&main).or_else(|| as_index(&main)) {
            return Ok(Some(found));
        }
    }
    Ok(as_index(target))
}

fn as_file(target: &Path) -> Option<PathBuf> {
    if target.is_file() {
        return Some(target.to_path_buf());
    }
    [".js", ".json", ".node"]
        .into_iter()
        .map(|extension| with_suffix(target, extension))
        .find(|path| path.is_file())
}

/// Node's `Module._findPath` for the main script: the file, then `.js`, `.json`,
/// `.node`, then a directory's `index`. The path as given when nothing matches, so
/// the missing-file error still names what the caller wrote.
pub(crate) fn resolve_main(path: &Path) -> PathBuf {
    if let Some(found) = as_file(path) {
        return found;
    }
    if path.is_dir()
        && let Some(found) = as_index(path)
    {
        return found;
    }
    path.to_path_buf()
}

fn as_index(target: &Path) -> Option<PathBuf> {
    ["index.js", "index.json", "index.node"]
        .into_iter()
        .map(|index| target.join(index))
        .find(|path| path.is_file())
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut text = path.as_os_str().to_owned();
    text.push(suffix);
    PathBuf::from(text)
}
