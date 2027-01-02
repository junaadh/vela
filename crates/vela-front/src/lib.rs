//! SWC parsing and lowering for the Vela prototype.

use std::borrow::Cow;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use swc_common::{BytePos, DUMMY_SP, FileName, SourceMap, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::{Syntax, parse_file_as_module};

mod apart;
pub mod asked;
pub mod bare;
pub mod ffi;
pub mod files;
pub mod graph;
mod commonjs;
mod constant;
pub mod made;
pub mod hooked;
mod jsdoc;
mod late;
mod packages;
mod desugar;
mod eval;
mod script;
mod wording;
mod with;
mod modules;
mod names;
mod natives;
mod pure;
mod sources;
pub mod strip;
use sources::{FileId, Sources};
pub mod lint;
pub mod members;
mod versions;
mod wasm;
pub mod target;
mod typescript;
use names::{NameId, NameMap, NameSet, Names, THIS};
use constant::Constant;
use vela_ir::*;

pub use files::{guard_files, read_to_string};
pub use lint::{Diagnostic, Level, LintConfig};
pub use modules::EVALUATED;
pub use packages::{Files, Gates, LoaderConfig, Notice, map::Cause, take_notices};
pub use sources::Origin;

/// Why Node refuses an `import()`.
pub struct ImportProblem {
    pub code: &'static str,
    pub message: String,
    /// Of the file that is not there; the path of one that may not be read.
    pub url: Option<String>,
    pub cause: Option<Cause>,
}

impl ImportProblem {
    /// For the library, which makes the error: its code, its message, the URL or `""`, and what its cause is.
    pub fn parts(self) -> Vec<String> {
        let mut parts = vec![self.code.into(), self.message, self.url.unwrap_or_default()];
        parts.extend(self.cause.into_iter().flat_map(Cause::parts));
        parts
    }
}

/// The code of the `SyntaxError` that a package map which cannot be read is.
pub const INVALID_PACKAGE_MAP: &str = "ERR_PACKAGE_MAP_INVALID";

/// The code of an error about a file the program may not read.
pub const ACCESS_DENIED: &str = "ERR_ACCESS_DENIED";

/// The problem with `path`, found as what a program asks for, when it may not be read ([guard_files]).
fn refused(path: &Path) -> std::result::Result<(), ImportProblem> {
    if files::may_read(path) {
        return Ok(());
    }
    Err(ImportProblem { code: ACCESS_DENIED, message: REFUSED.into(), url: Some(path.display().to_string()), cause: None })
}

/// The URL `import(specifier)` in file `filename` loads, by which the registry of modules
/// knows it, as Node's ESM loader resolves it. `kind`: the `type` its attributes give, or
/// for `import.meta.resolve`, which does not look at the file, `None`. `asked`: the conditions, when
/// a hook gave them.
pub fn resolve_import(
    loader: &LoaderConfig,
    files: &Files,
    specifier: &str,
    filename: &str,
    kind: Option<Option<&str>>,
    asked: Option<&[&str]>,
) -> std::result::Result<String, ImportProblem> {
    let problem = |code, message| Err(ImportProblem { code, message, url: None, cause: None });
    let texts = loader.gates.has(packages::Gates::IMPORT_TEXT);
    // The types a module can be asked for as. Any file can be text.
    let known = |kind: &str| modules::Attribute::named(kind).filter(|&kind| texts || kind != modules::Attribute::Text);
    let as_text = kind.flatten().and_then(known) == Some(modules::Attribute::Text);
    let builtin = |url: String| match kind.flatten() {
        None => Ok(url),
        Some(asked) => match known(asked) {
            Some(kind) => problem("ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE", modules::is_not_type(kind, &url)),
            None => problem("ERR_IMPORT_ATTRIBUTE_UNSUPPORTED", modules::unsupported_type(asked, &url)),
        },
    };
    let is_host = |name: &str| loader.hosts.as_ref().is_some_and(|hosts| hosts.iter().any(|host| host == name));
    let name = specifier.strip_prefix("node:").unwrap_or(specifier);
    if loader.has_builtin(name) && !is_host(specifier) {
        return builtin(format!("node:{name}"));
    }
    if is_host(specifier)
        || loader.host_sources.contains_key(specifier) && !specifier.starts_with("node:internal/") && !loader.withholds(specifier)
    {
        return builtin(specifier.into());
    }
    if specifier.starts_with("node:") {
        return builtin(specifier.into()).and_then(|_| problem("ERR_UNKNOWN_BUILTIN_MODULE", format!("No such built-in module: {specifier}")));
    }
    let parent = Path::new(filename);
    let directory = filename.ends_with('/').then_some(parent);
    let dir = directory.or(parent.parent()).unwrap_or(Path::new("/"));
    let failed = |problem: packages::Problem| {
        let problem = packages::hinted(problem, files, specifier, dir, parent, loader);
        ImportProblem {
            code: problem.code,
            message: problem.full_text(packages::Mode::Import, parent),
            url: problem.url,
            cause: problem.cause,
        }
    };
    let (path, query) = if modules::is_relative(specifier) {
        match modules::resolve_import(dir, specifier, modules::guesses_extensions(Some(parent))).map_err(failed)? {
            (modules::Found::Code(path), query) => (files.module_path(path, loader.preserve_symlinks), query),
            (modules::Found::Types(path), _) => {
                let message = format!("'{specifier}' has only type declarations ({}): nothing to import at run time", path.display());
                return problem("ERR_MODULE_NOT_FOUND", message);
            }
            (modules::Found::Builtin(name), _) => return Ok(name),
        }
    } else if specifier.is_empty() {
        return problem("ERR_MODULE_NOT_FOUND", format!("Cannot find package '' imported from {filename}"));
    } else if specifier.starts_with("data:") {
        let Some(kind) = kind else { return Ok(specifier.into()) };
        if as_text && modules::data_text(specifier).is_some() {
            return Ok(specifier.into());
        }
        let found = modules::data_module(specifier).filter(|&(_, needed)| texts || needed != modules::Attribute::Text);
        return match (found, kind) {
            (Some((_, needed)), kind) if needed.name() == kind.unwrap_or_default() => Ok(specifier.into()),
            (Some((_, needed)), None) => problem("ERR_IMPORT_ATTRIBUTE_MISSING", modules::needs_type(needed, specifier)),
            (Some(_), Some(asked)) => match known(asked) {
                Some(kind) => problem("ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE", modules::is_not_type(kind, specifier)),
                None => problem("ERR_IMPORT_ATTRIBUTE_UNSUPPORTED", modules::unsupported_type(asked, specifier)),
            },
            (None, _) => match modules::data_type(specifier) {
                Some(mime) => Err(ImportProblem { code: "ERR_UNKNOWN_MODULE_FORMAT", message: mime.into(), url: Some(specifier.into()), cause: None }),
                None => problem("ERR_INVALID_URL", "Invalid URL".into()),
            },
        };
    } else if let Ok(url) = url::Url::parse(specifier) {
        let known = if matches!(url.scheme(), "http" | "https") { "file and data are" } else { "file, data, and node are" };
        let message = format!("Only URLs with a scheme in: {known} supported by the default ESM loader. Received protocol '{}:'", url.scheme());
        return problem("ERR_UNSUPPORTED_ESM_URL_SCHEME", message);
    } else {
        let own = packages::conditions(packages::Mode::Import, true, loader);
        let found = packages::resolve(files, specifier, dir, packages::Mode::Import, asked.unwrap_or(&own), loader.preserve_symlinks, false);
        packages::tell(&packages::take_warnings(), specifier, Path::new(filename), packages::Mode::Import);
        match found.map_err(failed)? {
            Some((modules::Found::Code(path) | modules::Found::Types(path), query)) => (path, query),
            Some((modules::Found::Builtin(name), _)) => return Ok(format!("node:{}", name.strip_prefix("node:").unwrap_or(&name))),
            None => {
                let message = format!("Cannot find package '{}'", packages::package_name(specifier));
                return Err(failed(packages::Problem::new("ERR_MODULE_NOT_FOUND", message)));
            }
        }
    };
    refused(&path)?;
    let url = modules::file_url(&path.display().to_string()) + &query;
    let Some(kind) = kind.filter(|_| !as_text) else { return Ok(url) };
    let json = match path.extension().map(|extension| extension.to_string_lossy()).as_deref() {
        Some("wasm") if loader.host_sources.contains_key(wasm::LIBRARY) => false,
        None | Some("js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "node") => false,
        Some("json") => true,
        Some(other) => {
            return problem("ERR_UNKNOWN_FILE_EXTENSION", unknown_extension(other, &path));
        }
    };
    match kind {
        Some("json") if !json => {
            problem("ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE", modules::is_not_type(modules::Attribute::Json, &url))
        }
        None if json => {
            problem("ERR_IMPORT_ATTRIBUTE_MISSING", modules::needs_type(modules::Attribute::Json, &url))
        }
        None | Some("json") => Ok(url),
        Some(other) => {
            problem("ERR_IMPORT_ATTRIBUTE_UNSUPPORTED", modules::unsupported_type(other, &url))
        }
    }
}

/// Resolve a CommonJS `require()` / `require.resolve()` specifier from `parent_dir`
/// using Node's full resolution rules (`exports`, `imports`, `main`, extensions, symlinks).
/// The file Node runs for a main script path: `path`, `path.js`, or a directory index.
pub fn resolve_main(path: &Path) -> PathBuf {
    packages::resolve_main(path)
}

/// `asked`: the conditions, when a hook gave them. `from`: the file that asks.
pub fn resolve_require(
    loader: &LoaderConfig,
    files: &Files,
    specifier: &str,
    parent_dir: &str,
    asked: Option<&[&str]>,
    from: Option<&str>,
) -> std::result::Result<Option<String>, ImportProblem> {
    if loader.is_builtin(specifier) {
        return Ok(None);
    }
    let find = || {
        let dir = std::path::Path::new(parent_dir);
        let found = if specifier.starts_with("./")
            || specifier.starts_with("../")
            || specifier == "."
            || specifier == ".."
            || std::path::Path::new(specifier).is_absolute()
        {
            let path = match packages::relative_require(files, dir, specifier) {
                Some(modules::Found::Code(path)) => path,
                // Also handle exact file paths with non-JS extensions (e.g. `.css`, `.wasm`, `.node`, `.json`).
                _ => match Some(dir.join(specifier)).filter(|candidate| crate::files::is_file(candidate)) {
                    Some(path) => path,
                    None => return Ok(None),
                },
            };
            files.module_path(path, loader.preserve_symlinks)
        } else {
            let own = packages::conditions(packages::Mode::Require, true, loader);
            let found = packages::resolve(files, specifier, dir, packages::Mode::Require, asked.unwrap_or(&own), loader.preserve_symlinks, false);
            packages::tell(&packages::take_warnings(), specifier, Path::new(from.unwrap_or(parent_dir)), packages::Mode::Require);
            match found {
                Ok(Some((modules::Found::Code(path) | modules::Found::Types(path), _))) => path,
                // The loader knows it by its name.
                Ok(Some((modules::Found::Builtin(name), _))) => return Ok(Some(format!("node:{}", name.strip_prefix("node:").unwrap_or(&name)))),
                Ok(None) => return Ok(None),
                Err(problem) => {
                    let message = problem.text(packages::Mode::Require, Path::new(from.unwrap_or(parent_dir)));
                    return Err(ImportProblem { code: problem.code, message, url: problem.path, cause: problem.cause });
                }
            }
        };
        Ok(Some(found.display().to_string()))
    };
    let found = if asked.is_some() { find() } else { files.required(parent_dir, specifier, find) }?;
    if files::guarded() {
        match &found {
            Some(path) => refused(Path::new(path))?,
            // Of a folder Node asks for the `package.json`, there or not.
            None if modules::is_relative(specifier) => {
                if let Ok(folder) = files::canonicalize(&Path::new(parent_dir).join(specifier))
                    && crate::files::is_dir(&folder)
                {
                    refused(&folder.join("package.json"))?;
                }
            }
            None => {}
        }
    }
    Ok(found)
}
pub use target::TargetConfig;

pub const ENTRY: &str = "@entry";
/// Filename of the `eval` that dynamic `require` uses to load an ES module. The compiler
/// links that eval with the same facade as a static `require`, so the name is part of
/// the linker, not a label.
pub const REQUIRE_ESM_EVAL: &str = "<require-esm>.mjs";
/// Filename of the `eval` a computed `import(x)` becomes: `import("url")`, of the module it
/// resolved to.
pub const IMPORT_EVAL: &str = "<import>.mjs";
/// The same, for the program's main file, when others are loaded before it; and the entry of a
/// program that is a URL.
pub const ENTRY_EVAL: &str = "<entry>.mjs";
/// What the host module `vela:eval` has.
pub const EVAL_EXPORTS: [&str; 26] = [
    "cacheKey",
    "commonjsNames",
    "compileCacheDirectory",
    "compileFunction",
    "compileScript",
    "compileWrapper",
    "enableCompileCache",
    "evalCode",
    "evalDirect",
    "evalFunction",
    "evalGlobal",
    "evalHooked",
    "flushCompileCache",
    "hasModule",
    "linkVmModules",
    "mapSources",
    "moduleRequests",
    "packageScope",
    "resolveImport",
    "resolveRequire",
    "runInRealm",
    "runScript",
    "stripTypes",
    "takeNotices", "topLevelAwaits",
    "vmModule",
];
/// `APPLY(f, this, args)`: calls `f` with `this` and the array `args`, for the host.
pub const APPLY: &str = "@apply";
/// The function whose closures are functions with native bodies (`Cx::new_function`): it
/// hands its callee, `this`, `new.target` and arguments to the host, through the import
/// the VM links itself.
pub const NATIVE: &str = "@native";
/// [NATIVE] for functions that `new` refuses.
pub const NATIVE_METHOD: &str = "@nativeMethod";
/// One phase of an event loop turn, when the program has the prelude: called with the
/// phase (0 timers, 1 check, 2 the job queues only) and whether this is the loop's first
/// turn; returns what is left (see the prelude's `loopTurn`).
pub const TURN: &str = "@turn";

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub use_type_evidence: bool,
}

#[derive(Debug, Default)]
pub struct CompileError {
    pub source: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
    /// Byte offsets of the offending code in `text`.
    pub span: Option<Range<usize>>,
    /// The source file's text, for showing the code around `span`.
    pub text: Option<Arc<str>>,
    /// A suggestion for getting past the error.
    pub help: Option<String>,
    /// CommonJS code that does not parse, but would as an ES module.
    pub module_syntax: bool,
    /// What Node throws for it, when the code is compiled as the program runs and that is
    /// not a `SyntaxError` with this message.
    pub thrown: Option<Thrown>,
    /// What Node calls the file: an ES module is its URL.
    pub shown: String,
}

/// The `code` of the `SyntaxError` that a module without a source object is, imported for it.
pub const SOURCE_PHASE: &str = "ERR_SOURCE_PHASE_NOT_DEFINED";

/// See `CompileError::thrown`.
#[derive(Clone, Debug, Default)]
pub struct Thrown {
    /// The error's `code`; `None` for a `SyntaxError`.
    pub code: Option<&'static str>,
    pub message: String,
    pub type_error: bool,
    /// Byte offsets of what is wrong in the text, for a `SyntaxError`.
    pub range: Option<Range<usize>>,
    /// A module that does not have what another imports: Node puts the place in its `stack`.
    pub linking: bool,
    /// Of the file that is not there: the error's `url`.
    pub url: Option<String>,
    pub cause: Option<Cause>,
}

impl Thrown {
    fn of(problem: &packages::Problem, parent: Option<&Path>) -> Option<Self> {
        Some(Self {
            code: Some(problem.code),
            message: problem.full_text(packages::Mode::Import, parent.unwrap_or(Path::new(""))),
            type_error: problem.type_error,
            url: problem.url.clone(),
            cause: problem.cause.clone(),
            ..Self::default()
        })
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}: {}", self.source, self.message)
        } else {
            write!(
                f,
                "{}:{}:{}: {}",
                self.source, self.line, self.column, self.message
            )
        }
    }
}

impl std::error::Error for CompileError {}

/// Advice for errors with a known way around them.
fn help_for(message: &str) -> Option<String> {
    let help = match message {
        m if m.ends_with("is already declared in this scope") => {
            "rename one of them, or declare the second in an inner block"
        }
        "super outside a derived class" => "`super()` works in a derived class's constructor",
        "super outside a method" => "`super` properties work in methods, accessors and field initializers",
        "only simple parameters are supported" => {
            "use a plain name, a destructuring pattern or `...rest` with a name"
        }
        _ => return None,
    };
    Some(help.into())
}

/// Boxed: the error carries the source text and a span, and errors are rare.
type Result<T> = std::result::Result<T, Box<CompileError>>;

/// What text given to [Sources::parse_as] is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape<'a> {
    /// A file, read as its extension and package say.
    File,
    /// A module whose format hooks gave, whatever its name.
    Given(hooked::Format),
    /// Built-in TypeScript compiled independently of the application.
    Host,
    /// JavaScript evaluated at runtime, as a module.
    Eval,
    /// A classic script (`vm` and `runInThisContext`): parsed sloppily, not as a module.
    Script(desugar::Script),
    /// The code of a direct `eval`, and what its caller gives it.
    Direct(&'a eval::Given<'a>),
    /// The body of the function Node runs a CommonJS module in, which is the module's one
    /// statement.
    Wrapper { typescript: bool },
}

#[derive(Default)]
struct Source {
    name: String,
    map: Arc<SourceMap>,
    text: Arc<str>,
    /// Where the file starts in `map`'s positions.
    file: FileId,
    /// Where its lines start, once asked.
    lines: std::cell::OnceCell<sources::Lines>,
    /// Where they are said to be.
    origin: Origin,
    typescript: bool,
    body: Vec<ast::ModuleItem>,
    /// The text mentions `Error` or `try`: the module gets the prelude's classes. A cheap
    /// test that may say yes for nothing (`entry`), which only costs the prelude's setup.
    wants_prelude: bool,
    /// What the lints found, before their levels are known.
    lints: Option<lint::FileLints>,
    /// The `length` of functions whose parameters desugaring rewrote, by their start.
    lengths: HashMap<BytePos, u32>,
    /// A CommonJS module (see `modules::kind`): its body runs on its first `require`.
    commonjs: bool,
    /// A `.json` file: a CommonJS module whose `module.exports` is its value.
    json: bool,
    /// The compiler's own text for what is no JavaScript (`wasm::module`, `modules::text_module`):
    /// it may ask for Node's internal modules.
    synthetic: bool,
    /// An ES module with `await` (or `for await`) at its top level: its body runs as an
    /// async function, and the modules that import it wait for it.
    top_level_await: bool,
    /// Where those are.
    awaits: Vec<BytePos>,
    /// A wrapper's code that only its own `require` or the like makes an ES module.
    redeclares: bool,
    /// Decorators or `using` were lowered, with helpers and names for the whole file: its
    /// functions cannot be read from their text alone.
    rewritten: bool,
    /// A class declared under a name something assigns is a binding that changes (as
    /// `experimentalDecorators` makes them), not a constant.
    uses: modules::Uses,
    /// Some function may read `new.target`.
    new_target: bool,
    /// There may be something for [`modules::dynamic_imports`] to rewrite.
    dynamic: bool,
    /// `import(...)` or `import.meta` is there.
    imports: bool,
    /// A CommonJS module or classic script without `"use strict"`. Node runs those
    /// sloppily, so `delete name` is allowed and returns whether the binding went away.
    sloppy: bool,
    /// The file's `"use strict"`, where the parser found it.
    directive: Option<Span>,
    /// A classic `vm` script. Its assignments fail silently when the script is sloppy.
    script: bool,
    /// Text compiled as the program runs, perhaps inside a `vm` context.
    evaluated: bool,
    /// Code `eval` or `Function` made.
    eval: bool,
    /// The file `require` loads, compiled as the function it is run in.
    wrapper: bool,
    /// See `desugar::Desugared`.
    each_run: bool,
    /// Tells it from other text by the same name: evaluated code, each time it is, and a
    /// CommonJS module that changed before it was loaded again.
    mark: u64,
    /// A built-in module: whoever calls it, its globals are the program's own.
    host: bool,
    /// A built-in module for what V8 has in C++: its functions show `[native code]`.
    native: bool,
    /// It may have `%Name(…)` calls ([natives]).
    natives: bool,
    /// Its calls of `Function` that are compiled ahead.
    made: made::Made,
}

/// [Source::mark] of `text`.
fn mark(shape: Shape<'_>, text: &str) -> u64 {
    static EVALUATED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    match shape {
        Shape::Host => 0,
        Shape::Eval | Shape::Script(_) | Shape::Direct(_) => EVALUATED.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        // The same for the same text, as the code kept on disk has it.
        Shape::File | Shape::Wrapper { .. } | Shape::Given(_) => std::hash::BuildHasher::hash_one(&rustc_hash::FxBuildHasher, text),
    }
}

/// Whether the built-in module parsed as `name` has what V8 brings, not Node's JavaScript.
fn native_module(name: &str) -> bool {
    let name = name.strip_prefix("host:node:internal/").and_then(|name| name.strip_suffix(".ts"));
    name.is_some_and(|name| matches!(name, "intl" | "temporal" | "wasm") || name.starts_with("intl/"))
}

/// Parse a single file without resolving imports or executing the program.
pub fn check_syntax(path: &Path, source: String) -> Result<()> {
    Source::parse(path, source.into(), None, true).map(drop)
}

/// The final expression to display for Node's --print. Use parser offsets
/// so strings, comments and multiline expressions retain their meaning.
pub fn print_expression(path: &Path, code: &str) -> Result<Option<std::ops::Range<usize>>> {
    let source = Source::parse(path, code.into(), None, true)?;
    let last = source.body.iter().rev().find(|item| {
        !matches!(item, ast::ModuleItem::Stmt(ast::Stmt::Empty(_)))
    });
    let Some(ast::ModuleItem::Stmt(ast::Stmt::Expr(statement))) = last else {
        return Ok(None);
    };
    Ok(source.text_of(statement.expr.span()).map(|text| text.start as usize..text.end as usize))
}

impl Source {
    /// Parses `content`; `lint` runs the lints on it too. `iteration` lowers spread and
    /// array patterns over non-arrays to the iterator protocol, which the prelude, where
    /// they are always arrays, does without.
    /// `lint`: the target to check the file against, when its lints run.
    fn parse(path: &Path, content: Arc<str>, lint: Option<target::Target>, iteration: bool) -> Result<Self> {
        Sources::default().parse(path, content, lint, iteration)
    }
}

/// Decorators and `accessor` fields parse everywhere: tsc and bundlers run them.
/// The error a parse that ended with `last` is said to have: V8 stops at a bad target of an
/// update or an assignment, which swc notes among `errors` and reads on after.
fn stopped_by(errors: Vec<swc_ecma_parser::error::Error>, last: swc_ecma_parser::error::Error) -> swc_ecma_parser::error::Error {
    use swc_ecma_parser::error::SyntaxError;
    let target = |error: &swc_ecma_parser::error::Error| {
        matches!(error.kind(), SyntaxError::TS2406 | SyntaxError::InvalidAssignTarget) && error.span().lo < last.span().lo
    };
    errors.into_iter().find(target).unwrap_or(last)
}

/// A script's first parse error, past those about what sloppy code may do and swc does not
/// know: a function as an `if` branch (Annex B.3.3). Strict code's are early errors
/// (see [modules::early_error]).
fn first_script_error(errors: Vec<swc_ecma_parser::error::Error>, body: &[ast::Stmt]) -> Option<swc_ecma_parser::error::Error> {
    use swc_ecma_parser::error::SyntaxError;
    let allowed = if errors.iter().any(|error| matches!(error.kind(), SyntaxError::DeclNotAllowed)) {
        modules::if_functions(body)
    } else {
        Vec::new()
    };
    errors
        .into_iter()
        .find(|error| !(matches!(error.kind(), SyntaxError::DeclNotAllowed) && allowed.contains(&error.span().lo)))
}

fn javascript() -> swc_ecma_parser::EsSyntax {
    swc_ecma_parser::EsSyntax {
        decorators: true,
        decorators_before_export: true,
        auto_accessors: true,
        explicit_resource_management: true,
        ..Default::default()
    }
}

impl Sources {
    fn parse(&mut self, path: &Path, content: Arc<str>, lint: Option<target::Target>, iteration: bool) -> Result<Source> {
        self.parse_as(Shape::File, path, content, lint, iteration)
    }

    fn parse_as(
        &mut self,
        shape: Shape<'_>,
        path: &Path,
        content: Arc<str>,
        lint: Option<target::Target>,
        iteration: bool,
    ) -> Result<Source> {
        let given = if let Shape::Given(format) = shape { Some(format) } else { None };
        let direct = if let Shape::Direct(given) = shape { Some(given) } else { None };
        let json = given == Some(hooked::Format::Json) || shape == Shape::File && path.extension().is_some_and(|extension| extension == "json");
        // A native addon arrives as its module's text (`modules::addon_module`).
        let addon = shape == Shape::File && path.extension().is_some_and(|extension| extension == "node");
        let (content, lint) = if json {
            (modules::json_module(&content, &path.display().to_string()).into(), None)
        } else if given == Some(hooked::Format::Text) {
            (modules::text_module(&content).into(), None)
        } else if addon {
            (content, None)
        } else {
            (content, lint)
        };
        let es = javascript();
        let ts = swc_ecma_parser::TsSyntax {
            decorators: true,
            ..Default::default()
        };
        let syntax = match path.extension().and_then(|ext| ext.to_str()) {
            Some("tsx") if shape == (Shape::Wrapper { typescript: true }) => Syntax::Typescript(swc_ecma_parser::TsSyntax { tsx: true, ..ts }),
            _ if shape == (Shape::Wrapper { typescript: true }) => Syntax::Typescript(ts),
            // Whether `super` is legal there, its caller says (see [modules::early_error]).
            _ if direct.is_some() => Syntax::Es(swc_ecma_parser::EsSyntax { allow_super_outside_method: true, ..es }),
            _ if matches!(shape, Shape::Eval | Shape::Script(_) | Shape::Wrapper { .. }) => Syntax::Es(es),
            Some("tsx") if given.is_some_and(hooked::Format::typescript) => Syntax::Typescript(swc_ecma_parser::TsSyntax { tsx: true, ..ts }),
            _ if given.is_some_and(hooked::Format::typescript) => Syntax::Typescript(ts),
            _ if given.is_some() => Syntax::Es(if json { Default::default() } else { es }),
            Some("ts" | "mts" | "cts") => Syntax::Typescript(ts),
            Some("tsx") => Syntax::Typescript(swc_ecma_parser::TsSyntax { tsx: true, ..ts }),
            Some("json") => Syntax::Es(Default::default()),
            Some("js" | "mjs" | "cjs" | "node") | None => Syntax::Es(es),
            Some("jsx") => Syntax::Es(swc_ecma_parser::EsSyntax { jsx: true, ..es }),
            // CommonJS code, whatever the file is called; a module's says what it is.
            _ if modules::package_type(path.parent()).as_deref() != Some("module") => Syntax::Es(es),
            Some(extension) => {
                let message = unknown_extension(extension, path);
                return Err(Box::new(CompileError {
                    source: path.display().to_string(),
                    message: format!("{message} [ERR_UNKNOWN_FILE_EXTENSION]"),
                    thrown: Some(Thrown { code: Some("ERR_UNKNOWN_FILE_EXTENSION"), message, type_error: true, range: None, ..Default::default() }),
                    ..Default::default()
                }));
            }
        };
        let typescript = matches!(syntax, Syntax::Typescript(_));
        let jsx = (matches!(shape, Shape::File | Shape::Host) || typescript) && matches!(path.extension().and_then(|ext| ext.to_str()), Some("jsx" | "tsx"));
        let project = (shape == Shape::File || given.is_some_and(hooked::Format::typescript)) && iteration && !json && !addon;
        let text = sources::unmarked(content);
        let file = self.add(path, text.clone(), project);
        let mut source = Source {
            name: path.display().to_string(),
            map: self.map.clone(),
            file: FileId { start: file.start_pos },
            lines: Default::default(),
            origin: Origin::default(),
            typescript,
            // Code compiled as the program runs is linked with the prelude anyway.
            wants_prelude: matches!(shape, Shape::Eval | Shape::Script(_) | Shape::Direct(_) | Shape::Wrapper { .. }) || mentions_prelude(&text),
            mark: mark(shape, &text),
            text,
            json,
            synthetic: given == Some(hooked::Format::Text),
            body: Vec::new(),
            top_level_await: false,
            awaits: Vec::new(),
            redeclares: false,
            lints: None,
            lengths: HashMap::default(),
            commonjs: false,
            rewritten: false,
            uses: modules::Uses::default(),
            new_target: false,
            dynamic: true,
            imports: true,
            sloppy: false,
            directive: None,
            script: false,
            evaluated: matches!(shape, Shape::Eval | Shape::Script(_) | Shape::Direct(_)),
            eval: false,
            wrapper: matches!(shape, Shape::Wrapper { .. }),
            each_run: false,
            host: shape == Shape::Host,
            native: shape == Shape::Host && native_module(&path.to_string_lossy()),
            natives: false,
            made: Default::default(),
        };
        let natives = natives::Natives::new(natives::allowed() && shape != Shape::Host && !json && !addon && source.text.contains('%'));
        source.natives = natives.allowed;
        let config = self.config(source.file);
        let kind = if json || addon {
            modules::Kind::CommonJs
        } else if let Some(format) = given {
            format.kind()
        } else if shape != Shape::File {
            modules::Kind::Module
        } else if iteration {
            self.files.kind(path)
        } else {
            modules::Kind::Module
        };
        let comments = swc_common::comments::SingleThreadedComments::default();
        // JavaScript CommonJS is a function body: `return` may end it.
        let as_commonjs = || natives.parse(&file, |file| {
            let mut errors = Vec::new();
            let script = swc_ecma_parser::parse_file_as_commonjs(
                file,
                syntax,
                ast::EsVersion::latest(),
                Some(&comments),
                &mut errors,
            );
            let script = match script {
                Ok(script) => script,
                Err(last) => return Err(stopped_by(errors, last)),
            };
            match first_script_error(errors, &script.body) {
                Some(error) => Err(error),
                None => Ok(ast::Module {
                    span: script.span,
                    body: script.body.into_iter().map(ast::ModuleItem::Stmt).collect(),
                    shebang: script.shebang,
                }),
            }
        });
        let mut type_findings = Vec::new();
        let mut as_module = || natives.parse(&file, |file| {
            let mut errors = Vec::new();
            let module = parse_file_as_module(
                file,
                syntax,
                ast::EsVersion::latest(),
                Some(&comments),
                &mut errors,
            )?;
            // Type-only imports and exports disappear entirely. A redundant
            // modifier is a TypeScript diagnostic, with no runtime effect.
            use swc_ecma_parser::error::SyntaxError;
            for error in errors {
                if !typescript || !matches!(error.kind(), SyntaxError::TS2206 | SyntaxError::TS2207) {
                    return Err(error);
                }
                type_findings.push(lint::Finding {
                    lint: lint::Lint::RedundantTypeModifier,
                    span: error.span(),
                    message: error.kind().msg().into_owned(),
                    help: Some("remove the inner `type` modifier".into()),
                });
            }
            Ok(module)
        });
        // Code that does not parse is a `SyntaxError`, as in JavaScript.
        let parse_error = |error: swc_ecma_parser::error::Error| {
            let mut problem = source.error(Some(error.span()), format!("SyntaxError: {}", error.kind().msg()));
            let strict = has_use_strict_directive(&source.text);
            problem.thrown = wording::thrown(&error, source.file.start.0, &source.text, strict);
            if !matches!(kind, modules::Kind::Module) {
                problem.shown.clone_from(&source.name);
            }
            problem
        };
        let as_script = || natives.parse(&file, |file| {
            let mut errors = Vec::new();
            let script = swc_ecma_parser::parse_file_as_script(
                file,
                syntax,
                ast::EsVersion::latest(),
                Some(&comments),
                &mut errors,
            )?;
            if direct.is_some_and(eval::Given::new_target) {
                errors.retain(|error| !matches!(error.kind(), swc_ecma_parser::error::SyntaxError::InvalidNewTarget));
            }
            match first_script_error(errors, &script.body) {
                Some(error) => Err(error),
                None => Ok(ast::Module {
                    span: script.span,
                    body: script.body.into_iter().map(ast::ModuleItem::Stmt).collect(),
                    shebang: script.shebang,
                }),
            }
        });
        // Node's detection for a file that says neither: CommonJS, unless only a module
        // parses (`import`, `export`, `import.meta`, a top-level `await`).
        let mut detected_commonjs = false;
        // Parsed by swc as a script, whose strict mode it does not check.
        let parsed_script = matches!(shape, Shape::Wrapper { .. })
            || matches!(shape, Shape::Script(_) | Shape::Direct(_))
            || (!typescript && matches!(kind, modules::Kind::CommonJs | modules::Kind::Detect));
        let mut parsed = match kind {
            _ if matches!(shape, Shape::Wrapper { .. }) => {
                let script = as_commonjs().map_err(|error| {
                    let mut error = parse_error(error);
                    error.module_syntax = as_module().is_ok();
                    error
                })?;
                source.redeclares = modules::redeclares_wrapper(&script.body) && as_module().is_ok();
                modules::wrapped(script)
            }
            _ if matches!(shape, Shape::Script(_) | Shape::Direct(_)) => as_script().map_err(parse_error)?,
            modules::Kind::CommonJs if !typescript => as_commonjs().map_err(parse_error)?,
            modules::Kind::Detect if !typescript => match as_commonjs() {
                Ok(script) => match Some(()).filter(|()| modules::redeclares_wrapper(&script.body)).and_then(|()| as_module().ok()) {
                    Some(module) => module,
                    None => {
                        detected_commonjs = true;
                        script
                    }
                },
                Err(error) => as_module().map_err(|_| parse_error(error))?,
            },
            _ => as_module().map_err(parse_error)?,
        };
        source.commonjs = match kind {
            modules::Kind::CommonJs => true,
            modules::Kind::Module => false,
            modules::Kind::Detect if !typescript => detected_commonjs,
            // A TypeScript file is a module unless it uses CommonJS and has no module
            // syntax; a top-level `await` is module syntax too.
            modules::Kind::Detect => {
                !modules::has_module_syntax(&parsed.body)
                    && modules::top_level_awaits(&parsed.body).is_empty()
                    && modules::uses_commonjs(&parsed.body)
            }
        };
        natives.lower(&mut parsed.body).map_err(|(span, message)| source.error(Some(span), format!("SyntaxError: {message}")))?;
        source.wants_prelude |= source.natives;
        // A regular expression literal is a prelude `RegExp`; one that is not a pattern
        // is an early `SyntaxError`.
        let special = modules::Special::of(&parsed.body);
        source.wants_prelude |= special.regex;
        // The helpers of lowered syntax may read it too.
        source.new_target = special.new_target || special.decorators || special.using;
        source.dynamic = special.dynamic;
        source.imports = special.imports;
        if let Some((span, reason)) = special.invalid_regex {
            return Err(source.error(Some(span), format!("SyntaxError: {reason}")));
        }
        if let Some((span, reason)) = special.invalid_import {
            return Err(source.error(Some(span), format!("SyntaxError: {reason}")));
        }
        source.directive = modules::file_directive(&parsed.body, matches!(shape, Shape::Wrapper { .. }));
        // Only a script or CommonJS code is not strict from the start.
        let strict = !(parsed_script && (!matches!(shape, Shape::File | Shape::Given(_)) || source.commonjs))
            || source.directive.is_some()
            || direct.is_some_and(eval::Given::strict);
        // The compiler knows no caller of a `vm` script's.
        let lexical = matches!(shape, Shape::Script(script) if script.lexical);
        let supers = direct.map_or((lexical, lexical), eval::Given::supers);
        if !json
            && !addon
            && shape != Shape::Host
            && let Some(modules::Early { span, message, report }) = modules::early_error(&parsed.body, strict, typescript, supers, matches!(shape, Shape::Script(_) | Shape::Direct(_)), &source.text, source.file.start)
        {
            let Some(report) = report else { return Err(source.error(Some(span), format!("SyntaxError: {message}"))) };
            let mut error = source.error(Some(span), report);
            error.thrown = Some(Thrown { code: None, message: message.into(), type_error: false, range: error.span.clone(), ..Default::default() });
            return Err(error);
        }
        if !source.commonjs {
            source.awaits = modules::top_level_awaits(&parsed.body);
            source.top_level_await = !source.awaits.is_empty();
            source.wants_prelude |= source.top_level_await;
        }
        // A function wrapper's and a classic script's code is sloppy unless it says
        // otherwise.
        if matches!(shape, Shape::Wrapper { .. } | Shape::Script(_) | Shape::Direct(_)) {
            source.sloppy = !strict;
        }
        if source.commonjs {
            // Its `require` throws an `Error` for an unknown specifier.
            source.wants_prelude = true;
            // Node's CommonJS wrapper is sloppy unless the module opts into strict mode.
            source.sloppy = source.directive.is_none();
        }
        #[cfg(test)]
        if late::tests::FORGET_STRICT.get() {
            source.sloppy = true;
        }
        source.wants_prelude = source.wants_prelude || modules::has_computed_function_key(&parsed.body);
        // What each name means is for the lints, the passes that rewrite syntax, and for
        // whether the file needs the prelude, when that is still open.
        let resolves =
            lint.is_some() || typescript || jsx || special.decorators || special.using || !source.wants_prelude;
        let known_globals = if source.commonjs { commonjs_global_names() } else { prelude_global_names() };
        let gated = lint.map(|target| target.gated_globals()).unwrap_or_default();
        let narrowed: HashSet<String>;
        let known_globals = if gated.iter().any(|name| known_globals.contains(*name)) {
            narrowed = known_globals.iter().filter(|name| !gated.contains(&name.as_str())).cloned().collect();
            &narrowed
        } else {
            known_globals
        };
        let (module, lints, free) = swc_common::GLOBALS.set(&Default::default(), || {
            use swc_ecma_visit::VisitMutWith;
            let mut module = parsed;
            let marks = (swc_common::Mark::new(), swc_common::Mark::new());
            if resolves {
                module.visit_mut_with(&mut swc_ecma_transforms_base::resolver(marks.0, marks.1, typescript));
            }
            // JSX first: the lints then see the factory (`h`, `React`) used, and the
            // TypeScript pass keeps the imports the calls use.
            if jsx {
                source.rewritten = true;
                use swc_ecma_ast::Pass;
                let options = lint::jsx_options(config);
                let mut program = ast::Program::Module(module);
                // `react-jsxdev`: each element is told where it is written.
                if options.development == Some(true) {
                    swc_ecma_transforms_react::jsx_src(true, source.map.clone()).process(&mut program);
                }
                swc_ecma_transforms_react::jsx(source.map.clone(), Some(&comments), options, marks.1, marks.0)
                    .process(&mut program);
                let ast::Program::Module(lowered) = program else {
                    unreachable!("a module stays a module")
                };
                module = lowered;
                if source.commonjs {
                    modules::jsx_requires(&mut module.body);
                }
            }
            let lints = lint.map(|target| {
                let mut lints = lint::check(
                    &mut module,
                    &comments,
                    &source.text,
                    source.file.start,
                    typescript,
                    known_globals,
                    &source.map,
                    marks,
                );
                lints.extend(type_findings);
                // Before TypeScript's syntax is lowered away: `satisfies` and the like.
                lints.extend(versions::check(&module, &source.text, source.file.start, typescript, &target));
                lints
            });
            // Decorators, lowered as tsc lowers them (helpers inlined), types still there.
            if special.decorators {
                source.rewritten = true;
                use swc_ecma_ast::Pass;
                use swc_ecma_transforms_base::helpers::{HELPERS, Helpers, inject_helpers};
                let legacy = typescript && config.and_then(|config| config.get("experimentalDecorators")).and_then(|v| v.as_bool()) == Some(true);
                let mut program = ast::Program::Module(module);
                HELPERS.set(&Helpers::new(false), || {
                    if legacy {
                        swc_ecma_transforms_proposal::decorators::decorators(swc_ecma_transforms_proposal::decorators::Config {
                            legacy: true,
                            emit_metadata: false,
                            use_define_for_class_fields: true,
                        })
                        .process(&mut program);
                    } else {
                        swc_ecma_transforms_proposal::decorator_2023_11::decorator_2023_11().process(&mut program);
                    }
                    inject_helpers(marks.0).process(&mut program);
                });
                // Each class's generated names (`_initProto`, ...) apart: Vela binds by name.
                swc_ecma_transforms_base::hygiene::hygiene().process(&mut program);
                let ast::Program::Module(lowered) = program else {
                    unreachable!("a module stays a module")
                };
                module = lowered;
            }
            // `using` and `await using`, lowered as tsc lowers them (helpers inlined).
            if special.using {
                source.rewritten = true;
                use swc_ecma_ast::Pass;
                use swc_ecma_transforms_base::helpers::{HELPERS, Helpers, inject_helpers};
                let mut program = ast::Program::Module(module);
                let helpers = Helpers::new(false);
                program.visit_mut_with(&mut with::Used);
                HELPERS.set(&helpers, || {
                    swc_ecma_transforms_proposal::explicit_resource_management::explicit_resource_management()
                        .process(&mut program);
                    inject_helpers(marks.0).process(&mut program);
                });
                swc_ecma_transforms_base::hygiene::hygiene().process(&mut program);
                let ast::Program::Module(lowered) = program else {
                    unreachable!("a module stays a module")
                };
                module = lowered;
            }
            if typescript {
                module = typescript::lower(module, marks);
            } else if !json {
                jsdoc::apply(&mut module, &comments);
            }
            // A name nothing declares is looked up on the prelude's `globalThis`.
            let free = !source.wants_prelude && modules::has_free_names(&module, marks.0, known_globals);
            (module, lints, free)
        });
        source.lints = lints;
        source.wants_prelude |= free;
        let mut body = module.body;
        // A JavaScript file's declaration file (`a.d.ts` beside `a.js`) is its types.
        if !typescript
            && iteration
            && shape == Shape::File
            && let Some(declarations) = modules::declaration_file(path)
        {
            modules::Declarations::collect(&parse_declarations(&declarations)?).apply(&mut body);
        }
        if json {
            modules::own_proto_keys(&mut body);
        }
        if source.commonjs {
            modules::commonjs_typescript(&mut body).map_err(|(span, message)| source.error(Some(span), message))?;
        } else {
            modules::normalize_exports(&mut body).map_err(|(span, message)| source.error(Some(span), message))?;
        }
        // A built-in source (`node:*`, given by the host) asks for each primordial it
        // destructures by name, before destructuring is lowered.
        if source.name.starts_with("host:") {
            desugar::lazy_primordials(&mut body);
        }
        if special.evals && shape != Shape::Host && !json {
            let top = match shape {
                Shape::Direct(given) => eval::Top::Eval(given),
                Shape::Script(script) => eval::Top::Script { lexical: script.lexical },
                _ if source.commonjs => eval::Top::CommonJs,
                _ => eval::Top::Module,
            };
            source.new_target |= eval::calls(&mut body, top, !source.sloppy, &source.map);
            source.wants_prelude = true;
        }
        source.wants_prelude |= with::lower(&mut body, !source.sloppy);
        let script = match shape {
            Shape::Script(script) => Some(script),
            _ => None,
        };
        source.script = script.is_some();
        let desugared = desugar::patterns(&source, &mut body, iteration, !source.sloppy, script, direct)
            .map_err(|(span, message)| source.error(Some(span), message))?;
        source.lengths = desugared.lengths;
        source.each_run = desugared.each_run;
        // `for...of`, generators and async functions need the prelude's helpers too.
        // `arguments` does as well: it is the prelude's `argumentsObject`.
        source.wants_prelude |= desugared.arguments || (iteration && desugared.iterates);
        source.wants_prelude = source.wants_prelude || (iteration && has_for_of(&body));
        // `super.x = v` writes through the prelude's `superSet`.
        source.wants_prelude |= has_super_write(&body);
        source.uses = modules::uses(&body);
        source.body = body;
        Ok(source)
    }

}

impl Source {
    /// Parses `code`, a part of this JavaScript file from position `start` on with what the
    /// part needs around it, into the statements the whole file had for it. The file parsed
    /// before, so whether the part is allowed where it stands is not asked again.
    fn parse_part(&self, code: &str, start: BytePos, sloppy: bool) -> Result<Vec<ast::ModuleItem>> {
        let comments = swc_common::comments::SingleThreadedComments::default();
        let end = BytePos(start.0 + code.len() as u32);
        let natives = natives::Natives::new(self.natives);
        let parse = |code: &str| {
            let input = swc_ecma_parser::StringInput::new(code, start, end);
            let lexer = swc_ecma_parser::Lexer::new(Syntax::Es(javascript()), ast::EsVersion::latest(), input, Some(&comments));
            swc_ecma_parser::Parser::new_from(lexer).parse_commonjs()
        };
        let script = natives
            .parse_text(code, start, parse)
            .map_err(|error| self.error(Some(error.span()), format!("SyntaxError: {}", error.kind().msg())))?;
        let body = script.body.into_iter().map(ast::ModuleItem::Stmt).collect();
        let mut module = ast::Module { span: script.span, body, shebang: None };
        jsdoc::apply(&mut module, &comments);
        let mut body = module.body;
        natives.lower(&mut body).map_err(|(span, message)| self.error(Some(span), format!("SyntaxError: {message}")))?;
        with::lower(&mut body, !sloppy);
        desugar::patterns(self, &mut body, true, !sloppy, None, None).map_err(|(span, message)| self.error(Some(span), message))?;
        // What linking rewrites in a file read this way.
        if self.dynamic {
            modules::dynamic_imports(&mut body);
        }
        Ok(body)
    }

    /// What traces call it: Node names an ES module's frames by its URL, a CommonJS module's by
    /// its path.
    fn file_shown(&self) -> String {
        if !self.commonjs && Path::new(&self.name).is_absolute() { modules::file_url(&self.name) } else { self.name.clone() }
    }

    /// The text `span` covers, as a function's source text; `None` for generated code.
    fn text_of(&self, span: Span) -> Option<SourceText> {
        if span.is_dummy() || span.lo < self.file.start || span.hi < span.lo {
            return None;
        }
        let (start, end) = (span.lo.0 - self.file.start.0, span.hi.0 - self.file.start.0);
        (end as usize <= self.text.len()).then(|| SourceText {
            text: vela_ir::FileText::Shared(self.text.clone()),
            start,
            end,
        })
    }

    /// Where `span` starts, and how much of its first line it covers.
    fn locate(&self, span: Span) -> Option<Loc> {
        if span.is_dummy() || span.lo < self.file.start || (span.lo - self.file.start).0 as usize > self.text.len() {
            return None;
        }
        let lo = span.lo.0 - self.file.start.0;
        let hi = span.hi.0.saturating_sub(self.file.start.0).min(self.text.len() as u32).max(lo);
        Some(self.place(lo, hi))
    }

    /// Where the bytes `lo..hi` are said to be.
    fn place(&self, lo: u32, hi: u32) -> Loc {
        self.origin.place(self.lines.get_or_init(|| sources::Lines::of(&self.text)).locate(lo, hi))
    }

    /// Where the operator after `left` (a binary expression's left operand) is: past
    /// whitespace and comments, as V8 places an operator in stack traces.
    fn operator_after(&self, left: Span) -> Option<Loc> {
        let at = self.token_after(left)?;
        let len = self.text.as_bytes()[at..].iter().take_while(|byte| b"+-*/%<>=!&|^?~".contains(byte)).count().max(1);
        Some(self.place(at as u32, (at + len) as u32))
    }

    /// Where the text goes on after `left`: past whitespace, comments and a `?.`.
    fn token_after(&self, left: Span) -> Option<usize> {
        if left.is_dummy() || left.hi < self.file.start {
            return None;
        }
        let bytes = self.text.as_bytes();
        let mut at = (left.hi - self.file.start).0 as usize;
        loop {
            match bytes.get(at..)? {
                [b' ' | b'\t' | b'\n' | b'\r', ..] => at += 1,
                [b'/', b'*', ..] => at += 2 + self.text.get(at + 2..)?.find("*/")? + 2,
                [b'/', b'/', ..] => at += self.text.get(at..)?.find('\n')? + 1,
                // A call's `(` is after it.
                [b'?', b'.', ..] => at += 2,
                _ => return Some(at),
            }
        }
    }

    /// Where V8 places an operation on `expression`'s value, such as a compound
    /// assignment's: a binary expression at its operator, a property at its name, a call
    /// where the call is, anything else at its start.
    fn position(&self, expression: &ast::Expr) -> Option<Loc> {
        match expression {
            ast::Expr::Bin(binary) => self.operator_after(binary.left.span()),
            ast::Expr::Paren(inner) => self.position(&inner.expr),
            ast::Expr::Member(member) if after_call(&member.obj) => self.dot_before(member.prop.span()),
            ast::Expr::Member(member) => self.locate(member.prop.span()),
            ast::Expr::Assign(assignment) => self.operator_after(assignment.left.span()),
            ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), .. }) => self.call_position(callee),
            ast::Expr::OptChain(chain) => match &*chain.base {
                // At the `?.`.
                ast::OptChainBase::Member(member) if chain.optional && member.prop.is_ident() => {
                    let at = member.obj.span().hi.0.checked_sub(self.file.start.0)?;
                    Some(self.place(at, at + 2))
                }
                ast::OptChainBase::Member(member) => self.locate(member.prop.span()),
                ast::OptChainBase::Call(call) => match &*call.callee {
                    ast::Expr::OptChain(method) => match &*method.base {
                        ast::OptChainBase::Member(ast::MemberExpr { prop: ast::MemberProp::Ident(name), .. }) => self.method_position(name, true),
                        ast::OptChainBase::Member(member) => self.locate(member.prop.span()),
                        ast::OptChainBase::Call(_) => self.position(&call.callee),
                    },
                    callee if chain.optional => self.operator_after(callee.span()),
                    callee => self.call_position(callee),
                },
            },
            _ => self.locate(expression.span()),
        }
    }

    /// The `.` before a property's name, where V8 places a read that follows a call
    /// (`f().x`); a `[` is its own place.
    fn dot_before(&self, name: Span) -> Option<Loc> {
        let here = self.locate(name)?;
        let before = self.text.get(..(name.lo - self.file.start).0 as usize)?.trim_end();
        if !before.ends_with('.') {
            return Some(here);
        }
        Some(self.place(before.len() as u32 - 1, (name.hi - self.file.start).0))
    }

    /// Where V8 places a call of `callee`: at the name it ends with, else at the `(`.
    fn call_position(&self, callee: &ast::Expr) -> Option<Loc> {
        match callee {
            ast::Expr::Ident(_) => self.locate(callee.span()),
            ast::Expr::Member(ast::MemberExpr { prop: ast::MemberProp::Ident(name), obj, .. }) => self.method_position(name, after_call(obj)),
            _ => self.operator_after(callee.span()),
        }
    }

    /// Where V8 places the call of method `name`: at the name, or for a reserved word
    /// (`promise.catch(f)`) at the `(`. The read of the method, which is one instruction with
    /// the call, is at the name, or when `dotted` at the `.` before it (see [Self::dot_before]).
    /// The VM tells by how much the place covers (`Vm::unread_place`): the name, and with the
    /// `.` one character more; two characters from the `(`, and with the `.` three.
    fn method_position(&self, name: &ast::IdentName, dotted: bool) -> Option<Loc> {
        let more = u32::from(dotted && !self.apart(name, dotted));
        if wording::reserved(&name.sym) {
            let at = self.token_after(name.span)? as u32;
            return Some(self.place(at, at + 2 + more));
        }
        self.locate(Span { hi: swc_common::BytePos(name.span.hi.0 + more), ..name.span })
    }

    /// Whether the read of `name` and its call need instructions, and so places, of their own.
    fn apart_from_call(&self, name: &ast::MemberProp, dotted: bool) -> bool {
        name.as_ident().is_none_or(|name| self.apart(name, dotted))
    }

    /// That of a name: when what a place covers cannot say where the read is.
    fn apart(&self, name: &ast::IdentName, dotted: bool) -> bool {
        let reserved = wording::reserved(&name.sym);
        if !reserved && !dotted || name.span.is_dummy() || name.span.lo < self.file.start {
            return false;
        }
        let (start, end) = ((name.span.lo - self.file.start).0 as usize, (name.span.hi - self.file.start).0 as usize);
        let (Some(before), Some(after)) = (self.text.get(..start), self.text.get(end..)) else { return true };
        let covered = if reserved { 2 + usize::from(dotted) } else { 1 };
        end - start != name.sym.len()
            || dotted && !before.ends_with('.')
            || reserved && (name.sym.len() <= covered || !after.starts_with('('))
            || after.len() < covered
            || after.as_bytes()[..covered].iter().any(|byte| b"\r\n".contains(byte) || !byte.is_ascii())
    }

    /// `name` declared a second time in the module.
    fn redeclared(&self, span: Span, name: &str) -> Box<CompileError> {
        let mut error = self.error(Some(span), format!("`{name}` is already declared in this module"));
        let message = format!("Identifier '{name}' has already been declared");
        error.thrown = Some(Thrown { code: None, message, type_error: false, range: error.span.clone(), ..Default::default() });
        error
    }

    /// Without its flag, `import defer` is no syntax V8 knows.
    fn refuse_defer(&self, dynamic: &modules::Dynamic) -> Result<()> {
        let first = self.body.iter().find_map(|item| match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) if matches!(import.phase, ast::ImportPhase::Defer) => Some((import.span, '*', "Unexpected token '*'")),
            _ => None,
        });
        let first = first.or_else(|| Some((dynamic.imports[*dynamic.defers.iter().min()?].1, 'd', "Unexpected identifier 'defer'")));
        let Some((span, at, said)) = first else { return Ok(()) };
        // Where the first such character is after `import`.
        let text = &self.text[(span.lo.0 - self.file.start.0) as usize..];
        let lo = span.lo + BytePos(text.find(at).unwrap_or_default() as u32);
        let span = Span::new(lo, lo + BytePos(if at == '*' { 1 } else { 5 }));
        Err(self.error_as(Some(span), format!("SyntaxError: {said}"), said.into()))
    }

    /// An error the program sees with V8's message, `said`.
    fn error_as(&self, span: Option<Span>, message: impl Into<String>, said: String) -> Box<CompileError> {
        let mut error = self.error(span, message);
        error.thrown = Some(Thrown { code: None, message: said, type_error: false, range: error.span.clone(), ..Default::default() });
        error
    }

    fn error(&self, span: Option<Span>, message: impl Into<String>) -> Box<CompileError> {
        let span = span.filter(|span| !span.is_dummy() && span.lo >= self.file.start
            && (span.lo - self.file.start).0 as usize <= self.text.len());
        let (line, column) = span.map_or((0, 0), |span| {
            let location = self.map.lookup_char_pos(span.lo);
            (location.line, location.col.0 + 1)
        });
        let span = span.map(|span| {
            let len = self.text.len();
            let lo = ((span.lo.0.saturating_sub(self.file.start.0)) as usize).min(len);
            let hi = ((span.hi.0.saturating_sub(self.file.start.0)) as usize).clamp(lo, len);
            lo..hi
        });
        let message = message.into();
        Box::new(CompileError {
            source: self.name.clone(),
            line,
            column,
            help: help_for(&message),
            message,
            span,
            text: Some(self.text.clone()),
            module_syntax: false,
            thrown: None,
            shown: self.file_shown(),
        })
    }
}

/// The names `{ a, b as c }` of an import as a pattern: `{ a, b: c }`.
fn renamed(names: &str) -> String {
    let mut words = names.split_whitespace().peekable();
    let mut out = String::new();
    while let Some(word) = words.next() {
        if word == "as" && !out.is_empty() && words.peek().is_some() {
            out.push(':');
        } else {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
        }
    }
    out
}

/// Whether `object` is, or is read from, what a call gave.
fn after_call(object: &ast::Expr) -> bool {
    match object {
        // A name an `eval` is given is none of the program's.
        ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), .. }) => !matches!(&**callee, ast::Expr::Ident(name) if eval::holds_names(&name.sym)),
        ast::Expr::Call(_) | ast::Expr::OptChain(_) => true,
        ast::Expr::Member(member) => after_call(&member.obj),
        _ => false,
    }
}

#[derive(Clone)]
enum Callee {
    Local(String),
    Host { module: String, export: String },
}

/// A module being compiled: declared, then linked, then compiled.
/// Collects identifier names assigned to (`x = ...`, `x += ...`, `x++`, etc.) anywhere
/// in a module body, so top-level `function` declarations with those names get mutable
/// global slots instead of immutable direct-call symbols.
fn assigned_idents(body: &[ast::ModuleItem]) -> HashSet<String> {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(HashSet<String>);
    impl Visit for Finder {
        fn visit_assign_expr(&mut self, expr: &ast::AssignExpr) {
            if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident)) = &expr.left {
                self.0.insert(ident.id.sym.to_string());
            } else if let ast::AssignTarget::Pat(pat) = &expr.left {
                struct PatFinder<'a>(&'a mut HashSet<String>);
                impl Visit for PatFinder<'_> {
                    fn visit_binding_ident(&mut self, ident: &ast::BindingIdent) {
                        self.0.insert(ident.id.sym.to_string());
                    }
                }
                pat.visit_with(&mut PatFinder(&mut self.0));
            }
            expr.visit_children_with(self);
        }
        fn visit_update_expr(&mut self, expr: &ast::UpdateExpr) {
            if let ast::Expr::Ident(ident) = expr.arg.unwrap_parens() {
                self.0.insert(ident.sym.to_string());
            }
            expr.visit_children_with(self);
        }
    }
    let mut finder = Finder(HashSet::default());
    for item in body {
        item.visit_with(&mut finder);
    }
    finder.0
}

#[derive(Default)]
struct Unit {
    /// Its number, the prefix of its functions' names (`"0:main"`).
    id: String,
    source: Source,
    /// The code its calls of `Function` make, by their numbers (see [made]).
    made: Vec<Unit>,
    /// The directory its relative imports start from.
    base: Option<PathBuf>,
    /// Its functions, and once linked, the functions it imports.
    symbols: HashMap<String, Callee>,
    /// Its globals, and once linked, the bindings it imports (read-only).
    globals: Globals,
    /// Top-level `function` declarations reassigned in the module: `(local, fn_name, global_slot)`.
    reassigned_fns: Vec<(String, String, u32)>,
    imports: HashMap<String, Import>,
    exports: HashMap<String, (Export, Span)>,
    /// Names that two `export *` of it have different bindings of, once its exports are bound.
    conflicts: Vec<String>,
    /// `export * from` specifiers.
    stars: Vec<String>,
    /// Specifiers to load, in source order: its evaluation order.
    requests: Vec<(String, Span)>,
    /// What each specifier resolved to.
    resolved: HashMap<String, Dependency>,
    /// The global of its namespace object, once something imports it as one.
    namespace: Option<Global>,
    /// A CommonJS module: what its source requires and exports.
    commonjs: Option<commonjs::CommonJs>,
    /// Specifiers only `require` asks for: loaded, but not evaluated before this module.
    lazy: HashSet<String>,
    /// Specifiers imported `with { type: "json" }`.
    json: HashSet<String>,
    /// Its file, for `__filename` and `__dirname`.
    path: Option<PathBuf>,
    /// What its URL has after the path (`?a#b`): with another it is another module.
    query: String,
    /// A module of the running program ([lint::repl::LoadedModules]): compiled, and
    /// perhaps run, before; this program links to it.
    loaded: bool,
    /// The program imports it before it runs (see `Compiler::mark_linked`).
    linked: bool,
    /// Its URL, when hooks gave it (see [hooked]).
    hooked: Option<String>,
    /// The host module it is the source of (see `LoaderConfig::host_sources`): an
    /// import of that name in it is the host's own module.
    host: Option<String>,
    /// Its `import(...)` calls and `import.meta`, rewritten (see `modules::dynamic_imports`).
    dynamic: modules::Dynamic,
    /// For each dynamic import pattern (by the import's position): the specifiers of the
    /// files it can name, loaded with the rest.
    dynamic_candidates: HashMap<usize, Vec<String>>,
    /// Specifiers only `import(...)` asks for: loaded as `import` loads them, not
    /// evaluated before this module, and a promise rejected when they are not there.
    dynamic_only: HashSet<String>,
    /// A module of the precompiled [Library]: its functions are already compiled, and it
    /// is only linked against (no source).
    library: Option<&'static LibraryUnit>,
    /// A built-in source's `require`d specifiers, in order (see `modules::host_requires`).
    host_requires: Vec<String>,
    /// An ES module that calls `createRequire`: what the `require`s it makes are
    /// called with (see `modules::created_requires`).
    created_requires: Option<Vec<String>>,
    /// Its own code is, or will be, kept for other programs.
    apart: Option<apart::Apart>,
    /// The module whose namespace this one has for `import defer` (see `Compiler::deferred`).
    defers: Option<usize>,
}

/// The function that runs a module's own code, when its initializer is apart from it.
const MODULE_BODY: &str = "@module:@init";

/// The name of module `id`'s function `local`, which something assigns to.
fn reassigned(id: &str, local: &str) -> String {
    format!("{id}:@fn:{local}")
}

/// What to compile of a module.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Whole,
    /// Its own code, and what the program adds to it, which runs that.
    Own,
    Added,
}

impl Unit {
    /// One of Node's public built-in modules, or its facade: `import * as` of it has no
    /// `'module.exports'`, unlike that of a CommonJS file.
    fn is_public_builtin(&self) -> bool {
        let name = self.host.as_deref().and_then(|name| name.strip_prefix("node:"));
        name.is_some_and(|name| !name.starts_with("internal/") || name.starts_with("internal/facade/") || name.starts_with("internal/synced/"))
    }

    /// The modules its static imports run first, in order.
    fn dependencies(&self) -> impl Iterator<Item = usize> + '_ {
        self.requests.iter().filter(|(specifier, _)| !self.lazy.contains(specifier)).filter_map(|(specifier, _)| {
            match self.resolved.get(specifier) {
                Some(Dependency::Module(dependency)) => Some(*dependency),
                _ => None,
            }
        })
    }
}

#[derive(Clone)]
struct Import {
    specifier: String,
    kind: ImportKind,
    span: Span,
}

#[derive(Clone)]
enum ImportKind {
    /// `import { name }`, or `import name` for `default`.
    Name(String),
    /// `import * as ns`.
    Namespace,
}

/// What a module exports under one name.
#[derive(Clone)]
enum Export {
    /// One of its own bindings: a function, a global or an import.
    Local(String),
    /// `export { name } from "specifier"`.
    From { specifier: String, name: String },
    /// `export * as x from "specifier"`.
    Namespace(String),
}

/// What an import finally names.
enum Binds {
    Function(String),
    Global(Global),
    Namespace(usize),
    Host { module: String, export: String },
}

enum Found {
    /// Its module.
    Loaded(usize),
    /// Its code, from the text.
    Kept((PathBuf, String), Box<apart::Kept>, Arc<str>),
    Parsed((PathBuf, String), Source),
}

enum Dependency {
    Module(usize),
    /// A non-relative specifier: a host module.
    Host(String),
    /// Only a declaration file.
    Types(PathBuf),
    /// Nothing: a `require` that throws when it runs.
    Missing,
    /// A `require` that throws Node's resolution error when it runs.
    Failed {
        code: &'static str,
        message: String,
        type_error: bool,
    },
}

/// What Node says of a file that `--allow-fs-read` does not grant.
const REFUSED: &str = "Access to this API has been restricted. Use --allow-fs-read to manage permissions.";

/// `module.exports` as a CommonJS module's export (Node 23 on).
const MODULE_EXPORTS: &str = "module.exports";

/// The names the CommonJS module `specifier` (from `directory`) exports, and those of the
/// modules it re-exports, read from its text.
fn deferred_names(
    loader: &LoaderConfig,
    files: &Files,
    target: target::Target,
    specifier: &str,
    directory: &Path,
    seen: &mut HashSet<PathBuf>,
    names: &mut Vec<String>,
) {
    // What is left to look at, the next one last.
    let mut left = vec![(specifier.to_owned(), directory.to_owned())];
    while let Some((specifier, directory)) = left.pop() {
        let Ok(Some(path)) = resolve_require(loader, files, &specifier, &directory.display().to_string(), None, None) else {
            continue;
        };
        let path = PathBuf::from(path);
        if path.extension().is_some_and(|extension| extension == "json" || extension == "node") || !seen.insert(path.clone()) {
            continue;
        }
        // A file that does not read or parse says so when it is loaded.
        let Some(source) = crate::files::read_to_string(&path).ok().and_then(|text| Source::parse(&path, text.into(), None, true).ok()) else {
            continue;
        };
        if !source.commonjs {
            continue;
        }
        let info = commonjs::CommonJs::read(&source.body, &source.text, source.file.start, target.merve_lexer());
        names.extend(info.names);
        let directory = path.parent().unwrap_or(&directory);
        left.extend(info.reexports.into_iter().rev().map(|specifier| (specifier, directory.to_owned())));
    }
}

/// Exports `name` from CommonJS module `unit`, read from its `module.exports` once it
/// ran (`%cjs_named:i`), unless it is already exported: whether it was new.
fn export_commonjs_name(unit: &mut Unit, next_global: &mut u32, name: &str) -> bool {
    if name == modules::DEFAULT || unit.exports.contains_key(name) {
        return false;
    }
    let info = unit.commonjs.as_mut().expect("a CommonJS module");
    let local = format!("%cjs_named:{}", info.names.len());
    info.names.push(name.to_string());
    unit.globals.insert(
        local.clone(),
        Global {
            slot: *next_global,
            mutable: false,
        },
    );
    *next_global += 1;
    unit.exports.insert(name.to_string(), (Export::Local(local), DUMMY_SP));
    true
}

/// Gives synthesized names their declared forms: `%req_0` is `%req:0`, `%cjs_named_0`
/// is `%cjs_named:0` (a parser takes neither `:` nor `%` in a name).
fn rename_internal(statements: &mut [ast::Stmt]) {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    struct Rename;
    impl VisitMut for Rename {
        fn visit_mut_ident(&mut self, ident: &mut ast::Ident) {
            for prefix in ["%req_init_", "%req_", "%cjs_named_"] {
                if let Some(rest) = ident.sym.strip_prefix(prefix)
                    && rest.chars().all(|c| c.is_ascii_digit())
                {
                    ident.sym = format!("{}:{rest}", &prefix[..prefix.len() - 1]).into();
                    return;
                }
            }
        }
    }
    for statement in statements {
        statement.visit_mut_with(&mut Rename);
    }
}

/// Gives `unit` the CommonJS loader's functions (`commonjs::RUNTIME`), as `%cjs_rt_*`.
fn import_commonjs_runtime(unit: &mut Unit) {
    for (local, export) in [
        ("%cjs_rt_load", "load"),
        ("%cjs_rt_load_module", "loadModule"),
        ("%cjs_rt_not_found", "notFound"),
        ("%cjs_rt_cache", "cache"),
        ("%cjs_rt_module_error", "requireModuleError"),
        ("%cjs_rt_async_module", "requireAsyncModule"),
        ("%cjs_rt_cycle", "requireCycle"),
        ("%cjs_rt_check_imports", "checkImports"),
        ("%cjs_rt_failed", "failed"),
        ("%cjs_rt_value", "value"),
        ("%cjs_rt_create_require", "createRequire"),
    ] {
        unit.imports.insert(
            local.into(),
            Import {
                specifier: commonjs::RUNTIME_SPECIFIER.into(),
                kind: ImportKind::Name(export.into()),
                span: DUMMY_SP,
            },
        );
    }
    if !unit.requests.iter().any(|(known, _)| known == commonjs::RUNTIME_SPECIFIER) {
        unit.requests.push((commonjs::RUNTIME_SPECIFIER.into(), DUMMY_SP));
    }
}

/// Whether IR function `name` (of a CommonJS module) is one of the functions Vela wraps it in
/// (its `@init`, `%cjs_load`, ...), which Node's traces do not show. Its body,
/// `%cjs_body`, is the module's code.
fn commonjs_wrapper(name: &str) -> bool {
    let mut parts = name.split(':');
    let (Some(_module), Some(function), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    function == "@init" || (function.starts_with("%cjs_") && function != "%cjs_body")
}

/// The symbol of host function `export` in a module that has its module as `local`.
fn host_method(local: &str, export: &str) -> String {
    format!("%host_method:{local}.{export}")
}

/// The most arguments a host function used as a value passes on.
const HOST_VALUE_ARGS: usize = 10;

/// A function value calling host function `callee` (the name the module calls it by),
/// named `export`: it passes on as many arguments as it is given, at most
/// `HOST_VALUE_ARGS`.
fn host_value_text(callee: &str, export: &str) -> String {
    let mut cases = String::new();
    for count in 0..=HOST_VALUE_ARGS {
        let args: Vec<String> = (0..count).map(|at| format!("args[{at}]")).collect();
        cases.push_str(&format!("case {count}: return {callee}({}); ", args.join(", ")));
    }
    let name = modules::quote(export);
    format!(
        "({{ [{name}](...args) {{ switch (args.length) {{ {cases}default: throw new RangeError(\"Vela passes at most {HOST_VALUE_ARGS} arguments to a host function used as a value\"); }} }} }})[{name}]"
    )
}

/// Names `%host_value` (from `$$vela_host_value`) `global`, and `%host_callee` `callee`.
fn rename_host_value(statements: &mut [ast::Stmt], global: &str, callee: &str) {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    struct Rename<'a>(&'a str, &'a str);
    impl VisitMut for Rename<'_> {
        fn visit_mut_ident(&mut self, ident: &mut ast::Ident) {
            if ident.sym == "%host_value" {
                ident.sym = self.0.into();
            } else if ident.sym == "%host_callee" {
                ident.sym = self.1.into();
            }
        }
    }
    for statement in statements {
        statement.visit_mut_with(&mut Rename(global, callee));
    }
}

fn unknown_extension(extension: &str, path: &Path) -> String {
    format!("Unknown file extension \".{extension}\" for {}", path.display())
}

/// JSON that a module is to be: an error before anything runs, as in Node.
fn check_json(name: &str, text: &str) -> Result<()> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match vela_ir::json::error(&text.encode_utf16().collect::<Vec<_>>()) {
        None => Ok(()),
        Some(why) => Err(Box::new(CompileError {
            source: name.into(),
            message: format!("SyntaxError: {name}: {why}"),
            ..Default::default()
        })),
    }
}

/// The URL of built-in module `name`, with or without `node:`; that of what it is when
/// `name` is a facade's.
fn builtin_url(name: &str) -> String {
    let name = name.strip_prefix("node:").unwrap_or(name);
    let name = name.strip_prefix("internal/facade/").or_else(|| name.strip_prefix("internal/synced/")).unwrap_or(name);
    format!("node:{name}")
}

/// What a program that needs [`Compiler::synced_builtins`] mentions.
const SYNCS_BUILTINS: &str = "syncBuiltinESMExports";
/// What the names of its modules start with.
const SYNCED: &str = "node:internal/synced/";
/// What the names of facades start with ([Compiler::builtin_facade]).
const FACADE: &str = "node:internal/facade/";
/// The library's module that keeps their exports.
const BUILTIN_EXPORTS: &str = "node:internal/modules/builtin_exports";

/// The callee of an `import(x)` in `parent` that is resolved when it runs.
fn import_computed(parent: &str) -> String {
    format!("(specifier, options) => $$vela_dynamic_import_computed(specifier, options, {})", modules::quote(parent))
}

/// Where an import's name may lead (see `Compiler::find_export`).
enum Lead {
    /// What a module exports by a name.
    Export(usize, String),
    Is(Binds),
    /// When nothing else is found.
    Else(Binds),
}

impl Binds {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Function(one), Self::Function(two)) => one == two,
            (Self::Global(one), Self::Global(two)) => one.slot == two.slot,
            (Self::Namespace(one), Self::Namespace(two)) => one == two,
            (Self::Host { module, export }, Self::Host { module: other, export: name }) => module == other && export == name,
            _ => false,
        }
    }
}

/// Two `export *` of a module have different bindings of one name: it exports none.
struct Conflict;

/// What the `import()`s of one module can run (see `Compiler::build_import_graph`), each with
/// the positions of what it imports.
#[derive(Default)]
struct ImportGraph {
    nodes: Vec<(ImportNode, Vec<usize>)>,
    places: HashMap<ImportNode, usize>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum ImportNode {
    Module(usize),
    /// One of the host's own.
    Host(String),
}

impl ImportGraph {
    /// The place of module `index`, there with all it imports. What built-in and CommonJS
    /// modules ask for is theirs to run.
    fn add(&mut self, units: &[Unit], index: usize) -> usize {
        // Those there already have been looked at.
        if let Some(&place) = self.places.get(&ImportNode::Module(index)) {
            return place;
        }
        let place = self.place(ImportNode::Module(index));
        let mut stack = vec![(index, place)];
        while let Some((module, at)) = stack.pop() {
            let unit = &units[module];
            if unit.host.is_some() || unit.commonjs.is_some() {
                continue;
            }
            let mut dependencies = Vec::new();
            for (specifier, _) in unit.requests.iter().filter(|(specifier, _)| !unit.lazy.contains(specifier)) {
                let node = match unit.resolved.get(specifier) {
                    // The loader Vela links in is there to run, but no import of the program's.
                    Some(Dependency::Module(dependency)) => ImportNode::Module(*dependency),
                    Some(Dependency::Host(name)) => ImportNode::Host(name.clone()),
                    _ => continue,
                };
                let known = self.nodes.len();
                let place = self.place(node.clone());
                if let ImportNode::Module(dependency) = node
                    && place == known
                {
                    stack.push((dependency, place));
                }
                dependencies.push(place);
            }
            self.nodes[at].1 = dependencies;
        }
        place
    }

    fn place(&mut self, node: ImportNode) -> usize {
        *self.places.entry(node.clone()).or_insert_with(|| {
            self.nodes.push((node, Vec::new()));
            self.nodes.len() - 1
        })
    }
}

/// Module `index` and its dependencies, dependencies first, each once.
fn evaluation_order(units: &[Unit], index: usize, visited: &mut HashSet<usize>, order: &mut Vec<usize>) {
    dependencies_first(index, visited, order, |index| units[index].dependencies().collect());
}

/// Module `index` after what `dependencies` gives for it, and so on down, each once. Imports
/// can be as deep as there are files: no function here calls itself for one.
fn dependencies_first(index: usize, visited: &mut HashSet<usize>, order: &mut Vec<usize>, mut dependencies: impl FnMut(usize) -> Vec<usize>) {
    if !visited.insert(index) {
        return;
    }
    let mut left = vec![(index, dependencies(index).into_iter())];
    while let Some((index, rest)) = left.last_mut() {
        match rest.next() {
            Some(dependency) if visited.insert(dependency) => left.push((dependency, dependencies(dependency).into_iter())),
            Some(_) => {}
            None => {
                order.push(*index);
                left.pop();
            }
        }
    }
}

/// For each module of `order` ([evaluation_order]'s), the module its import cycle was
/// reached by, which runs last of them: itself when it is in none.
fn cycle_roots(units: &[Unit], order: &[usize]) -> HashMap<usize, usize> {
    let mut importers: HashMap<usize, Vec<usize>> = HashMap::default();
    for &index in order {
        for dependency in units[index].dependencies() {
            importers.entry(dependency).or_default().push(index);
        }
    }
    let mut roots = HashMap::default();
    for &root in order.iter().rev() {
        let mut stack = vec![root];
        while let Some(index) = stack.pop() {
            if let std::collections::hash_map::Entry::Vacant(entry) = roots.entry(index) {
                entry.insert(root);
                stack.extend(importers.get(&index).into_iter().flatten());
            }
        }
    }
    roots
}

/// A module in the order `evaluateModules` runs them.
struct ModuleRun {
    init: String,
    /// It has an `await` at its top level.
    awaits: bool,
    /// What it imports, by position in the order.
    dependencies: Vec<usize>,
    /// The URL the registry of modules has it by, if it is a file.
    url: String,
}

#[derive(Default)]
struct Compiler<'a> {
    module: Module,
    /// The Node and TypeScript whose semantics the program follows.
    target: target::Target,
    /// Every module of the program, in load order.
    units: Vec<Unit>,
    /// Those that are files, by path and `Unit::query`.
    by_path: HashMap<(PathBuf, String), usize>,
    /// The modules of the program this one is added to.
    loaded: Option<Arc<lint::repl::LoadedModules>>,
    /// More code may be compiled while this runs, which can ask for any module here.
    keeps: bool,
    /// Leaves what `import("literal")` asks for until it runs, as Node does: most of a large
    /// program can be behind one. Code that is only compiled has all of it, unless something
    /// there does not compile: that `import()` fails then, not the program.
    defers: bool,
    /// Something is there for `defers` to leave.
    deferrable: bool,
    /// The entry is the one `import("url")` a computed `import(x)` became.
    imports: bool,
    /// What it imports is the program's main module.
    imports_main: bool,
    /// Whom the entry's `import()`s are asked of (see [Origin::imports]): none is linked.
    asks: Option<u32>,
    sources: Sources,
    /// The units of host modules with sources, by name.
    by_host: HashMap<String, usize>,
    /// The host module the unit being added is the source of.
    adding_host: Option<String>,
    /// The modules hooks gave this program, and the URL of the one being added.
    hooked: Option<Arc<hooked::Hooked>>,
    adding_hooked: Option<String>,
    initializers: Vec<String>,
    /// With a top-level `await` in the graph, the modules' initializers in evaluation
    /// order, whether each awaits at its top level, and each one's dependencies (by
    /// position in this list): what `evaluateModules` runs.
    module_plan: Option<Vec<ModuleRun>>,
    next_module: usize,
    /// Globals numbered so far, across modules.
    next_global: u32,
    /// The `var` globals: `undefined` from the program's start.
    var_slots: Vec<u32>,
    /// Modules a CommonJS module requires: their initializers run once, when first asked.
    required_modules: HashSet<usize>,
    /// What the module being linked imports as it runs.
    import_graph: ImportGraph,
    /// The built-in modules the program imports before it runs, by URL.
    linked_hosts: HashSet<String>,
    /// Modules run on demand by an `import()` whose graph awaits at its top level: the
    /// prelude's `evaluateModules` runs them in order, so they do not run their own
    /// imports first.
    async_lazy: HashSet<usize>,
    /// The global of each host module namespace a module made, by module and name.
    host_namespaces: HashMap<(usize, String), String>,
    /// The program's entry module.
    entry: Option<usize>,
    /// Node's bootstrap (`node:internal/bootstrap/node`), when the host gives it: it runs
    /// before the entry, as Node's does before a program.
    bootstrap: Option<usize>,
    preloads: Vec<usize>,
    /// Whether that module is CommonJS (its jobs run in Node's order for one).
    entry_commonjs: bool,
    /// The entry's URL when it is an ES module, else `""`.
    entry_url: String,
    /// The CommonJS loader's module, once a CommonJS module needs it.
    commonjs_runtime: Option<usize>,
    /// The modules being loaded, each imported by the one before it, and what is left to load
    /// of what each asks for.
    loading: Vec<(usize, std::vec::IntoIter<(String, Span)>)>,
    /// Borrowed: it holds all of the host's sources, and a program compiles many times.
    loader: &'a LoaderConfig,
    options: Options,
    /// The prelude, once a module needed it.
    linked_prelude: Option<&'static Prelude>,
    /// The program this one is added to has set `NODE_VERSION`.
    version_set: bool,
    /// The caller's lint settings; `None`: no lints.
    lint_settings: Option<LintConfig>,
    /// What the lints reported, with levels.
    diagnostics: Vec<Diagnostic>,
    /// What its modules' numbers start with: `L` in the [Library], whose function names
    /// must not meet a program's.
    id_prefix: &'static str,
    /// The precompiled host modules, when they are the ones this program's host gives.
    library: Option<&'static Library>,
    /// Whether a module of [Compiler::library] is in the program.
    library_used: bool,
    /// What builds the library namespace objects the program asks for (see
    /// [LibraryUnit::namespace_init]): they run before the modules.
    namespace_inits: Vec<String>,
    /// Whether functions may be left as stubs (see [late]), and what those need then, by
    /// the id of their unit. A library's unit has none: it was compiled before.
    wait: bool,
    /// The same, for each file of at least this length.
    waits_from: Option<usize>,
    late: HashMap<String, (Visible, Names, late::Late)>,
    /// The functions left out of modules whose code was kept, by the modules' ids.
    stubs: HashMap<String, apart::Stubs>,
    /// Compiled code of earlier runs, for the modules that are files.
    code: Option<std::rc::Rc<lint::repl::cache::Cache>>,
    /// Which code of that the module being added is, and `Sources::around` for it.
    keeping: Option<(lint::repl::cache::Key, u64)>,
    /// See [Attempt] and [Again].
    fresh: bool,
    used_kept: bool,
    /// The file being parsed is the program's main one.
    entering: bool,
}

/// When the job queues run.
#[derive(Clone, Copy)]
enum Jobs {
    /// Once the program's entry is done.
    Last,
    /// In a function of this name, which the host calls.
    Apart(&'static str),
    /// Not by this code: that of a program that runs.
    None,
}

/// How a program is compiled, once more when it failed.
#[derive(Clone, Copy, Default)]
struct Attempt {
    /// See `Compiler::defers`.
    defers: bool,
    /// Without the code that was kept: an error is about a place in the text, and code can
    /// have been made for other imports.
    fresh: bool,
}

/// Which other [Attempt] could end differently.
#[derive(Default)]
struct Again {
    deferrable: bool,
    kept: bool,
}

fn attempts<T>(mut compile: impl FnMut(Attempt, &mut Again) -> Result<T>) -> Result<T> {
    let mut attempt = Attempt::default();
    loop {
        let mut again = Again::default();
        match compile(attempt, &mut again) {
            Err(_) if again.kept && !attempt.fresh => attempt.fresh = true,
            // What failed may be a module only an `import()` asks for.
            Err(_) if again.deferrable && !attempt.defers => attempt.defers = true,
            result => return result,
        }
    }
}

/// Whether `text` names something the prelude defines: one of its globals, a method of
/// its classes (`.map`, `.toFixed`), or `try` (whose `catch` receives its errors).
/// Matching words, not code: a mention in a comment includes the prelude for nothing.
/// The prelude's helpers modules reach under names no program can write (`%get_iterator`),
/// and the prelude's own names for them.
const HIDDEN_ALIASES: &[(&str, &str)] = &[
    ("%iterable", "iterableOf"),
    ("%arguments_object", "argumentsObject"),
    ("%mapped_arguments", "mappedArgumentsObject"),
    ("%arguments_view", "argumentsView"),
    ("%argument_at", "argumentAt"),
    ("%function_apply", "functionApply"),
    ("%function_constructor", "intrinsicFunction"),
    ("%sync_parameter", "syncParameter"),
    ("%get_iterator", "getIterator"),
    ("%iterator_made", "iteratorMade"),
    ("%delegate_yield", "delegateYield"),
    ("%yield_iterator", "yieldIterator"),
    ("%close_iterator", "closeIterator"),
    ("%close_iterator_throwing", "closeIteratorThrowing"),
    ("%close_walked", "closeWalked"),
    ("%pattern_iterator", "patternIterator"),
    ("%pattern_step", "patternStep"),
    ("%pattern_rest", "patternRest"),
    ("%pattern_close", "patternClose"),
    ("%pattern_fail", "patternFail"),
    ("%new_async_generator", "newAsyncGenerator"),
    ("%agen_yield", "asyncGeneratorYield"),
    ("%agen_complete", "asyncGeneratorComplete"),
    ("%agen_fail", "asyncGeneratorFail"),
    ("%agen_delegate_step", "asyncDelegateStep"),
    ("%agen_delegate_after", "asyncDelegateAfter"),
    ("%agen_delegate_value", "asyncDelegateValue"),
    ("%async_iterator", "asyncIteratorOf"),
    ("%for_await_done", "forAwaitDone"),
    ("%async_close", "asyncCloseStart"),
    ("%async_close_check", "asyncCloseCheck"),
    ("%async_close_throwing", "asyncCloseThrowing"),
    ("%async_close_none", "asyncCloseNone"),
    ("%module_done", "moduleDone"),
    ("%regexp_literal", "regexpLiteral"),
    ("%template_part", "templatePart"),
    ("%direct_eval", "directEvalBinding"),
    ("%direct_eval_call", "directEvalCall"),
    ("%global_get", "globalGet"),
    ("%global_object", "globalObject"),
    ("%global_peek", "globalPeek"),
    ("%main_global_get", "mainGlobalGet"),
    ("%main_global_typeof", "mainGlobalTypeof"),
    ("%global_set", "globalSet"),
    ("%sloppy_global_set", "sloppyGlobalSet"),
    ("%dynamic_import", "dynamicImport"),
    ("%dynamic_import_failed", "dynamicImportFailed"),
    ("%module_job", "moduleJob"),
    ("%run_required", "runRequired"),
    ("%module_enter", "enterModule"),
    ("%module_begin", "beginModule"),
    ("%module_check", "checkModule"),
    ("%module_evaluating", "moduleEvaluating"),
    ("%dynamic_import_computed", "dynamicImportComputed"),
    ("%dynamic_import_asked", "dynamicImportAsked"),
    ("%dynamic_import_source", "dynamicImportSource"),
    ("%dynamic_import_defer", "dynamicImportDefer"),
    ("%defer_namespace", "deferNamespace"),
    ("%make_import_meta", "makeImportMeta"),
    ("%vm_import_meta", "vmImportMeta"),
    ("%vm_linked", "vmModuleLinked"),
    ("%name_by_key", "nameByKeyGlobal"),
    ("%delete_strict", "deleteStrict"),
    ("%delete_sloppy", "deleteSloppy"),
    ("%delete_super", "deleteSuper"),
    ("%delete_name", "deleteName"),
    ("%sloppy_this", "sloppyThis"),
    ("%runtime", "runtimeFunction"),
    ("%script_declare", "declareScript"),
    ("%script_function", "scriptFunction"),
    ("%script_vars", "scriptVars"),
    ("%script_let", "scriptLet"),
    ("%known_template", "knownTemplate"),
    ("%template_object", "templateObjectGlobal"),
    ("%super_set", "superSetGlobal"),
    ("%with_object", "withObject"),
    ("%with_target", "withTarget"),
    ("%eval_vars", "evalVars"),
    ("%eval_declare", "evalDeclare"),
    ("%eval_var", "evalVar"),
    ("%eval_scope", "evalScope"),
    ("%eval_given", "evalGiven"),
    ("%eval_object", "evalObject"),
    ("%scope_objects", "scopeObjects"),
];

fn mentions_prelude(text: &str) -> bool {
    static NAMES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(prelude_names);
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .any(|word| names.contains(word))
}

/// The prelude's globals and its classes' method names.
fn prelude_names() -> HashSet<String> {
    let mut names: HashSet<String> = PRELUDE_GLOBALS.iter().chain(PRELUDE_METHODS).map(|name| name.to_string()).collect();
    names.extend(["try", "globalThis", "delete"].map(String::from));
    names
}

/// The prelude's globals and CommonJS's own bindings, for a CommonJS module's lints.
fn commonjs_global_names() -> &'static HashSet<String> {
    static NAMES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = prelude_global_names().clone();
        names.extend(["require", "module", "exports", "__filename", "__dirname"].map(String::from));
        names
    })
}

/// The names the prelude declares as globals: its classes and `const`s.
fn prelude_global_names() -> &'static HashSet<String> {
    static NAMES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        // `globalThis` is the prelude's `globalObject`.
        let mut names: HashSet<String> = PRELUDE_GLOBALS.iter().map(|name| name.to_string()).collect();
        names.insert("globalThis".to_string());
        names
    })
}

// The prelude's top-level classes and variables (`PRELUDE_GLOBALS`) and its classes'
// instance method names (`PRELUDE_METHODS`), found by build.rs: scanning the prelude here
// cost every program start half a millisecond.
include!(concat!(env!("OUT_DIR"), "/prelude_names.rs"));

/// A method's attributes: writable and configurable, not enumerable.
const METHOD: u8 = 1 | 4;

/// Parses the declaration file at `path` (`.d.ts`): its types only.
fn parse_declarations(path: &Path) -> Result<ast::Module> {
    let error = |message: String, line: usize, column: usize| {
        Box::new(CompileError {
            source: path.display().to_string(),
            line,
            column,
            message,
            ..Default::default()
        })
    };
    let content = crate::files::read_to_string(path).map_err(|e| error(e.to_string(), 0, 0))?;
    let map: Arc<SourceMap> = Arc::default();
    let file = map.new_source_file(FileName::Real(path.to_owned()).into(), content);
    let syntax = Syntax::Typescript(swc_ecma_parser::TsSyntax {
        dts: true,
        ..Default::default()
    });
    let mut errors = Vec::new();
    let located = |span: Span| {
        let at = map.lookup_char_pos(span.lo);
        (at.line, at.col.0 + 1)
    };
    let module = parse_file_as_module(&file, syntax, ast::EsVersion::latest(), None, &mut errors).map_err(|e| {
        let (line, column) = located(e.span());
        error(e.kind().msg().to_string(), line, column)
    })?;
    if let Some(e) = errors.first() {
        let (line, column) = located(e.span());
        return Err(error(e.kind().msg().to_string(), line, column));
    }
    Ok(module)
}

/// Whether `body` has a `for...of` anywhere: one that may meet an iterator.
/// A property key's name when the source spells it out (`a`, `"a"`, `1`): a method's
/// `name`. Computed keys are known only when they run.
fn static_key(key: &ast::PropName) -> Option<String> {
    match key {
        ast::PropName::Ident(name) => Some(name.sym.to_string()),
        ast::PropName::Str(name) => Some(String::from_utf16_lossy(
            &name.value.as_wtf8().to_ill_formed_utf16().collect::<Vec<_>>(),
        )),
        ast::PropName::Num(number) => Some(vela_number_name(number.value)),
        // `["a"]` and `[1]` are known too.
        ast::PropName::Computed(computed) => match &*computed.expr {
            ast::Expr::Lit(ast::Lit::Str(name)) => Some(String::from_utf16_lossy(
                &name.value.as_wtf8().to_ill_formed_utf16().collect::<Vec<_>>(),
            )),
            ast::Expr::Lit(ast::Lit::Num(number)) => Some(vela_number_name(number.value)),
            _ => None,
        },
        _ => None,
    }
}

/// A number key's name, as JavaScript writes the number (`1`, `1.5`).
fn vela_number_name(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

/// A template's text with each line's end a line feed, as JavaScript reads it.
fn line_feeds(raw: &str) -> Cow<'_, str> {
    if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n").into() } else { raw.into() }
}

/// What part `element` of a template literal says; `None` with an escape that says nothing.
fn template_text(element: &ast::TplElement) -> Option<Vec<u16>> {
    // The parser takes `\8` for an 8.
    if modules::legacy_escape(&element.raw) {
        return None;
    }
    Some(element.cooked.as_ref()?.to_ill_formed_utf16().collect())
}

/// What makes the record of an array pattern: `null` for an array read by index, else its
/// iterator (see `Desugar::expand_stepwise`).
fn record_choice(value: &ast::Expr) -> Option<&ast::CondExpr> {
    let ast::Expr::Cond(choice) = value else { return None };
    let made = matches!(&*choice.alt, ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), .. })
        if matches!(&**callee, ast::Expr::Ident(name) if &*name.sym == "%pattern_iterator"));
    made.then_some(choice)
}

/// Whether the steps `values` of an array pattern are lowered twice: a few, with no code of
/// their own that would be compiled again.
fn copied<'e>(values: impl Iterator<Item = &'e ast::Expr>) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_function(&mut self, _: &ast::Function) {
            self.0 = true;
        }
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {
            self.0 = true;
        }
        fn visit_class(&mut self, _: &ast::Class) {
            self.0 = true;
        }
        fn visit_yield_expr(&mut self, _: &ast::YieldExpr) {
            self.0 = true;
        }
        fn visit_await_expr(&mut self, _: &ast::AwaitExpr) {
            self.0 = true;
        }
    }
    let mut finder = Finder(false);
    let mut left = MOST_STEPS;
    for value in values {
        value.visit_with(&mut finder);
        if finder.0 || left == 0 {
            return false;
        }
        left -= 1;
    }
    true
}

/// How many steps of a pattern are lowered twice.
const MOST_STEPS: usize = 16;

/// An anonymous function or class, which takes its name from where it is put.
fn anonymous_function(value: &ast::Expr) -> bool {
    match value {
        ast::Expr::Arrow(_) => true,
        ast::Expr::Fn(function) => function.ident.is_none(),
        ast::Expr::Class(class) => class.ident.is_none(),
        ast::Expr::Paren(inner) => anonymous_function(&inner.expr),
        _ => false,
    }
}

/// Whether `found` names `%home`, or the scan gave up (then assume it does).
fn mentions_home(names: &Names, found: Option<NameSet<'_>>) -> bool {
    found.is_none_or(|found| found.iter().any(|&id| &*names.text(id) == "%home"))
}

/// Whether instance code of `class` reads or writes a `super` property: the constructor,
/// instance methods and accessors, and instance field initializers. Computed keys do not
/// count: they run with the outer home.
fn class_instance_home(names: &Names, class: &ast::Class) -> bool {
    class.body.iter().any(|member| match member {
        ast::ClassMember::Constructor(ctor) => ctor.body.as_ref().is_some_and(|body| {
            mentions_home(
                names,
                Mentions::of(names, |scan| {
                    scan.closure(|scan| {
                        scan.functions += 1;
                        scan.body(&body.stmts)
                    })
                })
                .map(Into::into),
            )
        }),
        ast::ClassMember::Method(method) if !method.is_static && !method.is_abstract => {
            mentions_home(names, function_names(names, &method.function))
        }
        ast::ClassMember::PrivateMethod(method) if !method.is_static && !method.is_abstract => {
            mentions_home(names, function_names(names, &method.function))
        }
        ast::ClassMember::ClassProp(field) if !field.is_static && !field.declare && !field.is_abstract => {
            field.value.as_deref().is_some_and(|value| {
                mentions_home(
                    names,
                    Mentions::of(names, |scan| scan.as_method(|scan| scan.expr(value))).map(Into::into),
                )
            })
        }
        ast::ClassMember::PrivateProp(prop) if !prop.is_static => prop.value.as_deref().is_some_and(|value| {
            mentions_home(
                names,
                Mentions::of(names, |scan| scan.as_method(|scan| scan.expr(value))).map(Into::into),
            )
        }),
        _ => false,
    })
}

/// Whether static code of `class` reads or writes a `super` property.
fn class_static_home(names: &Names, class: &ast::Class) -> bool {
    class.body.iter().any(|member| match member {
        ast::ClassMember::Method(method) if method.is_static && !method.is_abstract => {
            mentions_home(names, function_names(names, &method.function))
        }
        ast::ClassMember::PrivateMethod(method) if method.is_static && !method.is_abstract => {
            mentions_home(names, function_names(names, &method.function))
        }
        ast::ClassMember::ClassProp(field) if field.is_static && !field.declare && !field.is_abstract => {
            field.value.as_deref().is_some_and(|value| {
                mentions_home(
                    names,
                    Mentions::of(names, |scan| scan.as_method(|scan| scan.expr(value))).map(Into::into),
                )
            })
        }
        ast::ClassMember::PrivateProp(prop) if prop.is_static => prop.value.as_deref().is_some_and(|value| {
            mentions_home(
                names,
                Mentions::of(names, |scan| scan.as_method(|scan| scan.expr(value))).map(Into::into),
            )
        }),
        ast::ClassMember::StaticBlock(block) => mentions_home(
            names,
            Mentions::of(names, |scan| scan.as_method(|scan| scan.body(&block.body.stmts))).map(Into::into),
        ),
        _ => false,
    })
}

/// Whether a method or accessor of `literal` reads or writes a `super` property.
fn literal_home(names: &Names, literal: &ast::ObjectLit) -> bool {
    literal.props.iter().any(|property| {
        let ast::PropOrSpread::Prop(property) = property else {
            return false;
        };
        let function = match &**property {
            ast::Prop::Method(method) => &method.function,
            ast::Prop::Getter(getter) => &getter.function,
            ast::Prop::Setter(setter) => &setter.function,
            _ => return false,
        };
        mentions_home(names, function_names(names, function))
    })
}

/// Whether `body` assigns a `super` property (`super.x = v`, `super.x++`, `for (super.x of xs)`).
fn has_super_write(body: &[ast::ModuleItem]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    fn super_target(expr: &ast::Expr) -> bool {
        match expr.unwrap_parens() {
            ast::Expr::SuperProp(_) => true,
            _ => false,
        }
    }
    impl Visit for Finder {
        fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
            self.0 |= match &assign.left {
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::SuperProp(_)) => true,
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(paren)) => super_target(&paren.expr),
                _ => false,
            };
            assign.visit_children_with(self);
        }
        fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
            self.0 |= super_target(&update.arg);
            update.visit_children_with(self);
        }
        fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
            if let ast::ForHead::Pat(pattern) = &statement.left
                && let ast::Pat::Expr(expr) = &**pattern
            {
                self.0 |= super_target(expr);
            }
            statement.visit_children_with(self);
        }
    }
    let mut finder = Finder(false);
    body.visit_with(&mut finder);
    finder.0
}

fn has_for_of(body: &[ast::ModuleItem]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_for_of_stmt(&mut self, _: &ast::ForOfStmt) {
            self.0 = true;
        }
        // Generators run on the prelude's generator objects, async functions on its
        // promises.
        fn visit_function(&mut self, function: &ast::Function) {
            self.0 |= function.is_generator || function.is_async;
            function.visit_children_with(self);
        }
        fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
            self.0 |= arrow.is_async;
            arrow.visit_children_with(self);
        }
    }
    let mut finder = Finder(false);
    body.visit_with(&mut finder);
    finder.0
}

/// The prelude's module name, in place of a number.
const PRELUDE: &str = "prelude";

/// Names `global.ts` installs on `globalThis`. User code reads these live.
const GLOBAL_OBJECT_NAMES: &[&str] = &[
    "global", "clearImmediate", "setImmediate", "clearInterval", "clearTimeout", "setInterval", "setTimeout",
    "queueMicrotask", "AggregateError", "Array", "ArrayBuffer", "BigInt", "BigInt64Array", "BigUint64Array",
    "Boolean", "DataView", "Date", "Error", "EvalError", "Float16Array", "Float32Array", "Float64Array",
    "Function", "Int16Array", "Int32Array", "Int8Array", "Iterator", "Map", "Number", "Object", "Promise", "RangeError",
    "ReferenceError", "RegExp", "Set", "String", "Symbol", "SyntaxError", "TypeError", "Uint16Array",
    "Uint32Array", "Uint8Array", "Uint8ClampedArray", "URIError", "WeakMap", "WeakSet", "isFinite", "isNaN",
    "decodeURI", "decodeURIComponent", "encodeURI", "encodeURIComponent", "escape", "unescape", "JSON",
    "Proxy", "Reflect", "SuppressedError", "DisposableStack", "AsyncDisposableStack", "Math", "parseFloat",
    "parseInt", "process", "globalThis", "Atomics", "SharedArrayBuffer", "WeakRef", "FinalizationRegistry",
];
/// The standard library: classes and objects compiled into every program that mentions
/// one of its names, ahead of its own code, as JavaScriptCore's `builtins/*.js` and
/// SpiderMonkey's self-hosted `builtin/*.js` are. Its classes and constants are globals
/// every module sees unless the module declares the name itself; its functions stay
/// private to it. What has to be Rust (`Math`, parsing, case mapping, the `Map` index)
/// goes through `__vela_native`.
///
/// One file per area under `builtins/`, compiled as one module in this order: each
/// file's top-level code may use what the files before it define. Written in the subset
/// Vela compiles, so no local may reuse a global's name.
/// How long (in bytes) a CommonJS entry is to be left to the loader (see
/// [Compiler::load_entry]): below it, parsing it twice costs more than it saves.
const LOADED_ENTRY: usize = 1 << 15;

/// The host source that sets up `process` and the rest before a program runs.
const BOOTSTRAP: &str = "node:internal/bootstrap/node";

// `PRELUDE_SOURCE`, the prelude's text, packed: Vela's build compiles it, and a program reads it
// only to compile it again. `PRELUDE_HOST` is where its own timers, globals and bindings start:
// what is before them is JavaScript's built-ins. Both are made by build.rs.
include!(concat!(env!("OUT_DIR"), "/prelude_source.rs"));

/// The prelude's text, which its functions' sources are parts of.
pub fn prelude_source() -> &'static vela_ir::Packed {
    &PRELUDE_SOURCE
}

/// A compiled program and what the lints reported about it.
#[derive(Debug)]
pub struct Compiled {
    /// A CommonJS entry returns its exports to the loader, not a printable script result.
    pub entry_commonjs: bool,
    /// The program's functions: linked with the prelude's when `prelude` (see
    /// [`Compiled::into_module`]).
    pub module: Module,
    /// Whether the program uses the prelude.
    pub prelude: bool,
    /// Warnings and denied lints, in source order per file.
    pub diagnostics: Vec<Diagnostic>,
    /// When the program uses the [Library]: what it was compiled with, should its
    /// functions have to be compiled (see [Compiled::into_module]).
    library: Option<Box<(LoaderConfig, Options)>>,
    /// Its modules, for code compiled while it runs.
    pub modules: lint::repl::LoadedModules,
    /// The code of the functions that are stubs in `module`, if any is.
    pub late: Option<Box<dyn vela_ir::FunctionSource>>,
}

/// The prelude compiled on its own, the same for every program: what a program compiled
/// against it needs, and its functions. Its globals are numbered first, so its code does
/// not depend on the program's; programs number theirs after them. The target Node
/// version, which it reads as `__vela_node_version`, is a global the program's entry
/// sets before the prelude runs.
///
/// Vela compiles it when it is built and embeds the result ([Prelude::preset]): its
/// functions, lowered (`vela_vm::Base`), and this.
pub struct Prelude {
    /// Its functions: compiled when asked for, when it came from [Prelude::preset].
    module: std::sync::OnceLock<Module>,
    globals: Globals,
    /// What it installs on `globalThis`: the bindings programs see.
    public: HashSet<String>,
    /// What [Prelude::seen_by] gives.
    views: [std::sync::OnceLock<Globals>; 3],
    var_slots: Vec<u32>,
    /// Its initializer.
    init: String,
    /// Globals it numbered: a program's start after them.
    next_global: u32,
}

static SHARED_PRELUDE: std::sync::OnceLock<std::result::Result<Prelude, String>> = std::sync::OnceLock::new();

impl Prelude {
    /// Compiles the prelude.
    pub fn compile() -> Result<Self> {
        let mut compiler = Compiler::default();
        let mut source = compiler.sources.parse(Path::new("builtins.ts"), (&*PRELUDE_SOURCE).into(), None, false)?;
        source.wants_prelude = false;
        let public = public_globals(&source.body);
        let mut unit = compiler.declare(source, PRELUDE.into())?;
        let slot = compiler.next_global;
        compiler.next_global += 1;
        unit.globals.insert(NODE_VERSION.into(), Global { slot, mutable: false });
        let slot = compiler.next_global;
        compiler.next_global += 1;
        unit.globals.insert(ENTRY_URL.into(), Global { slot, mutable: false });
        let init = compiler.compile_unit(&mut unit, false)?;
        Ok(Self {
            module: std::sync::OnceLock::from(compiler.module),
            globals: unit.globals,
            public,
            views: Default::default(),
            var_slots: compiler.var_slots,
            init,
            next_global: compiler.next_global,
        })
    }

    /// The prelude this process compiles programs against: the one [Prelude::preset]
    /// gave, else compiled the first time it is asked for.
    pub fn shared() -> Result<&'static Self> {
        SHARED_PRELUDE
            .get_or_init(|| Prelude::compile().map_err(|error| error.to_string()))
            .as_ref()
            .map_err(|message| {
                Box::new(CompileError {
                    source: "builtins.ts".into(),
                    message: message.clone(),
                    ..Default::default()
                })
            })
    }

    /// The bindings a module finds when it declares no such name itself, one table for all
    /// modules. `trusted`: one of the built-ins (sources the host gives, as `node:*`), which
    /// see everything, `primordials` among them; a program sees the public globals but the
    /// `gated` ones, which the target Node does not have yet (`Float16Array` before 24).
    fn seen_by(&self, trusted: bool, gated: &[&str]) -> &Globals {
        let view = if trusted { 0 } else { 1 + usize::from(!gated.is_empty()) };
        self.views[view].get_or_init(|| {
            let visible = |name: &str| {
                trusted
                    || (self.public.contains(name) || name.starts_with("$$vela_") || name.starts_with('%')) && !gated.contains(&name)
            };
            let seen = self.globals.iter().filter(|(name, _)| visible(name));
            let mut seen: Globals = seen.map(|(name, global)| (name.clone(), *global)).collect();
            // Its iterator helpers, under names no program can write.
            for &(alias, name) in HIDDEN_ALIASES {
                if let Some(global) = self.globals.get(name) {
                    seen.insert(alias.into(), *global);
                }
            }
            // Its `globalObject` (TypeScript reserves the name) is `globalThis`.
            if let Some(global) = self.globals.get("globalObject") {
                seen.entry("globalThis".into()).or_insert(*global);
            }
            seen
        })
    }

    /// Makes what [Prelude::to_bytes] wrote (when Vela was built) the shared prelude,
    /// unless one is already: no compiling it. Whether `bytes` were such.
    pub fn preset(bytes: &[u8]) -> bool {
        match Self::from_bytes(bytes) {
            Some(prelude) => {
                let _ = SHARED_PRELUDE.set(Ok(prelude));
                true
            }
            None => false,
        }
    }

    /// Its functions, compiled now if it came from [Prelude::preset].
    pub fn module(&self) -> Result<&Module> {
        if let Some(module) = self.module.get() {
            return Ok(module);
        }
        let compiled = Prelude::compile()?;
        debug_assert_eq!(compiled.next_global, self.next_global, "the prelude compiles the same each time");
        let module = compiled.module.into_inner().unwrap_or_default();
        Ok(self.module.get_or_init(|| module))
    }

    /// What a program compiled against it needs, as text: one item per line.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = format!("vela-prelude 1\ninit {}\nnext {}\n", self.init, self.next_global);
        let mut globals: Vec<_> = self.globals.iter().collect();
        globals.sort_by_key(|(_, global)| global.slot);
        for (name, global) in globals {
            out += &format!("global {name} {} {}\n", global.slot, u8::from(global.mutable));
        }
        let mut public: Vec<_> = self.public.iter().collect();
        public.sort();
        for name in public {
            out += &format!("public {name}\n");
        }
        for slot in &self.var_slots {
            out += &format!("var {slot}\n");
        }
        out.into_bytes()
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.lines();
        if lines.next()? != "vela-prelude 1" {
            return None;
        }
        let mut prelude = Prelude {
            module: std::sync::OnceLock::new(),
            globals: Globals::default(),
            public: HashSet::default(),
            views: Default::default(),
            var_slots: Vec::new(),
            init: String::new(),
            next_global: 0,
        };
        for line in lines {
            let mut words = line.split(' ');
            match (words.next()?, words.next()?) {
                ("init", name) => prelude.init = name.into(),
                ("next", count) => prelude.next_global = count.parse().ok()?,
                ("global", name) => {
                    let slot = words.next()?.parse().ok()?;
                    let mutable = words.next()? == "1";
                    prelude.globals.insert(name.into(), Global { slot, mutable });
                }
                ("public", name) => {
                    prelude.public.insert(name.into());
                }
                ("var", slot) => prelude.var_slots.push(slot.parse().ok()?),
                _ => return None,
            }
        }
        Some(prelude)
    }
}

/// Node's library (the host's built-in sources: `node:path`, `node:internal/errors`,
/// ...) compiled on its own, after the prelude and the same for every program, as the
/// prelude is ([Prelude]). Its globals come after the prelude's; a program's after its.
/// A program that imports one of its modules is linked against it, not compiled with
/// it: each module comes with its namespace object built and its initializer run at
/// most once (its imports' first), whoever asks for it.
///
/// Vela compiles it when it is built ([Library::to_bytes]) and its functions go into the
/// same bytecode as the prelude's. A program compiles against it only when its host gives
/// those very sources and the same compile options ([Library::fits]); otherwise it
/// compiles them as before.
pub struct Library {
    module: std::sync::OnceLock<Module>,
    units: Vec<LibraryUnit>,
    var_slots: Vec<u32>,
    next_global: u32,
    /// The host function modules its sources import (`vela:node/process`).
    hosts: Vec<String>,
    /// Of what it was compiled from (see [Library::fingerprint]).
    fingerprint: u64,
}

/// One module of the [Library].
struct LibraryUnit {
    /// Its host name (`node:path`).
    name: String,
    /// Its functions' prefix (`L3`).
    id: String,
    /// Whether it uses the prelude.
    prelude: bool,
    /// The global holding its namespace object.
    namespace: u32,
    /// What builds that object, when the library itself never asks for it: a program that
    /// does runs it first thing. Otherwise the module builds it as it starts.
    namespace_init: Option<String>,
    /// The library modules it imports, in order: its initializer runs theirs first.
    deps: Vec<String>,
    exports: LibraryExports,
}

/// What a [LibraryUnit] exports, `export *` included, sorted. Read from the text the build
/// wrote only for a module a program imports.
struct LibraryExports {
    text: &'static str,
    read: std::sync::OnceLock<Vec<(String, LibraryExport)>>,
}

impl LibraryExports {
    fn get(&self) -> &[(String, LibraryExport)] {
        self.read.get_or_init(|| {
            let exports: Option<_> = self.text.lines().map(LibraryExport::from_line).collect();
            exports.expect("the exports read as the build wrote them")
        })
    }
}

/// What a [LibraryUnit] exports under one name.
enum LibraryExport {
    Function(String),
    Global(Global),
    Host { module: String, export: String },
    /// Another library module's namespace object.
    Namespace(String),
}

impl LibraryExport {
    /// One line of what [Library::to_bytes] writes of a module's exports.
    fn to_line(&self, name: &str) -> String {
        match self {
            Self::Function(function) => format!("{name}\tf\t{function}\n"),
            Self::Global(global) => format!("{name}\tg\t{}\t{}\n", global.slot, u8::from(global.mutable)),
            Self::Host { module, export } => format!("{name}\th\t{module}\t{export}\n"),
            Self::Namespace(module) => format!("{name}\tn\t{module}\n"),
        }
    }

    fn from_line(line: &str) -> Option<(String, Self)> {
        let fields: Vec<&str> = line.split('\t').collect();
        let (name, export) = match fields[..] {
            [name, "f", function] => (name, Self::Function(function.into())),
            [name, "g", slot, mutable] => (name, Self::Global(Global { slot: slot.parse().ok()?, mutable: mutable == "1" })),
            [name, "h", module, export] => (name, Self::Host { module: module.into(), export: export.into() }),
            [name, "n", module] => (name, Self::Namespace(module.into())),
            _ => return None,
        };
        Some((name.into(), export))
    }
}

static SHARED_LIBRARY: std::sync::OnceLock<Library> = std::sync::OnceLock::new();

impl Library {
    /// Compiles every source `loader` gives (`host_sources`) as one library.
    pub fn compile(loader: &LoaderConfig, options: Options) -> Result<Self> {
        let prelude = Prelude::shared()?;
        // Always with what a flag gives, which the loader withholds from programs: it is
        // compiled again for some, and its globals must have the same numbers.
        let loader = &LoaderConfig { gates: packages::Gates::ALL, ..loader.clone() };
        let mut compiler = Compiler {
            options,
            loader,
            next_global: prelude.next_global,
            id_prefix: "L",
            ..Default::default()
        };
        for name in loader.host_sources.keys() {
            compiler.host_source(name)?;
        }
        let count = compiler.units.len();
        let mut namespace_inits = vec![None; count];
        if count > 0 {
            // Every module as a program could ask for it: on demand, and by namespace.
            for index in 0..count {
                compiler.required_modules.insert(index);
            }
            compiler.link_and_compile(0)?;
            let unasked: Vec<usize> = (0..count).filter(|&index| compiler.units[index].namespace.is_none()).collect();
            for &index in &unasked {
                compiler.namespace_global(index);
            }
            for index in unasked {
                namespace_inits[index] = Some(compiler.namespace_builder(index)?);
            }
        }
        let library_error = |message: String| {
            Box::new(CompileError {
                source: "the host's built-in sources".into(),
                message,
                ..Default::default()
            })
        };
        let host_name = |compiler: &Compiler, index: usize| {
            compiler.units[index]
                .host
                .clone()
                .ok_or_else(|| library_error(format!("{} is not a host source", compiler.units[index].source.name)))
        };
        let mut units = Vec::with_capacity(count);
        let mut hosts = Vec::new();
        for index in 0..count {
            let unit = &compiler.units[index];
            let mut deps = Vec::new();
            for (specifier, _) in &unit.requests {
                match unit.resolved.get(specifier) {
                    Some(Dependency::Module(dependency)) if !unit.lazy.contains(specifier) => {
                        deps.push(host_name(&compiler, *dependency)?);
                    }
                    Some(Dependency::Host(module)) => hosts.push(module.clone()),
                    _ => {}
                }
            }
            let mut names = compiler.export_names(index);
            names.sort();
            names.dedup();
            let mut exports = Vec::new();
            for name in names {
                let export = match compiler.export_target(index, &name) {
                    None => continue,
                    Some(Binds::Function(function)) => LibraryExport::Function(function),
                    Some(Binds::Global(global)) => LibraryExport::Global(global),
                    Some(Binds::Host { module, export }) => LibraryExport::Host { module, export },
                    Some(Binds::Namespace(dependency)) => LibraryExport::Namespace(host_name(&compiler, dependency)?),
                };
                exports.push((name, export));
            }
            let unit = &compiler.units[index];
            units.push(LibraryUnit {
                name: host_name(&compiler, index)?,
                id: unit.id.clone(),
                prelude: unit.source.wants_prelude,
                namespace: unit.namespace.expect("every library module has one").slot,
                namespace_init: namespace_inits[index].take(),
                deps,
                exports: LibraryExports { text: "", read: exports.into() },
            });
        }
        hosts.sort();
        hosts.dedup();
        let prelude_slots: HashSet<u32> = prelude.var_slots.iter().copied().collect();
        let var_slots = compiler.var_slots.iter().copied().filter(|slot| !prelude_slots.contains(slot)).collect();
        let mut library = Self {
            module: std::sync::OnceLock::new(),
            units,
            var_slots,
            next_global: compiler.next_global,
            hosts,
            fingerprint: 0,
        };
        library.fingerprint = library.fingerprint(loader, options);
        let _ = library.module.set(compiler.module);
        Ok(library)
    }

    /// Of what compiling the library reads: its sources, the options, and what it knows
    /// of the host function modules it imports.
    fn fingerprint(&self, loader: &LoaderConfig, options: Options) -> u64 {
        use std::hash::{Hash, Hasher};
        // Of the sources, their fingerprints: this runs on every compile. It must give the
        // same number in build.rs as when Vela runs.
        let mut hasher = rustc_hash::FxHasher::default();
        options.use_type_evidence.hash(&mut hasher);
        for unit in &self.units {
            unit.name.hash(&mut hasher);
            loader.host_sources.get(&unit.name).map(|(_, fingerprint)| fingerprint).hash(&mut hasher);
        }
        for host in &self.hosts {
            host.hash(&mut hasher);
            loader.prelude_hosts.as_ref().map(|hosts| hosts.contains(host)).hash(&mut hasher);
            // In no order: build.rs lists by hand what a runtime collects.
            let mut exports: Option<Vec<&String>> =
                loader.host_exports.as_ref().and_then(|exports| exports.get(host)).map(|names| names.iter().collect());
            exports.iter_mut().for_each(|names| names.sort_unstable());
            exports.hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Built-ins always see the complete prelude. The entry and runtime
    /// imports must use the same library slots, including for older targets.
    pub fn fits(&self, loader: &LoaderConfig, options: Options) -> bool {
        !self.units.is_empty()
            && !self.hosts.iter().any(|host| loader.host_sources.contains_key(host))
            && self.fingerprint(loader, options) == self.fingerprint
    }

    /// The library programs compile against: the one [Library::preset] gave. Never
    /// compiled on demand: without it, a program compiles the host's sources itself.
    fn shared() -> Option<&'static Self> {
        SHARED_LIBRARY.get()
    }

    /// The library [Library::preset] gave, if any.
    pub fn preset_one() -> Option<&'static Self> {
        Self::shared()
    }

    /// Makes what [Library::to_bytes] wrote the shared library, unless one is already.
    /// Whether `bytes` were such.
    pub fn preset(bytes: &'static [u8]) -> bool {
        match Self::from_bytes(bytes) {
            Some(library) => {
                let _ = SHARED_LIBRARY.set(library);
                true
            }
            None => false,
        }
    }

    /// Its functions, compiled now (from `loader`'s sources) if it came from
    /// [Library::preset].
    pub fn module(&self, loader: &LoaderConfig, options: Options) -> Result<&Module> {
        if let Some(module) = self.module.get() {
            return Ok(module);
        }
        let compiled = Library::compile(loader, options)?;
        debug_assert_eq!(compiled.next_global, self.next_global, "the library compiles the same each time");
        let module = compiled.module.into_inner().unwrap_or_default();
        Ok(self.module.get_or_init(|| module))
    }

    /// What a program compiled against it needs, as text: one item per line, its fields
    /// apart by tabs. A module's exports follow their length in bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = format!("vela-library 2\nfingerprint\t{}\nnext\t{}\n", self.fingerprint, self.next_global);
        for host in &self.hosts {
            out += &format!("host\t{host}\n");
        }
        for slot in &self.var_slots {
            out += &format!("var\t{slot}\n");
        }
        for unit in &self.units {
            let namespace_init = unit.namespace_init.as_deref().unwrap_or("-");
            out += &format!(
                "unit\t{}\t{}\t{}\t{}\t{namespace_init}\n",
                unit.name,
                unit.id,
                u8::from(unit.prelude),
                unit.namespace
            );
            for dep in &unit.deps {
                out += &format!("dep\t{dep}\n");
            }
            let exports: String = unit.exports.get().iter().map(|(name, export)| export.to_line(name)).collect();
            out += &format!("exports\t{}\n{exports}", exports.len());
        }
        out.into_bytes()
    }

    fn from_bytes(bytes: &'static [u8]) -> Option<Self> {
        let mut rest = std::str::from_utf8(bytes).ok()?.strip_prefix("vela-library 2\n")?;
        let mut library = Library {
            module: std::sync::OnceLock::new(),
            units: Vec::new(),
            var_slots: Vec::new(),
            next_global: 0,
            hosts: Vec::new(),
            fingerprint: 0,
        };
        while let Some((line, after)) = rest.split_once('\n') {
            rest = after;
            let fields: Vec<&str> = line.split('\t').collect();
            match fields[..] {
                ["fingerprint", value] => library.fingerprint = value.parse().ok()?,
                ["next", count] => library.next_global = count.parse().ok()?,
                ["host", name] => library.hosts.push(name.into()),
                ["var", slot] => library.var_slots.push(slot.parse().ok()?),
                ["unit", name, id, prelude, namespace, namespace_init] => library.units.push(LibraryUnit {
                    name: name.into(),
                    id: id.into(),
                    prelude: prelude == "1",
                    namespace: namespace.parse().ok()?,
                    namespace_init: (namespace_init != "-").then(|| namespace_init.into()),
                    deps: Vec::new(),
                    exports: LibraryExports { text: "", read: Default::default() },
                }),
                ["dep", name] => library.units.last_mut()?.deps.push(name.into()),
                ["exports", size] => {
                    let (text, after) = rest.split_at_checked(size.parse().ok()?)?;
                    library.units.last_mut()?.exports.text = text;
                    rest = after;
                }
                _ => return None,
            }
        }
        Some(library)
    }
}

/// The global the prelude reads the target Node version from (`major * 10000 + minor *
/// 100 + patch`).
const NODE_VERSION: &str = "__vela_node_version";
/// The global the prelude reads the main module's URL from: `""` when it is no ES module.
const ENTRY_URL: &str = "__vela_entry_url";

impl Compiled {
    /// It with the code of all its functions.
    pub fn whole(mut self) -> std::result::Result<Self, String> {
        let Some(mut late) = self.late.take() else { return Ok(self) };
        let functions = &mut self.module.functions;
        let mut at = 0;
        while at < functions.len() {
            if functions[at].blocks.is_empty() {
                let mut made = late.compile(&functions[at].name)?;
                functions[at] = made.pop().ok_or("a function without code")?;
                functions.append(&mut made);
            }
            at += 1;
        }
        Ok(self)
    }

    /// The program's functions with the prelude's, when it uses the prelude: one
    /// module, for `vela_vm::Program::new`.
    pub fn into_module(self) -> Module {
        let whole = self.whole().expect("code that was checked when it was read");
        let mut module = whole.module;
        if let Some(library) = whole.library {
            let (loader, options) = *library;
            let functions = Library::shared()
                .expect("a program that used the library had it")
                .module(&loader, options)
                .expect("the library compiled when Vela was built");
            module.functions.splice(0..0, functions.functions.iter().cloned());
        }
        if whole.prelude {
            let prelude = Prelude::shared().and_then(Prelude::module).expect("a program that used the prelude compiled it");
            module.functions.splice(0..0, prelude.functions.iter().cloned());
        }
        module
    }

    /// How many lints are denied: the program should not run.
    pub fn denied(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.level == Level::Deny)
            .count()
    }
}

/// Compiles the file at `path` (or `content` as if it were that file), with its imports,
/// and runs the lints, their levels set by `lints` over each file's `tsconfig.json` and
/// `package.json`.
pub fn compile(
    path: &Path,
    content: Option<&str>,
    options: Options,
    lints: &LintConfig,
    target: &TargetConfig,
    loader: &LoaderConfig,
) -> Result<Compiled> {
    compile_with(path, content, options, lints, target, loader, None, usize::MAX)
}

/// [compile], with the modules' code that `code` has, which gets the others'. Files of at
/// least `waits_from` bytes whose code is not kept leave their functions for later
/// ([Compiled::late]).
#[allow(clippy::too_many_arguments)]
pub fn compile_with(
    path: &Path,
    content: Option<&str>,
    options: Options,
    lints: &LintConfig,
    target: &TargetConfig,
    loader: &LoaderConfig,
    code: Option<&std::rc::Rc<lint::repl::cache::Cache>>,
    waits_from: usize,
) -> Result<Compiled> {
    attempts(|attempt, again| compile_program(path, content, options, lints, target, loader, code, waits_from, attempt, again))
}

#[allow(clippy::too_many_arguments)]
fn compile_program(
    path: &Path,
    content: Option<&str>,
    options: Options,
    lints: &LintConfig,
    target: &TargetConfig,
    loader: &LoaderConfig,
    code: Option<&std::rc::Rc<lint::repl::cache::Cache>>,
    waits_from: usize,
    attempt: Attempt,
    again: &mut Again,
) -> Result<Compiled> {
    // Resolve the target before following npm bin links so workspace engines apply.
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let target = target::Target::resolve(&dir, target).map_err(|(manifest, message)| {
        let source = manifest.map_or_else(|| "the command line".into(), |path| path.display().to_string());
        Box::new(CompileError { source, message, ..Default::default() })
    })?;
    let mut compiler = Compiler {
        options,
        target,
        lint_settings: Some(lints.clone()),
        loader,
        imports_main: content.is_some() && path.file_name().is_some_and(|name| name == ENTRY_EVAL),
        defers: attempt.defers,
        fresh: attempt.fresh,
        code: code.cloned(),
        waits_from: Some(waits_from),
        // The prelude's globals come first (see `Prelude`).
        next_global: Prelude::shared()?.next_global,
        ..Default::default()
    };
    compiler.keeps = compiler.compiles_later();
    compiler.defers |= compiler.keeps && waits_from != usize::MAX;
    compiler.sources.watch = loader.on_load;
    compiler.sources.files = Files::of(loader);
    // Then the library's, when this program can link against it.
    if let Some(library) = Library::shared().filter(|library| library.fits(loader, options)) {
        compiler.library = Some(library);
        compiler.next_global = library.next_global;
    }
    let made = compiler.program(path, content);
    *again = Again { deferrable: compiler.deferrable && !compiler.defers, kept: compiler.used_kept };
    made?;
    // The library's code is in the prelude's bytecode: a program using it links with it.
    let library = compiler.library_used.then(|| Box::new((loader.clone(), options)));
    let modules = compiler.loaded_modules(None);
    let late = compiler.left(|unit| !unit.source.typescript && unit.commonjs.is_none(), None);
    Ok(Compiled {
        entry_commonjs: compiler.entry_commonjs,
        prelude: compiler.linked_prelude.is_some() || library.is_some(),
        diagnostics: std::mem::take(&mut compiler.diagnostics),
        library,
        modules,
        late,
        module: compiler.finish(),
    })
}

/// The first denied lint of `compiled` as an error, or its module.
fn unless_denied(mut compiled: Compiled) -> Result<Module> {
    let denied = std::mem::take(&mut compiled.diagnostics)
        .into_iter()
        .find(|diagnostic| diagnostic.level == Level::Deny);
    match denied {
        Some(diagnostic) => Err(Box::new(CompileError {
            shown: diagnostic.source.to_string(),
            source: diagnostic.source,
            line: diagnostic.line,
            column: diagnostic.column,
            message: format!("{} (lint `{}` is denied)", diagnostic.message, diagnostic.lint),
            span: diagnostic.span,
            text: diagnostic.text,
            help: diagnostic.help,
            module_syntax: false,
            thrown: None,
        })),
        None => Ok(compiled.into_module()),
    }
}

/// Compiles `content` as the file at `path`. Lints that are denied fail it; warnings
/// are dropped: use [`compile`] to see them.
pub fn compile_source(path: &Path, content: &str, options: Options) -> Result<Module> {
    unless_denied(compile(path, Some(content), options, &LintConfig::new(), &TargetConfig::new(), &LoaderConfig::default())?)
}

/// Compiles the file at `path`, as [`compile_source`] does.
pub fn compile_file(path: &Path, options: Options) -> Result<Module> {
    unless_denied(compile(path, None, options, &LintConfig::new(), &TargetConfig::new(), &LoaderConfig::default())?)
}

impl Compiler<'_> {
    /// Loads and links the program at `path` (or `content` as if it were that file).
    fn program(&mut self, path: &Path, content: Option<&str>) -> Result<()> {
        let loader = self.loader;
        let entry = match content {
            Some(content) => {
                let source = self.sources.parse(path, content.into(), Some(self.target), true);
                let base = path.parent().filter(|dir| crate::files::is_dir(dir)).map(Path::to_path_buf);
                let module = match &source {
                    Ok(source) => !source.commonjs,
                    // Said once the preloads ran, as Node does.
                    Err(_) => path.extension().is_some_and(|extension| extension == "mjs" || extension == "mts"),
                };
                if module && self.runs_after_preloads() {
                    if let Ok(mut source) = source {
                        self.report_lints(&mut source, base.as_deref());
                    }
                    self.evaluate_after_preloads(path, content, base)?
                } else {
                    self.add(None, source?, base)?
                }
            }
            None => self.load_entry(path)?,
        };
        // Separate roots keep the main module's identity, source positions and
        // resolution base intact. Node runs all requires before the first import.
        if !loader.require.is_empty() || !loader.import.is_empty() || loader.hooks || loader.frozen_intrinsics {
            let later = self.compiles_later();
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let mut preload = |name: &str, code: String| -> Result<()> {
                let mut source = self.sources.parse(&cwd.join(name), code.into(), None, true)?;
                source.wants_prelude = true;
                let index = self.add(None, source, Some(cwd.clone()))?;
                self.preloads.push(index);
                Ok(())
            };
            // The CommonJS cache keys the wrapper by filename. Use one parent
            // for all requires, just as Node's Module._preloadModules does.
            if !loader.require.is_empty() {
                // Node's preloads have a parent that looks in the `node_modules` from the
                // working directory up, unless that directory is gone.
                let paths = "module.id = 'internal/preload'; module.filename = null; module.paths = undefined; try { module.paths = module.constructor._nodeModulePaths(process.cwd()); } \
                             catch (error) { if (error.code !== 'ENOENT') throw error; }\n";
                let code = std::iter::once(paths.into())
                    .chain(loader.require.iter().map(|specifier| format!("require({});\n", modules::quote(specifier))))
                    .collect();
                let runtime = modules::quote(commonjs::RUNTIME_SPECIFIER);
                // `module.isPreloading`, which Node says while these load.
                let says = |now: bool| format!("import {{ setPreloading }} from {runtime};\nsetPreloading({now});\n");
                preload("[preload].mjs", says(true))?;
                preload("[preload].cjs", code)?;
                preload("[preload].mjs", says(false))?;
            }
            // The bootstrap defines it; a name of its own keeps the two wrappers apart.
            if loader.frozen_intrinsics {
                preload("[freeze].cjs", "__velaFreezeIntrinsics();\n".into())?;
            }
            if loader.hooks && later {
                let runtime = modules::quote(commonjs::RUNTIME_SPECIFIER);
                preload("[preload].mjs", format!("import {{ useLoaders }} from {runtime};\nuseLoaders();\n"))?;
            }
            // What was loaded before one may have registered hooks, which then give it.
            let mut hooked = later && (loader.hooks || !loader.require.is_empty());
            for specifier in &loader.import {
                let specifier = modules::quote(specifier);
                preload("[preload].mjs", if hooked { format!("await import({specifier});") } else { format!("import {specifier};") })?;
                hooked = later;
            }
        }
        // Node's bootstrap sets up what the prelude holds (`process`): a program that does not
        // use the prelude has nothing for it to set up.
        if loader.host_sources.contains_key(BOOTSTRAP) && self.units.iter().any(|unit| unit.source.wants_prelude) {
            self.bootstrap = Some(self.host_source(BOOTSTRAP)?);
        }
        self.link_and_compile(entry)?;
        if let Some(settings) = &self.lint_settings {
            self.diagnostics.extend(self.sources.diagnostics(settings));
        }
        Ok(())
    }

    /// What compiles the functions its modules left for later, if any did. `from_text`: whose
    /// functions can be read from the file's text alone, unless linking changed it.
    fn left(&mut self, from_text: impl Fn(&Unit) -> bool, file: Option<(String, String)>) -> Option<Box<dyn vela_ir::FunctionSource>> {
        let mut left = std::mem::take(&mut self.late);
        let kept = std::mem::take(&mut self.stubs);
        let options = self.options;
        let units: Vec<_> = std::mem::take(&mut self.units)
            .into_iter()
            .filter_map(|unit| {
                let (globals, names, late) = left.remove(&unit.id)?;
                let from_text = from_text(&unit)
                    && !unit.source.rewritten
                    && unit.dynamic.imports.is_empty()
                    && unit.dynamic.meta.is_none()
                    && unit.created_requires.is_none();
                late::LateUnit::new(unit.source, unit.symbols, globals, names, options, late, from_text)
            })
            .collect();
        (!units.is_empty() || !kept.is_empty()).then(|| Box::new(late::LateUnits { units, kept, file }) as _)
    }

    /// Whether the host compiles code as the program runs (`vela:eval`, for Node's modules).
    fn compiles_later(&self) -> bool {
        self.is_host("vela:eval") && self.loader.host_sources.contains_key(BOOTSTRAP)
    }

    /// Loads the module at `path` and, depth first, what it imports: its index.
    /// `query`: see `Unit::query`.
    fn load(&mut self, path: &Path, query: &str) -> Result<usize> {
        match self.parse_file(path, query, self.loader.preserve_symlinks)? {
            Found::Loaded(index) => Ok(index),
            Found::Parsed(key, source) => {
                let base = key.0.parent().map(Path::to_path_buf);
                self.add(Some(key), source, base)
            }
            Found::Kept(key, kept, text) => self.add_kept(Some(key), *kept, text),
        }
    }

    /// The `data:` URL that unit `index` imports.
    fn data(&mut self, index: usize, url: &str, span: Span) -> Result<Dependency> {
        let unit = &self.units[index];
        let wanted = if unit.json.contains(url) { modules::Attribute::Json } else { modules::Attribute::Implicit };
        let texts = self.loader.gates.has(packages::Gates::IMPORT_TEXT);
        let found = modules::data_module(url).filter(|&(_, needed)| texts || needed != modules::Attribute::Text);
        let refused = match &found {
            Some((_, needed)) if *needed == wanted => None,
            // `import()` of it is refused, when it runs.
            _ if unit.dynamic_only.contains(url) => return Ok(Dependency::Missing),
            Some((_, needed)) if wanted == modules::Attribute::Implicit => {
                Some(("ERR_IMPORT_ATTRIBUTE_MISSING", modules::needs_type(*needed, url), true))
            }
            Some(_) => Some(("ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE", modules::is_not_type(wanted, url), true)),
            None => match modules::data_type(url) {
                Some(mime) => {
                    Some(("ERR_UNKNOWN_MODULE_FORMAT", format!("Unknown module format: {mime} for URL {url}"), false))
                }
                None => Some(("ERR_INVALID_URL", "Invalid URL".into(), true)),
            },
        };
        if let Some((code, message, type_error)) = refused {
            let mut error = unit.source.error(Some(span), format!("{message} [{code}]"));
            error.thrown = Some(Thrown { code: Some(code), message, type_error, range: None, ..Default::default() });
            return Err(error);
        }
        let (text, kind) = found.unwrap_or_default();
        Ok(Dependency::Module(self.load_data(url, text, kind)?))
    }

    /// The module a `data:` URL holds: its code, JSON or text.
    fn load_data(&mut self, url: &str, text: String, kind: modules::Attribute) -> Result<usize> {
        let as_text = kind == modules::Attribute::Text;
        let key = (PathBuf::from(if as_text { format!("{url}{}", modules::TEXT) } else { url.into() }), String::new());
        if let Some(index) = self.by_path.get(&key).copied().or_else(|| self.link_loaded(&key)) {
            return Ok(index);
        }
        let text = match kind {
            modules::Attribute::Implicit => text,
            modules::Attribute::Json => {
                check_json(url, &text)?;
                modules::json_source(&text, url, "export default ")
            }
            modules::Attribute::Text => modules::text_module(&text),
        };
        let mut source = self.sources.parse(Path::new("<data>.mjs"), text.into(), None, true)?;
        source.synthetic = as_text;
        source.name = url.into();
        self.add(Some(key), source, None)
    }

    /// Links to the module of the running program that `key` names, if there is one.
    fn link_loaded(&mut self, key: &(PathBuf, String)) -> Option<usize> {
        let modules = self.loaded.clone()?;
        let module = modules.get(key)?;
        let first = module.register(self);
        // Each with how many of what it imports were looked at.
        let mut left = vec![(first, module, 0)];
        while let Some((index, module, next)) = left.last_mut() {
            let index = *index;
            let Some(dependency) = module.dependencies.get(*next).cloned() else {
                left.pop();
                continue;
            };
            *next += 1;
            let at = match self.by_path.get(&dependency) {
                Some(&at) => at,
                None => {
                    let Some(module) = modules.get(&dependency) else { continue };
                    let at = module.register(self);
                    left.push((at, module, 0));
                    at
                }
            };
            // By a name of its own: only the order of evaluation asks for it.
            let name = format!("{}{}", dependency.0.display(), dependency.1);
            let unit = &mut self.units[index];
            unit.requests.push((name.clone(), DUMMY_SP));
            unit.resolved.insert(name, Dependency::Module(at));
        }
        Some(first)
    }

    /// The file at `path` read and parsed, unless it is loaded already.
    fn parse_file(&mut self, path: &Path, query: &str, preserve: bool) -> Result<Found> {
        self.keeping = None;
        let io_error = |error: std::io::Error| {
            Box::new(CompileError {
                source: path.display().to_string(),
                message: error.to_string(),
                ..Default::default()
            })
        };
        let path = self.sources.files.known_as(path, preserve).map_err(io_error)?;
        let key = (path, query.to_owned());
        if let Some(index) = self.by_path.get(&key).copied().or_else(|| self.link_loaded(&key)) {
            return Ok(Found::Loaded(index));
        }
        let path = &key.0;
        if let Some(on_load) = self.loader.on_load {
            on_load(path);
        }
        if !files::may_read(path) {
            return Err(Box::new(CompileError {
                source: path.display().to_string(),
                message: format!("Error [{ACCESS_DENIED}]: {REFUSED}"),
                thrown: Some(Thrown { code: Some(ACCESS_DENIED), message: REFUSED.into(), type_error: false, range: None, ..Default::default() }),
                ..Default::default()
            }));
        }
        if query.ends_with(modules::TEXT) {
            let text = modules::text_module(&modules::decoded(&files::read(path).map_err(io_error)?));
            let mut source = self.sources.parse(&path.with_extension("mjs"), text.into(), None, true)?;
            source.name = path.display().to_string();
            source.synthetic = true;
            return Ok(Found::Parsed(key, source));
        }
        let extension = path.extension().and_then(|extension| extension.to_str());
        // Without an extension its first bytes say so, but for a main file that is CommonJS.
        let may_be = extension.is_none() && !(self.entering && !matches!(self.sources.files.kind(path), modules::Kind::Module));
        if self.loads_wasm() && (extension == Some("wasm") || may_be) {
            let bytes = files::read(path).map_err(io_error)?;
            if extension.is_some() || wasm::is_wasm(&bytes) {
                let name = path.display().to_string();
                let text = match query.strip_suffix(wasm::SOURCE) {
                    Some(query) => wasm::source_module(&name, &modules::module_url(path, query)),
                    None => wasm::module(&bytes, &name, &modules::module_url(path, query)),
                };
                let mut source = self.sources.parse(&path.with_extension("mjs"), text.into(), None, true)?;
                source.name = name;
                source.synthetic = true;
                return Ok(Found::Parsed(key, source));
            }
        }
        let content = if path.extension().is_some_and(|extension| extension == "node") {
            modules::addon_module(&path.display().to_string(), self.target.node_number())
        } else {
            crate::files::read_to_string(path).map_err(io_error)?
        };
        let heard = |settings: &LintConfig| !settings.silent() || content.contains("vela:") || !self.target.gated_globals().is_empty();
        let lint = self.lint_settings.as_ref().is_some_and(heard).then_some(self.target);
        let content = Arc::from(content);
        if lint.is_none()
            && let Some(kept) = self.find_kept(&key, &content)
        {
            return Ok(Found::Kept(key, kept, content));
        }
        // JSON with a query is read anew, for a module that `require` does not share.
        if !query.is_empty() && path.extension().is_some_and(|extension| extension == "json") {
            let name = path.display().to_string();
            let text = modules::json_source(&content, &name, "export default ");
            let mut source = self.sources.parse(&path.with_extension("mjs"), text.into(), None, true)?;
            source.name = name;
            return Ok(Found::Parsed(key, source));
        }
        let source = self.sources.parse(path, content, lint, true)?;
        Ok(Found::Parsed(key, source))
    }

    /// The code kept of the file `key`, with text `text`; if there is none, sees to it that
    /// what it compiles to is.
    fn find_kept(&mut self, key: &(PathBuf, String), text: &Arc<str>) -> Option<Box<apart::Kept>> {
        use lint::repl::cache::{Form, Key};
        // Functions that wait are not kept with their module.
        self.code.as_ref().filter(|_| !self.wait)?;
        let (path, query) = key;
        if !matches!(path.extension().and_then(|extension| extension.to_str()), Some("js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx") | None) {
            return None;
        }
        let kind = self.sources.files.kind(path);
        let around = self.sources.around(path, kind, self.target);
        let key = |form| Key { form, path: path.display().to_string(), query: query.clone() };
        // As a CommonJS file the main one can be Node's loader's to look up.
        let by_loader = self.entering && self.loads_entry(path, text.len());
        let forms = match kind {
            modules::Kind::Module => &[Form::Esm][..],
            modules::Kind::CommonJs if by_loader => &[],
            modules::Kind::CommonJs => &[Form::LinkedCommonJs],
            modules::Kind::Detect if by_loader => &[Form::Esm],
            modules::Kind::Detect => &[Form::LinkedCommonJs, Form::Esm],
        };
        let found = forms.iter().find_map(|&form| self.kept(&key(form), text, around));
        if found.is_none() {
            self.keeping = Some((key(Form::Esm), around));
        }
        found
    }

    fn kept(&mut self, key: &lint::repl::cache::Key, text: &str, around: u64) -> Option<Box<apart::Kept>> {
        let first_global = self.first_global()?;
        let code = self.code.as_ref().filter(|_| !self.fresh)?;
        let found = code.module(key, text.strip_prefix('\u{feff}').unwrap_or(text), around, first_global)?;
        self.used_kept = true;
        Some(Box::new(found))
    }

    /// The first global that is not the prelude's or the library's.
    fn first_global(&self) -> Option<u32> {
        self.library.map(|library| library.next_global).or_else(|| Some(Prelude::shared().ok()?.next_global))
    }

    /// Keeps what the lints found in `source`, a module in `base`.
    fn report_lints(&mut self, source: &mut Source, base: Option<&Path>) {
        let (Some(found), Some(settings)) = (source.lints.take(), &self.lint_settings) else {
            return;
        };
        let (mut layers, problems) = lint::project_layers(base.unwrap_or(Path::new(".")), self.sources.config(source.file), &self.sources.map);
        layers.push(lint::Layer::settings(settings));
        self.diagnostics.extend(problems);
        self.diagnostics.extend(lint::resolve(found, &layers, &source.name, &source.text, source.file.start));
    }

    /// The entry. A large CommonJS file is run by Node's loader, as `require` of it is, so
    /// its functions compile when they are called; here it is checked.
    fn load_entry(&mut self, path: &Path) -> Result<usize> {
        // Node's main script: an extensionless path loads `path.js`, and a directory
        // loads its `index`. `process.argv[1]` stays the path the caller gave.
        let resolved = packages::resolve_main(path);
        let path = resolved.as_path();
        if let Some(index) = self.load_after_preloads(path)? {
            return Ok(index);
        }
        if let Some((path, base)) = self.checked_entry(path) {
            return self.load_by_loader(&path, base);
        }
        self.entering = true;
        let index_or_source = self.parse_file(path, "", self.loader.preserve_symlinks_main);
        self.entering = false;
        let (path, mut source) = match index_or_source? {
            Found::Loaded(index) => return Ok(index),
            Found::Kept(key, kept, text) => return self.add_kept(Some(key), *kept, text),
            Found::Parsed((path, _), source) => (path, source),
        };
        let base = path.parent().map(Path::to_path_buf);
        if !source.commonjs || !self.loads_entry(&path, source.text.len()) {
            return self.add(Some((path, String::new())), source, base);
        }
        self.report_lints(&mut source, base.as_deref());
        self.load_by_loader(&path, base)
    }

    /// Whether something is loaded before the entry, which may register hooks.
    fn runs_after_preloads(&self) -> bool {
        let loader = self.loader;
        (!loader.require.is_empty() || !loader.import.is_empty() || loader.hooks)
            && self.target.node == target::Target::default().node
            && self.compiles_later()
    }

    /// The same for the ES module `content` (`--eval`), whose imports such hooks are asked for.
    fn evaluate_after_preloads(&mut self, path: &Path, content: &str, base: Option<PathBuf>) -> Result<usize> {
        let typescript = path.extension().is_some_and(|extension| extension == "mts");
        let text = format!(
            "import {{ runEvaluated }} from {};\nawait runEvaluated({}, {}, {typescript});\n",
            modules::quote(commonjs::RUNTIME_SPECIFIER),
            modules::quote(&modules::module_url(path, "")),
            modules::quote(content),
        );
        self.add_main(path, text, base)
    }

    /// With `--require` or `--import`, the entry is loaded once those ran, as in Node: they may
    /// register hooks, which then give it.
    fn load_after_preloads(&mut self, path: &Path) -> Result<Option<usize>> {
        let loader = self.loader;
        if loader.preserve_symlinks_main || !self.runs_after_preloads() {
            return Ok(None);
        }
        // One that is not there may be what a hook gives a module for.
        let (path, exists) = match self.sources.files.known_as(path, false) {
            Ok(path) => (path, true),
            Err(_) => (std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()), false),
        };
        let base = path.parent().map(Path::to_path_buf);
        if !self.lint_settings.as_ref().is_none_or(LintConfig::silent)
            && let Ok(Found::Parsed(_, mut source)) = self.parse_file(&path, "", false)
        {
            self.report_lints(&mut source, base.as_deref());
        }
        self.keeping = None;
        let imported = !loader.import.is_empty() || loader.hooks || exists && self.sources.files.kind(&path) == modules::Kind::Module;
        let text = format!(
            "import {{ runMain }} from {};\nconst running = runMain({}, {imported}, {});\nif (running !== undefined) await running;\n",
            modules::quote(commonjs::RUNTIME_SPECIFIER),
            modules::quote(&path.display().to_string()),
            loader.import.is_empty(),
        );
        self.add_main(&path, text, base).map(Some)
    }

    /// Whether Node's loader runs the entry, a CommonJS file.
    fn loads_entry(&self, path: &Path, length: usize) -> bool {
        length >= LOADED_ENTRY
            && path.extension().is_none_or(|extension| extension == "js" || extension == "cjs")
            && !self.loader.preserve_symlinks_main
            && self.target.node == target::Target::default().node
            && self.compiles_later()
    }

    /// The entry's file and directory when Node's loader runs it and its code is kept: it
    /// was checked then.
    fn checked_entry(&self, path: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
        let code = self.code.as_ref().filter(|_| !self.fresh)?;
        if !self.lint_settings.as_ref().is_none_or(LintConfig::silent) || !self.target.gated_globals().is_empty() {
            return None;
        }
        let path = self.sources.files.known_as(path, false).ok()?;
        if !self.loads_entry(&path, files::length(&path).ok()?) || self.sources.files.kind(&path) == modules::Kind::Module {
            return None;
        }
        let text = crate::files::read_to_string(&path).ok()?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let known = !text.contains("vela:") && code.has(&path, text);
        known.then(|| (path.clone(), path.parent().map(Path::to_path_buf)))
    }

    /// The module that has Node's loader run `path`, the entry.
    fn load_by_loader(&mut self, path: &Path, base: Option<PathBuf>) -> Result<usize> {
        self.keeping = None;
        let text = format!(
            "import {{ Module }} from {};\nModule._load({}, null, true);\n",
            modules::quote(commonjs::RUNTIME_SPECIFIER),
            modules::quote(&path.display().to_string()),
        );
        self.add_main(path, text, base)
    }

    /// The entry in place of the file at `path`: code of Vela's that has it run.
    fn add_main(&mut self, path: &Path, text: String, base: Option<PathBuf>) -> Result<usize> {
        let mut main = self.sources.parse(&path.with_extension("mjs"), text.into(), None, true)?;
        // No frame of its own in traces.
        main.name = "vela:main".into();
        main.wants_prelude = true;
        self.entry_commonjs = true;
        self.add(None, main, base)
    }

    /// Declares `source` as a module (keyed by `key` when it is a file, see `by_path`) and
    /// loads its dependencies. A dependency already loading (a cycle) is linked like any other.
    fn add(&mut self, key: Option<(PathBuf, String)>, mut source: Source, base: Option<PathBuf>) -> Result<usize> {
        self.report_lints(&mut source, base.as_deref());
        let id = format!("{}{}", self.id_prefix, self.next_module);
        self.next_module += 1;
        if key.is_some() {
            constant::leave_out_by_options(&mut source, self.loader, &self.sources.files);
        }
        let made = self.made_ahead(&mut source, &id);
        let dynamic = if source.dynamic {
            modules::dynamic_imports(&mut source.body)
        } else {
            modules::Dynamic::default()
        };
        if let Some(span) = dynamic.meta
            && source.commonjs
        {
            return Err(source.error(Some(span), "SyntaxError: Cannot use 'import.meta' outside a module"));
        }
        if !self.loader.gates.has(packages::Gates::DEFER) {
            source.refuse_defer(&dynamic)?;
        }
        if !dynamic.imports.is_empty() || dynamic.meta.is_some() {
            source.wants_prelude = true;
        }
        // A built-in source `require`s as Node's internal modules do.
        let host_requires = if self.adding_host.is_some() {
            modules::host_requires(&mut source.body)
        } else {
            Vec::new()
        };
        if !host_requires.is_empty() {
            source.wants_prelude = true;
        }
        let created = if source.commonjs || self.adding_host.is_some() {
            None
        } else {
            modules::created_requires(&mut source.body)
        };
        if created.is_some() {
            source.wants_prelude = true;
        }
        let mut unit = self.declare(source, id)?;
        if let Some(created) = created {
            for (specifier, span) in &created.requires {
                if !unit.requests.iter().any(|(known, _)| known == specifier) {
                    unit.requests.push((specifier.clone(), *span));
                    unit.lazy.insert(specifier.clone());
                }
            }
            import_commonjs_runtime(&mut unit);
            unit.created_requires = Some(created.requires.into_iter().map(|(specifier, _)| specifier).collect());
        }
        unit.made = made;
        // Whether `import defer` is allowed is not in the text.
        let defers = !dynamic.defers.is_empty() || unit.requests.iter().any(|(specifier, _)| specifier.ends_with(modules::DEFER));
        if let Some((mut key, around)) = self.keeping.take()
            && !unit.source.json
            && !defers
        {
            if unit.commonjs.is_some() {
                key.form = lint::repl::cache::Form::LinkedCommonJs;
            }
            let declared = Box::new(apart::Declared::of(&unit, &dynamic, &self.var_slots));
            unit.apart = Some(apart::Apart::Keep { key, around, items: unit.source.body.len(), declared });
        }
        self.add_declared(key, unit, dynamic, host_requires, base)
    }

    /// [Compiler::add] of a module whose code is kept.
    fn add_kept(&mut self, key: Option<(PathBuf, String)>, kept: apart::Kept, text: Arc<str>) -> Result<usize> {
        let path = key.as_ref().map(|(path, _)| path.clone()).unwrap_or_default();
        let base = path.parent().map(Path::to_path_buf);
        self.add_kept_as(key, kept, &path, text, base)
    }

    fn add_kept_as(
        &mut self,
        key: Option<(PathBuf, String)>,
        kept: apart::Kept,
        path: &Path,
        text: Arc<str>,
        base: Option<PathBuf>,
    ) -> Result<usize> {
        let id = format!("{}{}", self.id_prefix, self.next_module);
        self.next_module += 1;
        // Its `tsconfig.json` says where some of its imports are.
        let file = if kept.declared.typescript() {
            FileId { start: self.sources.add(path, text.clone(), true).start_pos }
        } else {
            FileId::default()
        };
        let (mut unit, dynamic) = kept.declared.unit(id, path, text, file, &mut self.next_global, &mut self.var_slots);
        unit.apart = Some(apart::Apart::Kept(Box::new(kept)));
        self.add_declared(key, unit, dynamic, Vec::new(), base)
    }

    /// The part of [Compiler::add] that depends on other files.
    fn add_declared(
        &mut self,
        key: Option<(PathBuf, String)>,
        mut unit: Unit,
        dynamic: modules::Dynamic,
        host_requires: Vec<(String, Span)>,
        base: Option<PathBuf>,
    ) -> Result<usize> {
        for (specifier, span) in &host_requires {
            if !unit.requests.iter().any(|(known, _)| known == specifier) {
                unit.requests.push((specifier.clone(), *span));
                unit.lazy.insert(specifier.clone());
            }
        }
        let asks = self.asks.or(unit.source.origin.imports);
        unit.host_requires = host_requires.into_iter().map(|(specifier, _)| specifier).collect();
        for (specifier, span) in &dynamic.imports {
            if asks.is_none()
                && let Some(specifier) = specifier
                && !unit.requests.iter().any(|(known, _)| known == specifier)
            {
                unit.requests.push((specifier.clone(), *span));
                unit.lazy.insert(specifier.clone());
                unit.dynamic_only.insert(specifier.clone());
            }
        }
        if let Some(base) = base.as_ref().filter(|_| asks.is_none()) {
            for (&at, parts) in &dynamic.patterns {
                let candidates = modules::pattern_files(base, parts);
                for specifier in &candidates {
                    if !unit.requests.iter().any(|(known, _)| known == specifier) {
                        unit.requests.push((specifier.clone(), dynamic.imports[at].1));
                        unit.lazy.insert(specifier.clone());
                        unit.dynamic_only.insert(specifier.clone());
                    }
                }
                unit.dynamic_candidates.insert(at, candidates);
            }
        }
        // One module asks for one file both ways: the second is looked at when it runs.
        let json = dynamic.json.iter().filter(|specifier| unit.dynamic_only.contains(*specifier));
        unit.json.extend(json.map(|specifier| specifier.strip_suffix(modules::DEFER).unwrap_or(specifier).to_owned()));
        self.deferrable |= !unit.dynamic_only.is_empty();
        unit.dynamic = dynamic;
        unit.base = base;
        unit.host = self.adding_host.take();
        unit.hooked = self.adding_hooked.take();
        let index = self.units.len();
        if let Some(key) = key {
            (unit.path, unit.query) = (Some(key.0.clone()), key.1.clone());
            self.by_path.insert(key, index);
        }
        // Before its imports, which can come back to it (a cycle among host sources).
        if let Some(name) = &unit.host {
            self.by_host.insert(name.clone(), index);
        }
        let requests = unit.requests.clone().into_iter();
        let host = unit.host.is_some();
        self.units.push(unit);
        // What a file imports is loaded by the loop that loads its importer: imports can be as
        // deep as there are files.
        let under = self.loading.len();
        self.loading.push((index, requests));
        if host || under == 0 {
            let loaded = self.load_requests(under);
            self.loading.truncate(under);
            loaded?;
        }
        Ok(index)
    }

    /// Loads what the modules of `loading` from `under` on still ask for, depth first.
    fn load_requests(&mut self, under: usize) -> Result<()> {
        while self.loading.len() > under
            && let Some((index, requests)) = self.loading.last_mut()
        {
            let index = *index;
            let Some((specifier, span)) = requests.next() else {
                self.loading.pop();
                continue;
            };
            let defers = self.defers && !(self.imports && index == 0);
            let dependency = self.dependency(index, &specifier, span, defers)?;
            self.units[index].resolved.insert(specifier, dependency);
        }
        Ok(())
    }

    /// What `specifier` in unit `index` is, loaded. `defers`: see `Compiler::defers`.
    fn dependency(&mut self, index: usize, specifier: &str, span: Span, defers: bool) -> Result<Dependency> {
        if let Some(asked) = specifier.strip_suffix(modules::DEFER) {
            // The same file can be asked for by an `import()` too.
            let defers = defers && self.units[index].dynamic_only.contains(specifier);
            return Ok(match self.dependency(index, asked, span, defers)? {
                Dependency::Module(module) => Dependency::Module(self.deferred(module)),
                other => other,
            });
        }
        let specifier = specifier.to_owned();
        let relative = modules::is_relative(&specifier);
        Ok(if defers
            && self.units[index].dynamic_only.contains(&specifier)
            // Its namespace is the one the imports of `synced_builtins` have.
            && !(self.units[index].source.text.contains(SYNCS_BUILTINS) && self.loader.is_builtin(&specifier))
        {
            Dependency::Missing
        } else if let Some(specifier) = specifier.strip_suffix(wasm::SOURCE) {
            self.source_phase(index, specifier, span)?
        } else if specifier == commonjs::RUNTIME_SPECIFIER {
            Dependency::Module(self.commonjs_runtime()?)
        } else if let Some(dependency) = self.hooked_dependency(index, &specifier)? {
            dependency
        } else if let Some(specifier) = specifier.strip_suffix(modules::TEXT) {
            self.text(index, specifier, span)?
        } else if self.units[index].host.as_ref() == Some(&specifier) {
            if self.host_needs_prelude(&specifier) {
                self.units[index].source.wants_prelude = true;
            }
            Dependency::Host(specifier.clone())
        } else if let Some(name) = self.builtin_source(index, &specifier) {
            let facade = self.builtin_facade(index, &specifier, &name)?;
            // What `require` gives is the built-in itself, and an `import()` beside it has
            // the facade ([Compiler::dynamic_callee]).
            if facade.is_none()
                && let Some(facade) = self.facade_of(&name)
                && self.units[index].dynamic.imports.iter().any(|(asked, _)| asked.as_deref() == Some(&*specifier))
            {
                self.host_source(&facade)?;
            }
            Dependency::Module(self.host_source(&facade.unwrap_or(name))?)
        } else if self.loader.host_sources.contains_key(&specifier)
            && !self.loader.withholds(&specifier)
            && (!(specifier.starts_with("node:internal/") || specifier.starts_with("vela:node/"))
                || self.units[index].host.is_some()
                || self.units[index].source.synthetic)
        {
            Dependency::Module(self.host_source(&specifier)?)
        } else if let Some(name) = specifier.strip_prefix("node:")
            && !self.loader.has_builtin(name)
            && !self.is_host(&specifier)
        {
            // Not a name Node has (`node:nope`), or one only its own modules may ask
            // for (`node:internal/...`).
            let unit = &self.units[index];
            if !unit.lazy.contains(&specifier) {
                let message = format!("No such built-in module: {specifier} [ERR_UNKNOWN_BUILTIN_MODULE]");
                return Err(unit.source.error(Some(span), message));
            }
            Dependency::Failed {
                code: "ERR_UNKNOWN_BUILTIN_MODULE",
                // Its class makes the message of the name.
                message: specifier.clone(),
                type_error: false,
            }
        } else if specifier.starts_with("data:") {
            self.data(index, &specifier, span)?
        } else if relative {
            let unit = &self.units[index];
            let from = unit.path.as_ref().map(|path| path.display().to_string());
            if let Some(from) = from.filter(|from| from.starts_with("data:") && !specifier.starts_with("file:")) {
                let message = format!("Failed to resolve module specifier \"{specifier}\" from \"{from}\": Invalid relative URL or base scheme is not hierarchical.");
                let mut error = unit.source.error(Some(span), format!("{message} [ERR_UNSUPPORTED_RESOLVE_REQUEST]"));
                error.thrown = Some(Thrown { code: Some("ERR_UNSUPPORTED_RESOLVE_REQUEST"), message, type_error: true, range: None, ..Default::default() });
                return Err(error);
            }
            // A `file:` URL needs no folder to start from.
            let root = specifier.starts_with("file:").then(|| PathBuf::from("/"));
            let Some(base) = unit.base.clone().or(root) else {
                return Err(unit.source.error(Some(span), "relative imports require compile_file"));
            };
            let mut problem = None;
            let mut import = |guesses| modules::resolve_import(&base, &specifier, guesses).map_err(|why| problem = Some(why)).ok();
            let found = if unit.dynamic_only.contains(&specifier) {
                import(modules::guesses_extensions(unit.path.as_deref()))
            } else if unit.lazy.contains(&specifier) {
                packages::relative_require(&self.sources.files, &base, &specifier).map(|found| (found, String::new()))
            } else {
                import(true)
            };
            match found {
                Some((modules::Found::Code(path), query)) => self.load_found(index, &specifier, span, &path, &query)?,
                Some((modules::Found::Types(path), _)) => Dependency::Types(path),
                Some((modules::Found::Builtin(name), _)) => Dependency::Host(name),
                // `require` of what is not there: `MODULE_NOT_FOUND` when it runs.
                None if unit.lazy.contains(&specifier) => Dependency::Missing,
                None => {
                    let mut error = unit.source.error(Some(span), format!("cannot find module '{specifier}'"));
                    if let Some(problem) = problem {
                        let parent = unit.path.as_deref().unwrap_or(&base);
                        let problem = packages::hinted(problem, &self.sources.files, &specifier, &base, parent, self.loader);
                        error.thrown = Thrown::of(&problem, unit.path.as_deref());
                        error.help = problem.help.or(error.help);
                    }
                    return Err(error);
                }
            }
        } else if self.loader.is_builtin(&specifier) || self.units[index].base.is_none() {
            if self.host_needs_prelude(&specifier) {
                self.units[index].source.wants_prelude = true;
            }
            // A program without a file has no packages: only what the host registered.
            if self.units[index].base.is_none()
                && self.loader.hosts.is_some()
                && !self.is_host(&specifier)
                && !self.loader.is_builtin(&specifier)
                && !self.units[index].lazy.contains(&specifier)
                // A built-in's binding may be one this host leaves out.
                && !(self.units[index].host.is_some() && specifier.starts_with("vela:"))
            {
                let unit = &self.units[index];
                return Err(unit.source.error(Some(span), format!("cannot find module '{specifier}'")));
            }
            Dependency::Host(specifier.clone())
        } else {
            self.package(index, &specifier, span)?
        })
    }

    /// The module that has the deferred namespace of module `target`, one for all who ask. It has
    /// no code. Before it runs what of `target`'s graph awaits, and nothing else of it.
    fn deferred(&mut self, target: usize) -> usize {
        let unit = &self.units[target];
        let path = unit.path.clone().unwrap_or_else(|| unit.host.as_ref().unwrap_or(&unit.source.name).into());
        let key = (path, format!("{}{}", unit.query, modules::DEFER));
        if let Some(index) = self.by_path.get(&key).copied().or_else(|| self.link_loaded(&key)) {
            return index;
        }
        let source = Source { name: self.units[target].source.name.clone(), wants_prelude: true, synthetic: true, ..Source::default() };
        let id = format!("{}{}", self.id_prefix, self.next_module);
        self.next_module += 1;
        let index = self.units.len();
        let (path, query) = (Some(key.0.clone()), key.1.clone());
        self.units.push(Unit { id, source, path, query, defers: Some(target), ..Unit::default() });
        self.by_path.insert(key, index);
        index
    }

    /// What runs before module `from` is deferred: those that await at their top level of what it
    /// imports, itself too (GatherAsynchronousTransitiveDependencies). A built-in is not deferred:
    /// Node has run it by then.
    fn awaiting_under(&self, from: usize) -> Vec<usize> {
        fn gather(units: &[Unit], index: usize, seen: &mut HashSet<usize>, found: &mut Vec<usize>) {
            let unit = &units[index];
            if !seen.insert(index) || unit.host.is_some() || unit.commonjs.is_some() {
                return;
            }
            if unit.source.top_level_await {
                return found.push(index);
            }
            for dependency in unit.defers.into_iter().chain(unit.dependencies()) {
                gather(units, dependency, seen, found);
            }
        }
        if self.units[from].host.is_some() {
            return vec![from];
        }
        let mut found = Vec::new();
        gather(&self.units, from, &mut HashSet::default(), &mut found);
        found
    }

    /// The host's source for Node built-in `specifier` (`fs` and `node:fs` are one
    /// module, `node:fs`) when it gave one. Node's internal modules (`node:internal/...`)
    /// are there only for the built-ins themselves, as in Node. A host module the embedder
    /// registered under the bare name (`rt.module("events")`) is theirs: it wins over
    /// Node's for `events`, never for `node:events`.
    fn builtin_source(&self, index: usize, specifier: &str) -> Option<String> {
        let internal = self.loader.expose_internals && specifier.starts_with("internal/");
        if (!internal && !self.loader.is_builtin(specifier))
            || self.loader.withholds(specifier)
            || (!specifier.starts_with("node:") && self.is_host(specifier))
        {
            return None;
        }
        let name = format!("node:{}", specifier.strip_prefix("node:").unwrap_or(specifier));
        if name.starts_with("node:internal/") && self.units[index].host.is_none() && !self.loader.expose_internals {
            return None;
        }
        self.loader.host_sources.contains_key(&name).then_some(name)
    }

    /// The facade of built-in `name`, when it has one: that of `node:vm` is for a flag.
    fn facade_of(&self, name: &str) -> Option<String> {
        let facade = name.replacen("node:", FACADE, 1);
        let has = self.loader.host_sources.contains_key(&facade) && (name != "node:vm" || self.loader.gates.has(packages::Gates::VM_MODULES));
        has.then_some(facade)
    }

    /// Node gives an ES module every member of a built-in by name. Those the built-in
    /// loads only when asked for (`util.aborted`) are exports of a facade beside it: used
    /// for an ES module that asks for one of them, or for the namespace.
    fn builtin_facade(&mut self, index: usize, specifier: &str, name: &str) -> Result<Option<String>> {
        let Some(facade) = self.facade_of(name) else { return Ok(None) };
        let unit = &self.units[index];
        if unit.host.is_some() || unit.lazy.contains(specifier) && !unit.dynamic_only.contains(specifier) {
            return Ok(None);
        }
        let mut wanted = Vec::new();
        let mut every = unit.dynamic_only.contains(specifier) || unit.stars.iter().any(|star| star == specifier);
        for import in unit.imports.values().filter(|import| import.specifier == specifier) {
            match &import.kind {
                ImportKind::Name(name) => wanted.push(name.clone()),
                ImportKind::Namespace => every = true,
            }
        }
        for (export, _) in unit.exports.values() {
            match export {
                Export::From { specifier: from, name } if from == specifier => wanted.push(name.clone()),
                Export::Namespace(from) if from == specifier => every = true,
                _ => {}
            }
        }
        if !every {
            let builtin = self.host_source(name)?;
            let names = self.export_names(builtin);
            every = wanted.iter().any(|name| !names.contains(name));
        }
        Ok(every.then_some(facade))
    }

    /// In a program that calls `module.syncBuiltinESMExports`, what its modules import from the
    /// built-ins changes with it: they get a module between whose exports are its variables.
    fn synced_builtins(&mut self) -> Result<()> {
        let own = |unit: &Unit| unit.host.is_none() && unit.library.is_none() && !unit.loaded;
        let calls = |unit: &Unit| {
            unit.requests.iter().any(|(specifier, _)| matches!(&**specifier, "module" | "node:module")) && unit.source.text.contains(SYNCS_BUILTINS)
        };
        if !self.loader.host_sources.contains_key(BUILTIN_EXPORTS) || !self.units.iter().any(|unit| own(unit) && calls(unit)) {
            return Ok(());
        }
        for index in 0..self.units.len() {
            if !own(&self.units[index]) {
                continue;
            }
            let unit = &self.units[index];
            let mut found: Vec<(String, usize)> = (unit.resolved.iter())
                .filter(|(specifier, _)| !unit.lazy.contains(*specifier) || unit.dynamic_only.contains(*specifier))
                .filter_map(|(specifier, dependency)| match dependency {
                    Dependency::Module(dependency) if self.units[*dependency].is_public_builtin() => Some((specifier.clone(), *dependency)),
                    _ => None,
                })
                .collect();
            found.sort_unstable();
            for (specifier, builtin) in found {
                let synced = self.synced_builtin(builtin)?;
                self.units[index].resolved.insert(specifier, Dependency::Module(synced));
            }
        }
        Ok(())
    }

    /// The module between for the built-in, or the facade, that unit `builtin` is.
    fn synced_builtin(&mut self, builtin: usize) -> Result<usize> {
        let url = builtin_url(self.units[builtin].host.as_deref().unwrap_or_default());
        let name = url.replacen("node:", SYNCED, 1);
        if let Some(&index) = self.by_host.get(&name) {
            return Ok(index);
        }
        let facade = url.replacen("node:", FACADE, 1);
        let every = if self.loader.host_sources.contains_key(&facade) { self.host_source(&facade)? } else { builtin };
        let mut names = self.export_names(every);
        names.retain(|name| name != modules::DEFAULT && name != MODULE_EXPORTS);
        names.sort_unstable();
        names.dedup();
        let mut text = format!(
            "import builtin from {};\nimport {{ getOwn, keepSynced }} from {};\nexport {{ builtin as default, builtin as 'module.exports' }};\n",
            modules::quote(&url),
            modules::quote(BUILTIN_EXPORTS),
        );
        let mut update = String::new();
        for (at, name) in names.iter().enumerate() {
            let name = modules::quote(name);
            text.push_str(&format!("let $${at};\nexport {{ $${at} as {name} }};\n"));
            update.push_str(&format!("$${at} = getOwn(builtin, {name});\n"));
        }
        text.push_str(&format!("keepSynced(() => {{\n{update}}});\n"));
        let source = self.sources.parse_as(Shape::Host, Path::new(&format!("host:{name}.ts")), text.into(), None, true)?;
        self.adding_host = Some(name.clone());
        let index = self.add(None, source, None)?;
        self.by_host.insert(name, index);
        Ok(index)
    }

    /// Whether host module `name` may need the prelude (async functions settle its
    /// promises; typed arrays are its classes): an importer loads it.
    fn host_needs_prelude(&self, name: &str) -> bool {
        self.loader.prelude_hosts.as_ref().is_none_or(|hosts| hosts.contains(name))
    }

    /// A unit for [Library] module `unit`, and for the library modules it imports.
    fn library_unit(&mut self, unit: &'static LibraryUnit) -> Result<usize> {
        let index = self.units.len();
        let source = Source {
            name: format!("host:{}.ts", unit.name),
            wants_prelude: unit.prelude,
            ..Source::default()
        };
        self.units.push(Unit {
            id: unit.id.clone(),
            source,
            host: Some(unit.name.clone()),
            namespace: Some(Global {
                slot: unit.namespace,
                mutable: false,
            }),
            library: Some(unit),
            ..Unit::default()
        });
        // Before its imports, which can come back to it.
        self.by_host.insert(unit.name.clone(), index);
        for dep in &unit.deps {
            let dependency = self.host_source(dep)?;
            let unit = &mut self.units[index];
            unit.requests.push((dep.clone(), DUMMY_SP));
            unit.resolved.insert(dep.clone(), Dependency::Module(dependency));
        }
        Ok(index)
    }

    /// The library's globals (`var`s, evaluation flags) start out `undefined` in a
    /// program that uses one of its modules.
    fn use_library(&mut self) {
        if !self.library_used
            && let Some(library) = self.library
        {
            self.library_used = true;
            self.var_slots.extend(&library.var_slots);
        }
    }

    /// The unit of host module `name`, compiled from the source the host gave for it.
    fn host_source(&mut self, name: &str) -> Result<usize> {
        if let Some(&index) = self.by_host.get(name) {
            return Ok(index);
        }
        if let Some(library) = self.library
            && let Some(unit) = library.units.iter().find(|unit| unit.name == name)
        {
            return self.library_unit(unit);
        }
        let content = Arc::from(&*self.loader.host_sources[name].0);
        // TypeScript, with JSX where its name says so.
        let extension = if name.ends_with(".tsx") { "" } else { ".ts" };
        let source = self.sources.parse_as(Shape::Host, Path::new(&format!("host:{name}{extension}")), content, None, true)?;
        self.adding_host = Some(name.to_string());
        let index = self.add(None, source, None)?;
        self.by_host.insert(name.to_string(), index);
        Ok(index)
    }

    /// Bare `specifier` in unit `index`: a package in `node_modules` (or `#name`), as
    /// Node resolves it for `import` or, when the unit only `require`s it, `require`.
    /// A name no package has is a host module, for `import`; for `require`,
    /// `MODULE_NOT_FOUND` when it runs.
    fn package(&mut self, index: usize, specifier: &str, span: Span) -> Result<Dependency> {
        let unit = &self.units[index];
        let lazy = unit.lazy.contains(specifier);
        let mode = if lazy && !unit.dynamic_only.contains(specifier) { packages::Mode::Require } else { packages::Mode::Import };
        let base = unit.base.clone().unwrap_or_default();
        let parent = unit.path.clone().unwrap_or_default();
        let found = self.sources.resolve(unit, specifier, mode, self.loader, self.target.require_module());
        if packages::has_notices() {
            // `process` is who warns.
            self.units[index].source.wants_prelude = true;
        }
        let unit = &self.units[index];
        match found {
            Ok(Some((modules::Found::Code(path), query))) => self.load_found(index, specifier, span, &path, &query),
            Ok(Some((modules::Found::Types(path), _))) => Ok(Dependency::Types(path)),
            Ok(Some((modules::Found::Builtin(builtin), _))) => match self.builtin_source(index, &builtin) {
                Some(name) => {
                    let name = self.builtin_facade(index, specifier, &name)?.unwrap_or(name);
                    Ok(Dependency::Module(self.host_source(&name)?))
                }
                None => Ok(Dependency::Host(builtin)),
            },
            Ok(None) if lazy && !self.is_host(specifier) => Ok(Dependency::Missing),
            Ok(None) if self.loader.hosts.as_ref().is_some_and(|hosts| !hosts.iter().any(|host| host == specifier)) => {
                let name = packages::package_name(specifier);
                let mut error = unit.source.error(
                    Some(span),
                    format!("Cannot find package '{name}' imported from {} [ERR_MODULE_NOT_FOUND]", parent.display()),
                );
                error.help = Some(format!(
                    "no `node_modules/{name}` in {} or a directory above it, and no host module '{specifier}': install it (`npm install {name}`)",
                    base.display()
                ));
                let problem = packages::Problem::new("ERR_MODULE_NOT_FOUND", format!("Cannot find package '{name}'"));
                let problem = packages::hinted(problem, &self.sources.files, specifier, &base, &parent, self.loader);
                error.thrown = Thrown::of(&problem, Some(&parent));
                error.help = problem.help.or(error.help);
                Err(error)
            }
            Ok(None) => {
                if self.host_needs_prelude(specifier) {
                    self.units[index].source.wants_prelude = true;
                }
                Ok(Dependency::Host(specifier.to_string()))
            }
            // The library makes the error, with its cause, when it runs.
            Err(problem) if lazy && problem.code == INVALID_PACKAGE_MAP => Ok(Dependency::Missing),
            Err(problem) if lazy => {
                let problem = packages::hinted(problem, &self.sources.files, specifier, &base, &parent, self.loader);
                Ok(Dependency::Failed { code: problem.code, message: problem.full_text(mode, &parent), type_error: problem.type_error })
            }
            Err(problem) => {
                let problem = packages::hinted(problem, &self.sources.files, specifier, &base, &parent, self.loader);
                let mut error = unit
                    .source
                    .error(Some(span), format!("{} [{}]", problem.text(mode, &parent), problem.code));
                error.thrown = Thrown::of(&problem, Some(&parent));
                if problem.help.is_some() {
                    error.help = problem.help;
                }
                Err(error)
            }
        }
    }

    /// A file a specifier in unit `index` resolved to, loaded.
    fn load_found(&mut self, index: usize, specifier: &str, span: Span, path: &Path, query: &str) -> Result<Dependency> {
        let unit = &self.units[index];
        let lazy = unit.lazy.contains(specifier);
        let wants_json = unit.json.contains(specifier);
        let extension = path.extension().and_then(|extension| extension.to_str());
        // It may be granted by nobody and yet be in a `try`: `require` and `import()` look for it when
        // they run, and are refused then. By then the program may have dropped what allows an
        // `import()` now; the one of `import("url")` is running.
        if lazy && files::guarded() {
            let later = unit.dynamic_only.contains(specifier) && !(self.imports && index == 0);
            if later || !self.sources.files.known_as(path, false).is_ok_and(|path| files::may_read(&path)) {
                return Ok(Dependency::Missing);
            }
        }
        // `import()` of it is refused, when it runs.
        if unit.dynamic_only.contains(specifier) && wants_json != (extension == Some("json")) {
            return Ok(Dependency::Missing);
        }
        match extension {
            // The module `require` makes of it too, so both see one object; a file that
            // is not JSON is an error before anything runs, as in Node.
            Some("json") if wants_json => {
                check_json(&path.display().to_string(), &crate::files::read_to_string(path).unwrap_or_default())?;
                Ok(Dependency::Module(self.load(path, query)?))
            }
            // Node imports JSON only with `with { type: "json" }`.
            Some("json") if !lazy => Err(unit.source.error(
                Some(span),
                format!("'{specifier}' is JSON: importing it needs `with {{ type: \"json\" }}` [ERR_IMPORT_ATTRIBUTE_MISSING]"),
            )),
            _ if wants_json => Err(unit.source.error(
                Some(span),
                format!("'{specifier}' is not JSON, but its import says `type: \"json\"` [ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE]"),
            )),
            Some("wasm") if self.loads_wasm() && (!lazy || unit.dynamic_only.contains(specifier)) => Ok(Dependency::Module(self.load(path, query)?)),
            // A host that loads native addons (`vela:addons`): a module of its exports.
            Some("node") if self.loads_addons() => Ok(Dependency::Module(self.load(path, query)?)),
            Some("node") if lazy => Ok(Dependency::Failed {
                code: "ERR_DLOPEN_FAILED",
                message: format!("Vela cannot load native addons: {}", path.display()),
                type_error: false,
            }),
            Some("node") => Err(unit
                .source
                .error(Some(span), format!("'{specifier}' is a native addon ({}), which Vela cannot load", path.display()))),
            // In Node mode with runtime `vela:eval`, defer CommonJS `require()` targets
            // (`.js`, `.cjs`, `.json`) to on-demand runtime loading instead of eagerly
            // AOT-compiling the entire transitive `node_modules` tree up front.
            // Dynamic `import()` and ESM targets (`.mjs` or `"type": "module"`) stay statically linked.
            Some("cjs" | "json")
                if lazy
                    && !wants_json
                    && !unit.dynamic_only.contains(specifier)
                    && self.is_host("vela:eval")
                    && self.loader.host_sources.contains_key(BOOTSTRAP) =>
            {
                Ok(Dependency::Missing)
            }
            Some("js") | None
                if lazy
                    && !wants_json
                    && !unit.dynamic_only.contains(specifier)
                    && self.is_host("vela:eval")
                    && self.loader.host_sources.contains_key(BOOTSTRAP)
                    && modules::package_type(path.parent()).as_deref() != Some("module") =>
            {
                Ok(Dependency::Missing)
            }
            // Non-JS/TS assets (e.g. `.css`, `.wasm`, `.txt`) referenced by `require.resolve(...)`
            // or conditional `require(...)` should not fail AOT compilation; defer to runtime.
            Some(ext)
                if lazy
                    && !modules::is_source(ext) =>
            {
                Ok(Dependency::Missing)
            }
            Some(extension) if !lazy && !modules::is_source(extension) => {
                let message = unknown_extension(extension, path);
                let mut error = unit.source.error(Some(span), format!("{message} [ERR_UNKNOWN_FILE_EXTENSION]"));
                error.thrown = Some(Thrown { code: Some("ERR_UNKNOWN_FILE_EXTENSION"), message, type_error: true, range: None, ..Default::default() });
                Err(error)
            }
            _ => Ok(Dependency::Module(self.load(path, query)?)),
        }
    }

    /// Whether the library has what the text of a `.wasm` file's module calls.
    fn loads_wasm(&self) -> bool {
        self.loader.host_sources.contains_key(wasm::LIBRARY)
    }

    /// The module of `import source x from "specifier"` in unit `index`, whose default export is
    /// the `WebAssembly.Module` of the file. No other files have such an object.
    fn source_phase(&mut self, index: usize, specifier: &str, span: Span) -> Result<Dependency> {
        let refused = |problem| self.refused(index, span, problem);
        let url = self.url_of(index, specifier, None).map_err(refused)?;
        let file = url::Url::parse(&url).ok().filter(|url| url.scheme() == "file");
        let path = file.as_ref().and_then(modules::file_path);
        let (Some(file), Some(path)) = (file, path.filter(|path| path.extension().is_some_and(|extension| extension == "wasm") && self.loads_wasm())) else {
            let message = format!("Source phase import object is not defined for module '{url}'");
            return Err(refused(ImportProblem { code: SOURCE_PHASE, message, url: None, cause: None }));
        };
        let mark = |mark: char, text: Option<&str>| text.map_or_else(String::new, |text| format!("{mark}{text}"));
        let query = mark('?', file.query()) + &mark('#', file.fragment()) + wasm::SOURCE;
        Ok(Dependency::Module(self.load(&path, &query)?))
    }

    /// What `import x from "specifier" with { type: "text" }` in unit `index` loads.
    fn text(&mut self, index: usize, specifier: &str, span: Span) -> Result<Dependency> {
        let unit = &self.units[index];
        let lazy = unit.dynamic_only.contains(&format!("{specifier}{}", modules::TEXT));
        // See [Compiler::load_found].
        if lazy && files::guarded() && !(self.imports && index == 0) {
            return Ok(Dependency::Missing);
        }
        let url = match self.url_of(index, specifier, Some(modules::Attribute::Text)) {
            Ok(url) => url,
            // It is refused when it runs.
            Err(_) if lazy => return Ok(Dependency::Missing),
            Err(problem) => return Err(self.refused(index, span, problem)),
        };
        let found = match modules::data_text(&url) {
            Some(text) => self.load_data(&url, text, modules::Attribute::Text)?,
            None => {
                let (path, query) = hooked::key(&url);
                self.load(&path, &(query + modules::TEXT))?
            }
        };
        Ok(Dependency::Module(found))
    }

    /// The URL of what unit `index` imports as `specifier`.
    fn url_of(&self, index: usize, specifier: &str, kind: Option<modules::Attribute>) -> std::result::Result<String, ImportProblem> {
        let unit = &self.units[index];
        let from = unit.path.clone().or_else(|| Some(unit.base.as_ref()?.join(&unit.source.name))).unwrap_or_default();
        let kind = kind.map(|kind| Some(kind.name()));
        resolve_import(self.loader, &self.sources.files, specifier, &from.display().to_string(), kind, None)
    }

    /// The error for an import in unit `index`, at `span`, that has this problem.
    fn refused(&self, index: usize, span: Span, problem: ImportProblem) -> Box<CompileError> {
        let ImportProblem { code, message, url, cause } = problem;
        let mut error = self.units[index].source.error(Some(span), format!("{message} [{code}]"));
        let type_error = matches!(
            code,
            "ERR_IMPORT_ATTRIBUTE_MISSING"
                | "ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE"
                | "ERR_IMPORT_ATTRIBUTE_UNSUPPORTED"
                | "ERR_INVALID_MODULE_SPECIFIER"
                | "ERR_INVALID_URL"
                | "ERR_PACKAGE_IMPORT_NOT_DEFINED"
                | "ERR_UNKNOWN_FILE_EXTENSION"
        );
        error.thrown = Some(Thrown { code: Some(code), message, url, type_error, cause, ..Default::default() });
        error
    }

    /// Whether the host registered `vela:addons`, which loads native addons.
    fn loads_addons(&self) -> bool {
        self.is_host("vela:addons")
    }

    /// Whether the host registered a module named `specifier`.
    fn is_host(&self, specifier: &str) -> bool {
        self.loader.hosts.as_ref().is_some_and(|hosts| hosts.iter().any(|host| host == specifier))
    }

    /// The prelude, compiled once ([Prelude::shared]). The first time a module wants it,
    /// the program is linked with its functions.
    fn prelude(&mut self) -> Result<&'static Prelude> {
        if let Some(prelude) = self.linked_prelude {
            return Ok(prelude);
        }
        let prelude = Prelude::shared()?;
        self.var_slots.extend(&prelude.var_slots);
        self.initializers.push(prelude.init.clone());
        self.linked_prelude = Some(prelude);
        Ok(prelude)
    }

    /// A module's own bindings: its functions, its globals (module-level `let`, `const`,
    /// `var` and classes, numbered across modules), its imports and exports, and what
    /// it needs loaded. Nothing is resolved across modules yet.
    fn declare(&mut self, source: Source, id: String) -> Result<Unit> {
        if source.commonjs {
            return self.declare_commonjs(source, id);
        }
        let mut unit = Unit {
            id: id.clone(),
            ..Unit::default()
        };
        let mut statements = Vec::new();
        let request = |unit: &mut Unit, specifier: &str, span: Span| {
            if !unit.requests.iter().any(|(known, _)| known == specifier) {
                unit.requests.push((specifier.to_string(), span));
            }
        };
        // What a module is asked for as, by its attributes too.
        let asked = |unit: &mut Unit, specifier: &str, with: Option<&ast::ObjectLit>| -> Result<String> {
            Ok(match modules::attribute(&source, with)? {
                modules::Attribute::Implicit => specifier.into(),
                modules::Attribute::Json => {
                    unit.json.insert(specifier.into());
                    specifier.into()
                }
                modules::Attribute::Text => format!("{specifier}{}", modules::TEXT),
            })
        };
        let name_of = |name: &ast::ModuleExportName| -> Result<String> {
            match name {
                ast::ModuleExportName::Ident(name) => Ok(name.sym.to_string()),
                ast::ModuleExportName::Str(name) => name
                    .value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| source.error(Some(name.span), "export name must be valid UTF-8")),
            }
        };
        let functions = |item: &ast::ModuleItem| matches!(item, ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(_))));
        let reassigned_fns =
            if source.body.iter().any(functions) { assigned_idents(&source.body) } else { HashSet::default() };
        for item in &source.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(declaration))) => {
                    let local = declaration.ident.sym.to_string();
                    if reassigned_fns.contains(&local) {
                        if unit.symbols.contains_key(&local) || unit.globals.contains_key(&local) {
                            return Err(source.redeclared(declaration.ident.span, &local));
                        }
                        let slot = self.next_global;
                        self.next_global += 1;
                        self.var_slots.push(slot);
                        unit.globals.insert(
                            local.clone(),
                            Global {
                                slot,
                                mutable: true,
                            },
                        );
                        let name = reassigned(&id, &local);
                        unit.reassigned_fns.push((local, name, slot));
                    } else {
                        let name = format!("{id}:{local}");
                        if unit.symbols.insert(local.clone(), Callee::Local(name)).is_some() {
                            return Err(source.redeclared(declaration.ident.span, &local));
                        }
                    }
                }
                ast::ModuleItem::Stmt(statement) => statements.push(statement),
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => {
                    if import.type_only {
                        continue;
                    }
                    let specifier = import.src.value.as_str().ok_or_else(|| {
                        source.error(Some(import.src.span), "module name must be valid UTF-8")
                    })?;
                    let phased = matches!(import.phase, ast::ImportPhase::Source).then(|| format!("{specifier}{}", wasm::SOURCE));
                    let mut specifier = asked(&mut unit, phased.as_deref().unwrap_or(specifier), import.with.as_deref())?;
                    if matches!(import.phase, ast::ImportPhase::Defer) {
                        specifier.push_str(modules::DEFER);
                    }
                    let specifier = &*specifier;
                    request(&mut unit, specifier, import.span);
                    for specifier_item in &import.specifiers {
                        let (local, kind, span) = match specifier_item {
                            ast::ImportSpecifier::Named(named) => {
                                if named.is_type_only {
                                    continue;
                                }
                                let imported = match &named.imported {
                                    Some(name) => name_of(name)?,
                                    None => named.local.sym.to_string(),
                                };
                                (&named.local, ImportKind::Name(imported), named.span)
                            }
                            ast::ImportSpecifier::Default(default) => {
                                (&default.local, ImportKind::Name(modules::DEFAULT.into()), default.span)
                            }
                            ast::ImportSpecifier::Namespace(namespace) => {
                                (&namespace.local, ImportKind::Namespace, namespace.span)
                            }
                        };
                        let name = local.sym.to_string();
                        if unit.symbols.contains_key(&name) || unit.imports.contains_key(&name) {
                            return Err(source.redeclared(local.span, &name));
                        }
                        unit.imports.insert(
                            name,
                            Import {
                                specifier: specifier.to_string(),
                                kind,
                                span,
                            },
                        );
                    }
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(export)) => {
                    let from = match &export.src {
                        Some(src) => {
                            let specifier = src.value.as_str().ok_or_else(|| {
                                source.error(Some(src.span), "module name must be valid UTF-8")
                            })?;
                            let specifier = asked(&mut unit, specifier, export.with.as_deref())?;
                            request(&mut unit, &specifier, export.span);
                            Some(specifier)
                        }
                        None => None,
                    };
                    for specifier in &export.specifiers {
                        let (exported, target, span) = match specifier {
                            ast::ExportSpecifier::Named(named) => {
                                if named.is_type_only {
                                    continue;
                                }
                                let orig = name_of(&named.orig)?;
                                let exported = match &named.exported {
                                    Some(name) => name_of(name)?,
                                    None => orig.clone(),
                                };
                                let target = match &from {
                                    Some(specifier) => Export::From {
                                        specifier: specifier.clone(),
                                        name: orig,
                                    },
                                    None => Export::Local(orig),
                                };
                                (exported, target, named.span)
                            }
                            ast::ExportSpecifier::Namespace(namespace) => {
                                let Some(specifier) = &from else {
                                    return Err(source.error(Some(namespace.span), "`export * as` needs a module"));
                                };
                                (name_of(&namespace.name)?, Export::Namespace(specifier.clone()), namespace.span)
                            }
                            ast::ExportSpecifier::Default(default) => {
                                return Err(source.error(Some(default.exported.span), "`export x from` is not JavaScript"));
                            }
                        };
                        if unit.exports.insert(exported.clone(), (target, span)).is_some() {
                            return Err(source.error_as(Some(span), format!("duplicate export of '{exported}'"), format!("Duplicate export of '{exported}'")));
                        }
                    }
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(export)) => {
                    let specifier = export.src.value.as_str().ok_or_else(|| {
                        source.error(Some(export.src.span), "module name must be valid UTF-8")
                    })?;
                    let specifier = &*asked(&mut unit, specifier, export.with.as_deref())?;
                    request(&mut unit, specifier, export.span);
                    unit.stars.push(specifier.to_string());
                }
                _ => return Err(source.error(Some(item.span()), "unsupported module declaration")),
            }
        }

        // Module-level `let` and `const` become globals every function here can read.
        let mut declare = |unit: &mut Unit, ident: &ast::Ident, mutable, var| {
            let name = ident.sym.to_string();
            if unit.symbols.contains_key(&name) || unit.globals.contains_key(&name) || unit.imports.contains_key(&name) {
                return Err(source.redeclared(ident.span, &name));
            }
            let slot = self.next_global;
            self.next_global += 1;
            if var {
                self.var_slots.push(slot);
            }
            unit.globals.insert(name, Global { slot, mutable });
            Ok(())
        };
        let mut vars = Vec::new();
        var_names(statements.iter().copied(), &mut vars);
        let mut seen = HashSet::default();
        for ident in vars {
            if seen.insert(&ident.sym) {
                declare(&mut unit, ident, true, true)?;
            }
        }
        for statement in &statements {
            if let ast::Stmt::Decl(ast::Decl::Class(class)) = statement
                && !class.declare
            {
                let mutable = source.uses.assigned.contains(class.ident.sym.as_str());
                declare(&mut unit, &class.ident, mutable, false)?;
                continue;
            }
            let ast::Stmt::Decl(ast::Decl::Var(declaration)) = statement else {
                continue;
            };
            if declaration.kind == ast::VarDeclKind::Var || declaration.declare {
                continue;
            }
            for item in &declaration.decls {
                let ast::Pat::Ident(binding) = &item.name else {
                    continue; // `hoist` reports it.
                };
                declare(&mut unit, &binding.id, declaration.kind == ast::VarDeclKind::Let, false)?;
            }
        }
        // Each local export names something declared here.
        for (exported, (target, span)) in &unit.exports {
            if let Export::Local(local) = target
                && !unit.symbols.contains_key(local)
                && !unit.globals.contains_key(local)
                && !unit.imports.contains_key(local)
            {
                return Err(source.error_as(
                    Some(*span),
                    format!("export '{exported}' names `{local}`, which is not declared in this module"),
                    format!("Export '{local}' is not defined in module"),
                ));
            }
        }
        unit.source = source;
        Ok(unit)
    }

    /// A CommonJS module: its body becomes `%cjs_body(exports, require, module, __filename,
    /// __dirname)`, which the shared loader (`commonjs::RUNTIME`) runs on the first
    /// `require` (or import), once. Its exports for modules that import it: `default`
    /// (and from Node 23 `'module.exports'`) is `module.exports`, and each name its
    /// source visibly exports (see `commonjs::CommonJs`) is that own property, read once
    /// it ran, as Node gives them.
    fn declare_commonjs(&mut self, mut source: Source, id: String) -> Result<Unit> {
        let mut info = if source.json {
            commonjs::CommonJs::default()
        } else {
            commonjs::CommonJs::read(&source.body, &source.text, source.file.start, self.target.merve_lexer())
        };
        let statements: Vec<ast::Stmt> = std::mem::take(&mut source.body)
            .into_iter()
            .filter_map(|item| match item {
                ast::ModuleItem::Stmt(statement) => Some(statement),
                ast::ModuleItem::ModuleDecl(_) => None,
            })
            .collect();
        // The wrapper's own, which the functions inside it do not see.
        let statements = if desugar::uses_arguments(&statements) {
            let made = "var arguments = $$vela_arguments_object([exports, require, module, __filename, __dirname]);";
            modules::synthesize(made).into_iter().chain(statements).collect()
        } else {
            statements
        };
        let mut wrapper = modules::synthesize("function $$vela_cjs_body(exports, require, module, __filename, __dirname) {}");
        if let Some(ast::Stmt::Decl(ast::Decl::Fn(function))) = wrapper.first_mut()
            && let Some(body) = &mut function.function.body
        {
            body.stmts = statements;
        }
        source.body = wrapper.into_iter().map(ast::ModuleItem::Stmt).collect();
        let mut unit = Unit {
            id: id.clone(),
            ..Unit::default()
        };
        for function in ["%cjs_body", "%cjs_load", "%cjs_run", "%cjs_require", "%cjs_resolve"] {
            unit.symbols.insert(function.into(), Callee::Local(format!("{id}:{function}")));
        }
        import_commonjs_runtime(&mut unit);
        for name in ["%cjs_exports", "%cjs_default"] {
            unit.globals.insert(
                name.into(),
                Global {
                    slot: self.next_global,
                    mutable: false,
                },
            );
            self.next_global += 1;
        }
        unit.exports.insert(modules::DEFAULT.into(), (Export::Local("%cjs_default".into()), DUMMY_SP));
        // A JSON module's namespace has `default` alone.
        if self.target.module_exports_export() && !source.json {
            unit.exports.insert(MODULE_EXPORTS.into(), (Export::Local("%cjs_default".into()), DUMMY_SP));
        }
        for (specifier, span) in &info.requires {
            unit.requests.push((specifier.clone(), *span));
            unit.lazy.insert(specifier.clone());
        }
        let names = std::mem::take(&mut info.names);
        unit.source = source;
        unit.commonjs = Some(info);
        for name in names {
            export_commonjs_name(&mut unit, &mut self.next_global, &name);
        }
        Ok(unit)
    }

    /// A CommonJS module also exports the names of the CommonJS modules it re-exports
    /// (`module.exports = require("x")`, ...), as Node reads them before running it.
    fn link_reexports(&mut self) {
        // Those of files left for when their `require` runs: read, not compiled.
        for unit in &mut self.units {
            let (Some(info), Some(base)) = (&unit.commonjs, &unit.base) else { continue };
            let mut names = Vec::new();
            for specifier in &info.reexports {
                if matches!(unit.resolved.get(specifier), Some(Dependency::Missing)) {
                    deferred_names(&self.loader, &self.sources.files, self.target, specifier, base, &mut HashSet::default(), &mut names);
                }
            }
            for name in names {
                export_commonjs_name(unit, &mut self.next_global, &name);
            }
        }
        loop {
            let mut added = false;
            for index in 0..self.units.len() {
                let Some(info) = &self.units[index].commonjs else { continue };
                for specifier in info.reexports.clone() {
                    let Some(Dependency::Module(dependency)) = self.units[index].resolved.get(&specifier) else {
                        continue;
                    };
                    let Some(names) = self.units[*dependency].commonjs.as_ref().map(|info| info.names.clone()) else {
                        continue;
                    };
                    for name in names {
                        added |= export_commonjs_name(&mut self.units[index], &mut self.next_global, &name);
                    }
                }
            }
            if !added {
                break;
            }
        }
    }

    /// The file a module was loaded from, its directory and `node_modules` lookup paths,
    /// as JavaScript literals.
    fn commonjs_location(&self, index: usize) -> (String, String, String) {
        let unit = &self.units[index];
        let filename = unit.path.as_ref().map_or_else(|| unit.source.name.clone(), |path| path.display().to_string());
        let dir = unit.path.as_ref().and_then(|path| path.parent()).map(Path::to_path_buf);
        let dirname = dir.as_ref().map_or_else(|| ".".into(), |dir| dir.display().to_string());
        let paths: Vec<String> = dir
            .as_deref()
            .map(commonjs::node_module_paths)
            .unwrap_or_default()
            .iter()
            .map(|path| modules::quote(path))
            .collect();
        (modules::quote(&filename), modules::quote(&dirname), format!("[{}]", paths.join(", ")))
    }

    /// What `require` gives for ES module `dependency` (bound as `%req:{at}`), as Node
    /// 22.12 on: its `'module.exports'` export if it has one; its namespace when it has
    /// no default export (or has `__esModule`); else a namespace with `__esModule: true`
    /// added, so code compiled from ES modules finds the default export.
    fn module_for_require(&mut self, dependency: usize, at: usize) -> String {
        let namespace = format!("$$vela_req_{at}");
        let mut names = self.export_names(dependency);
        names.sort();
        names.dedup();
        // A built-in's is its default export.
        if self.units[dependency].is_public_builtin() && names.iter().any(|name| name == modules::DEFAULT) {
            return format!("{namespace}.default");
        }
        if names.iter().any(|name| name == MODULE_EXPORTS) {
            return format!("{namespace}[{}]", modules::quote(MODULE_EXPORTS));
        }
        if !names.iter().any(|name| name == modules::DEFAULT) || names.iter().any(|name| name == "__esModule") {
            return namespace;
        }
        let mut keys: Vec<String> = names
            .into_iter()
            .filter(|name| !matches!(self.export_target(dependency, name), None | Some(Binds::Host { .. })))
            .collect();
        keys.push("__esModule".into());
        keys.sort();
        let mut text = String::from("(() => { const facade = $$vela_namespace_object(); ");
        for key in keys {
            let quoted = modules::quote(&key);
            if key == "__esModule" {
                text.push_str("$$vela_define_getter(facade, \"__esModule\", () => true); ");
            } else {
                text.push_str(&format!("$$vela_define_getter(facade, {quoted}, () => {namespace}[{quoted}]); "));
            }
        }
        text.push_str("$$vela_seal_namespace(facade); return facade; })()");
        text
    }

    /// Runs ES module `dependency` and what it imports for `require`, which gives `run`.
    /// `linked`: see [`Self::imports_check`].
    fn run_required(&self, dependency: usize, run: &str, cycle: &str, linked: bool) -> String {
        let (order, _) = self.import_order(dependency);
        let modules = order.into_iter().filter(|&module| self.units[module].host.is_none());
        let urls: Vec<String> = modules.map(|module| modules::quote(&self.import_url(module))).collect();
        let link = self.imports_check(dependency, linked);
        format!("$$vela_run_required([{}], () => {{ {run} }}, () => {{ {cycle} }}, () => {{ {link} }})", urls.join(", "))
    }

    /// The check that nothing the ES modules under `dependency` import is still running, in the
    /// order Node links them: each as its file (of a CommonJS one) or URL, the specifier, the
    /// importing file and whether it is CommonJS. `linked`: only those in a cycle can be, as all
    /// that asks for them is linked. What the program's entry imports was linked before.
    fn imports_check(&self, dependency: usize, linked: bool) -> String {
        if self.units[dependency].linked {
            return String::new();
        }
        let mut edges = Vec::new();
        let mut seen = HashSet::from_iter([dependency]);
        // What is left to look at, the next one last.
        let mut left: Vec<(usize, &str)> = Vec::new();
        fn enter<'a>(units: &'a [Unit], module: usize, left: &mut Vec<(usize, &'a str)>) {
            let unit = &units[module];
            if unit.path.is_some() && unit.commonjs.is_none() && unit.host.is_none() {
                for (specifier, _) in unit.requests.iter().rev() {
                    if !unit.lazy.contains(specifier) {
                        left.push((module, specifier));
                    }
                }
            }
        }
        enter(&self.units, dependency, &mut left);
        while let Some((module, specifier)) = left.pop() {
            let unit = &self.units[module];
            let Some(&Dependency::Module(found)) = unit.resolved.get(specifier) else { continue };
            let commonjs = self.units[found].commonjs.is_some();
            let key = if commonjs { self.commonjs_location(found).0 } else { modules::quote(&self.import_url(found)) };
            if self.units[found].host.is_none()
                && let Some(path) = &unit.path
                && (!linked || self.reaches(found, module))
            {
                edges.push(format!("[{key}, {}, {}, {commonjs}]", modules::quote(specifier), modules::quote(&path.display().to_string())));
            }
            if seen.insert(found) && !self.units[found].linked {
                enter(&self.units, found, &mut left);
            }
        }
        if edges.is_empty() {
            return String::new();
        }
        format!("$$vela_cjs_rt_check_imports([{}], $$vela_module_evaluating); ", edges.join(", "))
    }

    /// Whether module `from` asks for module `to`, by itself or through others.
    fn reaches(&self, from: usize, to: usize) -> bool {
        let mut seen = HashSet::default();
        let mut stack = vec![from];
        while let Some(at) = stack.pop() {
            if at == to {
                return true;
            }
            if seen.insert(at) {
                stack.extend(self.units[at].resolved.values().filter_map(|found| match found {
                    Dependency::Module(module) => Some(*module),
                    _ => None,
                }));
            }
        }
        false
    }

    /// Dynamic `require` of an ES module (`eval` of `import * as ns`, filename
    /// [`REQUIRE_ESM_EVAL`]) returns the same value as a static `require`: the facade
    /// from [`Self::module_for_require`], not the raw namespace. The `import *` only names
    /// the module, which `run_required` runs.
    fn link_require_facade(&mut self, entry: usize) -> Result<()> {
        let specifier = self.units[entry]
            .imports
            .values()
            .find(|import| matches!(import.kind, ImportKind::Namespace))
            .map(|import| import.specifier.clone());
        let Some(specifier) = specifier else {
            return Ok(());
        };
        let Some(&Dependency::Module(dependency)) = self.units[entry].resolved.get(&specifier) else {
            return Ok(());
        };
        let runtime = self.commonjs_runtime()?;
        import_commonjs_runtime(&mut self.units[entry]);
        self.units[entry].resolved.insert(commonjs::RUNTIME_SPECIFIER.into(), Dependency::Module(runtime));
        let awaits = self.graph_awaits(dependency);
        let exports = self.module_for_require(dependency, 0);
        let file = self.commonjs_location(dependency).0;
        let run = if awaits {
            format!("$$vela_cjs_rt_async_module({file});")
        } else {
            format!("$$vela_req_init_0(); return {exports};")
        };
        let run = self.run_required(dependency, &run, &format!("$$vela_cjs_rt_cycle({file});"), false);
        let mut statements = modules::synthesize(&format!("{run};"));
        rename_internal(&mut statements);
        let Some(statement) = statements.pop() else {
            return Ok(());
        };
        self.units[entry].lazy.insert(specifier);
        if awaits {
            self.async_lazy.insert(dependency);
        } else {
            self.required_modules.insert(dependency);
            let init = format!("{}:@init", self.units[dependency].id);
            self.bind(entry, "%req_init:0".into(), Binds::Function(init));
        }
        let body = &mut self.units[entry].source.body;
        match body.last_mut() {
            Some(item @ ast::ModuleItem::Stmt(ast::Stmt::Expr(_))) => {
                *item = ast::ModuleItem::Stmt(statement);
            }
            _ => body.push(ast::ModuleItem::Stmt(statement)),
        }
        self.bind(entry, "%req:0".into(), Binds::Namespace(dependency));
        Ok(())
    }

    /// Whether ES module `index`, or one it imports, awaits at its top level: `require`
    /// cannot run it.
    fn graph_awaits(&self, index: usize) -> bool {
        // Most programs have none.
        if !self.units.iter().any(|unit| unit.source.top_level_await) {
            return false;
        }
        let mut seen = HashSet::default();
        let mut stack = vec![index];
        while let Some(at) = stack.pop() {
            if !seen.insert(at) {
                continue;
            }
            let unit = &self.units[at];
            if unit.source.top_level_await {
                return true;
            }
            for (specifier, _) in &unit.requests {
                if unit.lazy.contains(specifier) {
                    continue;
                }
                if let Some(Dependency::Module(dependency)) = unit.resolved.get(specifier)
                    && self.units[*dependency].commonjs.is_none()
                {
                    stack.push(*dependency);
                }
            }
        }
        false
    }

    /// [Self::graph_awaits] of every module, by number.
    fn graphs_that_await(&self) -> Vec<bool> {
        let mut awaits = vec![false; self.units.len()];
        let mut left: Vec<usize> = (0..awaits.len()).filter(|&at| self.units[at].source.top_level_await).collect();
        if left.is_empty() {
            return awaits;
        }
        let mut importers = vec![Vec::new(); awaits.len()];
        for (at, unit) in self.units.iter().enumerate() {
            for (specifier, _) in unit.requests.iter().filter(|(specifier, _)| !unit.lazy.contains(specifier)) {
                if let Some(Dependency::Module(dependency)) = unit.resolved.get(specifier)
                    && self.units[*dependency].commonjs.is_none()
                {
                    importers[*dependency].push(at);
                }
            }
        }
        while let Some(at) = left.pop() {
            if !std::mem::replace(&mut awaits[at], true) {
                left.append(&mut importers[at]);
            }
        }
        awaits
    }

    /// How `require` of each of `specifiers` goes in module `index` (a CommonJS module's
    /// own, or one an ES module made with `createRequire`): the body of its dispatch
    /// function, of its `require.resolve`, and the bindings they use (`%req:N`, ...).
    fn require_table(&mut self, index: usize, specifiers: &[String]) -> (String, String, Vec<(String, Binds)>) {
        let mut dispatch = String::new();
        let mut resolve = String::new();
        let mut bindings = Vec::new();
        for (at, specifier) in specifiers.iter().enumerate() {
            let local = format!("%req:{at}");
            let (value, resolved) = match self.units[index].resolved.get(specifier) {
                Some(Dependency::Module(dependency)) if self.units[*dependency].commonjs.is_some() => {
                    let dependency = *dependency;
                    let loader = format!("{}:%cjs_load", self.units[dependency].id);
                    bindings.push((local.clone(), Binds::Function(loader)));
                    (format!("$$vela_req_{at}(parent, false)"), self.commonjs_location(dependency).0)
                }
                // An ES module runs when first required, once (`guard_evaluation`).
                Some(Dependency::Module(dependency)) => {
                    let dependency = *dependency;
                    let (dependency_file, dependency_dir, dependency_paths) = self.commonjs_location(dependency);
                    let requires = self.target.require_module() && !self.loader.no_require_module;
                    let value = if requires && self.graph_awaits(dependency) {
                        format!("$$vela_cjs_rt_async_module({dependency_file}, parent)")
                    } else if requires || self.units[dependency].host.is_some() {
                        // Built-in modules the host gives as source are `require`d on every target.
                        let init = format!("{}:@init", self.units[dependency].id);
                        bindings.push((local.clone(), Binds::Namespace(dependency)));
                        bindings.push((format!("%req_init:{at}"), Binds::Function(init)));
                        self.required_modules.insert(dependency);
                        let exports = self.module_for_require(dependency, at);
                        let run = format!("$$vela_req_init_{at}(); return {exports};");
                        let run = if self.units[dependency].host.is_none() {
                            let cycle = format!("$$vela_cjs_rt_cycle({dependency_file}, parent);");
                            self.run_required(dependency, &run, &cycle, true)
                        } else {
                            format!("{{ {run} }}")
                        };
                        format!(
                            "$$vela_cjs_rt_load_module({dependency_file}, {dependency_dir}, {dependency_paths}, parent, () => {run})"
                        )
                    } else {
                        format!("$$vela_cjs_rt_module_error({dependency_file}, parent)")
                    };
                    (value, dependency_file)
                }
                Some(Dependency::Missing) => continue,
                Some(Dependency::Failed { code, message, type_error }) => {
                    let thrown = format!(
                        "$$vela_cjs_rt_failed({}, {}, {type_error})",
                        modules::quote(code),
                        modules::quote(message)
                    );
                    (thrown.clone(), thrown)
                }
                _ => (
                    format!(
                        "(() => {{ throw new Error({}); }})()",
                        modules::quote(&format!("'{specifier}' cannot be required: it is not a JavaScript module"))
                    ),
                    modules::quote(specifier),
                ),
            };
            let quoted = modules::quote(specifier);
            // What a program puts in `require.cache` under a built-in's name stands for it, but not
            // for the `node:` spelling (`loadFile` of the loader).
            let stands = !specifier.starts_with("node:")
                && matches!(self.units[index].resolved.get(specifier), Some(Dependency::Module(dependency)) if self.units[*dependency].is_public_builtin());
            if stands {
                dispatch.push_str(&format!(
                    "  if (specifier === {quoted}) {{ const stand = $$vela_cjs_rt_cache[{quoted}]; return stand === undefined ? {value} : stand.exports; }}\n"
                ));
            } else {
                dispatch.push_str(&format!("  if (specifier === {quoted}) return {value};\n"));
            }
            resolve.push_str(&format!("  if (specifier === {quoted}) return {resolved};\n"));
        }
        (dispatch, resolve, bindings)
    }

    /// Whether `require` finds another file than module `index` linked for `specifier`, which it imports.
    fn requires_another(&mut self, index: usize, specifier: &str) -> bool {
        let unit = &self.units[index];
        let imported = !unit.lazy.contains(specifier) || unit.dynamic_only.contains(specifier);
        let Some(Dependency::Module(linked)) = unit.resolved.get(specifier).filter(|_| imported) else { return false };
        let Some(linked) = self.units[*linked].path.as_ref() else { return false };
        if modules::is_relative(specifier) {
            return false;
        }
        match self.sources.resolve(unit, specifier, packages::Mode::Require, self.loader, self.target.require_module()) {
            Ok(Some((modules::Found::Code(path), _))) => path != *linked,
            _ => true,
        }
    }

    /// An ES module's `createRequire`: each `%create_require(filename)` becomes the
    /// loader's `createRequire` over the specifiers its `require`s were seen to ask for.
    fn build_created_require(&mut self, index: usize) {
        let Some(specifiers) = self.units[index].created_requires.clone() else { return };
        // What is imported too is linked as `import` finds it: `require` may find another file.
        let specifiers: Vec<String> = specifiers.into_iter().filter(|specifier| !self.requires_another(index, specifier)).collect();
        let (dispatch, resolve, bindings) = self.require_table(index, &specifiers);
        // Without Node's library a program has no other files to look for.
        let unit = &self.units[index];
        let directory = unit.base.as_ref().filter(|_| self.loader.host_sources.contains_key(BOOTSTRAP));
        let directory = directory.map_or_else(|| "undefined".into(), |base| modules::quote(&base.display().to_string()));
        let text = format!(
            "function $$vela_create_require(filename) {{ return $$vela_cjs_rt_create_require(filename, function (specifier, parent) {{
{dispatch}  return $$vela_cjs_rt_not_found(specifier, parent);
}}, function (specifier, parent) {{
{resolve}  return $$vela_cjs_rt_not_found(specifier, parent, true);
}}, {directory}); }}"
        );
        let mut statements = modules::synthesize(&text);
        rename_internal(&mut statements);
        for (local, target) in bindings {
            self.bind(index, local, target);
        }
        self.add_function(index, "%create_require".into(), statements);
    }

    /// Gives module `index` the function its code calls `local`: the one declaration in
    /// `statements`.
    fn add_function(&mut self, index: usize, local: String, statements: Vec<ast::Stmt>) {
        let unit = &mut self.units[index];
        let callee = Callee::Local(format!("{}:{local}", unit.id));
        for statement in statements {
            if let ast::Stmt::Decl(ast::Decl::Fn(function)) = &statement {
                unit.symbols.insert(function.ident.sym.to_string(), callee.clone());
            }
            unit.source.body.insert(0, ast::ModuleItem::Stmt(statement));
        }
        unit.symbols.insert(local, callee);
    }

    /// The loader, `require` and initializer of CommonJS module `index`, once its
    /// dependencies are known.
    fn build_commonjs(&mut self, index: usize) {
        let Some(info) = self.units[index].commonjs.clone() else { return };
        let (file, dir, paths) = self.commonjs_location(index);
        let main = self.entry == Some(index);
        let specifiers: Vec<String> = info.requires.iter().map(|(specifier, _)| specifier.clone()).collect();
        let (dispatch, resolve, mut bindings) = self.require_table(index, &specifiers);
        let named: String = info
            .names
            .iter()
            .enumerate()
            .map(|(at, name)| format!("const $$vela_cjs_named_{at} = $$vela_cjs_rt_value($$vela_cjs_exports, {});\n", modules::quote(name)))
            .collect();
        // The entry has no parent (`null`); a module an ES module imports, `undefined`.
        let parent = if main { "null" } else { "undefined" };
        let text = format!(
            "function $$vela_cjs_load(parent, isMain) {{
  return $$vela_cjs_rt_load({file}, {dir}, {paths}, parent, isMain, $$vela_cjs_require, $$vela_cjs_resolve, $$vela_cjs_run);
}}
function $$vela_cjs_run(module, require) {{
  $$vela_call($$vela_cjs_body, module.exports, module.exports, require, module, {file}, {dir});
}}
function $$vela_cjs_require(specifier, parent) {{
{dispatch}  return $$vela_cjs_rt_not_found(specifier, parent);
}}
function $$vela_cjs_resolve(specifier, parent) {{
{resolve}  return $$vela_cjs_rt_not_found(specifier, parent, true);
}}
const $$vela_cjs_exports = $$vela_cjs_load({parent}, {main});
const $$vela_cjs_default = $$vela_cjs_exports;
{named}$$vela_cjs_exports;
"
        );
        let mut statements = modules::synthesize(&text);
        // `%req_0` and `%cjs_named_0` back to the names declared for them.
        rename_internal(&mut statements);
        // A native addon's module loads it through the host (`modules::addon_module`).
        if self.units[index].path.as_ref().is_some_and(|path| path.extension().is_some_and(|extension| extension == "node")) {
            bindings.push((
                modules::ADDON_LOAD.to_string(),
                Binds::Host {
                    module: "vela:addons".to_string(),
                    export: "load".to_string(),
                },
            ));
        }
        for (local, target) in bindings {
            self.bind(index, local, target);
        }
        self.units[index].source.body.splice(0..0, statements.into_iter().map(ast::ModuleItem::Stmt));
    }

    /// The loader every CommonJS module imports from: a module of its own, made once.
    fn commonjs_runtime(&mut self) -> Result<usize> {
        if self.loader.host_sources.contains_key(commonjs::RUNTIME_HOST) {
            return self.host_source(commonjs::RUNTIME_HOST);
        }
        if let Some(index) = self.commonjs_runtime {
            return Ok(index);
        }
        let source = self.sources.parse(Path::new("vela:commonjs.ts"), commonjs::RUNTIME.into(), None, false)?;
        let index = self.add(None, source, None)?;
        self.commonjs_runtime = Some(index);
        Ok(index)
    }

    /// Makes each `import(...)` of module `index` (`%dyn:i(...)`) what its specifier
    /// resolved to: a module (run when first imported, once), or a rejected promise.
    fn link_dynamic_imports(&mut self, index: usize) {
        let imports = self.units[index].dynamic.imports.clone();
        if imports.is_empty() {
            return;
        }
        // What `import("url")` could not load, though it was found, is not looked for again.
        let refuses = self.imports && index == 0;
        let parent_name = self.import_parent(index);
        let asks = self.asks.or(self.units[index].source.origin.imports);
        let mut callees = Vec::with_capacity(imports.len());
        for (at, (specifier, _)) in imports.iter().enumerate() {
            if let Some(id) = asks {
                let referrer = modules::quote(&self.units[index].source.name);
                let dynamic = &self.units[index].dynamic;
                let phase = if dynamic.sources.contains(&at) {
                    ast::ImportPhase::Source
                } else if dynamic.defers.contains(&at) {
                    ast::ImportPhase::Defer
                } else {
                    ast::ImportPhase::Evaluation
                };
                let phase = hooked::phase(phase);
                callees.push(format!("(specifier, options) => $$vela_dynamic_import_asked(specifier, options, {id}, {referrer}, {phase})"));
                continue;
            }
            let text = match specifier {
                _ if self.units[index].dynamic.sources.contains(&at) => {
                    format!("(specifier, options) => $$vela_dynamic_import_source(specifier, options, {})", modules::quote(&parent_name))
                }
                _ if self.units[index].dynamic.defers.contains(&at) => {
                    format!("(specifier, options) => $$vela_dynamic_import_defer(specifier, options, {})", modules::quote(&parent_name))
                }
                Some(specifier) => self.dynamic_callee(index, &at.to_string(), specifier, &parent_name),
                None => match self.units[index].dynamic_candidates.get(&at).cloned() {
                    // A pattern: the file whose specifier the string is, else what there is when
                    // it runs.
                    Some(candidates) => {
                        let mut text = String::from("(specifier, options) => { switch (specifier) { ");
                        for (c, candidate) in candidates.iter().enumerate() {
                            let callee = self.dynamic_callee(index, &format!("{at}_{c}"), candidate, &parent_name);
                            text.push_str(&format!("case {}: return ({callee})(specifier); ", modules::quote(candidate)));
                        }
                        text.push_str(&format!("default: return ({})(specifier, options); }} }}", import_computed(&parent_name)));
                        text
                    }
                    None => import_computed(&parent_name),
                },
            };
            let failed = || self.import_callee(index, "", "$$vela_dynamic_import_failed(\"ERR_MODULE_NOT_FOUND\", \"Cannot load the module\")");
            let loads = matches!(specifier.as_ref().and_then(|name| self.units[index].resolved.get(name)), Some(Dependency::Module(_) | Dependency::Host(_)));
            callees.push(if refuses && !loads { failed() } else { text });
        }
        if asks.is_none() {
            self.build_import_graph(index);
        }
        for (at, text) in callees.iter().enumerate() {
            let text = format!("function $$vela_dyn_{at}(specifier, options) {{ return ({text})(specifier, options); }}");
            self.add_function(index, format!("%dyn:{at}"), modules::synthesize(&text));
        }
    }

    /// Where the `import()`s of module `index` start from: its file, or its URL when that says more.
    fn import_parent(&self, index: usize) -> String {
        let unit = &self.units[index];
        match &unit.path {
            Some(path) if unit.query.is_empty() => path.display().to_string(),
            Some(path) => modules::module_url(path, &unit.query),
            None => unit.source.name.clone(),
        }
    }

    /// What `import()` knows module `index` by, `""` for one that is neither a file nor
    /// built in.
    fn import_url(&self, index: usize) -> String {
        let unit = &self.units[index];
        match (&unit.path, &unit.host) {
            (Some(path), _) => modules::module_url(path, &unit.query),
            (None, Some(host)) => builtin_url(host),
            (None, None) => String::new(),
        }
    }

    /// Module `index` and what it imports, dependencies first, and the names of the host's
    /// own modules among them. What built-in and
    /// CommonJS modules ask for is theirs to run.
    fn import_order(&self, index: usize) -> (Vec<usize>, Vec<String>) {
        let (mut order, mut hosts) = (Vec::new(), Vec::new());
        dependencies_first(index, &mut HashSet::default(), &mut order, |index| {
            let unit = &self.units[index];
            if unit.host.is_some() || unit.commonjs.is_some() {
                return Vec::new();
            }
            for (specifier, _) in unit.requests.iter().filter(|(specifier, _)| !unit.lazy.contains(specifier)) {
                if let Some(Dependency::Host(name)) = unit.resolved.get(specifier)
                    && !hosts.contains(name)
                {
                    hosts.push(name.clone());
                }
            }
            unit.dependencies().collect()
        });
        (order, hosts)
    }

    /// Those of `modules` whose graph awaits at its top level.
    fn waiting(&self, modules: &[usize]) -> HashSet<usize> {
        let mut stack: Vec<usize> = modules.iter().copied().filter(|&module| self.units[module].source.top_level_await).collect();
        let mut waiting = HashSet::default();
        if stack.is_empty() {
            return waiting;
        }
        let mut importers: HashMap<usize, Vec<usize>> = HashMap::default();
        for &module in modules {
            for dependency in self.units[module].dependencies() {
                importers.entry(dependency).or_default().push(module);
            }
        }
        while let Some(module) = stack.pop() {
            if waiting.insert(module) {
                stack.extend(importers.get(&module).into_iter().flatten());
            }
        }
        waiting
    }

    /// Defines `%import_graph` in module `index`: what its `import()`s can run, once for all
    /// of them, as the prelude's `ModuleGraph`. Each takes its part when it first runs.
    fn build_import_graph(&mut self, index: usize) {
        let graph = std::mem::take(&mut self.import_graph);
        if graph.nodes.is_empty() {
            return;
        }
        let graph = self.graph_text(index, &graph);
        let text = format!("$$vela_import_graph = () => {graph};");
        let slot = self.next_global;
        self.next_global += 1;
        self.var_slots.push(slot);
        let unit = &mut self.units[index];
        unit.globals.insert("%import_graph".into(), Global { slot, mutable: true });
        for (at, statement) in modules::synthesize(&text).into_iter().enumerate() {
            unit.source.body.insert(at, ast::ModuleItem::Stmt(statement));
        }
    }

    /// `graph` as an expression in module `index`, the prelude's `ModuleGraph`.
    fn graph_text(&mut self, index: usize, graph: &ImportGraph) -> String {
        let modules: Vec<usize> = graph.nodes.iter().filter_map(|(node, _)| if let ImportNode::Module(module) = node { Some(*module) } else { None }).collect();
        let waiting = self.waiting(&modules);
        let (mut urls, mut inits, mut awaits, mut lists) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (at, (node, dependencies)) in graph.nodes.iter().enumerate() {
            lists.push(format!("[{}]", dependencies.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")));
            match node {
                ImportNode::Module(module) => {
                    let module = *module;
                    urls.push(modules::quote(&self.import_url(module)));
                    awaits.push(self.units[module].source.top_level_await.to_string());
                    inits.push(format!("$$vela_dimp_init_{at}"));
                    self.required_modules.insert(module);
                    if waiting.contains(&module) {
                        self.async_lazy.insert(module);
                    }
                    let init = format!("{}:@init", self.units[module].id);
                    self.bind(index, format!("%dimp_init_{at}"), Binds::Function(init));
                }
                ImportNode::Host(name) => {
                    urls.push(modules::quote(&builtin_url(name)));
                    awaits.push("false".into());
                    inits.push("() => {}".into());
                }
            }
        }
        format!("[[{}], [{}], [{}], [{}]]", urls.join(", "), inits.join(", "), awaits.join(", "), lists.join(", "))
    }

    /// An `import()` in module `index` of the module with this URL, whose job `job` makes:
    /// for the one a computed `import(x)` became, that job itself. What the modules it loads
    /// import is a promise, as everywhere.
    fn import_callee(&self, index: usize, url: &str, job: &str) -> String {
        if self.imports && index == 0 {
            return format!("(specifier) => {job}");
        }
        let parent = modules::quote(&self.import_parent(index));
        format!("(specifier, options) => $$vela_dynamic_import({}, () => {job}, specifier, options, {parent})", modules::quote(url))
    }

    /// Marks what the program's static imports link before it runs.
    fn mark_linked(&mut self, entry: usize) {
        for root in self.preloads.iter().copied().chain([entry]) {
            if self.units[root].source.commonjs {
                continue;
            }
            let (mut order, mut hosts) = self.import_order(root);
            // What is deferred is linked with the rest.
            let mut at = 0;
            while let Some(&index) = order.get(at) {
                if let Some(target) = self.units[index].defers.filter(|&target| !self.units[target].linked) {
                    let (more, others) = self.import_order(target);
                    order.extend(more);
                    hosts.extend(others);
                }
                self.units[index].linked = true;
                at += 1;
                if let Some(host) = &self.units[index].host {
                    let url = builtin_url(host);
                    self.linked_hosts.insert(url);
                }
            }
            self.linked_hosts.extend(hosts.iter().map(|host| builtin_url(host)));
        }
    }

    /// What `import(specifier)` in module `index` does, for a specifier the loader saw:
    /// its bindings are named after `at`.
    fn dynamic_callee(&mut self, index: usize, at: &str, specifier: &str, parent_name: &str) -> String {
        match self.units[index].resolved.get(specifier) {
            Some(Dependency::Module(dependency)) => {
                let mut dependency = *dependency;
                // One specifier can be a `require`'s too, which has the built-in itself.
                if self.units[dependency].is_public_builtin()
                    && let url = self.import_url(dependency)
                    && let Some(&other) = [SYNCED, FACADE].iter().find_map(|kind| self.by_host.get(&url.replacen("node:", kind, 1)))
                {
                    dependency = other;
                }
                self.bind(index, format!("%dimp_{at}"), Binds::Namespace(dependency));
                let url = self.import_url(dependency);
                let job = format!(
                    "$$vela_module_job({}, {}, () => $$vela_dimp_{at}, $$vela_import_graph(), {})",
                    self.units[dependency].linked || self.linked_hosts.contains(&url),
                    self.units[dependency].commonjs.is_some(),
                    self.import_graph.add(&self.units, dependency),
                );
                self.import_callee(index, &url, &job)
            }
            Some(Dependency::Host(module)) => {
                let module = module.clone();
                let url = builtin_url(&module);
                let job = match self.host_namespace(index, &module) {
                    Some(global) => format!(
                        "$$vela_module_job({}, true, () => $$vela_{}, [[{}], [() => {{}}], [false], [[]]], 0)",
                        self.linked_hosts.contains(&url),
                        &global[1..],
                        modules::quote(&url),
                    ),
                    None => {
                        let message = format!("import('{module}'): the host did not say what this module exports");
                        format!("$$vela_dynamic_import_failed(\"ERR_VELA_UNSUPPORTED\", {})", modules::quote(&message))
                    }
                };
                self.import_callee(index, &url, &job)
            }
            // Not there, or not to be had: that is looked at again when it runs.
            Some(Dependency::Failed { .. } | Dependency::Types(_) | Dependency::Missing) | None => import_computed(parent_name),
        }
    }

    /// The global holding host module `module`'s namespace object in module `index`
    /// (`import * as m`, `import("m")`), made when the module starts: a function value
    /// per export, sealed as a module namespace is. `None` when its exports are unknown.
    fn host_namespace(&mut self, index: usize, module: &str) -> Option<String> {
        if let Some(global) = self.host_namespaces.get(&(index, module.to_string())) {
            return Some(global.clone());
        }
        let exports = self.loader.host_exports.as_ref()?.get(module)?.clone();
        let slot = self.next_global;
        self.next_global += 1;
        self.var_slots.push(slot);
        let n = slot;
        let mut text = format!("$$vela_host_ns_{n} = (() => {{ const ns = $$vela_namespace_object(); ");
        for (k, export) in exports.iter().enumerate() {
            self.units[index].symbols.insert(
                format!("%hns_{n}_{k}"),
                Callee::Host {
                    module: module.to_string(),
                    export: export.clone(),
                },
            );
            let value = host_value_text(&format!("$$vela_hns_{n}_{k}"), export);
            text.push_str(&format!("const f{k} = {value}; $$vela_define_getter(ns, {}, () => f{k}); ", modules::quote(export)));
        }
        text.push_str("$$vela_seal_namespace(ns); return ns; })();");
        let global = format!("%host_ns_{n}");
        let unit = &mut self.units[index];
        unit.globals.insert(global.clone(), Global { slot, mutable: true });
        for (at, statement) in modules::synthesize(&text).into_iter().enumerate() {
            unit.source.body.insert(at, ast::ModuleItem::Stmt(statement));
        }
        self.host_namespaces.insert((index, module.to_string()), global.clone());
        Some(global)
    }

    /// Binds the functions of host module `module`, which built-in module `index` imports as
    /// `local`, for `local.f(...)` to call them (see `Lowering::direct_callee`). Whether that
    /// is all it does with `local`, which then needs no namespace object.
    fn host_methods(&mut self, index: usize, local: &str, module: &str) -> bool {
        let unit = &mut self.units[index];
        let Some(exports) = self.loader.host_exports.as_ref().and_then(|exports| exports.get(module)) else {
            return false;
        };
        if !unit.source.host {
            return false;
        }
        for export in exports {
            let callee = Callee::Host { module: module.to_string(), export: export.clone() };
            unit.symbols.insert(host_method(local, export), callee);
        }
        modules::only_calls_members(&unit.source.body, local, exports)
    }

    /// A function value for each host function module `index` imports, made when the
    /// module starts, for reads that do not call it (`[1, 2].map(hostFn)`): it passes
    /// on as many arguments as it is given (at most `HOST_VALUE_ARGS`).
    fn host_values(&mut self, index: usize) {
        let mut hosts: Vec<(String, String)> = self.units[index]
            .symbols
            .iter()
            .filter_map(|(local, callee)| match callee {
                Callee::Host { export, .. } if !local.starts_with('%') => Some((local.clone(), export.clone())),
                _ => None,
            })
            .collect();
        // Only those read as values: a module that just calls them makes none.
        let names = hosts.iter().map(|(local, _)| local.clone()).collect();
        let used = modules::value_uses(&self.units[index].source.body, &names);
        hosts.retain(|(local, _)| used.contains(local));
        hosts.sort();
        self.make_host_values(index, hosts);
    }

    /// Makes the function values of `hosts` (the name module `index` calls each by, and
    /// its own) first thing when the module starts.
    fn make_host_values(&mut self, index: usize, hosts: Vec<(String, String)>) {
        for (local, export) in hosts {
            let text = format!("$$vela_host_value = {};", host_value_text("$$vela_host_callee", &export));
            let slot = self.next_global;
            self.next_global += 1;
            self.var_slots.push(slot);
            let global = format!("%host_value:{local}");
            let unit = &mut self.units[index];
            unit.globals.insert(global.clone(), Global { slot, mutable: true });
            let mut statements = modules::synthesize(&text);
            rename_host_value(&mut statements, &global, &local);
            for (at, statement) in statements.into_iter().enumerate() {
                unit.source.body.insert(at, ast::ModuleItem::Stmt(statement));
            }
        }
    }

    /// Module `index`'s `import.meta` (`%import_meta`), made when it starts to run.
    fn link_import_meta(&mut self, index: usize, entry: usize) {
        if self.units[index].dynamic.meta.is_none() {
            return;
        }
        // The library makes that of a `vm` module.
        if let Some(id) = self.vm_module(index) {
            return self.set_import_meta(index, &format!("$$vela_import_meta = $$vela_vm_import_meta({id});"));
        }
        let main = if self.imports_main { self.units[entry].resolved.values().find_map(|found| match found {
                Dependency::Module(main) => Some(*main),
                _ => None,
            }).unwrap_or(entry) } else { entry };
        let has = self.target.import_meta();
        let unit = &self.units[index];
        let name = unit.path.as_ref().map_or_else(|| unit.source.name.clone(), |path| path.display().to_string());
        let url = modules::module_url(Path::new(&name), &unit.query);
        let filename = modules::evaluated(&name).map_or_else(|| name.clone(), str::to_string);
        let dirname = Path::new(&filename).parent().filter(|dir| dir.is_absolute()).map_or_else(|| ".".to_string(), |dir| dir.display().to_string());
        let in_file = !modules::is_data(Path::new(&filename));
        // What the bare names `import.meta.resolve` is called with resolve to.
        let mut resolved = Vec::new();
        if unit.base.is_some() {
            for specifier in &unit.dynamic.resolves {
                let bare = !(specifier.starts_with('.') || specifier.starts_with('/') || specifier.contains(':'));
                if !bare {
                    continue;
                }
                let found = if self.loader.is_builtin(specifier) {
                    Some(format!("node:{specifier}"))
                } else {
                    match self.sources.resolve(unit, specifier, packages::Mode::Import, self.loader, self.target.require_module()) {
                        Ok(Some((modules::Found::Code(path), query))) => Some(modules::file_url(&path.display().to_string()) + &query),
                        _ => None,
                    }
                };
                if let Some(found) = found {
                    resolved.push(format!("{}: {}", modules::quote(specifier), modules::quote(&found)));
                }
            }
        }
        let flags = u8::from(has.resolve) | (u8::from(has.paths && in_file) << 1) | (u8::from(has.main) << 2);
        let text = format!(
            "$$vela_import_meta = $$vela_make_import_meta({}, {}, {}, {}, {{ {} }}, {flags});",
            modules::quote(&url),
            modules::quote(&filename),
            modules::quote(&dirname),
            index == main,
            resolved.join(", ")
        );
        self.set_import_meta(index, &text);
    }

    /// The host's id of module `index` when `vm` gave it: the library runs it, and what it
    /// imports before, and has its namespace from the time it is linked.
    fn vm_module(&self, index: usize) -> Option<u32> {
        let unit = &self.units[index];
        unit.source.origin.imports.filter(|_| unit.hooked.is_some())
    }

    /// Module `index` begins with `text`, which sets its `import.meta`.
    fn set_import_meta(&mut self, index: usize, text: &str) {
        let slot = self.next_global;
        self.next_global += 1;
        self.var_slots.push(slot);
        let unit = &mut self.units[index];
        unit.globals.insert("%import_meta".into(), Global { slot, mutable: true });
        for (at, statement) in modules::synthesize(text).into_iter().enumerate() {
            unit.source.body.insert(at, ast::ModuleItem::Stmt(statement));
        }
    }

    /// Makes module `index`'s initializer run once, after those of `dependencies` (its
    /// imports): `require` or `import()` may call it before its turn, and the program's
    /// entry calls it again.
    fn guard_evaluation(&mut self, index: usize, dependencies: &[usize]) {
        // One that awaits gives a promise, though its initializer is no async function when
        // its own code is apart.
        let unit = &self.units[index];
        let done = if unit.apart.is_some() && unit.source.top_level_await { "(async () => {})()" } else { "" };
        // An ES module that is a file is known by its URL: one that failed fails again.
        let known = (self.linked_prelude.is_some() || self.library.is_some()) && unit.path.is_some() && unit.host.is_none() && unit.commonjs.is_none();
        let url = Some(modules::quote(&self.import_url(index))).filter(|_| known && !unit.source.top_level_await);
        self.units[index].source.wants_prelude |= url.is_some();
        let check = url.as_ref().map_or_else(String::new, |url| format!("$$vela_module_check({url}); "));
        let mut text = format!("if ($$vela_evaluated) {{ {check}return {done}; }} $$vela_evaluated = true;");
        if let Some(url) = url.as_ref().filter(|_| !dependencies.is_empty()) {
            text.push_str(&format!(" $$vela_module_enter({url});"));
        }
        for (at, &dependency) in dependencies.iter().enumerate() {
            if url.is_some() && self.units[dependency].commonjs.is_some() {
                text.push_str(" $$vela_module_begin('');");
            }
            let init = format!("{}:@init", self.units[dependency].id);
            self.bind(index, format!("%dep_init_{at}"), Binds::Function(init));
            text.push_str(&format!(" $$vela_dep_init_{at}();"));
        }
        if let Some(url) = url {
            text.push_str(&format!(" $$vela_module_begin({url});"));
        }
        let slot = self.next_global;
        self.next_global += 1;
        self.var_slots.push(slot);
        let unit = &mut self.units[index];
        unit.globals.insert(
            "%evaluated".into(),
            Global {
                slot,
                mutable: true,
            },
        );
        let guard = modules::synthesize(&text);
        for (at, statement) in guard.into_iter().enumerate() {
            unit.source.body.insert(at, ast::ModuleItem::Stmt(statement));
        }
    }

    /// Links every module's imports to what they name and compiles the graph from
    /// `entry`. Modules initialize dependencies first, in import order, each once, as
    /// JavaScript evaluates them; in a cycle, the module reached first runs last.
    fn link_and_compile(&mut self, entry: usize) -> Result<()> {
        self.entry = Some(entry);
        self.entry_commonjs |= self.units[entry].source.commonjs;
        self.synced_builtins()?;
        self.link_deferred(entry);
        self.link_reexports();
        if self.loaded.is_none() {
            self.mark_linked(entry);
        }
        for index in 0..self.units.len() {
            self.build_commonjs(index);
            self.build_created_require(index);
        }
        for index in 0..self.units.len() {
            self.link_dynamic_imports(index);
            self.link_import_meta(index, entry);
        }
        for index in 0..self.units.len() {
            if self.vm_module(index).is_some() {
                self.namespace_global(index);
            }
        }
        for index in 0..self.units.len() {
            let mut imports: Vec<(String, Import)> = self.units[index]
                .imports
                .iter()
                .map(|(local, import)| (local.clone(), import.clone()))
                .collect();
            // In the order of their local names, as V8 keeps them: the first that is missing
            // is the one the error names, and namespaces get their functions in this order.
            imports.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            self.check_reexports(index)?;
            for (local, import) in imports {
                // `import * as m` of a host module: its namespace object.
                if matches!(import.kind, ImportKind::Namespace)
                    && let Some(module) = match self.units[index].resolved.get(&import.specifier) {
                        Some(Dependency::Host(module)) => Some(module.clone()),
                        _ => None,
                    }
                {
                    if self.host_methods(index, &local, &module) {
                        continue;
                    }
                    if let Some(global) = self.host_namespace(index, &module) {
                        let global = self.units[index].globals[&global];
                        self.bind(index, local, Binds::Global(global));
                        continue;
                    }
                }
                let target = self.import_target(index, &import)?;
                self.bind(index, local, target);
            }
            self.host_values(index);
            // A built-in source's `require`: the module's initializer, then its namespace.
            for (at, specifier) in self.units[index].host_requires.clone().into_iter().enumerate() {
                let Some(&Dependency::Module(dependency)) = self.units[index].resolved.get(&specifier) else {
                    // A module not ported yet: Node has all of its own, so its lazy
                    // `require` never fails; here it throws when it runs.
                    let Some(&global) = self.prelude()?.globals.get("missingBuiltin") else {
                        return Err(self.units[index].source.error(None, format!("cannot require '{specifier}': not a built-in source")));
                    };
                    self.bind(index, format!("%hreq_init:{at}"), Binds::Global(global));
                    self.bind(index, format!("%hreq_ns:{at}"), Binds::Global(global));
                    continue;
                };
                let init = format!("{}:@init", self.units[dependency].id);
                self.bind(index, format!("%hreq_init:{at}"), Binds::Function(init));
                self.bind(index, format!("%hreq_ns:{at}"), Binds::Namespace(dependency));
                self.required_modules.insert(dependency);
            }
        }
        // What code compiled later may ask for: what each module exports, and that it runs
        // once, whoever asks first.
        if self.keeps {
            let awaits = self.graphs_that_await();
            for index in self.own_files() {
                self.bind_exports(index);
                self.required_modules.insert(index);
                if awaits[index] {
                    self.async_lazy.insert(index);
                }
            }
        }
        // Namespace objects, built at the start of their module's initialization. Making
        // one can ask for more (`export * as`).
        let mut built = HashSet::default();
        loop {
            let wanted: Vec<usize> = (0..self.units.len())
                .filter(|&index| {
                    let unit = &self.units[index];
                    // A library module built its own.
                    unit.namespace.is_some() && unit.library.is_none() && !unit.loaded && !built.contains(&index)
                })
                .collect();
            if wanted.is_empty() {
                break;
            }
            for index in wanted {
                built.insert(index);
                if self.vm_module(index).is_some() || self.units[index].defers.is_some() {
                    let init = self.namespace_builder(index)?;
                    self.namespace_inits.push(init);
                } else {
                    self.build_namespace(index)?;
                }
            }
        }
        // A module `require` or `import()` runs on demand runs its own imports first,
        // and so on down: each of them runs once, whoever asks first.
        let mut pending: Vec<usize> = std::mem::take(&mut self.required_modules).into_iter().collect();
        pending.sort_unstable();
        let mut guarded = HashSet::default();
        while let Some(index) = pending.pop() {
            // A library module's initializer runs once already, its imports first.
            if !guarded.insert(index) || self.units[index].library.is_some() || self.units[index].loaded {
                continue;
            }
            let dependencies: Vec<usize> = self.units[index].dependencies().collect();
            // Run in order by `evaluateModules` instead, those that wait.
            let own = if self.async_lazy.contains(&index) || self.vm_module(index).is_some() { &[][..] } else { &dependencies[..] };
            self.guard_evaluation(index, own);
            pending.extend(dependencies);
        }
        let mut units = std::mem::take(&mut self.units);
        let mut inits = Vec::with_capacity(units.len());
        for unit in &mut units {
            let long = self.waits_from.is_some_and(|length| unit.source.text.len() >= length);
            let long = long && unit.host.is_none() && unit.apart.is_none() && unit.made.is_empty();
            inits.push(self.compile_unit(unit, self.wait || long)?);
        }
        let mut order = Vec::new();
        let mut visited = HashSet::default();
        if let Some(bootstrap) = self.bootstrap {
            evaluation_order(&units, bootstrap, &mut visited, &mut order);
        }
        // A top-level await in a preload must settle before even the next
        // root's dependencies start. Shared modules still evaluate only once.
        let mut after = HashMap::default();
        let mut previous = None;
        let mut under_entry = 0;
        for root in self.preloads.iter().copied().chain([entry]) {
            let start = order.len();
            evaluation_order(&units, root, &mut visited, &mut order);
            under_entry = order.len() - start;
            if let Some(prior) = previous {
                after.extend(order[start..].iter().map(|&index| (index, prior)));
            }
            previous = Some(root);
        }
        // A guarded module runs its imports first, so a cycle is run by the module it was
        // reached by: from another one, they would run in another order. The entry then
        // runs all that is under it, which can ask what waits for it, and its value is
        // the program's.
        let roots = cycle_roots(&units, &order);
        let runs_imports = |index: usize| guarded.contains(&index) && !self.async_lazy.contains(&index);
        if runs_imports(entry) && under_entry > 1 {
            order.truncate(order.len() - under_entry);
            order.push(entry);
        }
        for &index in &order {
            let root = roots[&index];
            if root != index && runs_imports(root) {
                inits[index] = inits[root].clone();
            }
        }
        if order.iter().any(|&index| units[index].source.top_level_await) {
            let position: HashMap<usize, usize> = order.iter().enumerate().map(|(at, &index)| (index, at)).collect();
            let plan = order
                .iter()
                .map(|&index| {
                    let unit = &units[index];
                    let url = unit.path.as_ref().map(|path| modules::module_url(path, &unit.query));
                    let dependencies = unit
                        .dependencies()
                        .filter_map(|dependency| position.get(&dependency).copied())
                        .chain(after.get(&index).map(|prior| position[prior]))
                        .collect();
                    ModuleRun {
                        init: inits[index].clone(),
                        awaits: unit.source.top_level_await,
                        dependencies,
                        url: url.unwrap_or_default(),
                    }
                })
                .collect();
            self.module_plan = Some(plan);
        }
        // After the prelude's initializer (their objects are its), before any module.
        self.initializers.append(&mut self.namespace_inits);
        self.initializers.extend(order.into_iter().map(|index| inits[index].clone()));
        self.units = units;
        if !self.entry_commonjs && !self.version_set {
            self.entry_url = self.import_url(entry);
            if self.entry_url.is_empty() {
                // Code of the command line is in no file.
                self.entry_url = "[eval1]".into();
            }
        }
        Ok(())
    }

    /// What `import` (in module `index`) names.
    fn import_target(&mut self, index: usize, import: &Import) -> Result<Binds> {
        if let Some(target) = self.find_export(self.import_leads(index, &import.specifier, &import.kind)) {
            return Ok(target);
        }
        let unit = &self.units[index];
        let error = |message: String| unit.source.error(Some(import.span), message);
        match unit.resolved.get(&import.specifier) {
            Some(&Dependency::Module(dependency)) => match &import.kind {
                ImportKind::Name(name) => Err(self.not_exported(index, dependency, import, name)),
                ImportKind::Namespace => Ok(Binds::Namespace(dependency)),
            },
            Some(Dependency::Host(_)) => Err(error("host imports require named functions".into())),
            Some(Dependency::Missing) => Err(error(format!("cannot find module '{}'", import.specifier))),
            Some(Dependency::Failed { code, message, .. }) => Err(error(format!("{message} [{code}]"))),
            Some(Dependency::Types(path)) => Err(error(format!(
                "'{}' has only type declarations ({}): nothing to import at run time",
                import.specifier,
                path.display()
            ))),
            None => Err(error(format!("cannot find module '{}'", import.specifier))),
        }
    }

    fn is_internal(&self, index: usize) -> bool {
        self.units[index].host.as_ref().is_some_and(|name| name.starts_with("node:internal/"))
    }

    /// `import` in module `index` asks for `name`, which module `dependency` does not export.
    fn not_exported(&mut self, index: usize, dependency: usize, import: &Import, name: &str) -> Box<CompileError> {
        let conflict = self.resolve_export(vec![Lead::Export(dependency, name.to_owned())]).is_err();
        let source = &self.units[index].source;
        let specifier = hooked::written(&import.specifier);
        let why = if conflict { format!("two `export *` of the module '{specifier}' have a '{name}'") } else { format!("the module '{specifier}' has no export named '{name}'") };
        let mut error = source.error(Some(import.span), why);
        // Node's `#asyncInstantiate` (lib/internal/modules/esm/module_job.js).
        let message = if conflict {
            format!("The requested module '{specifier}' contains conflicting star exports for name '{name}'")
        } else if self.units[dependency].commonjs.is_some() && !self.units[dependency].source.json {
            let range = error.span.clone().unwrap_or_default();
            let start = source.text[..range.start].rfind('\n').map_or(0, |at| at + 1);
            let line = source.text[start..].lines().next().unwrap_or_default();
            let named = line.find('{').and_then(|from| Some(&line[from..=line.rfind('}').filter(|&to| to > from)?]));
            let taken = named.map(|named| format!("const {} = pkg;\n", renamed(named))).unwrap_or_default();
            format!("Named export '{name}' not found. The requested module '{specifier}' is a CommonJS module, which may not support all module.exports as named exports.\nCommonJS modules can always be imported via the default export, for example using:\n\nimport pkg from '{specifier}';\n{taken}")
        } else {
            format!("The requested module '{specifier}' does not provide an export named '{name}'")
        };
        // Of `a as b` it is `a` that is missing.
        let range = error.span.clone().map(|span| {
            let asked = &source.text[span.clone()];
            span.start..span.start + asked.find(char::is_whitespace).unwrap_or(asked.len())
        });
        error.thrown = Some(Thrown { code: None, message, type_error: false, range, linking: true, ..Default::default() });
        error
    }

    /// Module `index` passes on names that other modules have.
    fn check_reexports(&mut self, index: usize) -> Result<()> {
        let unit = &self.units[index];
        // A type is a name that nothing has at run time.
        let typed = unit.path.as_ref().and_then(|path| path.extension()).is_some_and(|extension| ["ts", "mts", "cts", "tsx"].iter().any(|ts| extension == *ts));
        if typed || unit.library.is_some() || unit.host.is_some() || unit.commonjs.is_some() {
            return Ok(());
        }
        let passed = unit.exports.values().filter_map(|(export, span)| match export {
            Export::From { specifier, name } => Some(Import { specifier: specifier.clone(), kind: ImportKind::Name(name.clone()), span: *span }),
            _ => None,
        });
        let mut passed: Vec<_> = passed.collect();
        passed.sort_by_key(|import| import.span.lo);
        for import in passed {
            if let Some(&Dependency::Module(dependency)) = self.units[index].resolved.get(&import.specifier)
                && let ImportKind::Name(name) = &import.kind
                && self.export_target(dependency, name).is_none()
            {
                return Err(self.not_exported(index, dependency, &import, name));
            }
        }
        Ok(())
    }

    /// Where to look for what an import from `specifier` in module `index` names, first last.
    fn import_leads(&self, index: usize, specifier: &str, kind: &ImportKind) -> Vec<Lead> {
        match (self.units[index].resolved.get(specifier), kind) {
            (Some(&Dependency::Module(dependency)), ImportKind::Namespace) => vec![Lead::Is(Binds::Namespace(dependency))],
            (Some(&Dependency::Module(dependency)), ImportKind::Name(name)) => {
                let export = Lead::Export(dependency, name.clone());
                // An internal module of Node's is its `module.exports`, which here has no object.
                if name == modules::DEFAULT && self.is_internal(dependency) && !self.is_internal(index) {
                    return vec![Lead::Else(Binds::Namespace(dependency)), export];
                }
                vec![export]
            }
            (Some(Dependency::Host(module)), ImportKind::Name(name)) if name != modules::DEFAULT => {
                vec![Lead::Is(Binds::Host { module: module.clone(), export: name.clone() })]
            }
            _ => Vec::new(),
        }
    }

    /// What module `index` exports as `name`, following re-exports and `export *`.
    fn export_target(&mut self, index: usize, name: &str) -> Option<Binds> {
        self.find_export(vec![Lead::Export(index, name.to_owned())])
    }

    /// What `leads` come to; nothing when that is more than one thing.
    fn find_export(&mut self, leads: Vec<Lead>) -> Option<Binds> {
        self.resolve_export(leads).ok().flatten()
    }

    fn resolve_export(&mut self, mut leads: Vec<Lead>) -> std::result::Result<Option<Binds>, Conflict> {
        let mut seen = HashSet::default();
        let mut found = None;
        while let Some(lead) = leads.pop() {
            if let Lead::Export(index, name) = &lead
                && self.units[*index].conflicts.contains(name)
            {
                return Err(Conflict);
            }
            let target = match lead {
                Lead::Is(target) => Some(target),
                Lead::Else(target) if found.is_none() => Some(target),
                Lead::Else(_) => None,
                Lead::Export(index, name) => self.follow_export(index, name, &mut seen, &mut leads),
            };
            match (target, &found) {
                (Some(target), None) => found = Some(target),
                (Some(target), Some(other)) if !target.is(other) => return Err(Conflict),
                _ => {}
            }
        }
        Ok(found)
    }

    /// What module `index` itself has as its export `name`; what it passes on goes to `leads`.
    fn follow_export(&mut self, index: usize, name: String, seen: &mut HashSet<(usize, String)>, leads: &mut Vec<Lead>) -> Option<Binds> {
        if !seen.insert((index, name.clone())) {
            return None;
        }
        if let Some(library) = self.units[index].library {
            let Some((_, export)) = library.exports.get().iter().find(|(export, _)| *export == name) else { return None };
            return Some(match export {
                LibraryExport::Function(function) => Binds::Function(function.clone()),
                LibraryExport::Global(global) => Binds::Global(*global),
                LibraryExport::Host { module, export } => Binds::Host {
                    module: module.clone(),
                    export: export.clone(),
                },
                LibraryExport::Namespace(module) => match self.host_source(module) {
                    Ok(module) => Binds::Namespace(module),
                    Err(_) => return None,
                },
            });
        }
        let unit = &self.units[index];
        match unit.exports.get(&name).map(|(export, _)| export) {
            Some(Export::Local(local)) => {
                if let Some(import) = unit.imports.get(local) {
                    leads.extend(self.import_leads(index, &import.specifier, &import.kind));
                    return None;
                }
                match unit.symbols.get(local) {
                    Some(Callee::Local(function)) => return Some(Binds::Function(function.clone())),
                    Some(Callee::Host { module, export }) => {
                        return Some(Binds::Host {
                            module: module.clone(),
                            export: export.clone(),
                        });
                    }
                    None => {}
                }
                if let Some(&global) = unit.globals.get(local) {
                    return Some(Binds::Global(global));
                }
            }
            Some(Export::From { specifier, name }) => leads.extend(self.import_leads(index, specifier, &ImportKind::Name(name.clone()))),
            Some(Export::Namespace(specifier)) => leads.extend(self.import_leads(index, specifier, &ImportKind::Namespace)),
            None if name == modules::DEFAULT => {}
            None => leads.extend(unit.stars.iter().rev().filter_map(|specifier| match unit.resolved.get(specifier) {
                Some(&Dependency::Module(dependency)) => Some(Lead::Export(dependency, name.clone())),
                _ => None,
            })),
        }
        None
    }

    /// Every name module `index` exports, `export *` included: its own, then those of each module
    /// it has a star for.
    fn export_names(&self, index: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::default();
        // What is left to look at, the next one last; whether a built-in passes its names on.
        let mut left = vec![(index, false)];
        while let Some((at, builtin)) = left.pop() {
            if !seen.insert(at) {
                continue;
            }
            let unit = &self.units[at];
            let builtin = builtin || at != index && unit.is_public_builtin();
            let passes = |name: &String| at == index || name != modules::DEFAULT && !(builtin && name == MODULE_EXPORTS);
            if let Some(library) = unit.library {
                out.extend(library.exports.get().iter().map(|(name, _)| name).filter(|name| passes(name)).cloned());
                continue;
            }
            out.extend(unit.exports.keys().filter(|name| passes(name)).cloned());
            left.extend(unit.stars.iter().rev().filter_map(|specifier| match unit.resolved.get(specifier) {
                Some(&Dependency::Module(dependency)) => Some((dependency, builtin)),
                _ => None,
            }));
        }
        out
    }

    /// Binds `local` in module `index` to `target`: an imported binding is read-only.
    fn bind(&mut self, index: usize, local: String, target: Binds) {
        match target {
            Binds::Function(function) => {
                self.units[index].symbols.insert(local, Callee::Local(function));
            }
            Binds::Host { module, export } => {
                self.units[index].symbols.insert(local, Callee::Host { module, export });
            }
            Binds::Global(global) => {
                self.units[index].globals.insert(
                    local,
                    Global {
                        mutable: false,
                        ..global
                    },
                );
            }
            Binds::Namespace(dependency) => {
                let global = self.namespace_global(dependency);
                self.units[index].globals.insert(local, global);
            }
        }
    }

    /// The global holding module `index`'s namespace object, made on first use.
    fn namespace_global(&mut self, index: usize) -> Global {
        if let Some(global) = self.units[index].namespace {
            // A library module's that is built on request: the program builds it first.
            if let Some(init) = self.units[index].library.and_then(|unit| unit.namespace_init.as_ref())
                && !self.namespace_inits.contains(init)
            {
                self.namespace_inits.push(init.clone());
            }
            return global;
        }
        let loaded = self.units[index].loaded;
        let global = Global {
            slot: self.next_global,
            mutable: false,
        };
        self.next_global += 1;
        self.units[index].namespace = Some(global);
        // One of the running program that nothing asked for as an object: made here.
        if loaded {
            let init = self.namespace_builder(index).expect("the prelude is there: the program runs");
            self.namespace_inits.push(init);
        }
        global
    }

    /// The modules that are files, but for those of the running program.
    fn own_files(&self) -> Vec<usize> {
        let mut own: Vec<usize> = self.by_path.values().copied().filter(|&index| !self.units[index].loaded).collect();
        own.sort_unstable();
        own
    }

    /// Binds what module `index` exports under `%export:name` in it; the names, with those.
    fn bind_exports(&mut self, index: usize) -> Vec<(String, String)> {
        let mut names = self.export_names(index);
        names.sort();
        names.dedup();
        let mut readable = Vec::new();
        for name in names {
            let target = match self.resolve_export(vec![Lead::Export(index, name.clone())]) {
                Ok(Some(target)) => target,
                Ok(None) => continue,
                Err(Conflict) => {
                    self.units[index].conflicts.push(name);
                    continue;
                }
            };
            let alias = format!("%export:{name}");
            // `bind` makes globals read-only; these only read.
            self.bind(index, alias.clone(), target);
            readable.push((name, alias));
        }
        readable
    }

    /// Makes module `index` build its namespace object first thing when it initializes:
    /// an object without prototype whose properties read the module's exports live.
    fn build_namespace(&mut self, index: usize) -> Result<()> {
        let mut readable = self.bind_exports(index);
        if self.units[index].is_public_builtin() {
            readable.retain(|(name, _)| name != MODULE_EXPORTS);
        }
        let global = self.units[index].namespace.expect("asked for");
        let unit = &mut self.units[index];
        unit.globals.insert(modules::NAMESPACE.into(), global);
        let statements = modules::namespace_statements(modules::NAMESPACE, &readable);
        for (at, statement) in statements.into_iter().enumerate() {
            unit.source.body.insert(at, ast::ModuleItem::Stmt(statement));
        }
        // A host function it passes on is a property as any other: a function value.
        let hosts = readable
            .iter()
            .filter_map(|(_, alias)| match self.units[index].symbols.get(alias) {
                Some(Callee::Host { export, .. }) => Some((alias.clone(), export.clone())),
                _ => None,
            })
            .collect();
        self.make_host_values(index, hosts);
        Ok(())
    }

    /// Makes each deferred namespace's module ask for what has to run before it.
    fn link_deferred(&mut self, entry: usize) {
        let mut any = false;
        for index in 0..self.units.len() {
            let Some(target) = self.units[index].defers else { continue };
            any = true;
            for module in self.awaiting_under(target) {
                let name = format!("{}", self.units[module].id);
                self.units[index].requests.push((name.clone(), DUMMY_SP));
                self.units[index].resolved.insert(name, Dependency::Module(module));
            }
        }
        // A module that defers another one that imports it is to be known to run.
        if any && !self.imports && self.units[entry].commonjs.is_none() && !self.graph_awaits(entry) {
            self.required_modules.insert(entry);
        }
    }

    /// A function, apart from module `index`, that builds its namespace object as
    /// [Compiler::build_namespace] does: for the [Library], whose programs seldom ask for
    /// one, and for a deferred namespace, which is there before any module runs. Its name.
    fn namespace_builder(&mut self, index: usize) -> Result<String> {
        let (own, deferred) = (index, self.units[index].defers);
        let index = deferred.unwrap_or(index);
        let mut names = self.export_names(index);
        names.sort();
        names.dedup();
        let module = &self.units[index];
        if module.is_public_builtin() {
            names.retain(|name| name != MODULE_EXPORTS);
        }
        let builder = Unit {
            id: format!("{}n", self.units[own].id),
            source: Source {
                name: module.source.name.clone(),
                wants_prelude: true,
                ..Source::default()
            },
            host: module.host.clone(),
            ..Unit::default()
        };
        let global = self.units[own].namespace.expect("asked for");
        let at = self.units.len();
        self.units.push(builder);
        let mut readable = Vec::new();
        let mut hosts = Vec::new();
        for name in names {
            let Some(target) = self.export_target(index, &name) else { continue };
            let alias = format!("%export:{name}");
            // A host function it passes on is a property as any other: a function value.
            if let Binds::Host { export, .. } = &target {
                hosts.push((alias.clone(), export.clone()));
            }
            self.bind(at, alias.clone(), target);
            readable.push((name, alias));
        }
        self.make_host_values(at, hosts);
        let made = if deferred.is_some() { modules::DEFERRED } else { modules::NAMESPACE };
        let mut statements = modules::namespace_statements(made, &readable);
        if deferred.is_some() {
            let mut graph = ImportGraph::default();
            let root = graph.add(&self.units, index);
            let graph = self.graph_text(at, &graph);
            statements.extend(modules::synthesize(&format!("const $$vela_namespace = $$vela_defer_namespace($$vela_deferred, () => {graph}, {root});")));
            self.units[at].globals.insert(modules::DEFERRED.into(), Global { slot: self.next_global, mutable: false });
            self.next_global += 1;
        } else if let Some(id) = self.vm_module(index) {
            self.bind(at, "%vm_init".into(), Binds::Function(format!("{}:@init", self.units[index].id)));
            statements.extend(modules::synthesize(&format!("$$vela_vm_linked({id}, $$vela_namespace, $$vela_vm_init);")));
        }
        let mut builder = self.units.pop().expect("pushed above");
        builder.globals.insert(modules::NAMESPACE.into(), global);
        // After the function values, which the getters read.
        builder.source.body.extend(statements.into_iter().map(ast::ModuleItem::Stmt));
        self.compile_unit(&mut builder, false)
    }

    /// Compiles one declared and linked module: its functions and its initializer,
    /// whose name it returns.
    fn compile_unit(&mut self, unit: &mut Unit, wait: bool) -> Result<String> {
        if let Some(library) = unit.library {
            if library.prelude {
                self.prelude()?;
            }
            self.use_library();
            return Ok(format!("{}:@init", library.id));
        }
        let init = format!("{}:@init", unit.id);
        if unit.loaded {
            return Ok(init);
        }
        let part = match unit.apart.take() {
            Some(apart) => {
                self.compile_apart(unit, apart)?;
                Part::Added
            }
            None => Part::Whole,
        };
        self.compile_part(unit, part, wait)?;
        Ok(init)
    }

    /// Compiles `unit`'s own code, or takes what was kept of it, and leaves what the program
    /// adds to it, which runs that.
    fn compile_apart(&mut self, unit: &mut Unit, apart: apart::Apart) -> Result<()> {
        let kept = match apart {
            apart::Apart::Kept(kept) => *kept,
            apart::Apart::Keep { key, around, items, declared } => {
                let body = &mut unit.source.body;
                let added: Vec<_> = body.drain(..body.len() - items).collect();
                let (mut renamed, cells) = apart::renamed(unit);
                let others = std::mem::take(&mut self.module.functions);
                let made = self.compile_part(&renamed, Part::Own, false);
                let functions = std::mem::replace(&mut self.module.functions, others);
                unit.source = std::mem::take(&mut renamed.source);
                unit.source.made.unit.clone_from(&unit.id);
                unit.made = std::mem::take(&mut renamed.made);
                unit.source.body = added;
                made?;
                let kept = apart::Kept::new(*declared, unit, cells, functions);
                unit.made = Vec::new();
                match (&self.code, self.first_global(), kept.bytes()) {
                    (Some(code), Some(first_global), Ok(bytes)) => {
                        let bytes = lint::repl::cache::Blob::new(bytes);
                        code.keep_module(key, &unit.source.text, around, first_global, bytes.clone());
                        // As a later run reads it: its functions wait until they are called.
                        apart::Kept::read(&bytes).unwrap_or(kept)
                    }
                    _ => kept,
                }
            }
        };
        let functions = kept.functions(unit, &unit.source.file_shown());
        let (functions, stubs) = functions.ok_or_else(|| unit.source.error(None, "its code was made for other imports"))?;
        self.module.functions.extend(functions);
        self.stubs.extend(stubs.map(|stubs| (unit.id.clone(), stubs)));
        if unit.commonjs.is_none() {
            unit.symbols.insert("%module_body".into(), Callee::Local(apart::Kept::body(&unit.id)));
            unit.source.body.extend(modules::synthesize("$$vela_module_body();").into_iter().map(ast::ModuleItem::Stmt));
        }
        Ok(())
    }

    fn compile_part(&mut self, unit: &Unit, part: Part, wait: bool) -> Result<()> {
        let source = &unit.source;
        let id = &unit.id;
        let first = self.module.functions.len();
        // What the program adds to a module has none of its calls.
        if part != Part::Added {
            for made in &unit.made {
                self.compile_part(made, Part::Whole, false)?;
            }
        }
        // The prelude's classes, unless the module declares the name itself.
        let prelude = if source.wants_prelude {
            let trusted = unit.host.is_some();
            let gated = if trusted { &[][..] } else { self.target.gated_globals() };
            Some(self.prelude()?.seen_by(trusted, gated))
        } else {
            None
        };
        let symbols = &unit.symbols;
        let mut globals = unit.globals.clone();
        // The prelude calls its own helpers under `%` names (`%arguments_object`). Every
        // other module gets those aliases from the shared prelude; the prelude is
        // compiled with `wants_prelude` false, so it aliases its own globals here.
        if id == PRELUDE {
            let found: Vec<(String, Global)> = HIDDEN_ALIASES
                .iter()
                .filter_map(|&(alias, name)| globals.get(name).copied().map(|global| (alias.to_string(), global)))
                .collect();
            for (alias, global) in found {
                globals.insert(alias, global);
            }
        }
        let globals = Visible { own: globals, prelude };
        let names = Names::of(&source.body);
        let late = wait.then(|| late::Late::new(&source.body));
        let context = Context {
            source,
            symbols,
            globals: &globals,
            names: &names,
            late: late.as_ref(),
            options: self.options,
            prelude: id == PRELUDE,
            added: part == Part::Added,
        };
        // What a script declares, another may change.
        if !source.script && !source.evaluated {
            let functions = source.body.iter().filter_map(|item| match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(declaration))) => {
                    matches!(symbols.get(declaration.ident.sym.as_str()), Some(Callee::Local(_))).then_some(declaration)
                }
                _ => None,
            });
            names.bodies.read_module(functions, &|name| symbols.contains_key(name) || globals.own.contains_key(name));
        }
        let mut statements = Vec::new();
        let reassigned_fns = &unit.reassigned_fns;
        for item in &source.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(declaration))) => {
                    let local = declaration.ident.sym.as_str();
                    if let Some(Callee::Local(name)) = symbols.get(local) {
                        self.compile_module_function(&context, name.clone(), declaration)?;
                    } else if let Some((_, fn_name, _)) = reassigned_fns.iter().find(|(n, _, _)| n == local) {
                        self.compile_module_function(&context, fn_name.clone(), declaration)?;
                    }
                }
                ast::ModuleItem::Stmt(statement) => statements.push(statement),
                ast::ModuleItem::ModuleDecl(_) => {}
            }
        }
        // A CommonJS module's own code is a function its loader calls.
        if part == Part::Own && unit.commonjs.is_some() {
            return Ok(());
        }
        let init = if part == Part::Own { apart::Kept::body(id) } else { format!("{id}:@init") };
        // With a top-level `await`, an async body: its promise settles when the module
        // has run (`evaluateModules` waits for it).
        let meta = Meta {
            is_async: source.top_level_await && part != Part::Added,
            // The initializer is entered by the VM, not as a function value, so it
            // has no closure to remember a realm. It inherits the realm already set.
            realm_bound: false,
            sloppy: source.sloppy,
            ..Meta::default()
        };
        self.module.functions.extend(compile_function(
            init,
            if source.eval { "eval" } else { "<module>" }.into(),
            meta,
            &context,
            None,
            &[],
            false,
            &|builder| {
                // They are there before its imports run, and set once.
                let guard = usize::from(part != Part::Own && unit.globals.contains_key("%evaluated"));
                builder.statements(statements[..guard].iter().copied())?;
                for (_, fn_name, slot) in reassigned_fns.iter().filter(|_| part != Part::Own) {
                    let closure = builder.emit(Op::Closure {
                        function: fn_name.clone(),
                        captures: vec![],
                    });
                    builder.emit(Op::GlobalSet(*slot, closure));
                }
                builder.statements(statements[guard..].iter().copied())
            },
        )?);
        if !unit.made.is_empty() {
            self.place_made(unit, first);
        }
        if let Some(late) = late {
            self.late.insert(id.clone(), (globals, names, late));
        }
        Ok(())
    }

    fn compile_module_function(&mut self, context: &Context<'_>, name: String, declaration: &ast::FnDecl) -> Result<()> {
        let source = context.source;
        let function = &declaration.function;
        let body = function
            .body
            .as_ref()
            .ok_or_else(|| source.error(Some(function.span), "function requires a body"))?;
        if declaration.declare {
            return Err(source.error(Some(function.span), "a declared function has no body to run"));
        }
        let params: Vec<_> = function
            .params
            .iter()
            .map(|parameter| &parameter.pat)
            .collect();
        let meta = Meta {
            js_name: declaration.ident.sym.to_string(),
            length: source
                .lengths
                .get(&function.span.lo)
                .copied()
                .unwrap_or_else(|| desugar::param_length(params.iter().copied())),
            constructible: !function.is_generator && !function.is_async,
            method: false,
            fresh: false,
            generator: function.is_generator,
            is_async: function.is_async,
            source: Some(function.span),
            new_target: source.new_target && uses_new_target(&body.stmts),
            callee: desugar::reads_callee(&body.stmts),
            realm_bound: context.realm_bound(),
            sloppy: source.sloppy && !opens_strict(source, body.span),
            derived: false,
        };
        // A CommonJS module's code, as Node's traces call it.
        let display = if declaration.ident.sym == "%cjs_body" {
            "Object.<anonymous>".to_string()
        } else {
            declaration.ident.sym.to_string()
        };
        let binds_this = uses_this(context.names, function);
        if let Some(late) = context.late
            && late.can_wait((&**function).into(), context.names, &[])
        {
            self.module.functions.push(stub(name.clone(), display.clone(), &meta, (0, 0), context));
            late.defer(name, (&**function).into(), late::Deferred { display, meta, inherited: None, binds_this });
            return Ok(());
        }
        self.module.functions.extend(compile_function(
            name,
            display,
            meta,
            context,
            None,
            &params,
            binds_this,
            &|builder| builder.statements(&body.stmts),
        )?);
        Ok(())
    }

    fn finish(self) -> Module {
        self.finish_with_jobs(Jobs::Last)
    }

    fn finish_with_jobs(mut self, jobs: Jobs) -> Module {
        // Every module's `var` globals are `undefined` from the start, as JavaScript makes
        // them at instantiation: a module required lazily (CommonJS) or read in a cycle
        // before its body ran sees them so.
        let mut instructions = Vec::new();
        let mut next = 0;
        let mut reg = || {
            next += 1;
            Reg(next - 1)
        };
        if !self.var_slots.is_empty() {
            let undefined = reg();
            instructions.push(Instruction {
                dst: undefined,
                op: Op::Undefined,
                loc: Loc::default(),
            });
            for &slot in &self.var_slots {
                instructions.push(Instruction {
                    dst: reg(),
                    op: Op::GlobalInit(slot, undefined),
                    loc: Loc::default(),
                });
            }
        }
        // The target Node version, which the prelude reads as it runs.
        if !self.version_set
            && let Some(version) = self.linked_prelude.and_then(|prelude| prelude.globals.get(NODE_VERSION))
        {
            let number = reg();
            instructions.push(Instruction {
                dst: number,
                op: Op::ConstNumber(f64::from(self.target.node_number())),
                loc: Loc::default(),
            });
            instructions.push(Instruction {
                dst: reg(),
                op: Op::GlobalInit(version.slot, number),
                loc: Loc::default(),
            });
        }
        if !self.version_set
            && let Some(url) = self.linked_prelude.and_then(|prelude| prelude.globals.get(ENTRY_URL))
        {
            let text = reg();
            instructions.push(Instruction {
                dst: text,
                op: Op::ConstString(self.entry_url.encode_utf16().collect()),
                loc: Loc::default(),
            });
            instructions.push(Instruction {
                dst: reg(),
                op: Op::GlobalInit(url.slot, text),
                loc: Loc::default(),
            });
        }
        let planned: HashSet<String> = self.module_plan.iter().flatten().map(|run| run.init.clone()).collect();
        for function in self.initializers {
            if planned.contains(&function) {
                continue;
            }
            instructions.push(Instruction {
                dst: reg(),
                op: Op::Call {
                    function,
                    args: vec![],
                },
                loc: Loc::default(),
            });
        }
        let mut emit = |instructions: &mut Vec<Instruction>, op: Op| {
            let dst = reg();
            instructions.push(Instruction {
                dst,
                op,
                loc: Loc::default(),
            });
            dst
        };
        let async_entry = self.module_plan.is_some();
        if let Some(plan) = self.module_plan.take() {
            // A top-level `await` somewhere: the prelude's `evaluateModules` runs the
            // modules (those that wait for one later), and the entry's result is the
            // promise of the main module's completion value.
            let evaluate = self
                .linked_prelude
                .and_then(|prelude| prelude.globals.get("evaluateModules"))
                .expect("a module with a top-level await loads the prelude")
                .slot;
            let mut inits = Vec::new();
            let mut flags = Vec::new();
            let mut lists = Vec::new();
            let mut urls = Vec::new();
            for ModuleRun { init: function, awaits, dependencies, url } in plan {
                urls.push(emit(&mut instructions, Op::ConstString(url.encode_utf16().collect())));
                inits.push(emit(&mut instructions, Op::Closure { function, captures: vec![] }));
                flags.push(emit(&mut instructions, Op::ConstBoolean(awaits)));
                let items: Vec<Reg> = dependencies
                    .into_iter()
                    .map(|at| emit(&mut instructions, Op::ConstNumber(at as f64)))
                    .collect();
                lists.push(emit(&mut instructions, Op::NewArray(items)));
            }
            let inits = emit(&mut instructions, Op::NewArray(inits));
            let flags = emit(&mut instructions, Op::NewArray(flags));
            let lists = emit(&mut instructions, Op::NewArray(lists));
            let urls = emit(&mut instructions, Op::NewArray(urls));
            let callee = emit(&mut instructions, Op::GlobalGet(evaluate));
            emit(&mut instructions, Op::CallValue {
                callee,
                args: vec![inits, flags, lists, urls],
            });
        }
        let result = instructions
            .last()
            .expect("source graph always has an initializer")
            .dst;
        let entry = |name: &str, instructions, result| Function {
            name: name.into(),
            display: String::new(),
            file: String::new(),
            shown: Shown::Helper,
            locals: 0,
            captures: 0,
            fixed: 0,
            rest: false,
            counting: false,
            names: Vec::new(),
            global_names: Vec::new(),
            derived_this: None,
            parent_cell: None,
            forwarding: false,
            js_name: String::new(),
            length: 0,
            constructible: false,
            fresh: false,
            generator: false,
            is_async: false,
            source: None,
            realm_bound: false,
            sloppy: false,
            blocks: vec![Block {
                id: BlockId(0),
                params: vec![],
                instructions,
                terminator: Terminator::Return(result),
                loc: Loc::default(),
            }],
            type_slots: vec![],
        };
        // Then the job queues, as Node runs them once the main module is done: the
        // prelude's `runJobs`, when a module needed the prelude. The event loop's turns
        // come after, from the host, through `TURN`.
        if !matches!(jobs, Jobs::None) && let Some(run_jobs) = self.linked_prelude.and_then(|prelude| prelude.globals.get("runJobs")) {
            let mut apart = Vec::new();
            let (body, callee, es_module, done) = match jobs {
                Jobs::Apart(_) => (&mut apart, Reg(0), Reg(1), Reg(2)),
                _ => (&mut instructions, reg(), reg(), reg()),
            };
            body.push(Instruction {
                dst: callee,
                op: Op::GlobalGet(run_jobs.slot),
                loc: Loc::default(),
            });
            body.push(Instruction {
                dst: es_module,
                op: Op::ConstBoolean(!self.entry_commonjs),
                loc: Loc::default(),
            });
            body.push(Instruction {
                dst: done,
                op: Op::CallValue {
                    callee,
                    args: vec![es_module],
                },
                loc: Loc::default(),
            });
            if let Jobs::Apart(name) = jobs {
                self.module.functions.push(entry(name, apart, done));
            }
        }
        self.module.functions.push(entry(ENTRY, instructions, result));
        if async_entry {
            // The mark that the entry's result is a promise (see `vela_ir::ASYNC_ENTRY`).
            self.module.functions.push(Function {
                name: vela_ir::ASYNC_ENTRY.into(),
                display: String::new(),
                file: String::new(),
                shown: Shown::Helper,
                locals: 0,
                captures: 0,
                fixed: 0,
                rest: false,
                counting: false,
                names: Vec::new(),
                global_names: Vec::new(),
                derived_this: None,
                parent_cell: None,
                forwarding: false,
                js_name: String::new(),
                length: 0,
                constructible: false,
                fresh: false,
                generator: false,
                is_async: false,
                source: None,
                realm_bound: false,
                sloppy: false,
                blocks: vec![Block {
                    id: BlockId(0),
                    params: vec![],
                    instructions: vec![Instruction {
                        dst: Reg(0),
                        op: Op::Undefined,
                        loc: Loc::default(),
                    }],
                    terminator: Terminator::Return(Reg(0)),
                    loc: Loc::default(),
                }],
                type_slots: vec![],
            });
        }
        // `APPLY(f, this, args)`, for the host to call functions.
        {
            let (callee, this, args, result) = (Reg(0), Reg(1), Reg(2), Reg(3));
            self.module.functions.push(Function {
                name: APPLY.into(),
                display: String::new(),
                file: String::new(),
                shown: Shown::Helper,
                locals: 0,
                captures: 0,
                fixed: 0,
                rest: false,
                counting: false,
                names: Vec::new(),
                global_names: Vec::new(),
                derived_this: None,
                parent_cell: None,
                forwarding: false,
                js_name: String::new(),
                length: 3,
                constructible: false,
                fresh: false,
                generator: false,
                is_async: false,
                source: None,
                realm_bound: false,
                sloppy: false,
                blocks: vec![Block {
                    id: BlockId(0),
                    params: vec![(callee, Type::Value), (this, Type::Value), (args, Type::Value)],
                    instructions: vec![Instruction {
                        dst: result,
                        op: Op::CallSpread { callee, this, args, lead: Vec::new() },
                        loc: Loc::default(),
                    }],
                    terminator: Terminator::Return(result),
                    loc: Loc::default(),
                }],
                type_slots: vec![],
            });
        }
        // `NATIVE(...args)`: the body of every function with a native body, each a closure
        // whose one cell holds which (see `vela_vm::Cx::new_function`). Both have
        // no source, so `toString` gives `[native code]` as V8 does for native functions.
        for (name, constructible) in [(NATIVE, true), (NATIVE_METHOD, false)] {
            let (args, this, callee, target, result) = (Reg(0), Reg(1), Reg(2), Reg(3), Reg(4));
            self.module.functions.push(Function {
                name: name.into(),
                display: String::new(),
                file: String::new(),
                shown: Shown::Helper,
                // The captured cell is local 0, never read here: the VM reads it from the
                // closure.
                locals: 1,
                captures: 1,
                fixed: 0,
                rest: true,
                counting: false,
                names: Vec::new(),
                global_names: Vec::new(),
                derived_this: None,
                parent_cell: None,
                forwarding: false,
                js_name: String::new(),
                length: 0,
                constructible,
                fresh: false,
                generator: false,
                is_async: false,
                source: None,
                realm_bound: false,
                sloppy: false,
                blocks: vec![Block {
                    id: BlockId(0),
                    params: vec![(args, Type::Value)],
                    instructions: vec![
                        Instruction {
                            dst: this,
                            op: Op::This,
                            loc: Loc::default(),
                        },
                        Instruction {
                            dst: callee,
                            op: Op::Callee,
                            loc: Loc::default(),
                        },
                        Instruction {
                            dst: target,
                            op: Op::Native {
                                name: "newTarget".into(),
                                args: vec![this],
                            },
                            loc: Loc::default(),
                        },
                        Instruction {
                            dst: result,
                            op: Op::HostCall {
                                module: "vela:native".into(),
                                export: "call".into(),
                                args: vec![callee, this, target, args],
                            },
                            loc: Loc::default(),
                        },
                    ],
                    terminator: Terminator::Return(result),
                    loc: Loc::default(),
                }],
                type_slots: vec![],
            });
        }
        // `TURN(phase, first, thrown)`: one phase of an event loop turn, the prelude's
        // `loopTurn`.
        if let Some(turn) = self.linked_prelude.and_then(|prelude| prelude.globals.get("loopTurn")) {
            let (phase, first, thrown, callee, result) = (Reg(0), Reg(1), Reg(2), Reg(3), Reg(4));
            self.module.functions.push(Function {
                name: TURN.into(),
                display: String::new(),
                file: String::new(),
                shown: Shown::Helper,
                locals: 0,
                captures: 0,
                fixed: 0,
                rest: false,
                counting: false,
                names: Vec::new(),
                global_names: Vec::new(),
                derived_this: None,
                parent_cell: None,
                forwarding: false,
                js_name: String::new(),
                length: 3,
                constructible: false,
                fresh: false,
                generator: false,
                is_async: false,
                source: None,
                realm_bound: false,
                sloppy: false,
                blocks: vec![Block {
                    id: BlockId(0),
                    params: vec![(phase, Type::Value), (first, Type::Value), (thrown, Type::Value)],
                    instructions: vec![
                        Instruction {
                            dst: callee,
                            op: Op::GlobalGet(turn.slot),
                            loc: Loc::default(),
                        },
                        Instruction {
                            dst: result,
                            op: Op::CallValue {
                                callee,
                                args: vec![phase, first, thrown],
                            },
                            loc: Loc::default(),
                        },
                    ],
                    terminator: Terminator::Return(result),
                    loc: Loc::default(),
                }],
                type_slots: vec![],
            });
        }
        self.module
    }
}

/// The globals a module's code can name.
struct Visible {
    /// Its own, and the bindings it imports.
    own: Globals,
    /// The prelude's, for names it does not declare.
    prelude: Option<&'static Globals>,
}

struct Context<'a> {
    source: &'a Source,
    symbols: &'a HashMap<String, Callee>,
    globals: &'a Visible,
    /// The module's names, and those each function mentions.
    names: &'a Names,
    options: Options,
    /// The functions left for later, when some may be.
    late: Option<&'a late::Late>,
    /// Compiling the prelude, where `__vela_intrinsics` is an intrinsic.
    prelude: bool,
    /// Compiling what a program adds to a module ([Part::Added]).
    added: bool,
}

impl Context<'_> {
    /// User code, which remembers the `vm` realm that created each function.
    fn realm_bound(&self) -> bool {
        !self.prelude && !self.source.name.starts_with("host:")
    }

    /// The native that says whether iterating a value is reading an array by index. The
    /// library's own arrays are read so whatever a program did to `Array.prototype`.
    fn array_check(&self) -> &'static str {
        if self.realm_bound() { "arrayIterates" } else { "arrayItself" }
    }

    /// The native that says whether a `for...of` over a value reads it by index: an array, or
    /// in a program a string too.
    fn index_check(&self) -> &'static str {
        if self.realm_bound() { "readsByIndex" } else { "arrayItself" }
    }

    /// The native that says a spread may copy an array by index. Library code keeps
    /// `arrayItself`; user code needs a plain iterator, no index accessor and no hole.
    fn spread_check(&self) -> &'static str {
        if self.realm_bound() { "arraySpreads" } else { "arrayItself" }
    }
}

impl Context<'_> {
    /// The global the module's code means by `name`.
    fn global(&self, name: &str) -> Option<Global> {
        let Visible { own, prelude } = self.globals;
        let shared = || prelude.filter(|_| !self.symbols.contains_key(name))?.get(name);
        own.get(name).or_else(shared).copied()
    }

    /// The file of function `name`, called `display`, what traces show of it, and the name
    /// they show.
    fn place_of(&self, name: &str, display: String, meta: &Meta) -> (String, Shown, String) {
        // What the built-in iterators' `next` does, without its result object.
        let next = match display.as_str() {
            "arrayAdvance" => "Array Iterator.next",
            "pullHelper" => "Iterator.next",
            _ => "",
        };
        if self.prelude && !next.is_empty() {
            return (String::new(), Shown::Next, next.into());
        }
        let (file, shown) = self.file_of(name, &display, meta);
        // The one function that is all of the code `Function` makes has no name for V8.
        let made = shown == Shown::Eval && self.source.script && display == "anonymous";
        let whole = made && meta.source.is_some_and(|span| span.lo.0 == self.source.file.start.0 + 1);
        (file, shown, if whole { "eval".into() } else { display })
    }

    fn file_of(&self, name: &str, display: &str, meta: &Meta) -> (String, Shown) {
        let source = self.source;
        let shown = if self.prelude {
            self.shown_built_in(display, meta)
        } else if source.name.starts_with("host:")
            && display != "<module>"
            && !display.starts_with("new ")
            && meta.source.is_none_or(|span| span.is_dummy())
        {
            // A function made for a host export that is read as a value (`host_value_text`).
            Shown::Native
        } else if source.name == "host:node:internal/intl.ts"
            || source.name.starts_with("host:node:internal/intl/")
            || source.name == "host:node:internal/temporal.ts"
        {
            // Whatever a program calls of these is a built-in; what that calls in turn
            // has no frame (see [Shown::BuiltIn]).
            if meta.js_name.is_empty() { Shown::Native } else { Shown::BuiltIn }
        } else if source.name.starts_with("vela:")
            || source.name.starts_with("host:vela:node/")
            || matches!(source.name.as_str(), "host:node:internal/wasm.ts" | "host:node:internal/modules/module_wrap.ts")
        {
            Shown::Native
        } else if source.commonjs && commonjs_wrapper(name) || display.starts_with('%') || self.added && display == "<module>" {
            Shown::Helper
        } else if source.name == "host:node:internal/bootstrap/node.ts" && display == "eval" {
            Shown::BuiltIn
        } else if source.eval {
            Shown::Eval
        } else {
            Shown::Place
        };
        // The prelude's that Node has in its library. Its tick checkpoint is a frame which
        // `util.callbackify` checks for.
        let in_node = match display {
            "processTicksAndRejections" | "queueMicrotask" | "nextTick" => "node:internal/process/task_queues",
            "setTimeout" | "setInterval" | "setImmediate" => "node:timers",
            _ => "",
        };
        let file = if self.prelude && !in_node.is_empty() {
            return (in_node.into(), Shown::Place);
        } else if !matches!(shown, Shown::Place | Shown::Eval) {
            String::new()
        } else if let Some(id) = source.name.strip_prefix("host:") {
            // A built-in's frames name it as Node does: `node:fs`, not its source file.
            id.strip_suffix(".ts").unwrap_or(id).to_string()
        } else {
            source.file_shown()
        };
        (file, shown)
    }

    /// What traces show of the prelude's function `display`. What programs can call is
    /// written as methods, classes and constructor functions there; the other functions
    /// are what it uses itself.
    fn shown_built_in(&self, display: &str, meta: &Meta) -> Shown {
        let host = meta
            .source
            .and_then(|span| span.lo.0.checked_sub(self.source.file.start.0))
            .is_none_or(|at| at as usize >= PRELUDE_HOST);
        let made = display.strip_prefix("new ");
        match display {
            // V8's own code for these has no frame.
            "apply" | "call" | "construct" | "new Array" | "new Proxy" => Shown::Helper,
            "Error.captureStackTrace" => Shown::Native,
            // An error is made where `new` is.
            _ if made.is_some_and(|class| class.ends_with("Error")) => Shown::Native,
            _ if !host
                && (meta.method
                    || made.is_some()
                    || meta.constructible && display.starts_with(|first: char| first.is_ascii_uppercase())) =>
            {
                Shown::BuiltIn
            }
            _ => Shown::Helper,
        }
    }

    fn text_of(&self, meta: &Meta) -> Option<SourceText> {
        meta.source.filter(|_| !self.prelude && !self.source.native).and_then(|span| self.source.text_of(span))
    }
}

/// A function to compile when it is called (see [late]): all of it but its code.
fn stub(name: String, display: String, meta: &Meta, (captures, fixed): (u32, u32), context: &Context<'_>) -> Function {
    let (file, shown, display) = context.place_of(&name, display, meta);
    Function {
        file,
        shown,
        name,
        display,
        locals: captures,
        captures,
        fixed,
        rest: false,
        counting: false,
        names: Vec::new(),
        global_names: Vec::new(),
        derived_this: None,
        parent_cell: None,
        forwarding: false,
        js_name: meta.js_name.clone(),
        length: meta.length,
        constructible: meta.constructible,
        fresh: meta.fresh,
        generator: meta.generator,
        is_async: meta.is_async,
        source: context.text_of(meta),
        realm_bound: meta.realm_bound,
        sloppy: meta.sloppy,
        blocks: Vec::new(),
        type_slots: Vec::new(),
    }
}

/// Whether a function's body starts with a directive prologue that includes `"use strict"`.
/// Read from the text: earlier passes drop the directive.
fn opens_strict(source: &Source, body: Span) -> bool {
    source
        .text_of(body)
        .is_some_and(|text| text.get().strip_prefix('{').is_some_and(has_use_strict_directive))
}

/// Whether `text` starts, after a `#!` line, with a directive prologue that includes `"use strict"`.
pub(crate) fn has_use_strict_directive(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = if text.starts_with("#!") { text.find(['\n', '\r', '\u{2028}', '\u{2029}']).unwrap_or(text.len()) } else { 0 };
    let skip = |index: &mut usize| {
        while *index < bytes.len() {
            match bytes[*index] {
                b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b => *index += 1,
                b'/' if bytes.get(*index + 1) == Some(&b'/') => {
                    *index += 2;
                    while *index < bytes.len() && bytes[*index] != b'\n' {
                        *index += 1;
                    }
                }
                b'/' if bytes.get(*index + 1) == Some(&b'*') => {
                    *index += 2;
                    while *index + 1 < bytes.len() && !(bytes[*index] == b'*' && bytes[*index + 1] == b'/') {
                        *index += 1;
                    }
                    *index = (*index + 2).min(bytes.len());
                }
                _ => break,
            }
        }
    };
    loop {
        skip(&mut index);
        let Some(&quote) = bytes.get(index) else { return false };
        if quote != b'"' && quote != b'\'' {
            return false;
        }
        let start = index + 1;
        index += 1;
        while index < bytes.len() && bytes[index] != quote {
            // Another directive, which this is no more once it has an escape.
            index += if bytes[index] == b'\\' { 2 } else { 1 };
        }
        if index >= bytes.len() {
            return false;
        }
        let directive = &text[start..index];
        index += 1;
        let end = index;
        skip(&mut index);
        match bytes.get(index) {
            Some(b';') => index += 1,
            None | Some(b'}') => {}
            // A new line ends it, unless the next one carries the expression on.
            Some(next) => {
                let rest = &text[index..];
                let goes_on = b".,([`+-*/%<>=&|^?".contains(next)
                    || rest.starts_with("!=")
                    || ["in", "instanceof"].iter().any(|word| {
                        rest.strip_prefix(word).is_some_and(|after| {
                            !after.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
                        })
                    });
                if goes_on || !text[end..index].contains('\n') {
                    return false;
                }
            }
        }
        if directive == "use strict" {
            return true;
        }
    }
}

/// A property name in a literal or class body.
enum Key {
    Name(Vec<u16>),
    /// Computed or numeric: the VM converts the value.
    Value(Reg),
}

/// Whether a function body reads `new.target`, directly or in an arrow (a nested
/// function or class has its own).
fn uses_new_target(statements: &[ast::Stmt]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_meta_prop_expr(&mut self, meta: &ast::MetaPropExpr) {
            self.0 |= meta.kind == ast::MetaPropKind::NewTarget;
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        // Its `extends` and computed keys are this function's code.
        fn visit_class(&mut self, class: &ast::Class) {
            class.super_class.visit_with(self);
            for member in &class.body {
                match member {
                    ast::ClassMember::Method(method) => method.key.visit_with(self),
                    ast::ClassMember::ClassProp(prop) => prop.key.visit_with(self),
                    _ => {}
                }
            }
        }
    }
    let mut finder = Finder(false);
    statements.visit_with(&mut finder);
    finder.0
}

/// Whether code of the program's may run in a derived constructor before its `super()`,
/// or `super()` may run other than once. A conservative test: a getter, a conversion or
/// an iterator may `new` something as well as a call does. Reading a name is taken to run
/// nothing.
fn may_run_before_super(params: &[&ast::Pat], statements: &[ast::Stmt]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Supers(u32);
    impl Visit for Supers {
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            self.0 += u32::from(matches!(call.callee, ast::Callee::Super(_)));
            call.visit_children_with(self);
        }
        // Their `super()` is not this constructor's.
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_class(&mut self, _: &ast::Class) {}
    }
    let mut supers = Supers(0);
    statements.visit_with(&mut supers);
    let plain = |param: &&ast::Pat| match param {
        ast::Pat::Ident(_) => true,
        ast::Pat::Rest(rest) => rest.arg.is_ident(),
        _ => false,
    };
    // None to be seen: a direct `eval` may hold it.
    if supers.0 != 1 || !params.iter().all(plain) {
        return true;
    }
    for statement in statements {
        if let ast::Stmt::Expr(statement) = statement
            && let ast::Expr::Call(call) = &*statement.expr
            && matches!(call.callee, ast::Callee::Super(_))
        {
            return !call.args.iter().all(|arg| arg.spread.is_none() && inert(&arg.expr));
        }
        if !inert_statement(statement) {
            return true;
        }
    }
    true
}

/// Whether `statement` cannot run code and go on. A `throw` does not go on.
fn inert_statement(statement: &ast::Stmt) -> bool {
    match statement {
        ast::Stmt::Empty(_) | ast::Stmt::Throw(_) => true,
        ast::Stmt::Expr(statement) => inert(&statement.expr),
        ast::Stmt::Return(statement) => statement.arg.as_deref().is_none_or(inert),
        ast::Stmt::Block(block) => block.stmts.iter().all(inert_statement),
        ast::Stmt::If(statement) => {
            inert(&statement.test) && inert_statement(&statement.cons) && statement.alt.as_deref().is_none_or(inert_statement)
        }
        ast::Stmt::Decl(ast::Decl::Var(declaration)) => {
            declaration.decls.iter().all(|one| one.name.is_ident() && one.init.as_deref().is_none_or(inert))
        }
        _ => false,
    }
}

/// Whether evaluating `expression` runs no code of the program's.
fn inert(expression: &ast::Expr) -> bool {
    match expression {
        ast::Expr::Lit(_) | ast::Expr::Ident(_) | ast::Expr::Fn(_) | ast::Expr::Arrow(_) => true,
        ast::Expr::Paren(paren) => inert(&paren.expr),
        ast::Expr::Tpl(template) => template.exprs.is_empty(),
        ast::Expr::Unary(unary) => {
            matches!(unary.op, ast::UnaryOp::Bang | ast::UnaryOp::TypeOf | ast::UnaryOp::Void) && inert(&unary.arg)
        }
        ast::Expr::Bin(binary) => {
            use ast::BinaryOp::*;
            matches!(binary.op, EqEqEq | NotEqEq | LogicalAnd | LogicalOr | NullishCoalescing)
                && inert(&binary.left)
                && inert(&binary.right)
        }
        ast::Expr::Cond(cond) => inert(&cond.test) && inert(&cond.cons) && inert(&cond.alt),
        ast::Expr::Assign(assign) => {
            assign.op == ast::AssignOp::Assign
                && matches!(assign.left, ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(_)))
                && inert(&assign.right)
        }
        ast::Expr::Array(array) => {
            array.elems.iter().flatten().all(|element| element.spread.is_none() && inert(&element.expr))
        }
        ast::Expr::Object(object) => object.props.iter().all(|prop| match prop {
            ast::PropOrSpread::Prop(prop) => match &**prop {
                ast::Prop::Shorthand(_) => true,
                ast::Prop::KeyValue(pair) => !pair.key.is_computed() && inert(&pair.value),
                _ => false,
            },
            ast::PropOrSpread::Spread(_) => false,
        }),
        _ => false,
    }
}

/// Whether a function body uses its own `this` (or `super`), directly or through
/// arrows. When the scan gives up, assume it does.
fn uses_this(names: &Names, function: &ast::Function) -> bool {
    function_names(names, function).is_none_or(|names| names.contains(&THIS))
}

/// What `function` mentions, its own `this` included: as read when the module was, or
/// read now for a copy made while lowering.
fn function_names<'a>(names: &'a Names, function: &ast::Function) -> Option<NameSet<'a>> {
    match names.function(function) {
        Some(known) => known.map(Into::into),
        None => Mentions::of(names, |names| names.function_body(function)).map(Into::into),
    }
}

/// Whether a base class constructor starts by assigning every field, in declaration
/// order, none of which has an initializer: `x: number; y: number; constructor(x, y) {
/// this.x = x; this.y = y; }`. Setting them to `undefined` first is then unobservable
/// (`this` has not escaped while the right sides do not mention it), so it is skipped and
/// the object takes the same structures either way.
fn assigned_first(names: &Names, fields: &[FieldInit], statements: &[ast::Stmt]) -> bool {
    !fields.is_empty()
        && fields.len() <= statements.len()
        && fields.iter().zip(statements).all(|(field, statement)| {
            let FieldInit::Public(field) = field else {
                return false;
            };
            let name = match &field.key {
                ast::PropName::Ident(name) => name.sym.as_str(),
                ast::PropName::Str(name) => match name.value.as_str() {
                    Some(name) => name,
                    None => return false,
                },
                _ => return false,
            };
            let ast::Stmt::Expr(ast::ExprStmt { expr, .. }) = statement else {
                return false;
            };
            let ast::Expr::Assign(assign) = &**expr else {
                return false;
            };
            let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) = &assign.left
            else {
                return false;
            };
            field.value.is_none()
                && assign.op == ast::AssignOp::Assign
                && matches!(&*member.obj, ast::Expr::This(_))
                && matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == *name)
                && Mentions::of(names, |names| names.expr(&assign.right))
                    .is_some_and(|names| !names.contains(&THIS))
        })
}

/// What `a + b + ...` comes to (see `Compiler::sum`).
enum Sum {
    /// Primitives to join: one of the first two is a string.
    Text(Vec<Reg>),
    Value(ExprValue),
}

/// The additions of `a + b + c`, the last first, when one adds a literal string; none for
/// other expressions.
fn text_sum(binary: &ast::BinExpr) -> Vec<&ast::BinExpr> {
    let literal = |expr: &ast::Expr| matches!(expr, ast::Expr::Lit(ast::Lit::Str(_)) | ast::Expr::Tpl(_));
    let mut spine = vec![];
    let mut next = Some(binary);
    while let Some(sum) = next.filter(|sum| sum.op == ast::BinaryOp::Add) {
        spine.push(sum);
        next = match &*sum.left {
            ast::Expr::Bin(left) => Some(left),
            _ => None,
        };
    }
    if !spine.iter().any(|sum| literal(&sum.left) || literal(&sum.right)) {
        spine.clear();
    }
    spine
}

fn has_spread(args: &[ast::ExprOrSpread]) -> bool {
    args.iter().any(|arg| arg.spread.is_some())
}

/// A string's UTF-16 code units.
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Where an assignment or update writes.
/// What a class's constructor sets up on each instance, in order (see `init_fields`).
#[derive(Clone)]
enum FieldInit {
    /// `name = value`, or `[key] = value` with the key evaluated when the class was (the
    /// key then reads its `%fkey<n>` binding).
    Public(ast::ClassProp),
    /// `#name = value`.
    Private(ast::PrivateProp),
    /// Private method `#name` (`method`), or its getter and setter, added before the
    /// fields: the functions are in the bindings `private_function` names.
    Method { name: String, method: bool, getter: bool, setter: bool },
}

/// A class's static field or block, run after its methods are defined.
enum StaticElement<'a> {
    Field(Key, &'a ast::ClassProp),
    Private(&'a ast::PrivateProp),
    Block(&'a ast::StaticBlock),
}

/// The binding holding private method `#name`'s function (or its getter or setter).
fn private_function(name: &str, kind: ast::MethodKind) -> String {
    match kind {
        ast::MethodKind::Method => format!("%#{name}:fn"),
        ast::MethodKind::Getter => format!("%#{name}:get"),
        ast::MethodKind::Setter => format!("%#{name}:set"),
    }
}

enum Place {
    Local(ast::Ident),
    /// A named property of the object in the register.
    Prop(Reg, Vec<u16>),
    /// A computed property: object and key registers.
    Index(Reg, Reg),
    /// A private member `#x`: object and private-name symbol registers.
    Private(Reg, Reg),
    /// `super.x` or `super[key]`: home object, `this`, and the raw (unconverted) key.
    Super { home: Reg, receiver: Reg, key: Reg, named: bool },
}

#[derive(Clone, Copy)]
struct ExprValue {
    reg: Reg,
    /// The IR type of `reg`, proven by the operation that produced it.
    ty: Type,
}

#[derive(Clone, Copy)]
struct Binding {
    slot: u32,
    mutable: bool,
    /// Nothing writes it once it has its first value, or for a `var` the one that is not `undefined`:
    /// no assignment in the file has its name. Those that `eval` and `with` make are written out by now.
    fixed: bool,
    /// The TypeScript annotation, if any. Evidence only.
    annotation: Option<Type>,
    /// Typed copy only: the concrete type this initialized, uncaptured slot always holds.
    typed: Option<Type>,
    /// A module-level `let` or `const`: `slot` numbers the global, not a local.
    global: bool,
    /// Its declaration (see [pure::Bodies::declare]); 0 when nothing asks.
    id: u32,
    kind: Declared,
}

/// What a call of a function that reads the binding, or is in it, may take for granted.
#[derive(Clone, Copy, PartialEq)]
enum Declared {
    Plain,
    /// A `var` or parameter: it has a value from the start.
    Variable,
    /// A function that may have a [pure::Body].
    Function,
    /// One that has, which reads variables.
    Reader,
    /// A function expression's own name, which sloppy code assigns in vain.
    OwnName,
}

/// Module-level bindings by name.
type Globals = HashMap<String, Global>;

#[derive(Clone, Copy, PartialEq)]
struct Global {
    slot: u32,
    mutable: bool,
}

/// The names `var` declares in `statements`, nested blocks included and nested functions
/// not, in order and as often as they are declared.
fn var_names<'s>(statements: impl IntoIterator<Item = &'s ast::Stmt>, out: &mut Vec<&'s ast::Ident>) {
    for statement in statements {
        match statement {
            ast::Stmt::Decl(ast::Decl::Var(declaration)) => var_declaration(declaration, out),
            ast::Stmt::Block(block) => var_names(&block.stmts, out),
            ast::Stmt::If(statement) => {
                var_names([&*statement.cons], out);
                if let Some(alternate) = &statement.alt {
                    var_names([&**alternate], out);
                }
            }
            ast::Stmt::While(statement) => var_names([&*statement.body], out),
            ast::Stmt::DoWhile(statement) => var_names([&*statement.body], out),
            ast::Stmt::For(statement) => {
                if let Some(ast::VarDeclOrExpr::VarDecl(declaration)) = &statement.init {
                    var_declaration(declaration, out);
                }
                var_names([&*statement.body], out);
            }
            ast::Stmt::ForOf(statement) => {
                if let ast::ForHead::VarDecl(declaration) = &statement.left {
                    var_declaration(declaration, out);
                }
                var_names([&*statement.body], out);
            }
            ast::Stmt::Labeled(statement) => var_names([&*statement.body], out),
            ast::Stmt::Switch(statement) => {
                for case in &statement.cases {
                    var_names(&case.cons, out);
                }
            }
            ast::Stmt::Try(statement) => {
                var_names(&statement.block.stmts, out);
                if let Some(catch) = &statement.handler {
                    var_names(&catch.body.stmts, out);
                }
                if let Some(finally) = &statement.finalizer {
                    var_names(&finally.stmts, out);
                }
            }
            _ => {}
        }
    }
}

/// How many values the `var`s of `statements` are declared with, each a step of the function that runs
/// once: one in a loop (`looped`) counts as more.
fn first_values<'s>(statements: impl IntoIterator<Item = &'s ast::Stmt>, looped: bool, out: &mut HashMap<&'s str, u32>) {
    fn declared<'s>(declaration: &'s ast::VarDecl, looped: bool, out: &mut HashMap<&'s str, u32>) {
        if declaration.kind == ast::VarDeclKind::Var {
            for item in declaration.decls.iter().filter(|item| item.init.is_some() || looped) {
                if let ast::Pat::Ident(name) = &item.name {
                    *out.entry(name.id.sym.as_str()).or_default() += if looped { 2 } else { 1 };
                }
            }
        }
    }
    for statement in statements {
        match statement {
            ast::Stmt::Decl(ast::Decl::Var(declaration)) => declared(declaration, looped, out),
            ast::Stmt::Block(block) => first_values(&block.stmts, looped, out),
            ast::Stmt::If(statement) => first_values([&*statement.cons].into_iter().chain(statement.alt.as_deref()), looped, out),
            ast::Stmt::While(statement) => first_values([&*statement.body], true, out),
            ast::Stmt::DoWhile(statement) => first_values([&*statement.body], true, out),
            ast::Stmt::For(statement) => {
                if let Some(ast::VarDeclOrExpr::VarDecl(declaration)) = &statement.init {
                    declared(declaration, looped, out);
                }
                first_values([&*statement.body], true, out);
            }
            ast::Stmt::ForIn(statement) => {
                if let ast::ForHead::VarDecl(declaration) = &statement.left {
                    declared(declaration, true, out);
                }
                first_values([&*statement.body], true, out);
            }
            ast::Stmt::ForOf(statement) => {
                if let ast::ForHead::VarDecl(declaration) = &statement.left {
                    declared(declaration, true, out);
                }
                first_values([&*statement.body], true, out);
            }
            ast::Stmt::Labeled(statement) => first_values([&*statement.body], looped, out),
            ast::Stmt::Switch(statement) => statement.cases.iter().for_each(|case| first_values(&case.cons, looped, out)),
            ast::Stmt::Try(statement) => {
                first_values(&statement.block.stmts, looped, out);
                if let Some(catch) = &statement.handler {
                    first_values(&catch.body.stmts, looped, out);
                }
                if let Some(finally) = &statement.finalizer {
                    first_values(&finally.stmts, looped, out);
                }
            }
            _ => {}
        }
    }
}

fn var_declaration<'s>(declaration: &'s ast::VarDecl, out: &mut Vec<&'s ast::Ident>) {
    if declaration.kind != ast::VarDeclKind::Var || declaration.declare {
        return;
    }
    for item in &declaration.decls {
        if let ast::Pat::Ident(binding) = &item.name {
            out.push(&binding.id);
        }
    }
}

type Scope = NameMap<Binding>;

/// The names `hoist` declares for one scope's `statements`.
fn lexical_names<'s>(statements: impl IntoIterator<Item = &'s ast::Stmt>, out: &mut Vec<&'s ast::Ident>) {
    for statement in statements {
        match statement {
            ast::Stmt::Decl(ast::Decl::Var(declaration))
                if declaration.kind != ast::VarDeclKind::Var && !declaration.declare =>
            {
                out.extend(declaration.decls.iter().filter_map(|item| match &item.name {
                    ast::Pat::Ident(binding) => Some(&binding.id),
                    _ => None,
                }));
            }
            ast::Stmt::Decl(ast::Decl::Fn(declaration)) => out.push(&declaration.ident),
            ast::Stmt::Decl(ast::Decl::Class(declaration)) if !declaration.declare => out.push(&declaration.ident),
            _ => {}
        }
    }
}

/// How many of a closure's variables are never written: they come first.
fn fixed_first(bindings: &[(NameId, Binding)]) -> u32 {
    bindings.iter().take_while(|(_, binding)| binding.fixed).count() as u32
}

/// What a closure sees of the scopes around it.
struct Inherited {
    bindings: Vec<(NameId, Binding)>,
    /// The names in scope there that its body does not mention, so does not capture.
    /// Looking one up is a bug in [Mentions].
    #[cfg(debug_assertions)]
    unseen: HashSet<NameId>,
}

/// A point in the generic copy, just before a local write, where the typed copy resumes
/// when that write fails its guard. The block's parameters are the statement's live values.
#[derive(Clone, Copy)]
struct Resume {
    block: BlockId,
    live: usize,
}

enum Mode {
    /// Generic JavaScript operations only. When `resumable`, every local write starts a
    /// new block so the typed copy can deoptimize into it.
    Generic { resumable: bool },
    /// Uses type evidence. A failed guard jumps into the generic copy, which shares the frame.
    Typed {
        entry: BlockId,
        resumes: Vec<Resume>,
        captured: HashSet<u32>,
    },
}

struct OpenBlock {
    id: BlockId,
    params: Vec<(Reg, Type)>,
    instructions: Vec<Instruction>,
}

/// Whether `expression` always gives `true` or `false`, if anything.
fn is_boolean(expression: &ast::Expr) -> bool {
    use ast::BinaryOp::*;
    match expression.unwrap_parens() {
        ast::Expr::Unary(unary) => matches!(unary.op, ast::UnaryOp::Bang | ast::UnaryOp::Delete),
        ast::Expr::Bin(binary) => match binary.op {
            EqEq | NotEq | EqEqEq | NotEqEq | Lt | LtEq | Gt | GtEq | In | InstanceOf => true,
            LogicalAnd | LogicalOr => is_boolean(&binary.left) && is_boolean(&binary.right),
            _ => false,
        },
        _ => false,
    }
}

/// Whether a constant is truthy, and whether it is `null`.
fn constant(expression: &ast::Expr) -> Option<(bool, bool)> {
    let expression = expression.unwrap_parens();
    if let ast::Expr::Bin(binary) = expression {
        return match (binary.op, constant(&binary.left)?) {
            (ast::BinaryOp::LogicalAnd, (true, _)) | (ast::BinaryOp::LogicalOr, (false, _)) => constant(&binary.right),
            _ => None,
        };
    }
    match expression.as_lit()? {
        ast::Lit::Null(_) => Some((false, true)),
        ast::Lit::Bool(value) => Some((value.value, false)),
        ast::Lit::Num(value) => Some((value.value != 0.0 && !value.value.is_nan(), false)),
        ast::Lit::Str(value) => Some((!value.value.is_empty(), false)),
        _ => None,
    }
}

/// The name `expression` reads before it does anything else. V8 gives the first thing a
/// statement does the statement's place, and reading a name has none of its own: when `x` is
/// not defined, `return !x` fails at the `return`.
fn first_name(expression: &ast::Expr) -> Option<Span> {
    match expression {
        ast::Expr::Ident(name) => (!name.span.is_dummy()).then_some(name.span),
        ast::Expr::Paren(inner) => first_name(&inner.expr),
        ast::Expr::TsAs(inner) => first_name(&inner.expr),
        ast::Expr::TsNonNull(inner) => first_name(&inner.expr),
        ast::Expr::TsSatisfies(inner) => first_name(&inner.expr),
        ast::Expr::Unary(unary) => first_name(&unary.arg),
        ast::Expr::Update(update) => first_name(&update.arg),
        // V8 leaves out a side that a constant decides.
        ast::Expr::Bin(binary) => first_name(match (binary.op, constant(&binary.left)) {
            (ast::BinaryOp::LogicalAnd, Some((true, _)))
            | (ast::BinaryOp::LogicalOr, Some((false, _)))
            | (ast::BinaryOp::NullishCoalescing, Some((_, true))) => &binary.right,
            _ => &binary.left,
        }),
        ast::Expr::Cond(choice) => first_name(match constant(&choice.test) {
            Some((true, _)) => &choice.cons,
            Some((false, _)) => &choice.alt,
            None => &choice.test,
        }),
        ast::Expr::Seq(sequence) => first_name(sequence.exprs.first()?),
        ast::Expr::Member(member) => first_name(&member.obj),
        ast::Expr::New(made) => first_name(&made.callee),
        ast::Expr::TaggedTpl(tagged) => first_name(&tagged.tag),
        ast::Expr::Await(waited) => first_name(&waited.arg),
        ast::Expr::Yield(given) => first_name(given.arg.as_ref()?),
        ast::Expr::Tpl(template) if template.quasis.first()?.raw.is_empty() => first_name(template.exprs.first()?),
        ast::Expr::Array(array) => array.elems.first()?.as_ref().filter(|item| item.spread.is_some()).and_then(|item| first_name(&item.expr)),
        ast::Expr::Assign(assignment) if assignment.op == ast::AssignOp::Assign && assignment.left.as_ident().is_some() => first_name(&assignment.right),
        ast::Expr::OptChain(chain) => match &*chain.base {
            ast::OptChainBase::Member(member) => first_name(&member.obj),
            ast::OptChainBase::Call(call) => first_name(&call.callee),
        },
        ast::Expr::Call(call) => match &call.callee {
            // An `import()` has a place of its own.
            ast::Callee::Expr(callee) if matches!(&**callee, ast::Expr::Ident(name) if name.sym.starts_with("%dyn:")) => None,
            // What another expression was rewritten into.
            ast::Callee::Expr(callee) if matches!(&**callee, ast::Expr::Ident(name) if name.sym.starts_with('%')) => first_name(&call.args.first()?.expr),
            ast::Callee::Expr(callee) => first_name(callee),
            _ => None,
        },
        _ => None,
    }
}

struct Builder<'a> {
    name: String,
    /// The name stack traces show.
    display: String,
    /// Where the code being lowered came from: instructions emitted now get it.
    loc: Loc,
    /// The display name for the next closure: set where a function gets a name from its
    /// context (`const f = () => ...`, a method), taken by `closure`.
    name_hint: Option<String>,
    /// The next closure's `name` when it is not what `name_hint` ends in (`"a.b"`, a
    /// class's `get x`); set with `name_hint` by `name_next`.
    js_name_next: Option<String>,
    /// Trace-only name inferred from an enclosing member assignment (`a.b = () => ...`).
    inferred_name: Option<String>,
    /// The local whose `this` only `super()` sets (see `Function::derived_this`).
    derived_this: Option<u32>,
    /// See `Function::parent_cell`.
    parent_cell: Option<u32>,
    /// See `Function::forwarding`.
    forwarding: bool,
    /// The next closure is a derived class's written constructor.
    derived_next: bool,
    /// A derived class's constructor: `super()` may replace `this`, which it returns.
    derived_ctor: bool,
    /// The next closure's source text (see `Meta::source`).
    source_next: Option<Span>,
    /// The next closure reads `new.target` (see `Meta::new_target`).
    new_target_next: bool,
    /// The next function's body reads `%callee` (see [`Meta::callee`]).
    callee_next: bool,
    /// The next closure is a class method or constructor, which is always strict.
    strict_method_next: bool,
    /// The slot of a sloppy function's own `this` (see `fill_sloppy_this`).
    sloppy_this: Option<u32>,
    context: &'a Context<'a>,
    mode: Mode,
    blocks: Vec<Block>,
    slots: Vec<TypeSlot>,
    current: OpenBlock,
    /// Values of the current statement, in evaluation order. Both copies push exactly one
    /// value per evaluated expression, so positions line up at every resume point.
    live: Vec<(Reg, Type)>,
    scopes: Vec<Scope>,
    /// See [Inherited].
    #[cfg(debug_assertions)]
    unseen: HashSet<NameId>,
    reachable: bool,
    next_reg: u32,
    next_block: u32,
    locals: u32,
    captures: u32,
    /// See `Function::fixed`.
    fixed: u32,
    children: Vec<Function>,
    next_closure: u32,
    completion: Option<Reg>,
    /// The type `completion` had when made, to carry it through branches.
    completion_ty: Type,
    /// An async module initializer's completion value, in a local.
    completion_slot: Option<u32>,
    /// A local with the completion value of code compiled at runtime, when statements
    /// inside others may decide it (`if`, `try`, loops).
    nested_completion: Option<u32>,
    /// The names the statements around read before anything else, and where each is said to
    /// be read: at its statement's start (see [first_name]).
    first_names: Vec<(BytePos, Loc)>,
    /// Where the statement being lowered starts: the place of what has none of its own.
    started: Loc,
    /// Local writes lowered so far; numbers the resume points.
    sites: usize,
    /// Generic copy: resume points by write site.
    resumes: Vec<Resume>,
    /// Generic copy: slots some closure captures. They live in cells and are never typed.
    captured: HashSet<u32>,
    /// Typed copy: how many slots it types. Zero means the copy is not worth emitting.
    typed_slots: usize,
    /// Plain copy: the slots a typed copy would type, if no closure captures them.
    typeable: Vec<u32>,
    /// Typed copy: the copies diverged, so the typed copy is discarded. Plain copy: they
    /// would (see `try_statement`).
    broken: bool,
    /// A branch had only one way to go, so some of the blocks may be unreachable.
    decided: bool,
    /// Closure bodies are compiled by the first pass over a function only.
    compile_children: bool,
    /// Enclosing loops and `switch`es, innermost last: where `break` and `continue` go.
    loops: Vec<Loop>,
    /// Labels for the loop or `switch` about to be lowered.
    pending_labels: Vec<String>,
    /// Open `try` regions, innermost last.
    tries: Vec<TryRegion>,
    /// The array pattern lowered twice right now: its record's name, and whether this copy is
    /// the one for a plain array, which has no record (see `stepped`).
    stepped: Option<(String, bool)>,
    /// Whether the function's `var` bindings are declared yet.
    vars_hoisted: bool,
    /// Each local slot's source name, for error messages.
    local_names: Vec<String>,
    /// The globals it reads, by the names the source has for them (not a built-in's).
    global_names: Vec<(u32, String)>,
    /// What JavaScript sees of the function.
    meta: Meta,
    /// The next `closure` is an ordinary function (`new` can call it), or has this
    /// `length` (desugaring rewrote its parameters).
    constructible_next: bool,
    /// The next closure is a generator function.
    generator_next: bool,
    /// The next closure is an async function.
    async_next: bool,
    /// The `f.apply` whose arguments are being lowered, for their `%applies()`.
    applied: Option<Reg>,
    /// An async function's promise, in a local, and the block its body's `try` throws to.
    async_promise: Option<u32>,
    async_handler: Option<BlockId>,
    /// The next loop body is a `for...of` loop's, whose region `break` leaves.
    closes_on_exit: bool,
    length_next: Option<u32>,
    /// The index in `scopes` of the function's own scope (parameters, `var`s): 1 when
    /// scope 0 holds inherited captures.
    function_scope: usize,
    /// Slots never typed although nothing captures them: a typed slot has no TDZ check,
    /// which is only sound when every use runs after the initializer.
    generic_slots: HashSet<u32>,
    /// In a class constructor: the instance fields, initialized at entry, or after each
    /// `super()` in a derived class.
    class_fields: Vec<FieldInit>,
    /// The last parameter is `...rest`.
    rest: bool,
    /// See `Function::counting`.
    counting: bool,
}

/// Locals a `for...of` keeps for the array, walking and iterator paths.
#[derive(Clone, Copy)]
struct ForOfHeads {
    /// Typed boolean: the array path.
    is_array: u32,
    /// Typed boolean: the walking path, over the store of a plain `Set` or `Map`.
    walks: u32,
    /// The iterator, when the loop takes the iterator path,
    iterator: u32,
    /// and its `next`, read once.
    next: u32,
    /// The `Set`'s store, when the loop takes the walking path.
    store: u32,
    /// The next store position to visit, on the walking path.
    at: u32,
    /// A `Map`'s `[key, value]`, one for all passes, when an array pattern takes it apart
    /// at once and nothing else sees it.
    pair: Option<u32>,
}

/// How leaving a loop's region closes its iterator.
#[derive(Clone, Copy)]
enum Close {
    /// `for...of`: close the iterator, unless the loop runs over an array. A plain
    /// `Set` rebuilds an iterator so a `return` added during the body still runs.
    /// No VM handler.
    Sync(ForOfHeads),
    /// `for await`: the iterator in this local, through `AsyncIteratorClose`, which awaits.
    /// The region is also a VM handler, whose throws close the iterator too.
    Async(u32),
    /// A step of an array pattern: the iterator of the record in this local, if it has one.
    /// The region is also a VM handler.
    Pattern(u32),
}

#[derive(Clone)]
struct Loop {
    /// Where `break` goes.
    exit: BlockId,
    /// Where `continue` goes; none for a `switch` or a labeled block, which `continue`
    /// passes through.
    next: Option<BlockId>,
    /// The labels on the statement, for `break label` and `continue label`.
    labels: Vec<String>,
    /// Whether an unlabeled `break` stops here: loops and `switch` yes, labeled blocks no.
    breakable: bool,
    /// How many `try` regions were open outside it: a jump to it leaves the rest.
    tries: usize,
    /// The same for `break`, which also leaves a `for...of` loop's own region.
    exit_tries: usize,
}

/// An open `try` region, or a `for...of` loop's iterator that `break` and `return` close.
struct TryRegion {
    finally: Option<Finally>,
    /// The loop's iterator, which leaving the region closes.
    close: Option<Close>,
}

/// A `finally`. It is lowered once: every path that leaves its region says how it goes on and
/// jumps there, and a switch after it takes each on. A small one is faster lowered again where
/// a path leaves, so that is done for the first few (see [`is_small`]).
struct Finally {
    block: ast::BlockStmt,
    /// How many scopes and loops were open outside the `try`: what the block's names mean, and
    /// where its `break` goes.
    scopes: usize,
    loops: usize,
    /// How many more paths out may have a copy.
    copies: usize,
    entry: BlockId,
    /// The local that says how: `Finally::DONE`, `Finally::THROWN`, or from `Finally::EXITS` an
    /// index into `exits`.
    kind: u32,
    /// The local with what was thrown or is returned.
    value: u32,
    exits: Vec<Exit>,
}

impl Finally {
    const DONE: usize = 0;
    const THROWN: usize = 1;
    const EXITS: usize = 2;
    /// The most copies for `return`, `break` and `continue`.
    const COPIES: usize = 8;
}

/// Whether `finally` is a few plain expressions: copies of it stay small, and, with no `try`
/// in it, do not multiply.
fn is_small(finally: &ast::BlockStmt) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Size(usize);
    impl Size {
        const MOST: usize = 24;
    }
    impl Visit for Size {
        fn visit_expr(&mut self, expr: &ast::Expr) {
            self.0 += 1;
            if self.0 <= Self::MOST {
                expr.visit_children_with(self);
            }
        }
        fn visit_stmt(&mut self, statement: &ast::Stmt) {
            use ast::Stmt::*;
            match statement {
                Try(_) | While(_) | DoWhile(_) | For(_) | ForIn(_) | ForOf(_) | Switch(_) | Decl(_) => self.0 = usize::MAX / 2,
                _ => statement.visit_children_with(self),
            }
        }
        fn visit_function(&mut self, _: &ast::Function) {
            self.0 = usize::MAX / 2;
        }
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {
            self.0 = usize::MAX / 2;
        }
        fn visit_class(&mut self, _: &ast::Class) {
            self.0 = usize::MAX / 2;
        }
    }
    let mut size = Size(0);
    finally.visit_with(&mut size);
    size.0 <= Size::MOST
}

/// Where `return`, `break` and `continue` go, through the regions they leave.
#[derive(Clone, PartialEq)]
enum Exit {
    /// Out of the function. A derived constructor may refuse the value, at the place given.
    Return(Option<Loc>),
    /// To `block`, with the first `keep` regions still open.
    Jump { block: BlockId, keep: usize },
}

type Body<'s, 'a> = &'s dyn Fn(&mut Builder<'a>) -> Result<()>;

/// Lowers one function. With type evidence the result holds two copies that share one frame:
/// the typed copy is the entry, and every guard it fails jumps into the generic copy at the
/// matching point, so wrong annotations still produce ordinary JavaScript results.
/// What JavaScript sees of a function besides its code (see `vela_ir::Function`).
#[derive(Clone, Default)]
struct Meta {
    js_name: String,
    length: u32,
    constructible: bool,
    /// Written as a method or an accessor, in a class or an object.
    method: bool,
    fresh: bool,
    generator: bool,
    /// An async function: its body runs inside a `try` that rejects its promise, and
    /// `await` suspends it (see `start_async`).
    is_async: bool,
    /// Where its source text is, for `Function.prototype.toString`.
    source: Option<Span>,
    /// Its body reads `new.target` (outside nested non-arrow functions).
    new_target: bool,
    /// User code remembers the `vm` realm that created it.
    realm_bound: bool,
    /// A sloppy function's missing receiver is the realm global.
    sloppy: bool,
    /// Its body reads `%callee`, the function itself (a mapped `arguments`'s `callee`).
    callee: bool,
    /// A derived class's written constructor: `this` is unset until `super()` returns.
    derived: bool,
}

/// A function's `name` property from the name traces show: `Point.norm` is `norm`,
/// `<anonymous>` is empty.
fn js_name(display: &str) -> String {
    match display.strip_prefix("new ").unwrap_or(display) {
        "<anonymous>" | "<module>" => String::new(),
        display => display.rsplit('.').next().unwrap_or(display).to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn compile_function<'a>(
    name: String,
    display: String,
    meta: Meta,
    context: &'a Context<'a>,
    inherited: Option<&Inherited>,
    params: &[&ast::Pat],
    binds_this: bool,
    body: Body<'_, 'a>,
) -> Result<Vec<Function>> {
    let lower = |mode: Mode, next_reg: u32, next_block: u32, compile_children: bool| -> Result<Builder<'a>> {
        let mut builder = Builder::new(name.clone(), context, mode, next_reg, next_block);
        builder.compile_children = compile_children;
        builder.display.clone_from(&display);
        builder.meta = meta.clone();
        builder.inherit(inherited);
        builder.bind_this(binds_this);
        builder.bind_callee();
        builder.parameters(params)?;
        body(&mut builder)?;
        builder.seal_end();
        Ok(builder)
    };
    // Most functions have nothing to type, and this copy is all they need.
    let mut plain = lower(Mode::Generic { resumable: false }, 0, 0, true)?;
    if !context.options.use_type_evidence || plain.broken || !plain.would_type() || !plain.loops() {
        return Ok(plain.into_functions(Vec::new(), Vec::new()));
    }

    let mut generic = lower(Mode::Generic { resumable: true }, 0, 0, false)?;
    let resume_blocks: Vec<BlockId> = generic.resumes.iter().map(|resume| resume.block).collect();
    let mode = Mode::Typed {
        entry: BlockId(0),
        resumes: std::mem::take(&mut generic.resumes),
        captured: plain.captured.clone(),
    };
    let fast = lower(mode, generic.next_reg, generic.next_block, false)?;
    debug_assert!(fast.typed_slots > 0, "{name} was to have typed slots");
    if fast.broken {
        return Ok(plain.into_functions(Vec::new(), Vec::new()));
    }
    // The closure bodies, which the first pass compiled.
    generic.children = std::mem::take(&mut plain.children);
    debug_assert!(fast.children.is_empty());
    let targeted: HashSet<BlockId> = fast
        .blocks
        .iter()
        .flat_map(|block| block.terminator.targets())
        .map(|target| target.block)
        .collect();
    for resume in resume_blocks {
        if !targeted.contains(&resume) {
            merge_into_predecessor(&mut generic.blocks, resume);
        }
    }
    generic.decided |= fast.decided;
    Ok(generic.into_functions(fast.blocks, fast.slots))
}

/// A block a test goes to, and the live values it takes.
struct Way {
    block: BlockId,
    live: Vec<(Reg, Type)>,
}

/// What an arm of a conditional expression passes on: the values live around it, and its own.
type Arm = (Vec<(Reg, Type)>, ExprValue);

/// A call being lowered as its callee's body (see [pure]), once its arguments are evaluated.
struct Reading<'t> {
    callee: &'t ast::Expr,
    /// The callee, when it was read first.
    early: Option<Reg>,
    args: Vec<Reg>,
    tree: pure::Pure,
    /// The body's inputs.
    values: Vec<ExprValue>,
    /// Where the ordinary call is made, and whether anything goes there.
    leave: Way,
    left: bool,
}

/// Calls the module's function `direct`, else the value `dynamic`.
fn call_op(direct: Option<&Callee>, dynamic: Option<Reg>, args: Vec<Reg>) -> Op {
    match direct {
        Some(Callee::Local(function)) => Op::Call { function: function.clone(), args },
        Some(Callee::Host { module, export }) => Op::HostCall { module: module.clone(), export: export.clone(), args },
        None => Op::CallValue { callee: dynamic.expect("dynamic callee"), args },
    }
}

/// The fewest cases a table of them is for: below it, comparing one by one is as fast.
const TABLE_CASES: usize = 4;

/// The cases of `statement`, with their places in it, when each is a number or a string
/// written out: evaluating those does nothing, so they can be looked up at once.
fn literal_cases(statement: &ast::SwitchStmt) -> Option<Vec<(usize, Case)>> {
    let mut cases = Vec::with_capacity(statement.cases.len());
    for (at, case) in statement.cases.iter().enumerate() {
        cases.push((at, match case.test.as_deref() {
            None => continue,
            Some(ast::Expr::Lit(ast::Lit::Num(number))) => Case::Number(number.value),
            Some(ast::Expr::Lit(ast::Lit::Str(text))) => Case::String(text.value.as_wtf8().to_ill_formed_utf16().collect()),
            Some(_) => return None,
        }));
    }
    (cases.len() >= TABLE_CASES).then_some(cases)
}

/// Drops the blocks nothing leads to from the first one. What they hold was compiled all the
/// same: an error in it is one wherever it stands.
fn drop_unreachable(blocks: &mut Vec<Block>, type_slots: &mut Vec<TypeSlot>) {
    let places: HashMap<BlockId, usize> = blocks.iter().enumerate().map(|(at, block)| (block.id, at)).collect();
    let mut reached = vec![false; blocks.len()];
    let mut next = vec![0];
    while let Some(at) = next.pop() {
        if std::mem::replace(&mut reached[at], true) {
            continue;
        }
        let block = &blocks[at];
        let handlers = block.instructions.iter().filter_map(|instruction| match instruction.op {
            Op::TryEnter(handler, _) => Some(handler),
            _ => None,
        });
        next.extend(block.terminator.targets().map(|target| target.block).chain(handlers).map(|id| places[&id]));
    }
    type_slots.retain(|slot| reached[places[&slot.block]]);
    let mut reached = reached.into_iter();
    blocks.retain(|_| reached.next().expect("one a block"));
}

/// Undoes the split at a resume point no guard jumps to. The split passes every live value
/// under its own register, so the joined block reads the same registers it did before.
fn merge_into_predecessor(blocks: &mut Vec<Block>, id: BlockId) {
    let Some(at) = blocks.iter().position(|block| block.id == id) else {
        return;
    };
    let mut predecessors = blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.terminator.targets().any(|t| t.block == id));
    let (Some((before, _)), None) = (predecessors.next(), predecessors.next()) else {
        return;
    };
    let Terminator::Jump(jump) = &blocks[before].terminator else {
        return;
    };
    let same_registers = jump.args.len() == blocks[at].params.len()
        && jump
            .args
            .iter()
            .zip(&blocks[at].params)
            .all(|(arg, (param, _))| arg == param);
    if !same_registers {
        return;
    }
    let resumed = blocks.remove(at);
    let before = if before > at { before - 1 } else { before };
    blocks[before].instructions.extend(resumed.instructions);
    blocks[before].terminator = resumed.terminator;
}

impl<'a> Builder<'a> {
    fn new(
        name: String,
        context: &'a Context<'a>,
        mode: Mode,
        next_reg: u32,
        first_block: u32,
    ) -> Self {
        Self {
            name,
            display: String::new(),
            loc: Loc::default(),
            name_hint: None,
            js_name_next: None,
            inferred_name: None,
            derived_this: None,
            parent_cell: None,
            forwarding: false,
            derived_next: false,
            derived_ctor: false,
            source_next: None,
            new_target_next: false,
            callee_next: false,
            strict_method_next: false,
            sloppy_this: None,
            context,
            mode,
            blocks: vec![],
            slots: vec![],
            live: vec![],
            scopes: vec![Scope::default()],
            #[cfg(debug_assertions)]
            unseen: HashSet::default(),
            reachable: true,
            current: OpenBlock {
                id: BlockId(first_block),
                params: vec![],
                instructions: vec![],
            },
            next_reg,
            next_block: first_block + 1,
            completion: None,
            completion_ty: Type::Value,
            completion_slot: None,
            nested_completion: None,
            first_names: Vec::new(),
            started: Loc::default(),
            locals: 0,
            captures: 0,
            fixed: 0,
            children: vec![],
            next_closure: 0,
            sites: 0,
            resumes: vec![],
            captured: HashSet::default(),
            typed_slots: 0,
            typeable: Vec::new(),
            broken: false,
            decided: false,
            compile_children: true,
            loops: vec![],
            pending_labels: vec![],
            tries: vec![],
            generic_slots: HashSet::default(),
            stepped: None,
            vars_hoisted: false,
            local_names: Vec::new(),
            global_names: Vec::new(),
            meta: Meta::default(),
            constructible_next: false,
            generator_next: false,
            async_next: false,
            applied: None,
            async_promise: None,
            async_handler: None,
            closes_on_exit: false,
            length_next: None,
            function_scope: 0,
            class_fields: Vec::new(),
            rest: false,
            counting: false,
        }
    }

    fn error(&self, node: &impl Spanned, message: impl Into<String>) -> Box<CompileError> {
        self.context.source.error(Some(node.span()), message)
    }

    /// An error the program sees with V8's `message`.
    fn error_as(&self, node: &impl Spanned, message: impl Into<String>, said: String) -> Box<CompileError> {
        self.context.source.error_as(Some(node.span()), message, said)
    }

    fn no_super(&self, call: &ast::CallExpr) -> Box<CompileError> {
        self.error_as(call, "super outside a derived class", "'super' keyword unexpected here".into())
    }

    fn reg(&mut self) -> Reg {
        let reg = Reg(self.next_reg);
        self.next_reg += 1;
        reg
    }

    fn block(&mut self) -> BlockId {
        let id = BlockId(self.next_block);
        self.next_block += 1;
        id
    }

    fn emit(&mut self, op: Op) -> Reg {
        let dst = self.reg();
        let loc = self.loc;
        self.current.instructions.push(Instruction { dst, op, loc });
        dst
    }

    /// `value` with the type it has now: a resume block since it was made may have
    /// widened it (see `write_site`).
    fn refreshed(&self, value: ExprValue) -> ExprValue {
        match self.live.iter().rev().find(|&&(reg, _)| reg == value.reg) {
            Some(&(reg, ty)) => ExprValue { reg, ty },
            None => value,
        }
    }

    fn value(&mut self, op: Op, ty: Type) -> ExprValue {
        let reg = self.emit(op);
        self.live.push((reg, ty));
        ExprValue { reg, ty }
    }

    fn seal(&mut self, terminator: Terminator) {
        let terminator = match terminator {
            // `if (false)`, `while (true)`: there is only one way.
            Terminator::Branch { condition, on_true, on_false }
                if let Some(&Instruction { dst, op: Op::ConstBoolean(value), .. }) = self.current.instructions.last()
                    && dst == condition =>
            {
                self.decided = true;
                Terminator::Jump(if value { on_true } else { on_false })
            }
            terminator => terminator,
        };
        self.blocks.push(Block {
            id: self.current.id,
            params: std::mem::take(&mut self.current.params),
            instructions: std::mem::take(&mut self.current.instructions),
            terminator,
            loc: self.loc,
        });
        self.reachable = false;
    }

    /// Opens a block with no parameters at a statement boundary.
    fn open(&mut self, id: BlockId) {
        self.open_with(id, vec![]);
        self.live.clear();
    }

    /// Opens a block inside a statement. The caller keeps `live` consistent with `params`.
    fn open_with(&mut self, id: BlockId, params: Vec<(Reg, Type)>) {
        self.current = OpenBlock {
            id,
            params,
            instructions: vec![],
        };
        self.reachable = true;
    }

    fn seal_end(&mut self) {
        if let (Some(promise), Some(handler)) = (self.async_promise, self.async_handler) {
            if self.reachable {
                self.emit(Op::TryExit(1));
                if let Some(slot) = self.completion_slot {
                    // The module's completion value, for the program's result.
                    let value = match (self.nested_completion, self.completion) {
                        (Some(nested), _) => self.emit(Op::LocalGet(nested)),
                        (None, Some(_)) => self.emit(Op::LocalGet(slot)),
                        (None, None) => self.emit(Op::Undefined),
                    };
                    let helper = self.read_hidden("%module_done");
                    self.emit(Op::CallValue {
                        callee: helper,
                        args: vec![value],
                    });
                }
                let value = self.emit(Op::Undefined);
                self.async_settle(AsyncOp::Resolve, promise, value);
            }
            // A throw out of the body (or its parameters' defaults) rejects the promise.
            let thrown = self.reg();
            self.open_with(handler, vec![(thrown, Type::Value)]);
            self.live.clear();
            self.async_settle(AsyncOp::Reject, promise, thrown);
            return;
        }
        if self.reachable {
            let reg = match self.completion {
                _ if let Some(slot) = self.nested_completion => self.emit(Op::LocalGet(slot)),
                Some(reg) => reg,
                None if self.derived_ctor => self.this_value(),
                None => self.emit(Op::Undefined),
            };
            let reg = if self.meta.generator { self.last_result(reg) } else { reg };
            self.seal(Terminator::Return(reg));
        }
    }

    /// The generic copy's function, with the typed copy's blocks placed first as the entry.
    fn into_functions(mut self, mut fast: Vec<Block>, mut type_slots: Vec<TypeSlot>) -> Vec<Function> {
        fast.append(&mut self.blocks);
        if self.decided {
            drop_unreachable(&mut fast, &mut type_slots);
        }
        let (file, shown, display) = self.context.place_of(&self.name, self.display, &self.meta);
        let source = self.context.text_of(&self.meta);
        self.children.push(Function {
            name: self.name,
            display,
            file,
            shown,
            locals: self.locals,
            captures: self.captures,
            fixed: self.fixed,
            rest: self.rest,
            counting: self.counting,
            names: self.local_names,
            global_names: self.global_names,
            derived_this: self.derived_this,
            parent_cell: self.parent_cell,
            forwarding: self.forwarding,
            js_name: self.meta.js_name,
            length: self.meta.length,
            constructible: self.meta.constructible,
            fresh: self.meta.fresh,
            generator: self.meta.generator,
            is_async: self.meta.is_async,
            source,
            realm_bound: self.meta.realm_bound,
            sloppy: self.meta.sloppy,
            blocks: fast,
            type_slots,
        });
        self.children
    }

    /// Closure bodies see every enclosing binding as a captured slot.
    fn inherit(&mut self, inherited: Option<&Inherited>) {
        let Some(inherited) = inherited else {
            return;
        };
        let names = self.context.names;
        #[cfg(debug_assertions)]
        self.unseen.clone_from(&inherited.unseen);
        for (symbol, binding) in &inherited.bindings {
            let captured = Binding {
                slot: self.locals,
                typed: None,
                ..*binding
            };
            self.scopes[0].insert(*symbol, captured);
            if *symbol == THIS {
                self.derived_this = Some(self.locals);
            }
            self.name_slot(self.locals, &names.text(*symbol));
            self.locals += 1;
        }
        self.captures = self.locals;
        self.fixed = fixed_first(&inherited.bindings);
        self.scopes.push(Scope::default());
        self.function_scope = 1;
    }

    fn declare(
        &mut self,
        name: &ast::Ident,
        annotation: Option<Type>,
        mutable: bool,
    ) -> Result<u32> {
        let symbol = name.sym.as_str();
        let id = self.context.names.intern(symbol);
        // An inner scope may reuse an outer name (shadowing); one scope may not declare
        // a name twice.
        if self.scopes.last().is_some_and(|scope| scope.contains_key(&id)) {
            let said = format!("Identifier '{symbol}' has already been declared");
            return Err(self.error_as(name, format!("`{symbol}` is already declared in this scope"), said));
        }
        let slot = self.locals;
        self.locals += 1;
        self.name_slot(slot, symbol);
        self.scopes.last_mut().unwrap().insert(
            id,
            Binding {
                slot,
                mutable,
                fixed: !symbol.starts_with('%') && (!self.context.source.uses.assigned.contains(symbol) || self.context.source.uses.kept.contains(&name.span.lo)),
                annotation,
                typed: None,
                global: false,
                id: self.context.names.bodies.declare(),
                kind: Declared::Plain,
            },
        );
        self.emit(Op::LocalDeclare(slot));
        Ok(slot)
    }

    /// Records local `slot`'s source name, unless the program cannot write it.
    fn name_slot(&mut self, slot: u32, name: &str) {
        if name.starts_with('%') && !eval::holds_names(name) {
            return;
        }
        let slot = slot as usize;
        if self.local_names.len() <= slot {
            self.local_names.resize(slot + 1, String::new());
        }
        self.local_names[slot] = name.to_string();
    }

    fn name_global(&mut self, slot: u32, name: &str) {
        let source = &self.context.source.name;
        let library = self.context.prelude || ["node:", "vela:", "host:"].iter().any(|scheme| source.starts_with(scheme));
        // What a namespace reads.
        let name = name.strip_prefix("%export:").unwrap_or(name);
        if !library && (!name.starts_with('%') || eval::holds_names(name)) && !self.global_names.iter().any(|&(known, _)| known == slot) {
            self.global_names.push((slot, name.to_string()));
        }
    }

    fn binding(&self, name: &str) -> Option<Binding> {
        let id = self.context.names.get(name);
        let local = id.and_then(|id| self.scopes.iter().rev().find_map(|scope| scope.get(&id)));
        #[cfg(debug_assertions)]
        assert!(
            local.is_some() || id.is_none_or(|id| !self.unseen.contains(&id)),
            "`{name}` is read in {}, whose scan did not find it",
            self.name
        );
        local.copied().or_else(|| {
            let global = self.context.global(name)?;
            Some(Binding {
                slot: global.slot,
                mutable: global.mutable,
                fixed: false,
                annotation: None,
                typed: None,
                global: true,
                id: 0,
                kind: Declared::Plain,
            })
        })
    }

    /// The outermost scope of a module's top-level code, whose `let` and `const` are globals.
    fn module_scope(&self) -> bool {
        self.scopes.len() == 1 && self.name.ends_with(":@init")
    }

    fn binding_mut(&mut self, name: &str) -> &mut Binding {
        let id = self.context.names.get(name).expect("binding exists");
        self.scopes
            .iter_mut()
            .rev()
            .find_map(|scope| scope.get_mut(&id))
            .expect("binding exists")
    }

    fn parameters(&mut self, parameters: &[&ast::Pat]) -> Result<()> {
        let mut bindings = Vec::new();
        let mut defaults = Vec::new();
        let mut regs = Vec::new();
        for (i, parameter) in parameters.iter().enumerate() {
            let (binding, default) = match parameter {
                ast::Pat::Ident(binding) => (binding, None),
                ast::Pat::Rest(rest) if i + 1 == parameters.len() => match &*rest.arg {
                    ast::Pat::Ident(binding) => {
                        self.rest = true;
                        self.counting = binding.id.sym == desugar::COUNT;
                        (binding, None)
                    }
                    _ => return Err(self.error(*parameter, "only simple parameters are supported")),
                },
                ast::Pat::Assign(assign) => match &*assign.left {
                    ast::Pat::Ident(binding) => (binding, Some(&*assign.right)),
                    _ => return Err(self.error(*parameter, "only simple parameters are supported")),
                },
                _ => return Err(self.error(*parameter, "only simple parameters are supported")),
            };
            if binding.id.sym == "this" {
                return Err(self.error(binding, "TypeScript this parameters are unsupported"));
            }
            let reg = self.reg();
            self.current.params.push((reg, Type::Value));
            regs.push((reg, Type::Value));
            bindings.push(binding);
            defaults.push(default);
        }
        if let Mode::Typed {
            entry, captured, ..
        } = &self.mode
        {
            // Parameters are declared in order, so their slots are known before declaring.
            let entry = *entry;
            let wanted: Vec<_> = bindings
                .iter()
                .enumerate()
                .map(|(i, binding)| {
                    // A defaulted parameter is often `undefined`: checking it at entry would
                    // send those calls to the generic copy. It stays generic instead.
                    annotation(binding).filter(|_| {
                        !captured.contains(&(self.locals + i as u32)) && defaults[i].is_none()
                    })
                })
                .collect();
            self.guard_parameters(entry, &wanted, &mut regs);
        }
        for (i, ((&binding, (reg, ty)), default)) in bindings.iter().zip(regs).zip(&defaults).enumerate() {
            // Of sloppy parameters by one name, the last is the variable.
            if bindings[i + 1..].iter().any(|later| later.id.sym == binding.id.sym) {
                self.locals += 1;
                continue;
            }
            let slot = self.declare(&binding.id, annotation(binding), true)?;
            let parameter = self.binding_mut(binding.id.sym.as_str());
            // A default is stored later, and `arguments` may write it.
            (parameter.kind, parameter.fixed) = (Declared::Variable, false);
            if default.is_none() && annotation(binding).is_some() {
                self.typeable.push(slot);
            }
            if ty == Type::Value {
                self.emit(Op::LocalInit(slot, reg));
            } else {
                self.emit(Op::TypedSet(slot, reg));
                self.binding_mut(binding.id.sym.as_str()).typed = Some(ty);
            }
        }
        self.fill_sloppy_this()?;
        self.start_async();
        for (i, (binding, default)) in bindings.iter().zip(&defaults).enumerate() {
            if let Some(default) = default {
                let later: Vec<&ast::Ident> = bindings[i + 1..].iter().map(|b| &b.id).filter(|name| name.sym != desugar::COUNT).collect();
                self.default_parameter(binding.id.sym.as_str(), default, &later)?;
            }
        }
        Ok(())
    }

    /// `name = default` in a parameter list: when the argument is `undefined`, the
    /// default is evaluated and stored. The parameters after it (`later`) are not
    /// initialized yet when it runs: reading one is a `ReferenceError`, as in JavaScript.
    fn default_parameter(
        &mut self,
        name: &str,
        default: &ast::Expr,
        later: &[&ast::Ident],
    ) -> Result<()> {
        self.live.clear();
        let slot = self.binding(name).expect("declared parameter").slot;
        let current = self.emit(Op::LocalGet(slot));
        let undefined = self.emit(Op::Undefined);
        let missing = self.emit(Op::StrictEq(current, undefined));
        let (set, join) = (self.block(), self.block());
        self.seal(Terminator::Branch {
            condition: missing,
            on_true: Target {
                block: set,
                args: vec![],
            },
            on_false: Target {
                block: join,
                args: vec![],
            },
        });
        self.open(set);
        // Later parameters, still in their TDZ: uninitialized slots shadowing them.
        self.scopes.push(Scope::default());
        for &ident in later {
            self.declare(ident, None, false)?;
        }
        let value = self.expr(default);
        self.scopes.pop();
        let value = value?;
        self.store(name, value, false);
        self.jump_if_reachable(join);
        self.open(join);
        Ok(())
    }

    /// Checks annotated parameters once, at entry. Any mismatch runs the generic copy instead.
    fn guard_parameters(
        &mut self,
        generic_entry: BlockId,
        wanted: &[Option<Type>],
        regs: &mut [(Reg, Type)],
    ) {
        for ty in [Type::Number, Type::String, Type::Boolean] {
            let (checked, rest): (Vec<usize>, Vec<usize>) =
                (0..regs.len()).partition(|&i| wanted[i] == Some(ty));
            if checked.is_empty() {
                continue;
            }
            let values: Vec<Reg> = checked.iter().map(|&i| regs[i].0).collect();
            let mut args = values.clone();
            args.extend(rest.iter().map(|&i| regs[i].0));
            let cont = self.block();
            self.seal(Terminator::Guard {
                ty,
                values,
                on_match: Target { block: cont, args },
                on_other: Target {
                    block: generic_entry,
                    args: regs.iter().map(|&(reg, _)| reg).collect(),
                },
            });
            let fresh: Vec<Reg> = checked.iter().map(|_| self.reg()).collect();
            let mut params: Vec<_> = fresh.iter().map(|&reg| (reg, ty)).collect();
            params.extend(rest.iter().map(|&i| regs[i]));
            self.open_with(cont, params);
            for (&i, &reg) in checked.iter().zip(&fresh) {
                regs[i] = (reg, ty);
                self.slots.push(TypeSlot {
                    block: cont,
                    reg,
                    proposed: ty,
                    evidence: Evidence::Annotation,
                });
            }
            self.typed_slots += checked.len();
        }
    }

    /// The type a typed copy gives a binding its initializer sets to a value of type
    /// `actual`, if any.
    fn initial_type(annotation: Option<Type>, actual: Type) -> Option<Type> {
        match (annotation, actual) {
            (Some(declared), Type::Value) => Some(declared),
            (Some(declared), actual) if declared == actual => Some(declared),
            // A statically wrong annotation would always deoptimize; keep it generic.
            (Some(_), _) | (None, Type::Value) => None,
            (None, actual) => Some(actual),
        }
    }

    /// Plain copy, once lowered: whether a typed copy would type any slot. Exact: until a
    /// typed copy types its first slot, its values have the types they have here.
    fn would_type(&self) -> bool {
        self.typeable.iter().any(|slot| !self.captured.contains(slot) && !self.generic_slots.contains(slot))
    }

    /// Plain copy, once lowered: whether it has a loop. The interpreter's operations on numbers
    /// check their operands, typed or not: typed ones only save something where a loop runs on
    /// them. Without one, a typed copy costs its guards and the moves into its slots.
    fn loops(&self) -> bool {
        let mut seen = HashSet::default();
        self.blocks.iter().any(|block| {
            seen.insert(block.id);
            block.terminator.targets().any(|target| seen.contains(&target.block))
        })
    }

    /// Numbers a local write. The generic copy starts a resume block here.
    fn write_site(&mut self) -> usize {
        let site = self.sites;
        self.sites += 1;
        if let Mode::Generic { resumable: true } = self.mode {
            let block = self.block();
            let args = self.live.iter().map(|&(reg, _)| reg).collect();
            self.seal(Terminator::Jump(Target { block, args }));
            // The typed copy may arrive with more precise types; all are values here.
            for entry in &mut self.live {
                entry.1 = Type::Value;
            }
            self.open_with(block, self.live.clone());
            self.resumes.push(Resume {
                block,
                live: self.live.len(),
            });
        }
        site
    }

    /// Writes `value` (the last live value) to a local and returns it as an expression result.
    fn store(&mut self, symbol: &str, value: ExprValue, init: bool) -> ExprValue {
        let site = self.write_site();
        let value = match self.mode {
            Mode::Generic { resumable: true } => ExprValue {
                reg: value.reg,
                ty: Type::Value,
            },
            _ => value,
        };
        let binding = self
            .binding(symbol)
            .unwrap_or_else(|| panic!("caller resolved the binding `{symbol}`"));
        let slot = binding.slot;
        // A `var`'s first value is stored.
        debug_assert!(init || !binding.fixed || binding.kind == Declared::Variable, "`{symbol}` is written in {}", self.name);
        if binding.global {
            if !init && self.live_global(symbol) {
                self.write_free(symbol, value.reg);
                return value;
            }
            self.emit(if init {
                Op::GlobalInit(slot, value.reg)
            } else {
                Op::GlobalSet(slot, value.reg)
            });
            return value;
        }
        let generic = if init {
            Op::LocalInit(slot, value.reg)
        } else {
            Op::LocalSet(slot, value.reg)
        };
        let Mode::Typed {
            resumes, captured, ..
        } = &self.mode
        else {
            if init && Self::initial_type(binding.annotation, value.ty).is_some() {
                self.typeable.push(slot);
            }
            self.emit(generic);
            return value;
        };
        let target = if !init {
            binding.typed
        } else if captured.contains(&slot) || self.generic_slots.contains(&slot) {
            None
        } else {
            Self::initial_type(binding.annotation, value.ty)
        };
        let resume = resumes.get(site).copied();
        if init {
            self.binding_mut(symbol).typed = target;
            self.typed_slots += usize::from(target.is_some());
        }
        let Some(ty) = target else {
            self.emit(generic);
            return value;
        };
        if value.ty == ty {
            self.emit(Op::TypedSet(slot, value.reg));
            return value;
        }
        let Some(resume) = resume.filter(|resume| resume.live == self.live.len()) else {
            self.broken = true;
            self.emit(generic);
            return value;
        };
        let live: Vec<Reg> = self.live.iter().map(|&(reg, _)| reg).collect();
        let cont = self.block();
        let mut args = vec![value.reg];
        args.extend(&live);
        self.seal(Terminator::Guard {
            ty,
            values: vec![value.reg],
            on_match: Target { block: cont, args },
            on_other: Target {
                block: resume.block,
                args: live,
            },
        });
        let checked = self.reg();
        let mut params = vec![(checked, ty)];
        params.extend(self.live.iter().copied());
        self.open_with(cont, params);
        self.slots.push(TypeSlot {
            block: cont,
            reg: checked,
            proposed: ty,
            evidence: if binding.annotation.is_some() {
                Evidence::Annotation
            } else {
                Evidence::LocalInference
            },
        });
        self.emit(Op::TypedSet(slot, checked));
        value
    }

    fn statements<'b>(
        &mut self,
        statements: impl IntoIterator<Item = &'b ast::Stmt>,
    ) -> Result<()> {
        let statements: Vec<_> = statements.into_iter().collect();
        if self.nested_completion.is_none() && self.module_scope() && self.context.source.evaluated {
            let last = statements.iter().rev().find(|last| !matches!(last, ast::Stmt::Empty(_) | ast::Stmt::Decl(_)));
            if last.is_some_and(|last| !matches!(last, ast::Stmt::Expr(_))) {
                let undefined = self.emit(Op::Undefined);
                self.nested_completion = Some(self.hidden_local(undefined));
            }
        }
        // A generator's parameter prologue runs at the call; the body is instantiated
        // after the start marker, on the first `next()`.
        if self.meta.generator && self.scopes.len() == self.function_scope + 1 {
            return self.generator_statements(statements);
        }
        if self.scopes.len() == self.function_scope + 1 && !self.vars_hoisted {
            self.vars_hoisted = true;
            self.hoist_vars(&statements)?;
        }
        self.hoist(&statements)?;
        self.statement_list(statements)
    }

    /// A generator function's statements: the parameter prologue, the start marker, the
    /// body. Simple parameters leave the marker first, which starts before the body.
    fn generator_statements(&mut self, statements: Vec<&ast::Stmt>) -> Result<()> {
        let marker = statements.iter().position(|statement| desugar::is_generator_start(statement));
        let (prologue, body) = statements.split_at(marker.unwrap_or(0));
        let body = &body[usize::from(marker.is_some())..];
        self.hoist_vars(prologue)?;
        self.hoist(prologue)?;
        self.statement_list(prologue.to_vec())?;
        // A prologue that always throws never makes the generator.
        if !self.reachable {
            return Ok(());
        }
        self.start_generator()?;
        self.vars_hoisted = true;
        self.hoist_vars(body)?;
        self.hoist(body)?;
        self.statement_list(body.to_vec())
    }

    /// `var` bindings: `undefined` from the start of the function. A `var` naming a
    /// parameter is the parameter. At module level they are globals.
    fn hoist_vars(&mut self, statements: &[&ast::Stmt]) -> Result<()> {
        // Module-level ones are `undefined` from the program's start (see `finish`).
        if self.module_scope() {
            return Ok(());
        }
        let mut names = Vec::new();
        var_names(statements.iter().copied(), &mut names);
        let mut values = HashMap::default();
        first_values(statements.iter().copied(), false, &mut values);
        for name in names {
            // A `var` naming a parameter (or repeating an earlier `var`) is that binding;
            // one naming a captured variable shadows it.
            let id = self.context.names.intern(&name.sym);
            let once = values.get(name.sym.as_str()).is_some_and(|&count| count == 1);
            if let Some(known) = self.scopes[self.function_scope].get_mut(&id) {
                known.fixed &= once;
                continue;
            }
            let slot = self.declare(name, None, true)?;
            let variable = self.binding_mut(&name.sym);
            variable.kind = Declared::Variable;
            variable.fixed &= once;
            let undefined = self.emit(Op::Undefined);
            self.emit(Op::LocalInit(slot, undefined));
        }
        Ok(())
    }

    /// Declares the `let`, `const` and function bindings of one scope's statements and
    /// initializes the functions, before any statement runs.
    fn hoist(&mut self, statements: &[&ast::Stmt]) -> Result<()> {
        // In a function's own scope a function declaration may repeat a parameter, a
        // `var` or another function declaration: it is that binding, and the last one
        // declared initializes it. `let`, `const` and `class` still may not.
        let function_top = self.scopes.len() == self.function_scope + 1 && !self.module_scope();
        let lexical = |name: &str| {
            statements.iter().any(|statement| match statement {
                ast::Stmt::Decl(ast::Decl::Var(declaration)) => {
                    declaration.kind != ast::VarDeclKind::Var
                        && declaration.decls.iter().any(|item| {
                            matches!(&item.name, ast::Pat::Ident(binding) if binding.id.sym == name)
                        })
                }
                ast::Stmt::Decl(ast::Decl::Class(declaration)) => declaration.ident.sym == name,
                _ => false,
            })
        };
        // Slots a function declaration stores to rather than initializes.
        let mut initialized = HashSet::default();
        let mut declared = HashSet::default();
        // Those a call may be lowered as the body of.
        let mut small: Vec<pure::Candidate> = Vec::new();
        let fixed = |name: &str| !self.context.source.uses.assigned.contains(name);
        for statement in statements {
            match statement {
                ast::Stmt::Decl(ast::Decl::Var(declaration))
                    if declaration.kind != ast::VarDeclKind::Var
                        && !declaration.declare
                        && !self.module_scope() =>
                {
                    for item in &declaration.decls {
                        let ast::Pat::Ident(binding) = &item.name else {
                            return Err(self.error(item, "destructuring is unsupported"));
                        };
                        self.declare(
                            &binding.id,
                            annotation(binding),
                            declaration.kind == ast::VarDeclKind::Let,
                        )?;
                        if declaration.kind == ast::VarDeclKind::Const
                            && let Some(code) = item.init.as_deref().and_then(pure::Code::of_value)
                        {
                            small.push(self.small(&binding.id.sym, code));
                        }
                    }
                }
                ast::Stmt::Decl(ast::Decl::Fn(declaration)) => {
                    let name = declaration.ident.sym.as_str();
                    // The scope first: `lexical` reads every statement.
                    let repeat = function_top
                        && self.scopes.last().is_some_and(|scope| scope.contains_key(&self.context.names.intern(name)))
                        && !lexical(name);
                    if !repeat {
                        declared.insert(self.declare(&declaration.ident, None, true)?);
                        if fixed(name)
                            && let Some(code) = pure::Code::of(&declaration.function)
                        {
                            small.push(self.small(name, code));
                        }
                        continue;
                    }
                    // Which of them it is changes.
                    let again = self.binding_mut(name);
                    again.fixed = false;
                    if again.kind == Declared::Function {
                        again.kind = Declared::Plain;
                        let id = again.id;
                        small.retain(|function| function.id != id);
                    }
                    if let slot = self.binding(name).unwrap().slot
                        && !declared.contains(&slot)
                    {
                        initialized.insert(slot);
                    }
                }
                ast::Stmt::Decl(ast::Decl::Class(declaration))
                    if !declaration.declare && !self.module_scope() =>
                {
                    let mutable = self.context.source.uses.assigned.contains(declaration.ident.sym.as_str());
                    self.declare(&declaration.ident, None, mutable)?;
                }
                _ => {}
            }
        }
        if !small.is_empty() {
            let names: Vec<(NameId, u32)> = small.iter().map(|function| (function.name, function.id)).collect();
            self.context.names.bodies.read(small, &|name| self.meaning(name));
            for (name, id) in names {
                let kind = match self.context.names.bodies.get(id) {
                    None => Declared::Plain,
                    Some(body) if body.variables.is_empty() => Declared::Function,
                    Some(_) => Declared::Reader,
                };
                self.scopes.last_mut().and_then(|scope| scope.get_mut(&name)).expect("it was declared here").kind = kind;
            }
        }
        for statement in statements {
            if let ast::Stmt::Decl(ast::Decl::Fn(declaration)) = statement {
                self.name_hint = Some(desugar::declared_name(&declaration.ident.sym).to_string());
                let closure = self.function_expr(&declaration.function)?;
                let slot = self.binding(declaration.ident.sym.as_str()).unwrap().slot;
                if initialized.contains(&slot) {
                    self.emit(Op::LocalSet(slot, closure.reg));
                } else {
                    initialized.insert(slot);
                    self.emit(Op::LocalInit(slot, closure.reg));
                }
            }
        }
        Ok(())
    }

    /// Function `name`, which was just declared, as one that may be read where it is called.
    fn small<'t>(&mut self, name: &str, code: pure::Code<'t>) -> pure::Candidate<'t> {
        let binding = self.binding_mut(name);
        binding.kind = Declared::Function;
        let id = binding.id;
        pure::Candidate { name: self.context.names.intern(name), id, code }
    }

    /// What `name` is here, for the body of a function declared here.
    fn meaning(&self, name: &str) -> pure::Meaning {
        match self.binding(name) {
            Some(Binding { global: false, id, kind: Declared::Function | Declared::Reader, .. }) => pure::Meaning::Function(id),
            Some(Binding { global: false, id, kind: Declared::Variable, .. }) => pure::Meaning::Variable(id),
            Some(_) => pure::Meaning::Other,
            None if self.context.symbols.contains_key(name) => {
                self.context.names.bodies.module_id(name).map_or(pure::Meaning::Other, pure::Meaning::Function)
            }
            None if name == "undefined" => pure::Meaning::Undefined,
            None => pure::Meaning::Other,
        }
    }

    /// Lowers statements whose bindings are already hoisted.
    fn statement_list(&mut self, statements: Vec<&ast::Stmt>) -> Result<()> {
        let mut detached = false;
        for statement in statements {
            self.live.clear();
            // Empty statements and declarations keep the value before them, as in
            // JavaScript's completion values (`1; var x;` completes with 1).
            let declaration = matches!(statement, ast::Stmt::Empty(_) | ast::Stmt::Decl(_));
            if self.scopes.len() == 1 && !declaration {
                self.completion = None;
            }
            // A declaration that branches (`const x = a ? b : c`) carries the value
            // before it through its blocks.
            if declaration && let Some(reg) = self.completion {
                self.live.push((reg, self.completion_ty));
            }
            if !self.reachable {
                let id = self.block();
                self.open(id);
                detached = true;
            }
            self.statement(statement)?;
        }
        if detached && self.reachable {
            let undefined = self.emit(Op::Undefined);
            self.seal(Terminator::Return(undefined));
        }
        Ok(())
    }

    /// `function name() {}` as an expression: `name` is bound inside the body only, to
    /// the function itself, through a cell the closure captures. It may reuse an outer
    /// name, the one place a binding shadows another.
    fn named_function_expr(
        &mut self,
        name: &ast::Ident,
        function: &ast::Function,
    ) -> Result<ExprValue> {
        let slot = self.locals;
        self.locals += 1;
        let mut scope = Scope::default();
        scope.insert(
            self.context.names.intern(&name.sym),
            Binding {
                slot,
                mutable: false,
                fixed: true,
                annotation: None,
                typed: None,
                global: false,
                id: 0,
                kind: Declared::OwnName,
            },
        );
        self.scopes.push(scope);
        self.emit(Op::LocalDeclare(slot));
        self.name_hint = Some(name.sym.to_string());
        let closure = self.function_expr(function);
        self.scopes.pop();
        let closure = closure?;
        self.emit(Op::LocalInit(slot, closure.reg));
        Ok(closure)
    }

    fn function_expr(&mut self, function: &ast::Function) -> Result<ExprValue> {
        let body = function
            .body
            .as_ref()
            .ok_or_else(|| self.error(function, "function requires a body"))?;
        let params: Vec<_> = function
            .params
            .iter()
            .map(|parameter| &parameter.pat)
            .collect();
        let mentions = function_names(self.context.names, function);
        let binds_this = mentions.as_ref().is_none_or(|names| names.contains(&THIS));
        self.constructible_next = !function.is_generator && !function.is_async;
        self.generator_next = function.is_generator;
        self.async_next = function.is_async;
        self.length_hint(function.span);
        self.source_next.get_or_insert(function.span);
        self.new_target_next = self.context.source.new_target && uses_new_target(&body.stmts);
        self.callee_next = desugar::reads_callee(&body.stmts);
        self.strict_method_next = opens_strict(&self.context.source, body.span);
        self.closure_of(Some(function.into()), &params, mentions, binds_this, &|child| {
            child.statements(&body.stmts)
        })
    }

    fn arrow_body(&mut self, arrow: &ast::ArrowExpr) -> Result<()> {
        match &*arrow.body {
            ast::ArrowFunctionBody::FunctionBody(block) => {
                self.statements(&block.stmts)?
            }
            ast::ArrowFunctionBody::Expr(expression) => {
                self.starts_with(expression.span(), expression);
                let result = self.expr(expression)?;
                if self.meta.is_async {
                    self.return_value(result.reg)?;
                } else {
                    self.seal(Terminator::Return(result.reg));
                }
            }
        }
        Ok(())
    }

    /// A closure captures the enclosing bindings its body mentions, or all of them when
    /// `mentions` is None.
    fn closure(
        &mut self,
        params: &[&ast::Pat],
        mentions: Option<NameSet<'_>>,
        binds_this: bool,
        body: Body<'_, 'a>,
    ) -> Result<ExprValue> {
        self.closure_of(None, params, mentions, binds_this, body)
    }

    /// [Builder::closure] for the code of `node`, which may then be compiled later.
    fn closure_of(
        &mut self,
        node: Option<late::Node<'_>>,
        params: &[&ast::Pat],
        mentions: Option<NameSet<'_>>,
        binds_this: bool,
        body: Body<'_, 'a>,
    ) -> Result<ExprValue> {
        let index = self.next_closure;
        self.next_closure += 1;
        let name = format!("{}:@closure{index}", self.name);
        let display = self
            .name_hint
            .take()
            .unwrap_or_else(|| "<anonymous>".into());
        let exact_name = self.js_name_next.take();
        let constructible = std::mem::take(&mut self.constructible_next);
        let generator = std::mem::take(&mut self.generator_next);
        let is_async = std::mem::take(&mut self.async_next);
        let length = self.length_next.take();
        let source = self.source_next.take();
        let new_target = std::mem::take(&mut self.new_target_next);
        let callee = std::mem::take(&mut self.callee_next);
        let derived = std::mem::take(&mut self.derived_next);
        // Innermost first: where a name is shadowed, the closure sees the inner binding.
        let mut found: Vec<(usize, NameId, Binding)> = Vec::new();
        // A function with its own `this` never sees the enclosing one. An ordinary
        // function never sees a method's `%home`: `super` there is a SyntaxError.
        let ordinary = matches!(node, Some(late::Node::Function(_, late::Form::Function)));
        let home = ordinary.then(|| self.context.names.get("%home")).flatten();
        // Nor the enclosing `new.target`: one that needs its own binds it, and a
        // constructor without one leaves its `super()` to the `new` that entered it.
        let target = self.context.names.get("%new_target");
        let hidden = |name: NameId| (binds_this && (name == THIS || target == Some(name))) || home == Some(name);
        match &mentions {
            Some(names) => {
                for &name in names.iter().filter(|&&name| !hidden(name)) {
                    let mut scopes = self.scopes.iter().rev().enumerate();
                    found.extend(scopes.find_map(|(depth, scope)| scope.get(&name).map(|&binding| (depth, name, binding))));
                }
            }
            None => {
                let mut seen = HashSet::default();
                for (depth, scope) in self.scopes.iter().rev().enumerate() {
                    for (&name, &binding) in scope {
                        if !hidden(name) && seen.insert(name) {
                            found.push((depth, name, binding));
                        }
                    }
                }
            }
        }
        // Where it calls a function that is read there, it reads that one's variables.
        for at in 0..found.len() {
            let (.., Binding { id, kind: Declared::Reader, .. }) = found[at] else { continue };
            let Some(body) = self.context.names.bodies.get(id) else { continue };
            for (id, name) in &body.variables {
                let Some(name) = self.context.names.get(name) else { continue };
                let mut scopes = self.scopes.iter().rev().enumerate();
                if let Some((depth, &binding)) = scopes.find_map(|(depth, scope)| Some((depth, scope.get(&name)?)))
                    && binding.id == *id
                    && found.iter().all(|(_, known, _)| *known != name)
                {
                    found.push((depth, name, binding));
                }
            }
        }
        // By name within a scope: the order must not depend on how a map is laid out.
        let names = self.context.names;
        // Those that nothing writes first, so that how many they are says which.
        found.sort_unstable_by(|(a_depth, a, a_is), (b_depth, b, b_is)| {
            b_is.fixed.cmp(&a_is.fixed).then(a_depth.cmp(b_depth)).then_with(|| names.text(*a).cmp(&names.text(*b)))
        });
        let captures: Vec<u32> = found.iter().map(|(_, _, binding)| binding.slot).collect();
        let inherited = Inherited {
            #[cfg(debug_assertions)]
            unseen: {
                let visible = self.scopes.iter().flat_map(|scope| scope.keys()).chain(&self.unseen).copied();
                let caught: HashSet<NameId> = found.iter().map(|&(_, name, _)| name).collect();
                visible.filter(|&name| !hidden(name) && !caught.contains(&name)).collect()
            },
            bindings: found.into_iter().map(|(_, name, binding)| (name, binding)).collect(),
        };
        // The body is compiled once, by the first generic pass; later passes reuse its name.
        if let Mode::Generic { .. } = self.mode
            && self.compile_children
        {
            self.captured.extend(&captures);
            let meta = Meta {
                js_name: exact_name.unwrap_or_else(|| js_name(&display)),
                length: length.unwrap_or_else(|| desugar::param_length(params.iter().copied())),
                constructible,
                method: binds_this && !constructible,
                fresh: true,
                generator,
                is_async,
                source,
                new_target,
                callee,
                realm_bound: self.context.realm_bound(),
                sloppy: !std::mem::take(&mut self.strict_method_next) && self.meta.sloppy,
                derived,
            };
            if let (Some(late), Some(node)) = (self.context.late, node)
                && late.can_wait(node, self.context.names, &inherited.bindings)
            {
                let fixed = fixed_first(&inherited.bindings);
                self.children.push(stub(name.clone(), display.clone(), &meta, (captures.len() as u32, fixed), self.context));
                late.defer(name.clone(), node, late::Deferred { display, meta, inherited: Some(inherited), binds_this });
            } else {
                self.children.extend(compile_function(
                    name.clone(),
                    display,
                    meta,
                    self.context,
                    Some(&inherited),
                    params,
                    binds_this,
                    body,
                )?);
            }
        }
        Ok(self.value(
            Op::Closure {
                function: name,
                captures,
            },
            Type::Value,
        ))
    }

    fn scoped(&mut self, statement: &ast::Stmt) -> Result<()> {
        self.scopes.push(Scope::default());
        let result = self.statements([statement]);
        self.scopes.pop();
        result
    }

    fn statement(&mut self, statement: &ast::Stmt) -> Result<()> {
        let outer = self.loc;
        if let Some(loc) = self.context.source.locate(statement.span()) {
            self.loc = loc;
        }
        // These complete with `undefined` unless something in them has a value.
        if let Some(slot) = self.nested_completion
            && matches!(
                statement,
                ast::Stmt::If(_)
                    | ast::Stmt::Try(_)
                    | ast::Stmt::Switch(_)
                    | ast::Stmt::With(_)
                    | ast::Stmt::While(_)
                    | ast::Stmt::DoWhile(_)
                    | ast::Stmt::For(_)
                    | ast::Stmt::ForIn(_)
                    | ast::Stmt::ForOf(_)
            )
        {
            let undefined = self.emit(Op::Undefined);
            self.emit(Op::LocalSet(slot, undefined));
        }
        self.started = self.loc;
        let around = self.first_names.len();
        match statement {
            ast::Stmt::Expr(ast::ExprStmt { expr, .. })
            | ast::Stmt::Throw(ast::ThrowStmt { arg: expr, .. })
            | ast::Stmt::Return(ast::ReturnStmt { arg: Some(expr), .. })
            | ast::Stmt::Switch(ast::SwitchStmt { discriminant: expr, .. }) => self.starts_with(statement.span(), expr),
            // A constant's jump comes first.
            ast::Stmt::If(ast::IfStmt { test, .. }) if test.as_bin().is_some_and(|test| constant(&test.left).is_some()) => {}
            ast::Stmt::If(ast::IfStmt { test, .. }) => self.starts_with(statement.span(), test),
            ast::Stmt::While(ast::WhileStmt { test: expr, .. })
            | ast::Stmt::DoWhile(ast::DoWhileStmt { test: expr, .. })
            | ast::Stmt::ForOf(ast::ForOfStmt { right: expr, .. }) => self.starts_with(expr.span(), expr),
            ast::Stmt::Decl(ast::Decl::Var(declaration)) => self.declarations_start(declaration),
            ast::Stmt::For(each) => {
                match &each.init {
                    Some(ast::VarDeclOrExpr::VarDecl(declaration)) => self.declarations_start(declaration),
                    Some(ast::VarDeclOrExpr::Expr(expr)) => self.starts_with(expr.span(), expr),
                    None => {}
                }
                for expr in each.test.iter().chain(&each.update) {
                    self.starts_with(expr.span(), expr);
                }
            }
            _ => {}
        }
        let result = self.statement_at(statement);
        self.first_names.truncate(around);
        self.loc = outer;
        result
    }

    /// Notes that `expression` is evaluated first in what starts at `start`.
    fn starts_with(&mut self, start: Span, expression: &ast::Expr) {
        self.started = self.context.source.locate(start).unwrap_or(self.started);
        if let Some(name) = first_name(expression)
            && name.lo > start.lo
            && let Some(loc) = self.context.source.locate(start.with_hi(name.hi))
        {
            self.first_names.push((name.lo, loc));
        }
    }

    /// Where `name` is said to be read when it is the first thing a statement does.
    fn first_place(&self, name: &ast::Ident) -> Option<Loc> {
        self.first_names.iter().rev().find(|(first, _)| *first == name.span.lo).map(|(_, loc)| *loc)
    }

    /// The last place V8 notes while it evaluates `expression`, which is that of what comes
    /// next when that has none of its own: `delete` of the value's property, a `yield*` of it.
    /// `None` when it notes none.
    fn last_place(&self, expression: &ast::Expr) -> Option<Loc> {
        let source = &self.context.source;
        match expression {
            ast::Expr::Ident(name) if name.sym == *"undefined" => None,
            ast::Expr::Ident(name) => self.first_place(name).or_else(|| source.locate(name.span)),
            ast::Expr::Paren(inner) => self.last_place(&inner.expr),
            ast::Expr::TsAs(inner) => self.last_place(&inner.expr),
            ast::Expr::TsNonNull(inner) => self.last_place(&inner.expr),
            ast::Expr::TsSatisfies(inner) => self.last_place(&inner.expr),
            ast::Expr::Seq(sequence) => self.last_place(sequence.exprs.last()?),
            ast::Expr::Tpl(template) => template.exprs.iter().rev().find_map(|part| self.last_place(part)),
            ast::Expr::Cond(choice) => self.last_place(&choice.alt).or_else(|| self.last_place(&choice.cons)),
            ast::Expr::Bin(binary) if matches!(binary.op, ast::BinaryOp::LogicalAnd | ast::BinaryOp::LogicalOr | ast::BinaryOp::NullishCoalescing) => {
                self.last_place(&binary.right).or_else(|| self.last_place(&binary.left))
            }
            // V8 works these out itself.
            ast::Expr::Bin(binary) if binary.left.is_lit() && binary.right.is_lit() => None,
            ast::Expr::Update(update) if update.prefix => source.position(&update.arg),
            ast::Expr::Update(update) => source.operator_after(update.arg.span()),
            ast::Expr::Unary(unary) if matches!(unary.op, ast::UnaryOp::Bang | ast::UnaryOp::TypeOf | ast::UnaryOp::Void) => self.last_place(&unary.arg),
            ast::Expr::Lit(_) | ast::Expr::This(_) | ast::Expr::Fn(_) | ast::Expr::Arrow(_) | ast::Expr::Object(_) | ast::Expr::Array(_) => None,
            _ => source.position(expression),
        }
    }

    fn declarations_start(&mut self, declaration: &ast::VarDecl) {
        for value in declaration.decls.iter().filter_map(|item| item.init.as_ref()) {
            self.starts_with(value.span(), value);
        }
    }

    /// A function's name from where it is bound, for stack traces.
    fn hint_name(&mut self, name: &str, value: &ast::Expr) {
        let value = value.unwrap_parens();
        let anonymous = match value {
            ast::Expr::Arrow(_) => true,
            ast::Expr::Fn(function) => function.ident.is_none(),
            ast::Expr::Class(class) => class.ident.is_none(),
            _ => false,
        };
        if anonymous {
            self.name_hint = Some(name.into());
        }
    }

    /// A function or class without a name takes that of the variable it is assigned to.
    fn name_assigned(&mut self, assignment: &ast::AssignExpr) {
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) = &assignment.left
            && !name.id.sym.starts_with('%')
        {
            self.hint_name(&name.id.sym, &assignment.right);
        }
    }

    /// Declares or, a `var`, assigns `items` in turn.
    fn declarators(&mut self, items: &[ast::VarDeclarator], kind: ast::VarDeclKind) -> Result<()> {
        let init = kind != ast::VarDeclKind::Var;
        for (at, item) in items.iter().enumerate() {
            let ast::Pat::Ident(binding) = &item.name else {
                return Err(self.error(item, "destructuring is unsupported"));
            };
            let name = binding.id.sym.as_str();
            if item.init.as_deref().is_some_and(|value| self.closes_nothing(value)) {
                continue;
            }
            if self.stepped.is_none()
                && let Some(choice) = item.init.as_deref().and_then(record_choice)
                && copied(items[at + 1..].iter().filter_map(|item| item.init.as_deref()))
            {
                let typed = |this: &Self| -> Vec<_> {
                    items[at..].iter().filter_map(|item| item.name.as_ident()).map(|name| this.binding(name.id.sym.as_str()).map(|binding| binding.typed)).collect()
                };
                let mut first = None;
                self.stepped(name, choice, |this, record| {
                    if let Some(record) = record {
                        this.store(name, record, init);
                    }
                    this.declarators(&items[at + 1..], kind)?;
                    // The two leave each variable with the same type.
                    let found = typed(this);
                    this.broken |= first.replace(found.clone()).is_some_and(|first| first[1..] != found[1..]);
                    Ok(())
                })?;
                return Ok(());
            }
            let value = match &item.init {
                Some(expression) => {
                    self.hint_name(name, expression);
                    self.expr(expression)?
                }
                None if kind == ast::VarDeclKind::Let => self.value(Op::Undefined, Type::Value),
                None if kind == ast::VarDeclKind::Var => continue,
                None => return Err(self.error(item, "const requires an initializer")),
            };
            self.store(name, value, init);
        }
        Ok(())
    }

    /// The steps of an array pattern, which `steps` lowers, once for a plain array and once for
    /// what has the iterator `choice` makes, the value it is given: neither asks again at each
    /// step which of the two it is.
    fn stepped(&mut self, record: &str, choice: &ast::CondExpr, mut steps: impl FnMut(&mut Self, Option<ExprValue>) -> Result<()>) -> Result<()> {
        let (yes, no) = (self.block(), self.block());
        let mut exit = Way { block: self.block(), live: self.live.clone() };
        let ways = self.branch_on(&choice.test, yes, no)?;
        for (way, plain) in ways.into_iter().zip([true, false]) {
            self.follow(way);
            let made = if plain { None } else { Some(self.expr(&choice.alt)?) };
            self.stepped = Some((record.to_owned(), plain));
            let done = steps(self, made);
            self.stepped = None;
            done?;
            let target = self.way(&mut exit);
            self.seal(Terminator::Jump(target));
        }
        self.follow(exit);
        Ok(())
    }

    /// Whether `value` closes the iterator of the pattern being lowered, and this copy has none.
    fn closes_nothing(&self, value: &ast::Expr) -> bool {
        let ast::Expr::Cond(choice) = value else { return false };
        let ast::Expr::Ident(name) = &*choice.cons else { return false };
        self.stepped.as_ref().is_some_and(|(record, plain)| *plain && *record == *name.sym) && self.known_record(&choice.test).is_some()
    }

    /// Whether `test` holds, when it asks for the record of the pattern being lowered.
    fn known_record(&self, test: &ast::Expr) -> Option<bool> {
        let (record, plain) = self.stepped.as_ref()?;
        let ast::Expr::Bin(ast::BinExpr { op: ast::BinaryOp::EqEqEq, left, .. }) = test else { return None };
        matches!(&**left, ast::Expr::Ident(name) if *name.sym == **record).then_some(*plain)
    }

    fn statement_at(&mut self, statement: &ast::Stmt) -> Result<()> {
        match statement {
            ast::Stmt::Empty(_) => {}
            ast::Stmt::Block(block) => {
                self.scopes.push(Scope::default());
                self.statements(&block.stmts)?;
                self.scopes.pop();
            }
            ast::Stmt::Decl(ast::Decl::Var(declaration))
                if declaration.kind != ast::VarDeclKind::Var && !declaration.declare =>
            {
                self.declarators(&declaration.decls, declaration.kind)?;
            }
            ast::Stmt::Decl(ast::Decl::Var(declaration))
                if declaration.kind == ast::VarDeclKind::Var && !declaration.declare =>
            {
                // Declared by `hoist_vars`: an initializer is an assignment.
                self.declarators(&declaration.decls, ast::VarDeclKind::Var)?;
            }
            ast::Stmt::Decl(ast::Decl::Fn(_)) => {}
            ast::Stmt::Decl(ast::Decl::Class(declaration)) if !declaration.declare => {
                self.name_hint = Some(declaration.ident.sym.to_string());
                let class = self.class(&declaration.class, Some(&declaration.ident))?;
                self.store(declaration.ident.sym.as_str(), class, true);
            }
            ast::Stmt::Expr(expression) => {
                // Only top-level, straight-line expression statements define the CLI result.
                if let Some(slot) = self.nested_completion {
                    let value = self.expr(&expression.expr)?;
                    self.emit(Op::LocalSet(slot, value.reg));
                } else if !(self.name.ends_with(":@init") && self.scopes.len() == 1) {
                    self.effect(&expression.expr)?;
                } else {
                    let value = self.expr(&expression.expr)?;
                    self.completion = Some(value.reg);
                    self.completion_ty = value.ty;
                    // Across `await`s it lives in a local.
                    if let Some(slot) = self.completion_slot {
                        self.emit(Op::LocalSet(slot, value.reg));
                    }
                }
            }
            ast::Stmt::Return(statement) => {
                let reg = match &statement.arg {
                    // An async generator awaits what it returns, inside its `try`s.
                    Some(expression) if self.async_generator() => {
                        let value = self.expr(expression)?.reg;
                        self.await_value(value)?.reg
                    }
                    Some(expression) => self.expr(expression)?.reg,
                    None => self.emit(Op::Undefined),
                };
                self.return_value(reg)?;
            }
            ast::Stmt::Throw(statement) => {
                let value = self.expr(&statement.arg)?;
                self.seal(Terminator::Throw(value.reg));
            }
            ast::Stmt::Try(statement) => self.try_statement(statement)?,
            ast::Stmt::If(statement) => self.if_statement(statement)?,
            ast::Stmt::While(statement) => self.while_statement(statement)?,
            ast::Stmt::DoWhile(statement) => self.do_while_statement(statement)?,
            ast::Stmt::For(statement) => self.for_statement(statement)?,
            ast::Stmt::ForOf(statement) => self.for_of_statement(statement)?,
            ast::Stmt::Switch(statement) => self.switch_statement(statement)?,
            ast::Stmt::Break(statement) => {
                let target = self.loops.iter().rev().find(|target| match &statement.label {
                    Some(label) => target.labels.iter().any(|name| *name == *label.sym),
                    None => target.breakable,
                });
                let Some((exit, tries)) = target.map(|target| (target.exit, target.exit_tries)) else {
                    return Err(self.error(statement, "break outside a loop or label"));
                };
                self.leave(Exit::Jump { block: exit, keep: tries }, None)?;
            }
            ast::Stmt::Continue(statement) => {
                let next = match &statement.label {
                    Some(label) => self
                        .loops
                        .iter()
                        .rev()
                        .find(|target| target.labels.iter().any(|name| *name == *label.sym))
                        .and_then(|target| Some((target.next?, target.tries))),
                    None => self
                        .loops
                        .iter()
                        .rev()
                        .find_map(|target| Some((target.next?, target.tries))),
                };
                let Some((next, tries)) = next else {
                    return Err(self.error(statement, "continue outside a loop"));
                };
                self.leave(Exit::Jump { block: next, keep: tries }, None)?;
            }
            ast::Stmt::Labeled(statement) => self.labeled_statement(statement)?,
            // Without a debugger attached, as Node runs: nothing.
            ast::Stmt::Debugger(_) => {}
            // Modules, and so all Vela code, are strict.
            ast::Stmt::With(_) => {
                return Err(self.error(statement, "SyntaxError: Strict mode code may not include a with statement"));
            }
            _ => return Err(self.error(statement, "unsupported statement")),
        }
        Ok(())
    }

    fn jump_if_reachable(&mut self, block: BlockId) -> bool {
        if !self.reachable {
            return false;
        }
        self.seal(Terminator::Jump(Target {
            block,
            args: vec![],
        }));
        true
    }

    /// Goes to `yes` when `test` is truthy and to `no` when it is not. Both blocks get the
    /// values live now; returns those, with the types they have there, for each.
    fn branch_on(&mut self, test: &ast::Expr, yes: BlockId, no: BlockId) -> Result<[Way; 2]> {
        let mut ways = [yes, no].map(|block| Way { block, live: self.live.clone() });
        let [yes, no] = &mut ways;
        self.decide(test, yes, no)?;
        Ok(ways)
    }

    /// `&&`, `||` and `!` become jumps: no boolean is made just to be tested again.
    fn decide(&mut self, test: &ast::Expr, yes: &mut Way, no: &mut Way) -> Result<()> {
        if let Some(value) = constant::truth(test) {
            let value = self.value(Op::ConstBoolean(value), Type::Boolean);
            self.decide_value(value, yes, no);
            return Ok(());
        }
        match test {
            ast::Expr::Paren(inner) => return self.decide(&inner.expr, yes, no),
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::Bang => return self.decide(&unary.arg, no, yes),
            ast::Expr::Bin(binary) if matches!(binary.op, ast::BinaryOp::LogicalAnd | ast::BinaryOp::LogicalOr) => {
                let mut right = Way { block: self.block(), live: self.live[..yes.live.len()].to_vec() };
                match binary.op {
                    ast::BinaryOp::LogicalAnd => self.decide(&binary.left, &mut right, no)?,
                    _ => self.decide(&binary.left, yes, &mut right)?,
                }
                self.follow(right);
                return self.decide(&binary.right, yes, no);
            }
            ast::Expr::Call(call) if let ast::Callee::Expr(callee) = &call.callee => {
                let outer = self.loc;
                if let Some(loc) = self.context.source.locate(test.span()) {
                    self.loc = loc;
                }
                if let Some(mut read) = self.start_reading(callee, call)? {
                    let tree = std::mem::replace(&mut read.tree, pure::Pure::Leave);
                    self.decide_read(&tree, yes, no, &mut read)?;
                    if let Some(value) = self.call_unread(read)? {
                        self.decide_value(value, yes, no);
                    }
                    self.loc = outer;
                    return Ok(());
                }
                self.loc = outer;
            }
            // `undefined` is as good as false here.
            ast::Expr::OptChain(chain) => {
                let outer = self.loc;
                if let Some(loc) = self.context.source.locate(test.span()) {
                    self.loc = loc;
                }
                let value = self.chain_or(chain, no)?;
                self.decide_value(value, yes, no);
                self.loc = outer;
                return Ok(());
            }
            _ => {}
        }
        let value = self.expr(test)?;
        self.decide_value(value, yes, no);
        Ok(())
    }

    fn decide_value(&mut self, value: ExprValue, yes: &mut Way, no: &mut Way) {
        // Comparisons already give a boolean.
        let condition = if value.ty == Type::Boolean { value.reg } else { self.emit(Op::Truthy(value.reg)) };
        let on_true = self.way(yes);
        let on_false = self.way(no);
        self.seal(Terminator::Branch { condition, on_true, on_false });
    }

    /// The body to lower a call of `callee` as (see [pure]), with the variables it reads here.
    fn body_of(&self, callee: &ast::Expr) -> Option<(Rc<pure::Body>, Vec<Binding>)> {
        let name = callee.as_ident()?.sym.as_str();
        let body = match self.binding(name) {
            Some(Binding { global: false, id, kind: Declared::Function | Declared::Reader, .. }) => self.context.names.bodies.get(id)?,
            None if self.context.symbols.contains_key(name) => self.context.names.bodies.of_module(name)?,
            _ => return None,
        };
        // Another by the same name may be nearer here.
        let here = body.variables.iter().map(|(id, name)| self.binding(name).filter(|binding| !binding.global && binding.id == *id));
        let variables = here.collect::<Option<_>>()?;
        Some((body, variables))
    }

    /// Evaluates the arguments of `call` and what else its callee's body needs. `None`, and
    /// nothing is evaluated, when the call is an ordinary one.
    fn start_reading<'t>(&mut self, callee: &'t ast::Expr, call: &'t ast::CallExpr) -> Result<Option<Reading<'t>>> {
        let Some((body, variables)) = self.body_of(callee) else { return Ok(None) };
        if has_spread(&call.args) || self.context.source.uses.told.contains(&callee.span_lo()) {
            return Ok(None);
        }
        // What is written there may decide some of it.
        let inputs: Vec<pure::Pure> = (0..body.params + variables.len())
            .map(|at| match call.args.get(at) {
                _ if at >= body.params => pure::Pure::Input(at),
                Some(arg) => match arg.expr.unwrap_parens() {
                    ast::Expr::Lit(ast::Lit::Num(value)) => pure::Pure::Number(value.value),
                    ast::Expr::Lit(ast::Lit::Bool(value)) => pure::Pure::Boolean(value.value),
                    ast::Expr::Lit(ast::Lit::Null(_)) => pure::Pure::Null,
                    _ => pure::Pure::Input(at),
                },
                None => pure::Pure::Undefined,
            })
            .collect();
        let number = |at: usize| body.numbers >> at & 1 != 0;
        let fits = |(at, input): (usize, &pure::Pure)| !number(at) || matches!(input, pure::Pure::Input(_) | pure::Pure::Number(_));
        let tree = body.tree.with(&inputs);
        if tree == pure::Pure::Leave || !inputs.iter().enumerate().all(fits) {
            return Ok(None);
        }
        // A `const` may not be set yet, which is an error before the arguments are evaluated.
        let early = match self.binding(&callee.as_ident().expect("a name").sym) {
            Some(Binding { mutable: false, .. }) => Some(self.expr(callee)?.reg),
            _ => None,
        };
        let mut values = Vec::with_capacity(inputs.len());
        for arg in &call.args {
            values.push(self.expr(&arg.expr)?);
        }
        let args = values.iter().map(|value| value.reg).collect();
        let mut leave = Way { block: self.block(), live: self.live.clone() };
        // Evaluating an argument may have changed what is known of those before it.
        let mut values: Vec<ExprValue> = values.into_iter().map(|value| self.refreshed(value)).collect();
        let nothing = ExprValue { reg: Reg(u32::MAX), ty: Type::Value };
        values.resize(body.params, nothing);
        for (at, binding) in (body.params..).zip(variables) {
            values.push(match binding.typed {
                _ if !tree.reads(at) => nothing,
                Some(ty) => self.value(Op::TypedGet(binding.slot, ty), ty),
                None => self.value(Op::LocalGet(binding.slot), Type::Value),
            });
        }
        let mut left = false;
        let mut tree = tree;
        let unsure: Vec<usize> = (0..values.len()).filter(|&at| number(at) && tree.reads(at) && values[at].ty != Type::Number).collect();
        if unsure.iter().any(|&at| values[at].ty != Type::Value) {
            tree = pure::Pure::Leave;
        } else if !unsure.is_empty() {
            let numbers = self.numbers(unsure.iter().map(|&at| values[at].reg).collect(), &mut leave);
            left = true;
            for (at, number) in unsure.into_iter().zip(numbers) {
                values[at] = number;
            }
        }
        Ok(Some(Reading { callee, early, args, tree, values, leave, left }))
    }

    /// `values` as numbers; where one is none it goes to `other`.
    fn numbers(&mut self, values: Vec<Reg>, other: &mut Way) -> Vec<ExprValue> {
        let next = self.block();
        let args = values.iter().copied().chain(self.live.iter().map(|&(reg, _)| reg)).collect();
        let numbers: Vec<(Reg, Type)> = values.iter().map(|_| (self.reg(), Type::Number)).collect();
        let on_other = self.way(other);
        self.seal(Terminator::Guard { ty: Type::Number, values, on_match: Target { block: next, args }, on_other });
        self.open_with(next, numbers.iter().chain(&self.live).copied().collect());
        self.live.extend(&numbers);
        numbers.into_iter().map(|(reg, ty)| ExprValue { reg, ty }).collect()
    }

    /// The ordinary call, where the body was left for it; `None` when it never is.
    fn call_unread(&mut self, read: Reading<'_>) -> Result<Option<ExprValue>> {
        if !read.left {
            return Ok(None);
        }
        self.follow(read.leave);
        let direct = self.direct_callee(read.callee).cloned();
        let dynamic = match (&direct, read.early) {
            (None, None) => Some(self.expr(read.callee)?.reg),
            (_, early) => early,
        };
        self.loc = self.context.source.call_position(read.callee).unwrap_or(self.loc);
        Ok(Some(self.value(call_op(direct.as_ref(), dynamic, read.args), Type::Value)))
    }

    /// A call of `callee` as its body, when it has one (see [pure]).
    fn read_call(&mut self, callee: &ast::Expr, call: &ast::CallExpr) -> Result<Option<ExprValue>> {
        let kept = self.live.len();
        let Some(mut read) = self.start_reading(callee, call)? else { return Ok(None) };
        let tree = std::mem::replace(&mut read.tree, pure::Pure::Leave);
        let (join, mut arms) = (self.block(), Vec::new());
        self.read_arms(&tree, kept, join, &mut arms, &mut read)?;
        if let Some(value) = self.call_unread(read)? {
            arms.push(self.arm_end(kept, value, join));
        }
        Ok(Some(self.join(join, &arms)))
    }

    /// Evaluates `tree`, each of its results at the end of an arm to `join`.
    fn read_arms(&mut self, tree: &pure::Pure, kept: usize, join: BlockId, arms: &mut Vec<Arm>, read: &mut Reading<'_>) -> Result<()> {
        use pure::Pure::*;
        let way = |this: &mut Self| Way { block: this.block(), live: this.live.clone() };
        match tree {
            Leave => {
                let target = self.way(&mut read.leave);
                self.seal(Terminator::Jump(target));
                read.left = true;
            }
            And(..) | Or(..) | Not(_) | Choose(..) if tree.is_boolean() => {
                let (mut yes, mut no) = (way(self), way(self));
                self.decide_read(tree, &mut yes, &mut no, read)?;
                let (can, cannot) = tree.ends();
                for (way, value, there) in [(yes, true, can), (no, false, cannot)] {
                    if there {
                        self.follow(way);
                        let value = self.value(Op::ConstBoolean(value), Type::Boolean);
                        arms.push(self.arm_end(kept, value, join));
                    }
                }
            }
            Choose(test, a, b) => {
                let (mut yes, mut no) = (way(self), way(self));
                self.decide_read(test, &mut yes, &mut no, read)?;
                let (can, cannot) = test.ends();
                for (way, value, there) in [(yes, a, can), (no, b, cannot)] {
                    if there {
                        self.follow(way);
                        self.read_arms(value, kept, join, arms, read)?;
                    }
                }
            }
            And(a, b) | Or(a, b) => {
                let value = self.read_value(a, read)?;
                let (mut yes, mut no) = (way(self), way(self));
                self.decide_value(value, &mut yes, &mut no);
                let (more, done) = if matches!(tree, And(..)) { (yes, no) } else { (no, yes) };
                self.follow(done);
                let value = self.refreshed(value);
                arms.push(self.arm_end(kept, value, join));
                self.follow(more);
                self.read_arms(b, kept, join, arms, read)?;
            }
            _ => {
                let value = self.read_value(tree, read)?;
                arms.push(self.arm_end(kept, value, join));
            }
        }
        Ok(())
    }

    fn read_value(&mut self, tree: &pure::Pure, read: &mut Reading<'_>) -> Result<ExprValue> {
        use pure::Pure::*;
        let (op, ty) = match tree {
            Input(at) => return Ok(read.values[*at]),
            Number(value) => (Op::ConstNumber(*value), Type::Number),
            Boolean(value) => (Op::ConstBoolean(*value), Type::Boolean),
            Text(text) => (Op::ConstString(text.to_vec()), Type::String),
            Null => (Op::Null, Type::Value),
            Undefined => (Op::Undefined, Type::Value),
            Binary(op, a, b) => {
                let a = self.read_value(a, read)?;
                let b = self.read_value(b, read)?;
                self.binary(*op, a, b, &DUMMY_SP)?
            }
            Unit(point, text, at) => {
                let text = self.read_value(text, read)?.reg;
                let at = self.read_value(at, read)?.reg;
                let name = if *point { "pointAt" } else { "unitAt" };
                let unit = self.value(Op::Native { name: name.into(), args: vec![text, at] }, Type::Value);
                read.left = true;
                return Ok(self.numbers(vec![unit.reg], &mut read.leave)[0]);
            }
            Not(a) if !matches!(**a, And(..) | Or(..) | Choose(..)) => (Op::Not(self.read_value(a, read)?.reg), Type::Boolean),
            Negate(a) => (Op::NumberNeg(self.read_value(a, read)?.reg), Type::Number),
            TypeOf(a) => (Op::TypeOf(self.read_value(a, read)?.reg), Type::String),
            Not(_) | And(..) | Or(..) | Choose(..) | Leave => {
                let (join, mut arms) = (self.block(), Vec::new());
                self.read_arms(tree, self.live.len(), join, &mut arms, read)?;
                return Ok(self.join(join, &arms));
            }
        };
        Ok(self.value(op, ty))
    }

    /// [Builder::decide] for a body.
    fn decide_read(&mut self, tree: &pure::Pure, yes: &mut Way, no: &mut Way, read: &mut Reading<'_>) -> Result<()> {
        use pure::Pure::*;
        let way = |this: &mut Self| Way { block: this.block(), live: this.live.clone() };
        match tree {
            Leave => {
                let target = self.way(&mut read.leave);
                self.seal(Terminator::Jump(target));
                read.left = true;
            }
            _ if let Some(truth) = tree.truth() => {
                let target = self.way(if truth { yes } else { no });
                self.seal(Terminator::Jump(target));
            }
            Not(a) => self.decide_read(a, no, yes, read)?,
            And(a, b) | Or(a, b) => {
                let mut right = way(self);
                let (can, cannot) = a.ends();
                let goes_on = if matches!(tree, And(..)) {
                    self.decide_read(a, &mut right, no, read)?;
                    can
                } else {
                    self.decide_read(a, yes, &mut right, read)?;
                    cannot
                };
                if goes_on {
                    self.follow(right);
                    self.decide_read(b, yes, no, read)?;
                }
            }
            Choose(test, a, b) => {
                let (mut first, mut second) = (way(self), way(self));
                self.decide_read(test, &mut first, &mut second, read)?;
                let (can, cannot) = test.ends();
                for (way, value, there) in [(first, a, can), (second, b, cannot)] {
                    if there {
                        self.follow(way);
                        self.decide_read(value, yes, no, read)?;
                    }
                }
            }
            _ => {
                let value = self.read_value(tree, read)?;
                self.decide_value(value, yes, no);
            }
        }
        Ok(())
    }

    /// The module function `callee` names, unless a local binding shadows its name; in a
    /// built-in module also a host's function named by its module (`host.f`).
    fn direct_callee(&self, callee: &ast::Expr) -> Option<&'a Callee> {
        let context = self.context;
        if context.source.host
            && let ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Ident(export), .. }) = callee
            && let ast::Expr::Ident(module) = &**obj
            && self.binding(module.sym.as_str()).is_none_or(|binding| binding.global)
        {
            return context.symbols.get(&host_method(&module.sym, &export.sym));
        }
        let name = callee.as_ident().filter(|name| self.binding(name.sym.as_str()).is_none())?;
        context.symbols.get(name.sym.as_str())
    }

    /// Evaluates `expression`, whose value nothing reads: `a && b()` and `a ? b() : c()` are
    /// then the `if`s they stand for. Leaves the live values as they were.
    fn effect(&mut self, expression: &ast::Expr) -> Result<()> {
        let outer = self.loc;
        if let Some(loc) = self.context.source.locate(expression.span()) {
            self.loc = loc;
        }
        let kept = self.live.len();
        let way = |this: &mut Self| Way { block: this.block(), live: this.live.clone() };
        match expression {
            ast::Expr::Paren(inner) => self.effect(&inner.expr)?,
            ast::Expr::Unary(unary) if matches!(unary.op, ast::UnaryOp::Bang | ast::UnaryOp::Void) => self.effect(&unary.arg)?,
            ast::Expr::Seq(sequence) => self.effects(&sequence.exprs, 0)?,
            ast::Expr::Bin(binary) if matches!(binary.op, ast::BinaryOp::LogicalAnd | ast::BinaryOp::LogicalOr) => {
                let (mut right, mut exit) = (way(self), way(self));
                match binary.op {
                    ast::BinaryOp::LogicalAnd => self.decide(&binary.left, &mut right, &mut exit)?,
                    _ => self.decide(&binary.left, &mut exit, &mut right)?,
                }
                self.effect_to(right, &binary.right, &mut exit)?;
                self.follow(exit);
            }
            ast::Expr::Cond(conditional) if let Some(plain) = self.known_record(&conditional.test) => {
                self.effect(if plain { &conditional.cons } else { &conditional.alt })?;
            }
            ast::Expr::Cond(conditional) => {
                let (mut yes, mut no, mut exit) = (way(self), way(self), way(self));
                self.decide(&conditional.test, &mut yes, &mut no)?;
                self.effect_to(yes, &conditional.cons, &mut exit)?;
                self.effect_to(no, &conditional.alt, &mut exit)?;
                self.follow(exit);
            }
            ast::Expr::OptChain(chain) => {
                let mut exit = way(self);
                self.chain_or(chain, &mut exit)?;
                let target = self.way(&mut exit);
                self.seal(Terminator::Jump(target));
                self.follow(exit);
            }
            _ => drop(self.expr(expression)?),
        }
        self.live.truncate(kept);
        self.loc = outer;
        Ok(())
    }

    /// Evaluates a sequence for its effects, starting with expression `from`.
    fn effects(&mut self, expressions: &[Box<ast::Expr>], from: usize) -> Result<()> {
        for (at, expression) in expressions.iter().enumerate().skip(from) {
            if at > 0 {
                self.starts_with(expression.span(), expression);
            }
            if let ast::Expr::Assign(made) = &**expression
                && self.closes_nothing(&made.right)
            {
                continue;
            }
            let rest = &expressions[at + 1..];
            // An assignment pattern's record (see `declarators`).
            if self.stepped.is_none()
                && let ast::Expr::Assign(made) = &**expression
                && let Some(name) = made.left.as_ident()
                && let Some(choice) = record_choice(&made.right)
                && copied(rest.iter().map(|value| &**value))
            {
                let name = name.id.sym.as_str();
                return self.stepped(name, choice, |this, record| {
                    if let Some(record) = record {
                        this.store(name, record, false);
                    }
                    this.effects(expressions, at + 1)
                });
            }
            self.effect(expression)?;
        }
        Ok(())
    }

    /// Evaluates `expression` for its effects at the end of `from`, then goes to `exit`.
    fn effect_to(&mut self, from: Way, expression: &ast::Expr, exit: &mut Way) -> Result<()> {
        self.follow(from);
        self.effect(expression)?;
        let target = self.way(exit);
        self.seal(Terminator::Jump(target));
        Ok(())
    }

    /// The edge from here to `way`.
    fn way(&self, way: &mut Way) -> Target {
        // The registers are the ones from before the test: only types can have changed.
        for (there, here) in way.live.iter_mut().zip(&self.live) {
            debug_assert_eq!(there.0, here.0);
            if there.1 != here.1 {
                there.1 = Type::Value;
            }
        }
        Target { block: way.block, args: way.live.iter().map(|&(reg, _)| reg).collect() }
    }

    /// Opens the block `way` leads to.
    fn follow(&mut self, way: Way) {
        self.open_with(way.block, way.live.clone());
        self.live = way.live;
    }

    fn if_statement(&mut self, statement: &ast::IfStmt) -> Result<()> {
        let yes = self.block();
        let no = self.block();
        let join = self.block();
        self.branch_on(&statement.test, yes, no)?;
        self.open(yes);
        self.scoped(&statement.cons)?;
        let yes_reaches_join = self.jump_if_reachable(join);
        self.open(no);
        if let Some(alternate) = &statement.alt {
            self.scoped(alternate)?;
        }
        let no_reaches_join = self.jump_if_reachable(join);
        self.completion = None;
        if yes_reaches_join || no_reaches_join {
            self.open(join);
        }
        Ok(())
    }

    fn while_statement(&mut self, statement: &ast::WhileStmt) -> Result<()> {
        let header = self.block();
        let body = self.block();
        let exit = self.block();
        self.jump_if_reachable(header);
        self.open(header);
        self.branch_on(&statement.test, body, exit)?;
        self.open(body);
        self.loop_body(exit, header, &statement.body)?;
        self.jump_if_reachable(header);
        self.completion = None;
        self.open(exit);
        Ok(())
    }

    /// `try`. A function with one has no typed copy: a guard failing inside the region
    /// would continue in the generic copy, while a `throw` still went to the typed
    /// copy's handler.
    fn try_statement(&mut self, statement: &ast::TryStmt) -> Result<()> {
        self.broken = true;
        match (&statement.handler, &statement.finalizer) {
            (Some(catch), None) => self.try_catch(&statement.block, catch),
            (None, Some(finally)) => {
                self.try_finally(|this| this.block_statements(&statement.block), finally)
            }
            (Some(catch), Some(finally)) => {
                self.try_finally(|this| this.try_catch(&statement.block, catch), finally)
            }
            (None, None) => Err(self.error(statement, "try needs catch or finally")),
        }
    }

    fn block_statements(&mut self, block: &ast::BlockStmt) -> Result<()> {
        self.scopes.push(Scope::default());
        let result = self.statements(&block.stmts);
        self.scopes.pop();
        result
    }

    /// A `finally`, whose own completion value does not count.
    fn finally_statements(&mut self, finally: &ast::BlockStmt) -> Result<()> {
        let Some(slot) = self.nested_completion else {
            return self.block_statements(finally);
        };
        let value = self.emit(Op::LocalGet(slot));
        let kept = self.hidden_local(value);
        self.block_statements(finally)?;
        if self.reachable {
            let value = self.emit(Op::LocalGet(kept));
            self.emit(Op::LocalSet(slot, value));
        }
        Ok(())
    }

    fn try_catch(&mut self, block: &ast::BlockStmt, catch: &ast::CatchClause) -> Result<()> {
        let handler = self.block();
        let after = self.block();
        self.emit(Op::TryEnter(handler, false));
        self.tries.push(TryRegion {
            finally: None,
            close: None,
        });
        let result = self.block_statements(block);
        self.tries.pop();
        result?;
        if self.reachable {
            self.emit(Op::TryExit(1));
            self.jump_if_reachable(after);
        }
        // The VM has already dropped this region when it jumps here.
        let thrown = self.reg();
        self.open_with(handler, vec![(thrown, Type::Value)]);
        self.live.clear();
        self.scopes.push(Scope::default());
        let result = self.catch_body(catch, thrown);
        self.scopes.pop();
        result?;
        self.jump_if_reachable(after);
        self.completion = None;
        self.open(after);
        Ok(())
    }

    fn catch_body(&mut self, catch: &ast::CatchClause, thrown: Reg) -> Result<()> {
        if let Some(param) = &catch.param {
            let ast::Pat::Ident(binding) = param else {
                return Err(self.error(param, "destructuring is unsupported"));
            };
            self.declare(&binding.id, None, true)?;
            // A `var` by its name stores to it.
            self.binding_mut(&binding.id.sym).fixed = false;
            self.live.push((thrown, Type::Value));
            let value = ExprValue {
                reg: thrown,
                ty: Type::Value,
            };
            self.store(binding.id.sym.as_str(), value, true);
        }
        self.statements(&catch.body.stmts)
    }

    /// `body` with `finally` after it on every path: falling off the end, a `throw`
    /// (then thrown again), and each `return`, `break` and `continue` that leaves it.
    fn try_finally(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<()>,
        finally: &ast::BlockStmt,
    ) -> Result<()> {
        let small = is_small(finally);
        let handler = self.block();
        let entry = self.block();
        let after = self.block();
        let [kind, value] = [(); 2].map(|()| {
            let slot = self.locals;
            self.locals += 1;
            self.emit(Op::LocalDeclare(slot));
            slot
        });
        self.emit(Op::TryEnter(handler, true));
        self.tries.push(TryRegion {
            finally: Some(Finally {
                block: finally.clone(),
                scopes: self.scopes.len(),
                loops: self.loops.len(),
                copies: if small { Finally::COPIES } else { 0 },
                entry,
                kind,
                value,
                exits: vec![],
            }),
            close: None,
        });
        let result = body(self);
        let region = self.tries.pop();
        result?;
        let exits = region.and_then(|region| region.finally).expect("the region opened above").exits;
        // How the shared one can go on.
        let mut ways = Vec::new();
        if self.reachable {
            self.emit(Op::TryExit(1));
            if small {
                self.finally_statements(finally)?;
                self.jump_if_reachable(after);
            } else {
                self.enter_finally(entry, kind, Finally::DONE);
                ways.push((Finally::DONE, after));
            }
        }
        let thrown = self.reg();
        self.open_with(handler, vec![(thrown, Type::Value)]);
        self.live.clear();
        self.emit(Op::LocalInit(value, thrown));
        let throw = if small {
            self.finally_statements(finally)?;
            let throw = self.block();
            self.jump_if_reachable(throw).then_some(throw)
        } else {
            self.enter_finally(entry, kind, Finally::THROWN);
            let throw = self.block();
            ways.push((Finally::THROWN, throw));
            Some(throw)
        };
        if let Some(throw) = throw {
            self.open(throw);
            let thrown = self.emit(Op::LocalGet(value));
            self.seal(Terminator::Throw(thrown));
        }
        let first = ways.len();
        for at in 0..exits.len() {
            ways.push((Finally::EXITS + at, self.block()));
        }
        if !ways.is_empty() {
            self.open(entry);
            self.finally_statements(finally)?;
            let exits = exits.into_iter().zip(ways[first..].iter().map(|way| way.1).collect::<Vec<_>>());
            if self.reachable {
                let how = self.emit(Op::TypedGet(kind, Type::Number));
                let target = |block| Target { block, args: vec![] };
                let default = target(ways.pop().expect("not empty").1);
                let cases = ways.into_iter().map(|(way, block)| (Case::Number(way as f64), target(block))).collect();
                self.seal(Terminator::Switch { value: how, cases, default });
                for (exit, way) in exits {
                    self.open(way);
                    self.leave(exit, Some(value))?;
                }
            }
        }
        self.completion = None;
        self.open(after);
        Ok(())
    }

    /// Jumps to the `finally` at `entry`, to go on after it as `how` says.
    fn enter_finally(&mut self, entry: BlockId, kind: u32, how: usize) {
        let how = self.emit(Op::ConstNumber(how as f64));
        self.emit(Op::TypedSet(kind, how));
        self.jump_if_reachable(entry);
    }

    /// Goes to `exit`, out of the `try` regions on the way, innermost first. The first with
    /// a `finally` runs that, and goes on from there. A returned value is in local `value`.
    fn leave(&mut self, exit: Exit, value: Option<u32>) -> Result<()> {
        let keep = match exit {
            Exit::Return(_) => 0,
            Exit::Jump { keep, .. } => keep,
        };
        let mut left = Vec::new();
        let mut result = Ok(());
        while self.tries.len() > keep && self.reachable {
            let mut region = self.tries.pop().expect("a region above keep");
            match region.close {
                Some(Close::Sync(heads)) => self.close_iterator(heads),
                Some(Close::Pattern(record)) => {
                    self.emit(Op::TryExit(1));
                    self.live.clear();
                    self.close_pattern("%pattern_close", record);
                }
                Some(Close::Async(iterator)) => {
                    self.emit(Op::TryExit(1));
                    result = self.async_close(iterator);
                }
                None => {
                    self.emit(Op::TryExit(1));
                }
            }
            if let Some(finally) = &mut region.finally
                && finally.copies > 0
            {
                finally.copies -= 1;
                self.live.clear();
                // Not the bindings and loops of the code that leaves.
                let scopes = self.scopes.split_off(finally.scopes);
                let loops = self.loops.split_off(finally.loops);
                result = self.finally_statements(&finally.block);
                self.scopes.extend(scopes);
                self.loops.extend(loops);
            } else if let Some(finally) = &mut region.finally {
                if let Some(value) = value
                    && value != finally.value
                    && matches!(exit, Exit::Return(_))
                {
                    let value = self.emit(Op::LocalGet(value));
                    self.emit(Op::LocalInit(finally.value, value));
                }
                let at = finally.exits.iter().position(|known| *known == exit).unwrap_or_else(|| {
                    finally.exits.push(exit.clone());
                    finally.exits.len() - 1
                });
                self.enter_finally(finally.entry, finally.kind, Finally::EXITS + at);
            }
            left.push(region);
            if result.is_err() {
                break;
            }
        }
        // The regions are still open on the paths that don't take this exit.
        self.tries.extend(left.into_iter().rev());
        result?;
        if !self.reachable {
            return Ok(());
        }
        match (exit, value) {
            (Exit::Jump { block, .. }, _) => {
                self.jump_if_reachable(block);
            }
            (Exit::Return(at), Some(value)) => {
                self.loc = at.unwrap_or(self.loc);
                let value = self.emit(Op::LocalGet(value));
                self.finish_return(value)?;
            }
            (Exit::Return(_), None) => unreachable!("a return has a value"),
        }
        Ok(())
    }

    /// Has the prelude's `how` close the iterator of the pattern record in local `record`.
    fn close_pattern(&mut self, how: &str, record: u32) {
        let callee = self.read_hidden(how);
        let record = self.emit(Op::LocalGet(record));
        self.emit(Op::CallValue { callee, args: vec![record] });
    }

    /// `value`, a step of the array pattern whose record is `record` (see [crate::desugar]): a
    /// throw out of it, or a `return` where it yields, closes the iterator.
    fn closing(&mut self, record: &ast::Expr, value: &ast::Expr) -> Result<ExprValue> {
        if let (ast::Expr::Ident(name), Some((of, true))) = (record, &self.stepped)
            && *name.sym == **of
        {
            return self.expr(value);
        }
        let kept = self.live.len();
        let record = self.expr(record)?.reg;
        let record = self.hidden_local(record);
        let (handler, join) = (self.block(), self.block());
        self.emit(Op::TryEnter(handler, true));
        self.tries.push(TryRegion { finally: None, close: Some(Close::Pattern(record)) });
        let value = self.expr(value);
        self.tries.pop();
        let value = value?;
        self.emit(Op::TryExit(1));
        let arm = self.arm_end(kept, value, join);
        let thrown = self.reg();
        self.open_with(handler, vec![(thrown, Type::Value)]);
        self.live.clear();
        let thrown = self.hidden_local(thrown);
        self.close_pattern("%pattern_fail", record);
        let thrown = self.emit(Op::LocalGet(thrown));
        self.seal(Terminator::Throw(thrown));
        Ok(self.join(join, &[arm]))
    }

    /// Closes a `for...of` loop's iterator, unless it loops over an array. A plain `Set` or `Map`
    /// rebuilds an iterator so a `return` added during the body still runs.
    fn close_iterator(&mut self, heads: ForOfHeads) {
        self.live.clear();
        let close = self.block();
        let after = self.block();
        let array = self.emit(Op::TypedGet(heads.is_array, Type::Boolean));
        self.branch(array, after, close);
        self.open(close);
        // The iterator path's `try` region (see `for_of_statement`) ends first.
        self.emit(Op::TryExit(1));
        let set_close = self.block();
        let iterator_close = self.block();
        let set = self.emit(Op::TypedGet(heads.walks, Type::Boolean));
        self.branch(set, set_close, iterator_close);
        self.open(set_close);
        self.close_walked(heads, false);
        self.jump_if_reachable(after);
        self.open(iterator_close);
        let helper = self.read_hidden("%close_iterator");
        let target = self.emit(Op::LocalGet(heads.iterator));
        self.emit(Op::CallValue {
            callee: helper,
            args: vec![target],
        });
        self.jump_if_reachable(after);
        self.open(after);
    }

    /// Hands a real `SetIterator`, positioned after the current element, to
    /// `closeIterator` or `closeIteratorThrowing`.
    fn close_walked(&mut self, heads: ForOfHeads, throwing: bool) {
        let helper = self.read_hidden("%close_walked");
        let store = self.emit(Op::LocalGet(heads.store));
        let at = self.emit(Op::LocalGet(heads.at));
        let flag = self.emit(Op::ConstBoolean(throwing));
        self.emit(Op::CallValue {
            callee: helper,
            args: vec![store, at, flag],
        });
    }

    /// Releases the pin a walking `for...of` took on `store`.
    fn unpin_walked(&mut self, store: u32) {
        let target = self.emit(Op::LocalGet(store));
        let delta = self.emit(Op::ConstNumber(-1.0));
        self.emit(Op::Native {
            name: "collectionPin".into(),
            args: vec![target, delta],
        });
    }

    /// A local no source name refers to, holding `value`.
    fn hidden_local(&mut self, value: Reg) -> u32 {
        let slot = self.locals;
        self.locals += 1;
        self.emit(Op::LocalDeclare(slot));
        self.emit(Op::LocalInit(slot, value));
        slot
    }

    /// `label: statement`. On a loop or `switch` the labels go to it; on anything else
    /// they name a block that `break label` leaves.
    fn labeled_statement(&mut self, statement: &ast::LabeledStmt) -> Result<()> {
        let mut labels = vec![statement.label.sym.to_string()];
        let mut body = &*statement.body;
        while let ast::Stmt::Labeled(inner) = body {
            labels.push(inner.label.sym.to_string());
            body = &inner.body;
        }
        if matches!(
            body,
            ast::Stmt::While(_)
                | ast::Stmt::DoWhile(_)
                | ast::Stmt::For(_)
                | ast::Stmt::ForOf(_)
                | ast::Stmt::Switch(_)
        ) {
            self.pending_labels = labels;
            return self.statement(body);
        }
        let exit = self.block();
        self.loops.push(Loop {
            exit,
            next: None,
            labels,
            breakable: false,
            tries: self.tries.len(),
            exit_tries: self.tries.len(),
        });
        let result = self.scoped(body);
        self.loops.pop();
        result?;
        self.jump_if_reachable(exit);
        self.completion = None;
        self.open(exit);
        Ok(())
    }

    /// Lowers a loop body, with `break` going to `exit` and `continue` to `next`.
    fn loop_body(&mut self, exit: BlockId, next: BlockId, body: &ast::Stmt) -> Result<()> {
        let labels = std::mem::take(&mut self.pending_labels);
        // A `for...of` loop's region is the innermost: `break` leaves it, `continue` not.
        let closes = std::mem::take(&mut self.closes_on_exit);
        self.loops.push(Loop {
            exit,
            next: Some(next),
            labels,
            breakable: true,
            tries: self.tries.len(),
            exit_tries: self.tries.len() - usize::from(closes),
        });
        let result = self.scoped(body);
        self.loops.pop();
        result
    }

    /// `switch`: the discriminant is compared with `===` to each `case` in order, each
    /// test evaluated only if the ones before it failed. With no match, control goes to
    /// `default` wherever it stands. Bodies fall through in source order, and all cases
    /// share one scope.
    fn switch_statement(&mut self, statement: &ast::SwitchStmt) -> Result<()> {
        self.scopes.push(Scope::default());
        let all: Vec<&ast::Stmt> = statement.cases.iter().flat_map(|case| &case.cons).collect();
        self.hoist(&all)?;
        // A case can be entered past another case's `let`, so its bindings keep the checks.
        let declared: Vec<u32> = self.scopes.last().unwrap().values().map(|b| b.slot).collect();
        self.generic_slots.extend(declared);
        self.live.clear();
        // The cases' bindings are not in scope in it.
        let cases = self.scopes.pop().expect("the cases' scope");
        let discriminant = self.expr(&statement.discriminant);
        self.scopes.push(cases);
        let discriminant = discriminant?;
        let bodies: Vec<BlockId> = statement.cases.iter().map(|_| self.block()).collect();
        let exit = self.block();
        let default = statement
            .cases
            .iter()
            .position(|case| case.test.is_none())
            .map_or(exit, |i| bodies[i]);
        let to = |block| Target { block, args: vec![] };
        if let Some(literals) = literal_cases(statement) {
            let cases = literals.into_iter().map(|(at, case)| (case, to(bodies[at]))).collect();
            self.seal(Terminator::Switch { value: discriminant.reg, cases, default: to(default) });
        } else {
            // The discriminant is the only value carried from test to test.
            let carried = vec![(discriminant.reg, discriminant.ty)];
            for (case, &body) in statement.cases.iter().zip(&bodies) {
                let Some(test) = &case.test else {
                    continue;
                };
                let value = self.expr(test)?;
                let matched = self.emit(Op::StrictEq(discriminant.reg, value.reg));
                let next = self.block();
                self.seal(Terminator::Branch {
                    condition: matched,
                    on_true: Target {
                        block: body,
                        args: vec![],
                    },
                    on_false: Target {
                        block: next,
                        args: vec![discriminant.reg],
                    },
                });
                self.open_with(next, carried.clone());
                self.live = carried.clone();
            }
            self.seal(Terminator::Jump(Target {
                block: default,
                args: vec![],
            }));
        }
        let labels = std::mem::take(&mut self.pending_labels);
        self.loops.push(Loop {
            exit,
            next: None,
            labels,
            breakable: true,
            tries: self.tries.len(),
            exit_tries: self.tries.len(),
        });
        for (i, case) in statement.cases.iter().enumerate() {
            self.open(bodies[i]);
            let result = self.statement_list(case.cons.iter().collect());
            if result.is_err() {
                self.loops.pop();
                self.scopes.pop();
                return result;
            }
            // Fall through into the next body.
            self.jump_if_reachable(bodies.get(i + 1).copied().unwrap_or(exit));
        }
        self.loops.pop();
        self.completion = None;
        self.open(exit);
        self.scopes.pop();
        Ok(())
    }

    fn do_while_statement(&mut self, statement: &ast::DoWhileStmt) -> Result<()> {
        let body = self.block();
        let test = self.block();
        let exit = self.block();
        self.jump_if_reachable(body);
        self.open(body);
        self.loop_body(exit, test, &statement.body)?;
        self.jump_if_reachable(test);
        self.open(test);
        self.branch_on(&statement.test, body, exit)?;
        self.completion = None;
        self.open(exit);
        Ok(())
    }

    /// `for (init; test; update) body`. A `let` in `init` is a new binding in every
    /// iteration, which closures can tell apart: before the first test and before each
    /// update, a captured one is copied into a fresh cell.
    fn for_statement(&mut self, statement: &ast::ForStmt) -> Result<()> {
        self.scopes.push(Scope::default());
        let mut per_iteration = Vec::new();
        match &statement.init {
            Some(ast::VarDeclOrExpr::VarDecl(declaration)) => {
                let in_closures = Mentions::in_closures(self.context.names, |names| names.for_stmt(statement));
                // A `var` is one binding for the whole function, not one per iteration.
                let fresh = declaration.kind != ast::VarDeclKind::Var;
                for item in declaration.decls.iter().filter(|_| fresh) {
                    if let ast::Pat::Ident(binding) = &item.name {
                        let name = binding.id.sym.as_str();
                        if in_closures.as_ref().is_none_or(|names| names.contains(&self.context.names.intern(name))) {
                            per_iteration.push(name.to_string());
                        }
                    }
                }
                let declaration = ast::Stmt::Decl(ast::Decl::Var(declaration.clone()));
                self.statements([&declaration])?;
            }
            Some(ast::VarDeclOrExpr::Expr(expression)) => {
                self.live.clear();
                self.expr(expression)?;
            }
            None => {}
        }
        let header = self.block();
        let body = self.block();
        let next = self.block();
        let exit = self.block();
        self.fresh_bindings(&per_iteration);
        self.jump_if_reachable(header);
        self.open(header);
        match &statement.test {
            Some(test) => drop(self.branch_on(test, body, exit)?),
            None => self.seal(Terminator::Jump(Target {
                block: body,
                args: vec![],
            })),
        }
        self.open(body);
        self.loop_body(exit, next, &statement.body)?;
        self.jump_if_reachable(next);
        self.open(next);
        self.fresh_bindings(&per_iteration);
        if let Some(update) = &statement.update {
            self.effect(update)?;
        }
        self.jump_if_reachable(header);
        self.completion = None;
        self.open(exit);
        self.scopes.pop();
        Ok(())
    }

    /// `for (x of iterable)` over an array or string: an index loop that reads the length
    /// on every iteration, as the array iterator does, so elements pushed during the loop
    /// are visited. A `let` or `const` is a fresh binding per iteration.
    /// `for await (x of iterable)`: over its async iterator (a sync one wrapped), each
    /// `next()` result awaited. Leaving the body by `break`, `return` or `throw`
    /// closes the iterator (AsyncIteratorClose, which awaits `return()`'s result).
    fn for_await_statement(&mut self, statement: &ast::ForOfStmt) -> Result<()> {
        if self.async_promise.is_none() {
            return Err(self.error(statement, "for await is only valid in async functions"));
        }
        self.scopes.push(Scope::default());
        self.live.clear();
        let iterable = self.expr(&statement.right)?.reg;
        let helper = self.read_hidden("%async_iterator");
        let iterator = self.emit(Op::CallValue {
            callee: helper,
            args: vec![iterable],
        });
        let next = self.emit(Op::GetProp(iterator, "next".encode_utf16().collect()));
        let iterator = self.hidden_local(iterator);
        let next = self.hidden_local(next);
        let undefined = self.emit(Op::Undefined);
        let result = self.hidden_local(undefined);
        let header = self.block();
        let read = self.block();
        let body = self.block();
        let continued = self.block();
        let exit = self.block();
        let handler = self.block();
        self.jump_if_reachable(header);
        self.open(header);
        self.live.clear();
        // V8 places each step's `await` at the loop's binding.
        let outer = self.loc;
        let binding = match &statement.left {
            ast::ForHead::VarDecl(declaration) => declaration.decls.first().map(|declarator| declarator.name.span()),
            ast::ForHead::UsingDecl(declaration) => declaration.decls.first().map(|declarator| declarator.name.span()),
            ast::ForHead::Pat(pattern) => Some(pattern.span()),
        };
        if let Some(loc) = binding.and_then(|span| self.context.source.locate(span)) {
            self.loc = loc;
        }
        let target = self.emit(Op::LocalGet(iterator));
        let callee = self.emit(Op::LocalGet(next));
        let step = self.emit(Op::CallThis {
            callee,
            this: target,
            args: vec![],
        });
        let step = self.await_value(step);
        self.loc = outer;
        let step = step?.reg;
        self.live.clear();
        self.emit(Op::LocalSet(result, step));
        let check = self.read_hidden("%for_await_done");
        let done = self.emit(Op::CallValue {
            callee: check,
            args: vec![step],
        });
        let done = self.emit(Op::Truthy(done));
        self.branch(done, exit, read);
        self.open(read);
        let step = self.emit(Op::LocalGet(result));
        let value = self.emit(Op::GetProp(step, "value".encode_utf16().collect()));
        self.seal(Terminator::Jump(Target {
            block: body,
            args: vec![value],
        }));
        let element = self.reg();
        self.open_with(body, vec![(element, Type::Value)]);
        self.live = vec![(element, Type::Value)];
        self.scopes.push(Scope::default());
        self.emit(Op::TryEnter(handler, true));
        self.tries.push(TryRegion {
            finally: None,
            close: Some(Close::Async(iterator)),
        });
        self.closes_on_exit = true;
        let outcome = self.for_of_body(statement, iterator, 0, Some(element), exit, continued);
        self.tries.pop();
        self.scopes.pop();
        outcome?;
        // The end of the body, and `continue`: still in the region, which ends here.
        self.jump_if_reachable(continued);
        self.open(continued);
        self.emit(Op::TryExit(1));
        self.jump_if_reachable(header);
        // A throw out of the body: the iterator closes, its errors ignored, then the
        // throw goes on.
        let thrown = self.reg();
        self.open_with(handler, vec![(thrown, Type::Value)]);
        self.live.clear();
        let thrown = self.hidden_local(thrown);
        let close = self.read_hidden("%async_close_throwing");
        let target = self.emit(Op::LocalGet(iterator));
        let pending = self.emit(Op::CallValue {
            callee: close,
            args: vec![target],
        });
        let none = self.read_hidden("%async_close_none");
        let nothing = self.emit(Op::StrictEq(pending, none));
        let pending = self.hidden_local(pending);
        let wait = self.block();
        let rethrow = self.block();
        self.branch(nothing, rethrow, wait);
        self.open(wait);
        let pending = self.emit(Op::LocalGet(pending));
        self.await_raw(pending)?;
        self.jump_if_reachable(rethrow);
        self.open(rethrow);
        let thrown = self.emit(Op::LocalGet(thrown));
        self.seal(Terminator::Throw(thrown));
        self.completion = None;
        self.open(exit);
        self.scopes.pop();
        Ok(())
    }

    /// AsyncIteratorClose after a normal completion (`break`, `return`, `continue` to
    /// an outer loop): `return()`, if there is one, its result awaited, which must be an
    /// object.
    fn async_close(&mut self, iterator: u32) -> Result<()> {
        self.live.clear();
        let close = self.read_hidden("%async_close");
        let target = self.emit(Op::LocalGet(iterator));
        let pending = self.emit(Op::CallValue {
            callee: close,
            args: vec![target],
        });
        let none = self.read_hidden("%async_close_none");
        let nothing = self.emit(Op::StrictEq(pending, none));
        let pending = self.hidden_local(pending);
        let wait = self.block();
        let after = self.block();
        self.branch(nothing, after, wait);
        self.open(wait);
        let pending = self.emit(Op::LocalGet(pending));
        let closed = self.await_value(pending)?.reg;
        self.live.clear();
        let check = self.read_hidden("%async_close_check");
        self.emit(Op::CallValue {
            callee: check,
            args: vec![closed],
        });
        self.jump_if_reachable(after);
        self.open(after);
        Ok(())
    }

    fn for_of_statement(&mut self, statement: &ast::ForOfStmt) -> Result<()> {
        if statement.is_await {
            return self.for_await_statement(statement);
        }
        self.scopes.push(Scope::default());
        self.live.clear();
        // The keys of a `for...in` are an array no program sees. Its object is kept, to ask
        // before each pass whether the key is still there.
        let object = match &*statement.right {
            ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), args, .. })
                if matches!(&**callee, ast::Expr::Ident(name) if &*name.sym == "%for_in_keys") => args.first(),
            _ => None,
        };
        let (iterable, each_in) = match object {
            None => (self.expr(&statement.right)?.reg, None),
            Some(object) => {
                let object = self.expr(&object.expr)?.reg;
                let object = self.hidden_local(object);
                let target = self.emit(Op::LocalGet(object));
                let keys = self.emit(Op::Native { name: "forInKeys".into(), args: vec![target] });
                let deletions = self.emit(Op::Native { name: "deletions".into(), args: Vec::new() });
                (keys, Some((object, self.hidden_local(deletions))))
            }
        };
        let iterable = self.hidden_local(iterable);
        // Outside the prelude, anything but an array or a plain `Set` or `Map` goes through the
        // iterator protocol (`getIterator`, then `next()` until `done`), with one copy of
        // the body: the header picks the array, walking or iterator path each time.
        let outer = self.loc;
        self.loc = self.context.source.position(&statement.right).unwrap_or(outer);
        let protocol = (!self.context.prelude && each_in.is_none()).then(|| {
            let pair = match &statement.left {
                ast::ForHead::VarDecl(declaration) => declaration.decls.first().and_then(|item| item.name.as_ident()),
                _ => None,
            };
            self.iterator_setup(iterable, pair.is_some_and(|name| name.id.sym.starts_with(crate::desugar::PAIR)))
        });
        self.loc = outer;
        // The index is always a number: a typed local, so the loop test and increment
        // are numeric instructions in both copies.
        let zero = self.emit(Op::ConstNumber(0.0));
        let index = self.locals;
        self.locals += 1;
        self.emit(Op::LocalDeclare(index));
        self.emit(Op::TypedSet(index, zero));
        // For `for...in`, `iterable` is a hidden array whose length never changes: read it
        // once before the loop so `header` is a single comparison and `latches` fuses it.
        let for_in_len = each_in.map(|_| {
            let target = self.emit(Op::LocalGet(iterable));
            let len = self.emit(Op::IterLen(target));
            let slot = self.locals;
            self.locals += 1;
            self.emit(Op::LocalDeclare(slot));
            self.emit(Op::TypedSet(slot, len));
            slot
        });
        let header = self.block();
        let body = self.block();
        let next = self.block();
        let exit = self.block();
        // A throw out of the body on the iterator or walking path closes the iterator:
        // those paths enter a `try` region before each pass (arrays need none, and skip it).
        let handler = protocol.map(|_| self.block());
        self.jump_if_reachable(header);
        self.open(header);
        let mut array_pass = header;
        let mut other_pass = header;
        let element = match protocol {
            None => None,
            Some(heads) => {
                let array_head = self.block();
                array_pass = array_head;
                let other_head = self.block();
                other_pass = other_head;
                let iterator_head = self.block();
                let walk_head = self.block();
                let flag = self.emit(Op::TypedGet(heads.is_array, Type::Boolean));
                self.branch(flag, array_head, other_head);
                self.open(other_head);
                let set = self.emit(Op::TypedGet(heads.walks, Type::Boolean));
                self.branch(set, walk_head, iterator_head);
                // `const r = iterator.next(); if (r.done) break; element = r.value`
                self.open(iterator_head);
                let outer = self.loc;
                // Where V8 places it: at the variable.
                let variable = match &statement.left {
                    ast::ForHead::VarDecl(declaration) => declaration.decls.first().map(|declarator| declarator.name.span()),
                    ast::ForHead::Pat(pattern) => Some(pattern.span()),
                    ast::ForHead::UsingDecl(_) => None,
                };
                self.loc = variable.and_then(|span| self.context.source.locate(span)).unwrap_or(outer);
                let target = self.emit(Op::LocalGet(heads.iterator));
                // Does the call and the reads of its result, when that can be told apart by no one.
                let next = self.emit(Op::LocalGet(heads.next));
                self.emit(Op::Native { name: "stepNext".into(), args: vec![target, next] });
                let result = self.emit(Op::CallThis { callee: next, this: target, args: vec![] });
                let result = self.hidden_local(result);
                let step = self.emit(Op::LocalGet(result));
                self.emit(Op::Native { name: "stepResult".into(), args: vec![step] });
                let done = self.emit(Op::GetProp(step, "done".encode_utf16().collect()));
                let done = self.emit(Op::Truthy(done));
                let read = self.block();
                self.branch(done, exit, read);
                self.open(read);
                let step = self.emit(Op::LocalGet(result));
                let value = self.emit(Op::GetProp(step, "value".encode_utf16().collect()));
                self.loc = outer;
                self.emit(Op::TryEnter(handler.expect("the iterator path has a handler"), true));
                self.seal(Terminator::Jump(Target {
                    block: body,
                    args: vec![value],
                }));
                // Walk the store: the next live entry, without an iterator result.
                self.open(walk_head);
                let store = self.emit(Op::LocalGet(heads.store));
                let from = self.emit(Op::LocalGet(heads.at));
                let at = self.emit(Op::Native { name: "walkNext".into(), args: vec![store, from] });
                let undefined = self.emit(Op::Undefined);
                let ended = self.emit(Op::StrictEq(at, undefined));
                let walk_read = self.block();
                let walk_done = self.block();
                self.seal(Terminator::Branch {
                    condition: ended,
                    on_true: Target { block: walk_done, args: Vec::new() },
                    on_false: Target { block: walk_read, args: vec![at] },
                });
                self.open(walk_done);
                self.unpin_walked(heads.store);
                self.jump_if_reachable(exit);
                self.open_with(walk_read, vec![(at, Type::Value)]);
                self.live.clear();
                self.emit(Op::LocalSet(heads.at, at));
                let store = self.emit(Op::LocalGet(heads.store));
                let mut args = vec![store, at];
                if let Some(pair) = heads.pair {
                    args.push(self.emit(Op::LocalGet(pair)));
                }
                let value = self.emit(Op::Native { name: "walkedItem".into(), args });
                self.emit(Op::TryEnter(handler.expect("the walking path has a handler"), true));
                self.seal(Terminator::Jump(Target {
                    block: body,
                    args: vec![value],
                }));
                self.open(array_head);
                Some(self.reg())
            }
        };
        let len = match for_in_len {
            Some(slot) => self.emit(Op::TypedGet(slot, Type::Number)),
            None => {
                let target = self.emit(Op::LocalGet(iterable));
                self.emit(Op::IterLen(target))
            }
        };
        let i = self.emit(Op::TypedGet(index, Type::Number));
        let more = self.emit(Op::NumberLess(i, len));
        let array_element = if element.is_some() { self.block() } else { body };
        self.branch(more, array_element, exit);
        // The element arrives as the body block's parameter from either path.
        if let Some(element) = element {
            self.open(array_element);
            let target = self.emit(Op::LocalGet(iterable));
            let i = self.emit(Op::TypedGet(index, Type::Number));
            let value = self.emit(Op::GetIndex(target, i));
            // Counted before the body, which cannot see it: the loader makes this block and
            // the test one instruction.
            let i = self.emit(Op::TypedGet(index, Type::Number));
            let one = self.emit(Op::ConstNumber(1.0));
            let i = self.emit(Op::NumberAdd(i, one));
            self.emit(Op::TypedSet(index, i));
            self.seal(Terminator::Jump(Target {
                block: body,
                args: vec![value],
            }));
            self.open_with(body, vec![(element, Type::Value)]);
            self.live = vec![(element, Type::Value)];
        } else {
            self.open(body);
        }
        let mut element = element;
        if let Some((object, deletions)) = each_in {
            let object = self.emit(Op::LocalGet(object));
            let keys = self.emit(Op::LocalGet(iterable));
            let i = self.emit(Op::TypedGet(index, Type::Number));
            let key = self.emit(Op::GetIndex(keys, i));
            let deletions = self.emit(Op::LocalGet(deletions));
            let still = self.emit(Op::Native { name: "forInStill".into(), args: vec![object, key, deletions] });
            let still = self.emit(Op::Truthy(still));
            let visit = self.block();
            self.seal(Terminator::Branch {
                condition: still,
                on_true: Target { block: visit, args: vec![key] },
                on_false: Target { block: next, args: Vec::new() },
            });
            let key = self.reg();
            self.open_with(visit, vec![(key, Type::Value)]);
            self.live = vec![(key, Type::Value)];
            element = Some(key);
        }
        self.scopes.push(Scope::default());
        // Leaving the body by `break` or `return` closes the iterator.
        if let Some(heads) = protocol {
            self.tries.push(TryRegion {
                finally: None,
                close: Some(Close::Sync(heads)),
            });
            self.closes_on_exit = true;
        }
        let result = self.for_of_body(statement, iterable, index, element, exit, next);
        if protocol.is_some() {
            self.tries.pop();
        }
        self.scopes.pop();
        result?;
        self.jump_if_reachable(next);
        self.open(next);
        // The end of a pass, and `continue`: the iterator and walking paths' region
        // ends here.
        if let Some(heads) = protocol {
            let leave = self.block();
            let array = self.emit(Op::TypedGet(heads.is_array, Type::Boolean));
            self.branch(array, array_pass, leave);
            self.open(leave);
            self.emit(Op::TryExit(1));
        } else {
            let i = self.emit(Op::TypedGet(index, Type::Number));
            let one = self.emit(Op::ConstNumber(1.0));
            let i = self.emit(Op::NumberAdd(i, one));
            self.emit(Op::TypedSet(index, i));
        }
        self.jump_if_reachable(other_pass);
        // A throw out of the body (or its binding): the iterator closes, whatever its
        // `return` does ignored, and the throw goes on (IteratorClose). A plain `Set` or `Map`
        // rebuilds an iterator for that close.
        if let (Some(handler), Some(heads)) = (handler, protocol) {
            let thrown = self.reg();
            self.open_with(handler, vec![(thrown, Type::Value)]);
            self.live.clear();
            let thrown = self.hidden_local(thrown);
            let set_close = self.block();
            let iterator_close = self.block();
            let set = self.emit(Op::TypedGet(heads.walks, Type::Boolean));
            self.branch(set, set_close, iterator_close);
            self.open(set_close);
            self.close_walked(heads, true);
            let thrown_set = self.emit(Op::LocalGet(thrown));
            self.seal(Terminator::Throw(thrown_set));
            self.open(iterator_close);
            let close = self.read_hidden("%close_iterator_throwing");
            let target = self.emit(Op::LocalGet(heads.iterator));
            self.emit(Op::CallValue {
                callee: close,
                args: vec![target],
            });
            let thrown = self.emit(Op::LocalGet(thrown));
            self.seal(Terminator::Throw(thrown));
        }
        self.completion = None;
        self.open(exit);
        self.scopes.pop();
        Ok(())
    }

    /// Goes to `missing` when `value` is `undefined`, else on: `value` there.
    fn when_given(&mut self, value: Reg, missing: BlockId) -> Reg {
        let undefined = self.emit(Op::Undefined);
        let none = self.emit(Op::StrictEq(value, undefined));
        let given = self.block();
        self.seal(Terminator::Branch {
            condition: none,
            on_true: Target { block: missing, args: Vec::new() },
            on_false: Target { block: given, args: vec![value] },
        });
        self.open_with(given, vec![(value, Type::Value)]);
        self.live.clear();
        value
    }

    /// Before a `for...of` over the value in local `iterable`: whether it is an array or
    /// a plain `Set` or `Map`, and its iterator when it is neither (else `undefined`). A plain
    /// `Set` pins its store here.
    fn iterator_setup(&mut self, iterable: u32, takes_apart: bool) -> ForOfHeads {
        let target = self.emit(Op::LocalGet(iterable));
        let array = self.emit(Op::Native {
            name: self.context.index_check().into(),
            args: vec![target],
        });
        let array = self.emit(Op::Truthy(array));
        let is_array = self.locals;
        self.locals += 1;
        self.emit(Op::LocalDeclare(is_array));
        self.emit(Op::TypedSet(is_array, array));
        let set_check = self.block();
        let start = self.block();
        self.branch(array, start, set_check);
        self.open(set_check);
        // Only here: a loop over an array asks for none of these.
        let no = self.emit(Op::ConstBoolean(false));
        let walks = self.locals;
        self.locals += 1;
        self.emit(Op::LocalDeclare(walks));
        self.emit(Op::TypedSet(walks, no));
        let undefined = self.emit(Op::Undefined);
        let iterator = self.hidden_local(undefined);
        let undefined = self.emit(Op::Undefined);
        let next = self.hidden_local(undefined);
        let undefined = self.emit(Op::Undefined);
        let store = self.hidden_local(undefined);
        let pair = takes_apart.then(|| {
            let undefined = self.emit(Op::Undefined);
            self.hidden_local(undefined)
        });
        let zero = self.emit(Op::ConstNumber(0.0));
        let at = self.hidden_local(zero);
        // An ordinary object's own function is called from here.
        let target = self.emit(Op::LocalGet(iterable));
        let method = self.emit(Op::Native { name: "iteratorMethod".into(), args: vec![target] });
        let (ask, make, read) = (self.block(), self.block(), self.block());
        let method = self.when_given(method, ask);
        let target = self.emit(Op::LocalGet(iterable));
        let made = self.emit(Op::CallThis { callee: method, this: target, args: Vec::new() });
        self.emit(Op::LocalSet(iterator, made));
        let primitive = self.emit(Op::Primitive(made));
        let check = self.block();
        self.branch(primitive, check, read);
        self.open(check);
        let callee = self.read_hidden("%iterator_made");
        let made = self.emit(Op::LocalGet(iterator));
        self.emit(Op::CallValue { callee, args: vec![made] });
        self.jump_if_reachable(read);
        self.open(ask);
        let target = self.emit(Op::LocalGet(iterable));
        let walked = self.emit(Op::Native { name: "walkedStore".into(), args: vec![target] });
        let walked = self.when_given(walked, make);
        let yes = self.emit(Op::ConstBoolean(true));
        self.emit(Op::TypedSet(walks, yes));
        self.emit(Op::LocalSet(store, walked));
        if let Some(pair) = pair {
            let made = self.emit(Op::Native { name: "walkedPair".into(), args: vec![walked] });
            self.emit(Op::LocalSet(pair, made));
        }
        self.jump_if_reachable(start);
        self.open(make);
        let callee = self.read_hidden("%get_iterator");
        let target = self.emit(Op::LocalGet(iterable));
        let made = self.emit(Op::CallValue { callee, args: vec![target] });
        self.emit(Op::LocalSet(iterator, made));
        self.jump_if_reachable(read);
        self.open(read);
        let made = self.emit(Op::LocalGet(iterator));
        let method = self.emit(Op::GetProp(made, "next".encode_utf16().collect()));
        self.emit(Op::LocalSet(next, method));
        self.jump_if_reachable(start);
        self.open(start);
        ForOfHeads {
            is_array,
            walks,
            iterator,
            next,
            store,
            at,
            pair,
        }
    }

    fn branch(&mut self, condition: Reg, on_true: BlockId, on_false: BlockId) {
        self.seal(Terminator::Branch {
            condition,
            on_true: Target {
                block: on_true,
                args: vec![],
            },
            on_false: Target {
                block: on_false,
                args: vec![],
            },
        });
    }

    fn for_of_body(
        &mut self,
        statement: &ast::ForOfStmt,
        iterable: u32,
        index: u32,
        element: Option<Reg>,
        exit: BlockId,
        next: BlockId,
    ) -> Result<()> {
        let element = match element {
            Some(reg) => ExprValue {
                reg,
                ty: Type::Value,
            },
            None => {
                let target = self.emit(Op::LocalGet(iterable));
                let i = self.emit(Op::TypedGet(index, Type::Number));
                self.value(Op::GetIndex(target, i), Type::Value)
            }
        };
        match &statement.left {
            ast::ForHead::VarDecl(declaration) => {
                let [item] = &declaration.decls[..] else {
                    return Err(self.error(&**declaration, "for...of declares one binding"));
                };
                let ast::Pat::Ident(binding) = &item.name else {
                    return Err(self.error(item, "destructuring is unsupported"));
                };
                let name = binding.id.sym.as_str();
                if declaration.kind == ast::VarDeclKind::Var {
                    self.store(name, element, false);
                } else {
                    let mutable = declaration.kind == ast::VarDeclKind::Let;
                    self.declare(&binding.id, annotation(binding), mutable)?;
                    self.store(name, element, true);
                }
            }
            ast::ForHead::Pat(pattern) => {
                match &**pattern {
                    ast::Pat::Ident(binding) => {
                        self.assign(&Place::Local(binding.id.clone()), element);
                    }
                    ast::Pat::Expr(target) => {
                        let place = match target.unwrap_parens() {
                            ast::Expr::Ident(name) => Place::Local(name.clone()),
                            ast::Expr::Member(member) => self.member_place(member)?,
                            ast::Expr::SuperProp(member) => self.super_place(member)?,
                            other => return Err(self.error(other, "unsupported assignment target")),
                        };
                        self.assign(&place, element);
                    }
                    other => return Err(self.error(other, "destructuring is unsupported")),
                }
            }
            ast::ForHead::UsingDecl(declaration) => {
                return Err(self.error(&**declaration, "using declarations are unsupported"));
            }
        }
        self.loop_body(exit, next, &statement.body)
    }

    /// Moves each named binding that lives in a cell into a fresh cell holding its value.
    fn fresh_bindings(&mut self, names: &[String]) {
        if !self.reachable {
            return;
        }
        for name in names {
            let binding = self.binding(name).expect("declared by the loop");
            let captured = match &self.mode {
                Mode::Typed { captured, .. } => captured.contains(&binding.slot),
                // Known only once the body is lowered; the caller's scan stands in for it.
                Mode::Generic { .. } => binding.typed.is_none(),
            };
            if !captured || binding.typed.is_some() {
                continue;
            }
            let value = self.emit(Op::LocalGet(binding.slot));
            self.emit(Op::LocalDeclare(binding.slot));
            self.emit(Op::LocalInit(binding.slot, value));
        }
    }

    /// `typeof name` should ask the global object: the name is undeclared, or it is a
    /// live global that a local does not shadow.
    fn typeof_reads_global(&self, name: &str) -> bool {
        match self.binding(name) {
            Some(binding) => binding.global && self.live_global(name),
            None => self.undeclared(name),
        }
    }

    /// Whether `name` is a property of `globalThis` that user code should read live.
    fn live_global(&self, name: &str) -> bool {
        !self.context.prelude
            && !self.context.globals.own.contains_key(name)
            && !self.context.symbols.contains_key(name)
            && self.context.global("%global_get").is_some()
            && GLOBAL_OBJECT_NAMES.contains(&name)
    }

    /// `globalThis[name]`, for a global whose property user code may replace.
    fn read_live_global(&mut self, name: &str) -> Result<(Op, Type)> {
        // A file's code always runs in the main realm: a cached property read. That of a `vm`
        // module may not.
        if !self.context.source.evaluated && self.context.source.origin.imports.is_none() && self.context.global("%global_object").is_some() {
            let object = self.read_hidden("%global_object");
            // Read there, but written without it.
            if let Some(global) = self.context.global("%global_object") {
                self.name_global(global.slot, "");
            }
            return Ok((Op::GetProp(object, name.encode_utf16().collect()), Type::Value));
        }
        Ok((self.read_free(name, "%global_get"), Type::Value))
    }

    /// Reads `name`, which nothing declares, as the global object's property; the prelude's
    /// `helper` tells where that is not enough.
    fn read_free(&mut self, name: &str, helper: &str) -> Op {
        let callee = self.read_hidden(helper);
        let name: Vec<u16> = name.encode_utf16().collect();
        let key = self.emit(Op::ConstString(name.clone()));
        Op::FreeGet { name, callee, args: vec![key] }
    }

    /// Writes `value` there.
    fn write_free(&mut self, name: &str, value: Reg) {
        let callee = self.read_hidden(if self.meta.sloppy { "%sloppy_global_set" } else { "%global_set" });
        let name: Vec<u16> = name.encode_utf16().collect();
        let key = self.emit(Op::ConstString(name.clone()));
        self.emit(Op::FreeSet { name, callee, args: vec![key, value] });
    }

    /// The value of a name: a local, a module function, or `undefined`.
    fn read(&mut self, ident: &ast::Ident) -> Result<(Op, Type)> {
        Ok(if let Some(binding) = self.binding(ident.sym.as_str()) {
            match binding.typed {
                // A name on `globalThis` is read from there, so replacing
                // `globalThis.Date` (mock timers) replaces `Date`.
                _ if binding.global && self.live_global(ident.sym.as_str()) => {
                    return self.read_live_global(ident.sym.as_str());
                }
                _ if binding.global => {
                    self.name_global(binding.slot, ident.sym.as_str());
                    (Op::GlobalGet(binding.slot), Type::Value)
                }
                Some(ty) => (Op::TypedGet(binding.slot, ty), ty),
                None => (Op::LocalGet(binding.slot), Type::Value),
            }
        } else if let Some(Callee::Local(function)) =
            self.context.symbols.get(ident.sym.as_str())
        {
            (
                Op::Closure {
                    function: function.clone(),
                    captures: vec![],
                },
                Type::Value,
            )
        } else if let Some(Callee::Host { .. }) = self.context.symbols.get(ident.sym.as_str())
            && let Some(global) = self.context.global(&format!("%host_value:{}", ident.sym))
        {
            (Op::GlobalGet(global.slot), Type::Value)
        } else if ident.sym == "undefined"
            && !self.context.symbols.contains_key("undefined")
        {
            (Op::Undefined, Type::Value)
        } else if ident.sym.starts_with('%') {
            (self.compiler_bug(&ident.sym), Type::Value)
        } else {
            // Nothing declares it: the global object's property (`globalThis.x = 1`
            // then `x`), else a `ReferenceError` if this runs, as in JavaScript.
            if self.context.global("%global_get").is_some() && !self.context.source.host {
                return Ok((self.read_free(&ident.sym, "%global_get"), Type::Value));
            }
            let name = self.emit(Op::ConstString(ident.sym.encode_utf16().collect()));
            // A built-in module, which a `vm` context may be running.
            if self.context.global("%main_global_get").is_some() {
                let helper = self.read_hidden("%main_global_get");
                return Ok((
                    Op::CallValue {
                        callee: helper,
                        args: vec![name],
                    },
                    Type::Value,
                ));
            }
            let op = Op::Native {
                name: "notDefined".into(),
                args: vec![name],
            };
            (op, Type::Value)
        })
    }

    /// Code that ends the program when it runs: `name`, which only the compiler writes, has no
    /// binding here, so two of its passes disagree about this function. The report points at the
    /// function, and says what they disagree about where that is known.
    fn compiler_bug(&mut self, name: &str) -> Op {
        let source = self.context.source;
        // Only a sloppy function's `arguments` reads its callee (see `desugar`): it was found to
        // be strict when the file was read.
        let message = if name == "%callee" && self.meta.sloppy {
            let directive = source.directive.and_then(|span| source.locate(span));
            let place = directive.map(|at| format!(": the \"use strict\" on line {} was not applied to it", at.line));
            format!("this function is strict code, but was compiled as sloppy code{}", place.unwrap_or_default())
        } else {
            format!("the compiler's own name `{name}` has no binding in this function")
        };
        if let Some(at) = self.meta.source.and_then(|span| source.locate(span)) {
            self.loc = at;
        }
        let message = self.emit(Op::ConstString(format!("internal compiler error: {message}").encode_utf16().collect()));
        Op::Native { name: "compilerBug".into(), args: vec![message] }
    }

    /// Whether `name` resolves to nothing: no binding, no module function.
    fn undeclared(&self, name: &str) -> bool {
        self.binding(name).is_none()
            && !self.context.symbols.contains_key(name)
            && name != "undefined"
    }

    /// Code that throws when it runs: native `native` with `name` as its argument.
    fn fail_at_runtime(&mut self, native: &str, name: &str) {
        let name = self.emit(Op::ConstString(name.encode_utf16().collect()));
        self.emit(Op::Native {
            name: native.into(),
            args: vec![name],
        });
    }

    /// `left op right` once both are evaluated. Comparisons that JavaScript defines by
    /// swapping operands (`>`, `>=`) swap them here; `!=` and `!==` negate.
    fn binary(
        &mut self,
        op: ast::BinaryOp,
        left: ExprValue,
        right: ExprValue,
        node: &impl Spanned,
    ) -> Result<(Op, Type)> {
        use ast::BinaryOp::*;
        // The right operand may have started a resume block (a local write in the
        // generic copy), which made every live value, the left one too, a Value.
        let left = self.refreshed(left);
        let (a, b) = (left.reg, right.reg);
        let both = |ty| left.ty == ty && right.ty == ty;
        let numeric = both(Type::Number);
        let same = numeric || both(Type::String) || both(Type::Boolean);
        // A number unless both could be BigInts (see `vela_ir::arithmetic`).
        let arithmetic = vela_ir::arithmetic(left.ty, right.ty);
        Ok(match op {
            Add if numeric => (Op::NumberAdd(a, b), Type::Number),
            Add if both(Type::String) => (Op::StringAdd(a, b), Type::String),
            Add if left.ty == Type::String || right.ty == Type::String => {
                (Op::JsAdd(a, b), Type::String)
            }
            Add => (Op::JsAdd(a, b), Type::Value),
            Sub if numeric => (Op::NumberSub(a, b), Type::Number),
            Sub => (Op::JsSub(a, b), arithmetic),
            Mul if numeric => (Op::NumberMul(a, b), Type::Number),
            Mul => (Op::JsMul(a, b), arithmetic),
            Div if numeric => (Op::NumberDiv(a, b), Type::Number),
            Div => (Op::JsDiv(a, b), arithmetic),
            Mod if numeric => (Op::NumberRem(a, b), Type::Number),
            Mod => (Op::JsRem(a, b), arithmetic),
            Lt if numeric => (Op::NumberLess(a, b), Type::Boolean),
            Lt => (Op::JsLess(a, b), Type::Boolean),
            Gt if numeric => (Op::NumberLess(b, a), Type::Boolean),
            Gt => (Op::JsGreater(a, b), Type::Boolean),
            LtEq if numeric => (Op::NumberLessEq(a, b), Type::Boolean),
            LtEq => (Op::JsLessEq(a, b), Type::Boolean),
            GtEq if numeric => (Op::NumberLessEq(b, a), Type::Boolean),
            GtEq => (Op::JsGreaterEq(a, b), Type::Boolean),
            EqEqEq => (Op::StrictEq(a, b), Type::Boolean),
            // Of one type, such as `typeof x == "object"`: nothing converts.
            EqEq if same => (Op::StrictEq(a, b), Type::Boolean),
            NotEq if same => (Op::Not(self.emit(Op::StrictEq(a, b))), Type::Boolean),
            EqEq => (Op::LooseEq(a, b), Type::Boolean),
            NotEqEq => (Op::Not(self.emit(Op::StrictEq(a, b))), Type::Boolean),
            NotEq => (Op::Not(self.emit(Op::LooseEq(a, b))), Type::Boolean),
            Exp => (Op::JsNumeric(NumericOp::Pow, a, b), arithmetic),
            BitAnd => (Op::JsNumeric(NumericOp::BitAnd, a, b), arithmetic),
            BitOr => (Op::JsNumeric(NumericOp::BitOr, a, b), arithmetic),
            BitXor => (Op::JsNumeric(NumericOp::BitXor, a, b), arithmetic),
            LShift => (Op::JsNumeric(NumericOp::Shl, a, b), arithmetic),
            RShift => (Op::JsNumeric(NumericOp::Shr, a, b), arithmetic),
            ZeroFillRShift => (Op::JsNumeric(NumericOp::UShr, a, b), arithmetic),
            In => (Op::HasProp(a, b), Type::Boolean),
            InstanceOf => (Op::InstanceOf(a, b), Type::Boolean),
            _ => return Err(self.error(node, "unsupported binary operator")),
        })
    }

    /// `a && b`, `a || b` and `a ?? b`: `b` is evaluated only when it decides the result.
    fn logical(&mut self, binary: &ast::BinExpr, inferred: Option<String>) -> Result<ExprValue> {
        if binary.op != ast::BinaryOp::NullishCoalescing && is_boolean(&binary.left) {
            return self.either(binary, inferred);
        }
        self.inferred_name = inferred.clone();
        let kept = self.live.len();
        if binary.op == ast::BinaryOp::NullishCoalescing
            && let ast::Expr::OptChain(chain) = binary.left.unwrap_parens()
        {
            let mut right = Way { block: self.block(), live: self.live.clone() };
            let left = self.chain_or(chain, &mut right)?;
            self.unless_nullish(left.reg, &mut right);
            let join = self.block();
            let mut arms = vec![self.arm_end(kept, left, join)];
            self.follow(right);
            self.inferred_name = inferred;
            let right = self.expr(&binary.right)?;
            arms.push(self.arm_end(kept, right, join));
            return Ok(self.join(join, &arms));
        }
        let left = self.expr(&binary.left)?;
        // What the left side worked with is not needed on the right.
        self.live.truncate(kept);
        self.short_circuit(binary.op, left, |this| {
            this.inferred_name = inferred;
            this.expr(&binary.right)
        })
    }

    /// `a && b` or `a || b` where `a` is `true` or `false`: `a ? b : false`, `a ? true : b`. The
    /// tests in `a` are then jumps, and the boolean it decides is a constant.
    fn either(&mut self, binary: &ast::BinExpr, inferred: Option<String>) -> Result<ExprValue> {
        let and = binary.op == ast::BinaryOp::LogicalAnd;
        let (yes, no, join) = (self.block(), self.block(), self.block());
        let mut arms = Vec::new();
        for (way, truth) in self.branch_on(&binary.left, yes, no)?.into_iter().zip([true, false]) {
            let kept = way.live.len();
            self.follow(way);
            let value = if truth == and {
                self.inferred_name = inferred.clone();
                self.expr(&binary.right)?
            } else {
                self.value(Op::ConstBoolean(truth), Type::Boolean)
            };
            arms.push(self.arm_end(kept, value, join));
        }
        Ok(self.join(join, &arms))
    }

    /// `x &&= y`, `x ||= y` and `x ??= y`: assigns only when `x && y` (and so on) would
    /// evaluate `y`.
    fn logical_assignment(&mut self, assignment: &ast::AssignExpr, inferred: Option<String>) -> Result<ExprValue> {
        let op = match assignment.op {
            ast::AssignOp::AndAssign => ast::BinaryOp::LogicalAnd,
            ast::AssignOp::OrAssign => ast::BinaryOp::LogicalOr,
            _ => ast::BinaryOp::NullishCoalescing,
        };
        let next_inferred = match &assignment.left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
                self.member_inferred(inferred, member)
            }
            _ => None,
        };
        let place = self.place(&assignment.left, assignment)?;
        let current = self.load(&place)?;
        self.short_circuit(op, current, |this| {
            this.inferred_name = next_inferred;
            this.name_assigned(assignment);
            let value = this.expr(&assignment.right)?;
            Ok(this.assign(&place, value))
        })
    }

    /// Branches on `left` for `op` (`&&`, `||` or `??`): `right` lowers the other operand
    /// on the path that needs it, and the result is whichever was taken.
    fn short_circuit(
        &mut self,
        op: ast::BinaryOp,
        left: ExprValue,
        right: impl FnOnce(&mut Self) -> Result<ExprValue>,
    ) -> Result<ExprValue> {
        let decide = match op {
            ast::BinaryOp::NullishCoalescing => {
                // `== null` holds for exactly `null` and `undefined`.
                let null = self.emit(Op::Null);
                self.emit(Op::LooseEq(left.reg, null))
            }
            _ if left.ty == Type::Boolean => left.reg,
            _ => self.emit(Op::Truthy(left.reg)),
        };
        // `&&` and `??` evaluate the right side when the test holds, `||` when it fails.
        self.left_or_right(decide, op != ast::BinaryOp::LogicalOr, left, right)
    }

    /// `left`, or what `right` lowers when `decide` is `right_on_true`.
    fn left_or_right(
        &mut self,
        decide: Reg,
        right_on_true: bool,
        left: ExprValue,
        right: impl FnOnce(&mut Self) -> Result<ExprValue>,
    ) -> Result<ExprValue> {
        let start = self.live.clone();
        let right_block = self.block();
        let join = self.block();
        let pass: Vec<Reg> = start.iter().map(|&(reg, _)| reg).collect();
        let to_right = Target {
            block: right_block,
            args: pass.clone(),
        };
        let mut skip = pass;
        skip.push(left.reg);
        let to_join = Target {
            block: join,
            args: skip,
        };
        let (on_true, on_false) = if right_on_true {
            (to_right, to_join)
        } else {
            (to_join, to_right)
        };
        self.seal(Terminator::Branch {
            condition: decide,
            on_true,
            on_false,
        });
        self.open_with(right_block, start.clone());
        let right = right(self)?;
        let mut arms = vec![(start, left)];
        arms.push(self.arm_end(arms[0].0.len(), right, join));
        Ok(self.join(join, &arms))
    }

    /// `test ? consequent : alternate`.
    fn conditional(&mut self, conditional: &ast::CondExpr, inferred: Option<String>) -> Result<ExprValue> {
        if let Some(plain) = self.known_record(&conditional.test) {
            return self.expr(if plain { &conditional.cons } else { &conditional.alt });
        }
        let (yes, no, join) = (self.block(), self.block(), self.block());
        let ways = self.branch_on(&conditional.test, yes, no)?;
        let mut arms = Vec::new();
        for (way, arm) in ways.into_iter().zip([&conditional.cons, &conditional.alt]) {
            let kept = way.live.len();
            self.follow(way);
            self.inferred_name = inferred.clone();
            let value = self.expr(arm)?;
            arms.push(self.arm_end(kept, value, join));
        }
        Ok(self.join(join, &arms))
    }

    /// Ends one arm of a conditional expression with a jump to `join`, passing the values
    /// live at the branch and the arm's result. Returns what the arm passes, with types.
    fn arm_end(
        &mut self,
        kept: usize,
        value: ExprValue,
        join: BlockId,
    ) -> (Vec<(Reg, Type)>, ExprValue) {
        let passed = self.live[..kept].to_vec();
        let mut args: Vec<Reg> = passed.iter().map(|&(reg, _)| reg).collect();
        args.push(value.reg);
        self.seal(Terminator::Jump(Target { block: join, args }));
        (passed, value)
    }

    /// Opens `join` after the arms of a conditional expression. Each parameter takes the
    /// type every arm agrees on, `value` otherwise.
    fn join(&mut self, join: BlockId, arms: &[(Vec<(Reg, Type)>, ExprValue)]) -> ExprValue {
        fn agree(mut types: impl Iterator<Item = Type>) -> Type {
            let first = types.next().expect("an arm");
            if types.all(|ty| ty == first) {
                first
            } else {
                Type::Value
            }
        }
        let (first, _) = &arms[0];
        let mut params: Vec<(Reg, Type)> = (0..first.len())
            .map(|i| {
                let ty = agree(arms.iter().map(|(passed, _)| passed[i].1));
                (first[i].0, ty)
            })
            .collect();
        let result = ExprValue {
            reg: self.reg(),
            ty: agree(arms.iter().map(|(_, value)| value.ty)),
        };
        params.push((result.reg, result.ty));
        self.open_with(join, params.clone());
        self.live = params;
        result
    }

    /// `tag``a${x}b``: `tag(strings, x)`, `strings` the site's template object (see
    /// the prelude's `templateObject`); a member tag (`o.f````) is called on `o`.
    fn tagged_template(&mut self, tagged: &ast::TaggedTpl) -> Result<ExprValue> {
        let tag = tagged.tag.unwrap_parens();
        let chain = self.grouped_chain(tag)?;
        let (callee, this) = match tag {
            _ if let Some(chain) = chain => chain,
            ast::Expr::Member(member) if !matches!(member.prop, ast::MemberProp::PrivateName(_)) => {
                let object = self.expr(&member.obj)?.reg;
                let place = self.place_on(object, &member.prop)?;
                let outer = self.loc;
                self.loc = self.context.source.position(tag).unwrap_or(outer);
                let method = self.load(&place)?.reg;
                self.loc = outer;
                (method, object)
            }
            ast::Expr::Member(member) => {
                let object = self.expr(&member.obj)?.reg;
                let ast::MemberProp::PrivateName(name) = &member.prop else {
                    unreachable!("matched above")
                };
                let key = self.private_key(name)?;
                let place = Place::Private(object, key);
                (self.load(&place)?.reg, object)
            }
            ast::Expr::SuperProp(member) => {
                let method = self.super_get(member)?;
                (method, self.this_value())
            }
            tag => {
                let callee = self.expr(tag)?.reg;
                (callee, self.value(Op::Undefined, Type::Value).reg)
            }
        };
        let site = format!("{}:{}:{}", self.context.source.name, self.context.source.mark, tagged.tpl.span.lo.0.saturating_sub(self.context.source.file.start.0));
        // The tag and receiver must survive the cache miss and any suspension
        // in a substitution. A super receiver may not yet be in the live set.
        for reg in [callee, this] {
            if !self.live.iter().any(|&(live, _)| live == reg) {
                self.live.push((reg, Type::Value));
            }
        }
        let site = self.value(Op::ConstString(units(&site)), Type::String).reg;
        let lookup = self.read_hidden("%known_template");
        let strings = self.emit(Op::CallValue { callee: lookup, args: vec![site] });
        let (make, join) = (self.block(), self.block());
        let mut pass: Vec<_> = self.live.iter().map(|&(reg, _)| reg).collect();
        let missing = Target { block: make, args: pass.clone() };
        pass.push(strings);
        let found = self.emit(Op::Truthy(strings));
        self.seal(Terminator::Branch {
            condition: found,
            on_true: Target { block: join, args: pass },
            on_false: missing,
        });
        self.open_with(make, self.live.clone());
        let mut args = vec![site];
        for element in &tagged.tpl.quasis {
            let cooked = match template_text(element) {
                Some(cooked) => self.emit(Op::ConstString(cooked)),
                None => self.emit(Op::Undefined),
            };
            args.push(cooked);
            let raw = self.emit(Op::ConstString(units(&line_feeds(&element.raw))));
            args.push(raw);
        }
        let helper = self.read_hidden("%template_object");
        let made = self.emit(Op::CallValue { callee: helper, args });
        let mut pass: Vec<_> = self.live.iter().map(|&(reg, _)| reg).collect();
        pass.push(made);
        self.seal(Terminator::Jump(Target { block: join, args: pass }));
        self.live.push((strings, Type::Value));
        self.open_with(join, self.live.clone());
        let mut values = vec![strings];
        for expression in &tagged.tpl.exprs {
            values.push(self.expr(expression)?.reg);
        }
        // V8 calls the tag where the template starts.
        let outer = self.loc;
        self.loc = self.context.source.locate(tagged.tpl.span).unwrap_or(outer);
        let result = self.value(Op::CallThis { callee, this, args: values }, Type::Value);
        self.loc = outer;
        Ok(result)
    }

    /// An untagged template literal: the strings and the values converted to strings,
    /// concatenated left to right.
    fn template(&mut self, template: &ast::Tpl) -> Result<ExprValue> {
        let text = |this: &Self, element: &ast::TplElement| -> Result<Vec<u16>> {
            template_text(element).ok_or_else(|| this.error(element, "invalid escape in a template literal"))
        };
        let first = text(self, &template.quasis[0])?;
        let mut parts = Vec::with_capacity(template.exprs.len() * 2 + 1);
        if !first.is_empty() {
            parts.push(self.value(Op::ConstString(first), Type::String));
        }
        for (expression, element) in template.exprs.iter().zip(&template.quasis[1..]) {
            let mut value = self.expr(expression)?;
            // ToString, not an addition's ToPrimitive: an object gets the hint "string".
            // (Without the prelude, nothing in the file can change an object's hint.)
            if value.ty == Type::Value && self.context.global("%template_part").is_some() {
                let outer = self.loc;
                self.loc = self.context.source.position(expression).unwrap_or(outer);
                // The call reads it in a block of its own.
                if !self.live.iter().any(|&(reg, _)| reg == value.reg) {
                    self.live.push((value.reg, value.ty));
                }
                let plain = self.emit(Op::PlainPart(value.reg));
                value = self.left_or_right(plain, false, value, |this| {
                    let helper = this.read_hidden("%template_part");
                    let op = Op::CallValue {
                        callee: helper,
                        args: vec![value.reg],
                    };
                    Ok(this.value(op, Type::Value))
                })?;
                self.loc = outer;
            }
            parts.push(value);
            let units = text(self, element)?;
            if !units.is_empty() {
                parts.push(self.value(Op::ConstString(units), Type::String));
            }
        }
        // All primitives by now, so joining them at once shows nothing.
        if parts.len() > 2 && self.context.global("%template_part").is_some() {
            let args = parts.iter().map(|part| part.reg).collect();
            return Ok(self.value(Op::Native { name: "concat".into(), args }, Type::String));
        }
        let mut parts = parts.into_iter();
        let mut result = match parts.next() {
            Some(first) if first.ty == Type::String => first,
            first => {
                let empty = self.value(Op::ConstString(vec![]), Type::String);
                let Some(first) = first else {
                    return Ok(empty);
                };
                let first = self.refreshed(first);
                let (op, ty) = self.binary(ast::BinaryOp::Add, empty, first, template)?;
                self.value(op, ty)
            }
        };
        for part in parts {
            let part = self.refreshed(part);
            let (op, ty) = self.binary(ast::BinaryOp::Add, result, part, template)?;
            result = self.value(op, ty);
        }
        Ok(result)
    }

    /// `left + right` where that is a longer text, joined at once: `a + b + c` from the first
    /// string on, and `a + (b + "c")`. `None`, with nothing done, for other expressions.
    fn addition(&mut self, binary: &ast::BinExpr) -> Result<Option<ExprValue>> {
        if binary.op != ast::BinaryOp::Add || self.context.global("%template_part").is_none() {
            return Ok(None);
        }
        let spine = text_sum(binary);
        if spine.len() > 1 {
            return Ok(Some(match self.sum(&spine, false)? {
                Sum::Text(parts) => self.joined(parts),
                Sum::Value(value) => value,
            }));
        }
        let ast::Expr::Bin(right) = binary.right.unwrap_parens() else { return Ok(None) };
        let spine = text_sum(right);
        if spine.is_empty() {
            return Ok(None);
        }
        let left = self.expr(&binary.left)?;
        let loc = self.context.source.operator_after(binary.left.span());
        self.add_sum(left, &spine, loc, binary).map(Some)
    }

    /// `left + sum`, at `loc`.
    fn add_sum(&mut self, left: ExprValue, sum: &[&ast::BinExpr], loc: Option<Loc>, node: &impl Spanned) -> Result<ExprValue> {
        let sum = self.sum(sum, true)?;
        self.loc = loc.unwrap_or(self.loc);
        let left = self.refreshed(left);
        match sum {
            Sum::Text(mut parts) => {
                let left = self.text_part(left, node)?;
                parts.insert(0, left);
                Ok(self.joined(parts))
            }
            Sum::Value(right) => {
                let (op, ty) = self.binary(ast::BinaryOp::Add, left, right, node)?;
                Ok(self.value(op, ty))
            }
        }
    }

    /// The parts of `a + b + ...`, a [text_sum]. Each is made a primitive before the next is
    /// evaluated, so joining them later shows nothing. `apart`: also when there are two.
    fn sum(&mut self, spine: &[&ast::BinExpr], apart: bool) -> Result<Sum> {
        let mut sum = self.expr(&spine[spine.len() - 1].left)?;
        let mut parts: Vec<Reg> = Vec::new();
        for (at, &node) in spine.iter().enumerate().rev() {
            let right = self.expr(&node.right)?;
            let outer = self.loc;
            self.loc = self.context.source.operator_after(node.left.span()).unwrap_or(outer);
            if parts.is_empty() {
                sum = self.refreshed(sum);
                if (at == 0 && !apart) || (sum.ty != Type::String && right.ty != Type::String) {
                    let (op, ty) = self.binary(ast::BinaryOp::Add, sum, right, node)?;
                    sum = self.value(op, ty);
                    self.loc = outer;
                    continue;
                }
                parts.push(self.text_part(sum, node)?);
            }
            parts.push(self.text_part(right, node)?);
            self.loc = outer;
        }
        Ok(if parts.is_empty() { Sum::Value(sum) } else { Sum::Text(parts) })
    }

    fn joined(&mut self, parts: Vec<Reg>) -> ExprValue {
        self.value(Op::Native { name: "concat".into(), args: parts }, Type::String)
    }

    /// `value` as a part of a longer string: `"" + value`, unless it is a primitive already.
    fn text_part(&mut self, value: ExprValue, node: &impl Spanned) -> Result<Reg> {
        if value.ty != Type::Value {
            return Ok(value.reg);
        }
        let empty = self.value(Op::ConstString(vec![]), Type::String);
        let (op, ty) = self.binary(ast::BinaryOp::Add, empty, value, node)?;
        Ok(self.value(op, ty).reg)
    }

    /// `x op= y` on a local.
    fn compound_assignment(&mut self, assignment: &ast::AssignExpr, inferred: Option<String>) -> Result<ExprValue> {
        use ast::AssignOp::*;
        let op = match assignment.op {
            AddAssign => ast::BinaryOp::Add,
            SubAssign => ast::BinaryOp::Sub,
            MulAssign => ast::BinaryOp::Mul,
            DivAssign => ast::BinaryOp::Div,
            ModAssign => ast::BinaryOp::Mod,
            ExpAssign => ast::BinaryOp::Exp,
            BitAndAssign => ast::BinaryOp::BitAnd,
            BitOrAssign => ast::BinaryOp::BitOr,
            BitXorAssign => ast::BinaryOp::BitXor,
            LShiftAssign => ast::BinaryOp::LShift,
            RShiftAssign => ast::BinaryOp::RShift,
            ZeroFillRShiftAssign => ast::BinaryOp::ZeroFillRShift,
            AndAssign | OrAssign | NullishAssign => {
                return self.logical_assignment(assignment, inferred);
            }
            Assign => unreachable!("plain assignment is lowered by `expr`"),
        };
        let place = self.place(&assignment.left, assignment)?;
        let outer = self.loc;
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) = &assignment.left {
            self.loc = self.context.source.locate(member.prop.span()).unwrap_or(outer);
        }
        let current = self.load(&place)?;
        self.loc = outer;
        // Where V8 places it: at the right operand's position.
        let at = self.context.source.position(&assignment.right);
        let sum = match assignment.right.unwrap_parens() {
            ast::Expr::Bin(right) if op == ast::BinaryOp::Add && self.context.global("%template_part").is_some() => text_sum(right),
            _ => vec![],
        };
        let value = if sum.is_empty() {
            let right = self.expr(&assignment.right)?;
            self.loc = at.unwrap_or(outer);
            let (op, ty) = self.binary(op, current, right, assignment)?;
            self.value(op, ty)
        } else {
            self.add_sum(current, &sum, at, assignment)?
        };
        self.loc = self.context.source.operator_after(assignment.left.span()).unwrap_or(outer);
        Ok(self.assign(&place, value))
    }

    /// `x++`, `x--`, `++x` and `--x` on a local or a property. The old value is converted
    /// to a number first; postfix returns that number.
    fn update(&mut self, update: &ast::UpdateExpr) -> Result<ExprValue> {
        let place = match update.arg.unwrap_parens() {
            ast::Expr::Ident(name) => Place::Local(name.clone()),
            ast::Expr::Member(member) => self.member_place(member)?,
            ast::Expr::SuperProp(member) => self.super_place(member)?,
            _ => return Err(self.error(update, "unsupported increment target")),
        };
        let outer = self.loc;
        self.loc = self.context.source.position(&update.arg).unwrap_or(outer);
        // Read without a live value, so a typed number costs no conversion: each copy
        // then pushes exactly one value for the old number, whatever its type.
        let (old, ty) = match &place {
            Place::Super { .. } => (self.load(&place)?.reg, Type::Value),
            _ => {
                let (read, ty) = match &place {
                    Place::Local(name) => {
                        self.loc = self.first_place(name).unwrap_or(self.loc);
                        self.read(name)?
                    }
                    Place::Prop(object, name) => (Op::GetProp(*object, name.clone()), Type::Value),
                    Place::Index(object, key) => (Op::GetIndex(*object, *key), Type::Value),
                    Place::Private(object, key) => (
                        Op::Native {
                            name: "privateGet".into(),
                            args: vec![*object, *key],
                        },
                        Type::Value,
                    ),
                    Place::Super { .. } => unreachable!("matched above"),
                };
                (self.emit(read), ty)
            }
        };
        self.loc = outer;
        // A number steps by 1; anything else by 1 of its numeric type (`1n` for a BigInt).
        let (old, new) = if ty == Type::Number {
            self.live.push((old, Type::Number));
            let one = self.emit(Op::ConstNumber(1.0));
            let op = match update.op {
                ast::UpdateOp::PlusPlus => Op::NumberAdd(old, one),
                ast::UpdateOp::MinusMinus => Op::NumberSub(old, one),
            };
            (ExprValue { reg: old, ty: Type::Number }, self.value(op, Type::Number))
        } else {
            let old = self.emit(Op::JsUnary(UnaryOp::ToNumeric, old));
            self.live.push((old, Type::Value));
            let op = match update.op {
                ast::UpdateOp::PlusPlus => UnaryOp::Inc,
                ast::UpdateOp::MinusMinus => UnaryOp::Dec,
            };
            (ExprValue { reg: old, ty: Type::Value }, self.value(Op::JsUnary(op, old), Type::Value))
        };
        if !update.prefix {
            self.loc = self.context.source.operator_after(update.arg.span()).unwrap_or(outer);
        }
        let stored = self.assign(&place, new);
        Ok(if update.prefix { stored } else { old })
    }

    /// Where an assignment writes. A property's object (and computed key) is evaluated
    /// here, before the right-hand side, as JavaScript does.
    fn place(&mut self, left: &ast::AssignTarget, node: &impl Spanned) -> Result<Place> {
        match left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => {
                Ok(Place::Local(name.id.clone()))
            }
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
                self.member_place(member)
            }
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::SuperProp(member)) => {
                self.super_place(member)
            }
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(paren)) => {
                match paren.expr.unwrap_parens() {
                    ast::Expr::Ident(name) => Ok(Place::Local(name.clone())),
                    ast::Expr::Member(member) => self.member_place(member),
                    ast::Expr::SuperProp(member) => self.super_place(member),
                    _ => Err(self.error(node, "unsupported assignment target")),
                }
            }
            ast::AssignTarget::Pat(_) => Err(self.error(node, "destructuring is unsupported")),
            _ => Err(self.error(node, "unsupported assignment target")),
        }
    }

    /// The name of `object.name` or `object["name"]`; `None` for a computed key.
    fn property_name(member: &ast::MemberExpr) -> Option<Vec<u16>> {
        match &member.prop {
            ast::MemberProp::Ident(name) => Some(name.sym.encode_utf16().collect()),
            ast::MemberProp::Computed(computed) => match &*computed.expr {
                ast::Expr::Lit(ast::Lit::Str(name)) => {
                    Some(name.value.as_wtf8().to_ill_formed_utf16().collect())
                }
                _ => None,
            },
            ast::MemberProp::PrivateName(_) => None,
        }
    }

    /// Whether evaluating `args` runs no code that could tell when a method was read:
    /// JavaScript reads `o.m` before the arguments, and a method call reads it after them.
    /// The prelude calls no method that could change.
    fn calm(&self, args: &[ast::ExprOrSpread]) -> bool {
        self.context.prelude || args.iter().all(|arg| arg.spread.is_none() && self.quiet(&arg.expr))
    }

    /// Whether `expression` calls nothing, not even a getter or a `valueOf`.
    fn quiet(&self, expression: &ast::Expr) -> bool {
        use ast::{BinaryOp, UnaryOp};
        match expression {
            ast::Expr::Lit(_) | ast::Expr::This(_) | ast::Expr::Arrow(_) | ast::Expr::Fn(_) => true,
            // A name nothing declares may be a getter of the global object.
            ast::Expr::Ident(name) => {
                name.sym == "undefined"
                    || self.binding(name.sym.as_str()).is_some()
                    || self.context.symbols.contains_key(name.sym.as_str())
            }
            ast::Expr::Paren(inner) => self.quiet(&inner.expr),
            ast::Expr::Array(array) => array.elems.iter().flatten().all(|item| item.spread.is_none() && self.quiet(&item.expr)),
            ast::Expr::Object(object) => object.props.iter().all(|property| match property {
                ast::PropOrSpread::Prop(property) => match &**property {
                    ast::Prop::Shorthand(name) => self.quiet(&ast::Expr::Ident(name.clone())),
                    ast::Prop::KeyValue(pair) => !pair.key.is_computed() && self.quiet(&pair.value),
                    _ => false,
                },
                ast::PropOrSpread::Spread(_) => false,
            }),
            ast::Expr::Unary(unary) => match unary.op {
                UnaryOp::Bang | UnaryOp::TypeOf | UnaryOp::Void => self.quiet(&unary.arg),
                UnaryOp::Minus | UnaryOp::Plus | UnaryOp::Tilde => self.primitive(&unary.arg),
                _ => false,
            },
            ast::Expr::Bin(binary) => match binary.op {
                BinaryOp::EqEqEq | BinaryOp::NotEqEq | BinaryOp::LogicalAnd | BinaryOp::LogicalOr | BinaryOp::NullishCoalescing => {
                    self.quiet(&binary.left) && self.quiet(&binary.right)
                }
                BinaryOp::In | BinaryOp::InstanceOf => false,
                _ => self.primitive(&binary.left) && self.primitive(&binary.right),
            },
            _ => false,
        }
    }

    /// Whether `expression` is quiet and proven to be a primitive, which converts by itself.
    fn primitive(&self, expression: &ast::Expr) -> bool {
        match expression {
            // Not a BigInt: mixed with a number it throws.
            ast::Expr::Lit(literal) => !matches!(literal, ast::Lit::Regex(_) | ast::Lit::BigInt(_)),
            ast::Expr::Ident(name) => self
                .binding(name.sym.as_str())
                .is_some_and(|binding| matches!(binding.typed, Some(Type::Number | Type::String | Type::Boolean))),
            ast::Expr::Paren(inner) => self.primitive(&inner.expr),
            ast::Expr::Bin(binary) => {
                !matches!(binary.op, ast::BinaryOp::LogicalAnd | ast::BinaryOp::LogicalOr | ast::BinaryOp::NullishCoalescing)
                    && self.quiet(expression)
            }
            ast::Expr::Unary(unary) => unary.op != ast::UnaryOp::Void && self.quiet(expression),
            _ => false,
        }
    }

    fn arguments(&mut self, args: &[ast::ExprOrSpread]) -> Result<Vec<Reg>> {
        let mut regs = Vec::with_capacity(args.len());
        for arg in args {
            if arg.spread.is_some() {
                return Err(self.error(arg, "spread arguments are unsupported"));
            }
            regs.push(self.expr(&arg.expr)?.reg);
        }
        Ok(regs)
    }

    /// A property name as written: a name, or a value the VM converts (numbers, computed).
    fn key(&mut self, key: &ast::PropName) -> Result<Key> {
        Ok(match key {
            ast::PropName::Ident(name) => Key::Name(name.sym.encode_utf16().collect()),
            ast::PropName::Str(name) => {
                Key::Name(name.value.as_wtf8().to_ill_formed_utf16().collect())
            }
            ast::PropName::Num(n) => Key::Value(self.emit(Op::ConstNumber(n.value))),
            ast::PropName::Computed(computed) => Key::Value(self.property_key(&computed.expr)?),
            key => return Err(self.error(key, "unsupported property name")),
        })
    }

    /// A computed key, converted if it is an object: before what the property holds is
    /// evaluated, and once.
    fn property_key(&mut self, key: &ast::Expr) -> Result<Reg> {
        let ExprValue { reg, ty } = self.expr(key)?;
        // The prelude knows its keys.
        Ok(if self.context.prelude || matches!(ty, Type::String | Type::Number) {
            reg
        } else {
            self.value(Op::Native { name: "propertyKey".into(), args: vec![reg] }, Type::Value).reg
        })
    }

    /// Names `closure` after a computed `key` when the code runs (the prelude's
    /// `nameByKey`), with `prefix` ("get", "set" or ""); the key converted once.
    /// The next closure's name, for traces and its `name` alike.
    fn name_next(&mut self, name: Option<String>) {
        self.js_name_next.clone_from(&name);
        self.name_hint = name;
    }

    fn computed_name(&mut self, written: &ast::PropName, key: Key, closure: Reg, prefix: &str) -> Key {
        match (written, key) {
            (ast::PropName::Computed(_), Key::Value(key)) if static_key(written).is_none() => {
                Key::Value(self.name_by_key(closure, key, prefix))
            }
            (_, key) => key,
        }
    }

    fn name_by_key(&mut self, closure: Reg, key: Reg, prefix: &str) -> Reg {
        // The prelude names its own functions with `nameByKey` directly (hoisted).
        let helper = self.read_hidden(if self.context.prelude { "nameByKey" } else { "%name_by_key" });
        let prefix = self.emit(Op::ConstString(units(prefix)));
        self.emit(Op::CallValue {
            callee: helper,
            args: vec![closure, key, prefix],
        })
    }

    /// `object[key]` defined as a data property with attributes `flags` (writable 1,
    /// enumerable 2, configurable 4), as `Object.defineProperty` does.
    fn define_with(&mut self, object: Reg, key: Key, value: Reg, flags: u8) {
        if flags == 7
            && let Key::Name(name) = key
        {
            self.emit(Op::DefineProp(object, name, value));
            return;
        }
        let key = match key {
            Key::Name(name) => self.emit(Op::ConstString(name)),
            Key::Value(key) => key,
        };
        let flags = self.emit(Op::ConstNumber(f64::from(flags)));
        self.emit(Op::Native {
            name: "defineProperty".into(),
            args: vec![object, key, value, flags],
        });
    }

    /// The public `field` of a class defined on `object`. What goes wrong is where its value is
    /// written, or its key without one.
    fn define_field(&mut self, object: Reg, key: Key, value: Reg, field: &ast::ClassProp) {
        let source = &self.context.source;
        let at = match (&field.value, &field.key) {
            (Some(value), _) => source.position(value),
            (None, ast::PropName::Computed(key)) => source.position(&key.expr),
            (None, key) => source.locate(key.span()),
        };
        let outer = self.loc;
        self.loc = at.unwrap_or(outer);
        self.define_with(object, key, value, 7);
        self.loc = outer;
    }

    /// `object[key]` defined as an accessor: its getter or setter (the other one, if
    /// already there, stays), with attributes `flags` (enumerable 2, configurable 4).
    fn define_accessor(&mut self, object: Reg, key: Key, getter: Option<Reg>, setter: Option<Reg>, flags: u8) {
        let key = match key {
            Key::Name(name) => self.emit(Op::ConstString(name)),
            Key::Value(key) => key,
        };
        let which = u8::from(getter.is_some()) | (u8::from(setter.is_some()) << 1);
        let undefined = self.emit(Op::Undefined);
        let which = self.emit(Op::ConstNumber(f64::from(which)));
        let flags = self.emit(Op::ConstNumber(f64::from(flags)));
        self.emit(Op::Native {
            name: "defineAccessor".into(),
            args: vec![object, key, getter.unwrap_or(undefined), setter.unwrap_or(undefined), which, flags],
        });
    }

    /// `{ value, done: true }`, a generator's last.
    fn last_result(&mut self, value: Reg) -> Reg {
        self.emit(Op::Native { name: "lastResult".into(), args: vec![value] })
    }

    /// `return value`, from where the lowering is: through every `finally` on the way out.
    /// A generator's frame returns its last iterator result, `done` true.
    fn return_value(&mut self, reg: Reg) -> Result<()> {
        if self.tries.is_empty() {
            return self.finish_return(reg);
        }
        // What is on the way out runs first, and may split blocks: the value waits in a local.
        let slot = match self.tries.last() {
            Some(TryRegion { finally: Some(finally), close: None }) => {
                let slot = finally.value;
                self.emit(Op::LocalInit(slot, reg));
                slot
            }
            _ => self.hidden_local(reg),
        };
        self.leave(Exit::Return(self.derived_ctor.then_some(self.loc)), Some(slot))
    }

    /// Returns `reg`, with every `try` region left. An async function's promise resolves with
    /// it, and the frame returns it (to the caller, or to whoever resumed it, which ignores
    /// it); an async generator completes its request instead.
    fn finish_return(&mut self, reg: Reg) -> Result<()> {
        if let Some(promise) = self.async_promise {
            self.async_settle(AsyncOp::Resolve, promise, reg);
            return Ok(());
        }
        let reg = if self.derived_ctor { self.derived_result(reg)? } else { reg };
        let reg = if self.meta.generator { self.last_result(reg) } else { reg };
        self.seal(Terminator::Return(reg));
        Ok(())
    }

    /// What a derived constructor that returns `value` gives: an object, or else its `this`.
    /// Checked once the body is left: a `finally` may still call `super()`.
    fn derived_result(&mut self, value: Reg) -> Result<Reg> {
        let value = self.value(Op::Native { name: "derivedReturn".into(), args: vec![value] }, Type::Value);
        let result = self.short_circuit(ast::BinaryOp::NullishCoalescing, value, |this| {
            Ok(ExprValue { reg: this.this_value(), ty: Type::Value })
        })?;
        Ok(result.reg)
    }

    /// A generator function's callee, read first, for its generators' prototype.
    fn bind_callee(&mut self) {
        if !self.meta.generator && !self.meta.callee {
            return;
        }
        let value = self.emit(Op::Callee);
        let slot = self.hidden_binding("%callee");
        self.emit(Op::LocalInit(slot, value));
    }

    /// A generator function, after its parameters: makes the generator object and
    /// suspends, handing it to the caller. The body runs from the first `next()`.
    /// Called at the start marker, after the parameter prologue (plain defaults already
    /// ran in [Self::parameters]).
    fn start_generator(&mut self) -> Result<()> {
        if !self.meta.generator {
            return Ok(());
        }
        let callee = self.read_hidden("%callee");
        if !self.meta.is_async {
            let generator = self.emit(Op::Native {
                name: "newGenerator".into(),
                args: vec![callee],
            });
            self.emit(Op::Suspend(generator));
            return Ok(());
        }
        let proto = self.emit(Op::GetProp(callee, "prototype".encode_utf16().collect()));
        let helper = self.read_hidden("%new_async_generator");
        let generator = self.emit(Op::CallValue {
            callee: helper,
            args: vec![proto],
        });
        // An async generator: its object owns the task its `await`s resume, and its
        // body runs inside a `try` whose throws complete it (`asyncGeneratorFail`).
        // Its parameter prologue ran before, so those throws reach the caller.
        let slot = self.hidden_local(generator);
        self.emit(Op::Suspend(generator));
        self.open_async_body(slot);
        Ok(())
    }

    /// Whether the function is an async generator.
    fn async_generator(&self) -> bool {
        self.meta.generator && self.meta.is_async
    }

    /// An async function, after its parameters are bound and before their defaults run:
    /// makes its promise and opens the `try` around the rest, which rejects it.
    fn start_async(&mut self) {
        if !self.meta.is_async || self.meta.generator {
            return;
        }
        let promise = self.emit(Op::AsyncStep { step: AsyncOp::Start, args: vec![] });
        let slot = self.hidden_local(promise);
        self.open_async_body(slot);
    }

    /// Opens the `try` around an async body whose task's owner (the promise, or the
    /// async generator) is in local `slot`.
    fn open_async_body(&mut self, slot: u32) {
        self.async_promise = Some(slot);
        if self.name.ends_with(":@init") {
            let undefined = self.emit(Op::Undefined);
            self.completion_slot = Some(self.hidden_local(undefined));
        }
        let handler = self.block();
        self.async_handler = Some(handler);
        self.emit(Op::TryEnter(handler, false));
        self.tries.push(TryRegion {
            finally: None,
            close: None,
        });
    }

    /// Ends an async function's frame: `step` (`Resolve` or `Reject`) settles its promise
    /// with `value`, or an async generator's request, and the frame returns the promise.
    fn async_settle(&mut self, step: AsyncOp, promise: u32, value: Reg) {
        if self.async_generator() {
            let helper = self.read_hidden(if step == AsyncOp::Resolve { "%agen_complete" } else { "%agen_fail" });
            let promise = self.emit(Op::LocalGet(promise));
            self.emit(Op::CallValue {
                callee: helper,
                args: vec![promise, value],
            });
            self.seal(Terminator::Return(promise));
            return;
        }
        let promise = self.emit(Op::LocalGet(promise));
        self.emit(Op::AsyncStep { step, args: vec![promise, value] });
        self.seal(Terminator::Return(promise));
    }

    /// `await value`: subscribes the function to the value's promise, then suspends. The
    /// first suspension moves the frame to a task owned by the function's promise and
    /// returns that promise to the caller. Resumed with the fulfillment value (mode 0), or
    /// the rejection reason (mode 1), which it throws here.
    fn await_expr(&mut self, expression: &ast::AwaitExpr) -> Result<ExprValue> {
        let Some(slot) = self.async_promise else {
            return Err(self.error(expression, "await is only supported in async functions"));
        };
        let _ = slot;
        let value = self.expr(&expression.arg)?.reg;
        self.await_value(value)
    }

    /// `Await(value)` without its throw: suspends until `value` settles. The value it
    /// settled with, and how (0 fulfilled, 1 rejected), both in the open block.
    fn await_raw(&mut self, value: Reg) -> Result<(Reg, Reg)> {
        let Some(slot) = self.async_promise else {
            return Err(self.context.source.error(None, "await is only supported in async functions"));
        };
        let owner = self.emit(Op::LocalGet(slot));
        self.emit(Op::AsyncStep { step: AsyncOp::Await, args: vec![owner, value] });
        let sent = self.emit(Op::Suspend(owner));
        let mode = self.emit(Op::ResumeMode);
        Ok((sent, mode))
    }

    /// `Await(value)`: its fulfillment value, or its rejection reason thrown here.
    fn await_value(&mut self, value: Reg) -> Result<ExprValue> {
        let start = self.live.clone();
        let mut pass: Vec<Reg> = start.iter().map(|&(reg, _)| reg).collect();
        let (sent, mode) = self.await_raw(value)?;
        let zero = self.emit(Op::ConstNumber(0.0));
        let fulfilled = self.emit(Op::StrictEq(mode, zero));
        let next = self.block();
        let throw = self.block();
        pass.push(sent);
        self.seal(Terminator::Branch {
            condition: fulfilled,
            on_true: Target { block: next, args: pass },
            on_false: Target {
                block: throw,
                args: vec![sent],
            },
        });
        self.open_with(throw, vec![(sent, Type::Value)]);
        self.seal(Terminator::Throw(sent));
        let mut params = start.clone();
        params.push((sent, Type::Value));
        self.open_with(next, params);
        self.live = start;
        // Live like any value, so a later suspension in the statement carries it.
        self.live.push((sent, Type::Value));
        Ok(ExprValue {
            reg: sent,
            ty: Type::Value,
        })
    }

    /// A binding only the compiler names (`%callee`, a prelude helper), read.
    fn read_hidden(&mut self, name: &str) -> Reg {
        // The prelude has these under their own names (an `async` method of its own).
        let name = match HIDDEN_ALIASES.iter().find(|(alias, _)| *alias == name) {
            Some((_, own)) if self.context.prelude => own,
            _ => name,
        };
        let ident = ast::Ident::new_no_ctxt(name.into(), swc_common::DUMMY_SP);
        let (op, _) = self.read(&ident).expect("reading a name does not fail");
        self.emit(op)
    }

    /// Yields `value` from a sync generator. Resumed by `next`, the value is what it sent;
    /// by `throw`, it throws that here; by `return`, it returns that through every `finally`.
    fn yield_point(&mut self, value: Reg) -> Result<ExprValue> {
        let start = self.live.clone();
        let sent = self.emit(Op::Yield(value));
        let mode = self.emit(Op::ResumeMode);
        self.resumption(start, sent, mode)
    }

    /// After a suspension at a `yield` (the values live before it, `start`): `sent`
    /// as the expression's value in mode 0, thrown in mode 1, returned in mode 2.
    fn resumption(&mut self, start: Vec<(Reg, Type)>, sent: Reg, mode: Reg) -> Result<ExprValue> {
        let mut pass: Vec<Reg> = start.iter().map(|&(reg, _)| reg).collect();
        let zero = self.emit(Op::ConstNumber(0.0));
        let resumed = self.emit(Op::StrictEq(mode, zero));
        let next = self.block();
        let abrupt = self.block();
        pass.push(sent);
        self.seal(Terminator::Branch {
            condition: resumed,
            on_true: Target { block: next, args: pass },
            on_false: Target {
                block: abrupt,
                args: vec![sent, mode],
            },
        });
        self.open_with(abrupt, vec![(sent, Type::Value), (mode, Type::Value)]);
        let one = self.emit(Op::ConstNumber(1.0));
        let thrown = self.emit(Op::StrictEq(mode, one));
        let throw = self.block();
        let finish = self.block();
        self.seal(Terminator::Branch {
            condition: thrown,
            on_true: Target {
                block: throw,
                args: vec![sent],
            },
            on_false: Target {
                block: finish,
                args: vec![sent],
            },
        });
        self.open_with(throw, vec![(sent, Type::Value)]);
        self.seal(Terminator::Throw(sent));
        self.open_with(finish, vec![(sent, Type::Value)]);
        self.live.clear();
        self.return_value(sent)?;
        let mut params = start.clone();
        params.push((sent, Type::Value));
        self.open_with(next, params);
        self.live = start;
        // Live like any value, so a later suspension in the statement carries it.
        self.live.push((sent, Type::Value));
        Ok(ExprValue {
            reg: sent,
            ty: Type::Value,
        })
    }

    /// `yield value` and `yield* iterable`.
    fn yield_expr(&mut self, expression: &ast::YieldExpr) -> Result<ExprValue> {
        if expression.delegate {
            let iterable = match &expression.arg {
                Some(argument) => self.expr(argument)?.reg,
                None => self.emit(Op::Undefined),
            };
            self.loc = expression.arg.as_ref().and_then(|argument| self.last_place(argument)).unwrap_or(self.started);
            if self.async_generator() {
                return self.async_yield_star(iterable);
            }
            return self.yield_star(iterable);
        }
        let value = match &expression.arg {
            Some(argument) => self.expr(argument)?.reg,
            None => self.emit(Op::Undefined),
        };
        if self.async_generator() {
            // `AsyncGeneratorYield(? Await(value))`.
            let value = self.await_value(value)?.reg;
            self.live.pop();
            let start = self.live.clone();
            let (sent, mode) = self.async_yield(value)?;
            let sent = self.emit(Op::LocalGet(sent));
            let mode = self.emit(Op::LocalGet(mode));
            return self.resumption(start, sent, mode);
        }
        self.yield_point(value)
    }

    /// AsyncGeneratorYield(value): settles the request at the head of the queue with
    /// `{ value, done: false }` and suspends only if no more requests wait.
    /// Returns the locals of the sent value and mode (0, 1, 2) after awaiting
    /// a `return`'s value (AsyncGeneratorUnwrapYieldResumption).
    fn async_yield(&mut self, value: Reg) -> Result<(u32, u32)> {
        let owner = self.async_promise.expect("an async generator has its object");
        let start = self.live.clone();
        let pass: Vec<Reg> = start.iter().map(|&(reg, _)| reg).collect();
        let helper = self.read_hidden("%agen_yield");
        let generator = self.emit(Op::LocalGet(owner));
        let request = self.emit(Op::CallValue {
            callee: helper,
            args: vec![generator, value],
        });
        let undefined = self.emit(Op::Undefined);
        let idle = self.emit(Op::StrictEq(request, undefined));
        let (wait, queued, join) = (self.block(), self.block(), self.block());
        let mut ready = pass.clone();
        ready.push(request);
        self.seal(Terminator::Branch {
            condition: idle,
            on_true: Target { block: wait, args: pass.clone() },
            on_false: Target { block: queued, args: ready },
        });
        self.open_with(wait, start.clone());
        let undefined = self.emit(Op::Undefined);
        let sent = self.emit(Op::Suspend(undefined));
        let mode = self.emit(Op::ResumeMode);
        let mut args = pass.clone();
        args.extend([sent, mode]);
        self.seal(Terminator::Jump(Target { block: join, args }));

        // Already executing on this task's stack. Take the next request without
        // swapping to the resumer and immediately back.
        let mut params = start.clone();
        params.push((request, Type::Value));
        self.open_with(queued, params);
        let received = self.emit(Op::GetProp(request, "value".encode_utf16().collect()));
        let how = self.emit(Op::GetProp(request, "mode".encode_utf16().collect()));
        let mut args = pass.clone();
        args.extend([received, how]);
        self.seal(Terminator::Jump(Target { block: join, args }));
        let mut params = start.clone();
        params.extend([(sent, Type::Value), (mode, Type::Value)]);
        self.open_with(join, params);
        let sent = self.hidden_local(sent);
        let mode_slot = self.hidden_local(mode);
        let two = self.emit(Op::ConstNumber(2.0));
        let returning = self.emit(Op::StrictEq(mode, two));
        let unwrap = self.block();
        let after = self.block();
        self.seal(Terminator::Branch {
            condition: returning,
            on_true: Target {
                block: unwrap,
                args: pass.clone(),
            },
            on_false: Target {
                block: after,
                args: pass.clone(),
            },
        });
        self.open_with(unwrap, start.clone());
        let value = self.emit(Op::LocalGet(sent));
        let (awaited, how) = self.await_raw(value)?;
        self.emit(Op::LocalSet(sent, awaited));
        let one = self.emit(Op::ConstNumber(1.0));
        let rejected = self.emit(Op::StrictEq(how, one));
        let thrown = self.block();
        self.seal(Terminator::Branch {
            condition: rejected,
            on_true: Target {
                block: thrown,
                args: pass.clone(),
            },
            on_false: Target {
                block: after,
                args: pass.clone(),
            },
        });
        self.open_with(thrown, start.clone());
        let one = self.emit(Op::ConstNumber(1.0));
        self.emit(Op::LocalSet(mode_slot, one));
        self.seal(Terminator::Jump(Target {
            block: after,
            args: pass,
        }));
        self.open_with(after, start.clone());
        self.live = start;
        Ok((sent, mode_slot))
    }

    /// `yield* iterable` in an async generator: over its async iterator (a sync one
    /// wrapped), each step's result awaited; `asyncDelegateStep` calls the method the
    /// resumption asks for, `asyncDelegateAfter` reads the awaited result: 0 yield its
    /// value (not awaited), 1 done (the expression's value), 2 return the value.
    fn async_yield_star(&mut self, iterable: Reg) -> Result<ExprValue> {
        let owner = self.async_promise.expect("an async generator has its object");
        let start = self.live.clone();
        let pass: Vec<Reg> = start.iter().map(|&(reg, _)| reg).collect();
        let get_iterator = self.read_hidden("%async_iterator");
        let iterator = self.emit(Op::CallValue {
            callee: get_iterator,
            args: vec![iterable],
        });
        let next = self.emit(Op::GetProp(iterator, "next".encode_utf16().collect()));
        let iterator = self.hidden_local(iterator);
        let next = self.hidden_local(next);
        let undefined = self.emit(Op::Undefined);
        let received = self.hidden_local(undefined);
        let zero = self.emit(Op::ConstNumber(0.0));
        let mode = self.hidden_local(zero);
        let undefined = self.emit(Op::Undefined);
        let value = self.hidden_local(undefined);
        let looped = self.block();
        self.seal(Terminator::Jump(Target {
            block: looped,
            args: pass.clone(),
        }));
        self.open_with(looped, start.clone());
        self.live = start.clone();
        let step = self.read_hidden("%agen_delegate_step");
        let generator = self.emit(Op::LocalGet(owner));
        let mut args = vec![generator];
        args.extend([iterator, next, received, mode].map(|slot| self.emit(Op::LocalGet(slot))));
        let pending = self.emit(Op::CallValue { callee: step, args });
        let result = self.await_value(pending)?.reg;
        self.live = start.clone();
        let after = self.read_hidden("%agen_delegate_after");
        let generator = self.emit(Op::LocalGet(owner));
        let code = self.emit(Op::CallValue {
            callee: after,
            args: vec![generator, result],
        });
        let read = self.read_hidden("%agen_delegate_value");
        let generator = self.emit(Op::LocalGet(owner));
        let read = self.emit(Op::CallValue {
            callee: read,
            args: vec![generator],
        });
        self.emit(Op::LocalSet(value, read));
        let code = self.hidden_local(code);
        let blocks = [self.block(), self.block(), self.block()];
        // A chain of tests: 0, 1, else 2.
        for (n, &target) in blocks.iter().enumerate().take(2) {
            let code = self.emit(Op::LocalGet(code));
            let expected = self.emit(Op::ConstNumber(n as f64));
            let matched = self.emit(Op::StrictEq(code, expected));
            let otherwise = if n == 1 { blocks[2] } else { self.block() };
            self.seal(Terminator::Branch {
                condition: matched,
                on_true: Target {
                    block: target,
                    args: pass.clone(),
                },
                on_false: Target {
                    block: otherwise,
                    args: pass.clone(),
                },
            });
            if n < 1 {
                self.open_with(otherwise, start.clone());
            }
        }
        // 0: yield the inner value; what the generator is resumed with goes in.
        self.open_with(blocks[0], start.clone());
        self.live = start.clone();
        let inner = self.emit(Op::LocalGet(value));
        let (sent, how) = self.async_yield(inner)?;
        let sent = self.emit(Op::LocalGet(sent));
        let how = self.emit(Op::LocalGet(how));
        self.emit(Op::LocalSet(received, sent));
        self.emit(Op::LocalSet(mode, how));
        self.seal(Terminator::Jump(Target {
            block: looped,
            args: pass.clone(),
        }));
        // 2: the generator returns.
        self.open_with(blocks[2], start.clone());
        self.live.clear();
        let inner = self.emit(Op::LocalGet(value));
        self.return_value(inner)?;
        // 1: done, the expression's value.
        self.open_with(blocks[1], start.clone());
        self.live = start;
        let result = self.emit(Op::LocalGet(value));
        self.live.push((result, Type::Value));
        Ok(ExprValue {
            reg: result,
            ty: Type::Value,
        })
    }

    /// `yield* iterable`: each result of the inner iterator goes out as it is, and
    /// `next`, `throw` and `return` go in to it (the prelude's `delegateYield`), until
    /// it is done. Then the expression is its value, or after a `return` the generator
    /// returns it.
    fn yield_star(&mut self, iterable: Reg) -> Result<ExprValue> {
        let start = self.live.clone();
        let pass: Vec<Reg> = start.iter().map(|&(reg, _)| reg).collect();
        let get_iterator = self.read_hidden("%yield_iterator");
        let iterator = self.emit(Op::CallValue {
            callee: get_iterator,
            args: vec![iterable],
        });
        let next = self.emit(Op::GetProp(iterator, "next".encode_utf16().collect()));
        let iterator = self.hidden_local(iterator);
        let next = self.hidden_local(next);
        let undefined = self.emit(Op::Undefined);
        let received = self.hidden_local(undefined);
        let zero = self.emit(Op::ConstNumber(0.0));
        let mode = self.hidden_local(zero);
        let undefined = self.emit(Op::Undefined);
        let result = self.hidden_local(undefined);
        let looped = self.block();
        self.seal(Terminator::Jump(Target {
            block: looped,
            args: pass.clone(),
        }));
        self.open_with(looped, start.clone());
        let delegate = self.read_hidden("%delegate_yield");
        let args = [iterator, next, received, mode].map(|slot| self.emit(Op::LocalGet(slot)));
        let inner = self.emit(Op::CallValue {
            callee: delegate,
            args: args.to_vec(),
        });
        self.emit(Op::LocalSet(result, inner));
        let done = self.emit(Op::GetProp(inner, "done".encode_utf16().collect()));
        let done = self.emit(Op::Truthy(done));
        let more = self.block();
        let finished = self.block();
        self.seal(Terminator::Branch {
            condition: done,
            on_true: Target {
                block: finished,
                args: pass.clone(),
            },
            on_false: Target {
                block: more,
                args: pass.clone(),
            },
        });
        self.open_with(more, start.clone());
        let inner = self.emit(Op::LocalGet(result));
        let sent = self.emit(Op::Suspend(inner));
        let resumed = self.emit(Op::ResumeMode);
        self.emit(Op::LocalSet(received, sent));
        self.emit(Op::LocalSet(mode, resumed));
        self.seal(Terminator::Jump(Target {
            block: looped,
            args: pass.clone(),
        }));
        self.open_with(finished, start.clone());
        let inner = self.emit(Op::LocalGet(result));
        let value = self.emit(Op::GetProp(inner, "value".encode_utf16().collect()));
        let resumed = self.emit(Op::LocalGet(mode));
        let two = self.emit(Op::ConstNumber(2.0));
        let returning = self.emit(Op::StrictEq(resumed, two));
        let finish = self.block();
        let after = self.block();
        let mut onward = pass;
        onward.push(value);
        self.seal(Terminator::Branch {
            condition: returning,
            on_true: Target {
                block: finish,
                args: vec![value],
            },
            on_false: Target {
                block: after,
                args: onward,
            },
        });
        self.open_with(finish, vec![(value, Type::Value)]);
        self.live.clear();
        self.return_value(value)?;
        let mut params = start.clone();
        params.push((value, Type::Value));
        self.open_with(after, params);
        self.live = start;
        self.live.push((value, Type::Value));
        Ok(ExprValue {
            reg: value,
            ty: Type::Value,
        })
    }

    fn bind_this(&mut self, binds: bool) {
        if !binds && !self.meta.new_target {
            return;
        }
        let value = self.emit(Op::This);
        if binds {
            let slot = self.hidden_binding("this");
            if self.meta.derived {
                // What `super()` gives the parent; `this` once that returns.
                self.derived_this = Some(slot);
                let receiver = self.hidden_binding("%receiver");
                self.emit(Op::LocalInit(receiver, value));
            } else {
                self.emit(Op::LocalInit(slot, value));
            }
            self.sloppy_this = self.meta.sloppy.then_some(slot);
        }
        // `new.target`, read first: the constructor `new` called, when it made `this`
        // (also through `super()`, which passes the same object); else `undefined`.
        if self.meta.new_target {
            let target = self.emit(Op::Native {
                name: "newTarget".into(),
                args: vec![value],
            });
            let slot = self.hidden_binding("%new_target");
            self.emit(Op::LocalInit(slot, target));
        }
    }

    /// A sloppy call with no receiver gets the realm's global object, and one on a primitive
    /// a wrapper of it. The stored `this` is that value, so arrows inside the function see it too. After the parameters, which
    /// belong to the entry block: this branches.
    fn fill_sloppy_this(&mut self) -> Result<()> {
        let Some(slot) = self.sloppy_this else {
            return Ok(());
        };
        let given = ExprValue { reg: self.emit(Op::LocalGet(slot)), ty: Type::Value };
        let depth = self.live.len();
        let primitive = self.emit(Op::Primitive(given.reg));
        let filled = self.left_or_right(primitive, true, given, |this| {
            let helper = this.read_hidden("%sloppy_this");
            let receiver = this.emit(Op::LocalGet(slot));
            let op = Op::CallValue {
                callee: helper,
                args: vec![receiver],
            };
            Ok(this.value(op, Type::Value))
        })?;
        self.emit(Op::LocalSet(slot, filled.reg));
        self.live.truncate(depth);
        Ok(())
    }

    /// A binding user code cannot name (`this`, `%parent`), in the innermost scope. It may
    /// shadow an outer one: lookups take the innermost.
    fn hidden_binding(&mut self, name: &str) -> u32 {
        let slot = self.locals;
        self.locals += 1;
        let name = self.context.names.intern(name);
        self.scopes.last_mut().unwrap().insert(
            name,
            Binding {
                slot,
                mutable: false,
                fixed: false,
                annotation: None,
                typed: None,
                global: false,
                id: 0,
                kind: Declared::Plain,
            },
        );
        self.emit(Op::LocalDeclare(slot));
        slot
    }

    /// `this`: the enclosing function's, through arrows. A classic script's top-level
    /// `this` is the realm global, including inside a block or an object literal.
    /// Other top-level code, such as a module, has `undefined`.
    fn this_value(&mut self) -> Reg {
        match self.binding("this") {
            Some(binding) => self.emit(Op::LocalGet(binding.slot)),
            None if self.context.source.script => {
                let helper = self.read_hidden("%sloppy_this");
                let undef = self.emit(Op::Undefined);
                self.emit(Op::CallValue {
                    callee: helper,
                    args: vec![undef],
                })
            }
            None => self.emit(Op::Undefined),
        }
    }

    /// The symbol of private name `#x`, as the enclosing class made it.
    fn private_key(&mut self, name: &ast::PrivateName) -> Result<Reg> {
        match self.binding(&format!("%#{}", name.name)) {
            // Live: a logical assignment (`this.#x ??= v`) uses it across a branch.
            Some(binding) => Ok(self.value(Op::LocalGet(binding.slot), Type::Value).reg),
            None => Err(self.error(name, format!("SyntaxError: Private field '#{}' must be declared in an enclosing class", name.name))),
        }
    }

    /// The home object of the enclosing method, constructor or field initializer.
    fn home_object(&mut self, node: &impl Spanned) -> Result<Reg> {
        match self.binding("%home") {
            Some(binding) => Ok(self.emit(Op::LocalGet(binding.slot))),
            None => Err(self.error(node, "super outside a method")),
        }
    }

    /// Binds `%home` to `value` for the duration of `f`. The binding is not left in the
    /// current scope: computed keys and non-method values use the outer home.
    fn with_home<T>(&mut self, value: Reg, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.scopes.push(Scope::default());
        let slot = self.hidden_binding("%home");
        // A fresh cell each time: in a loop, earlier closures keep their own home.
        self.emit(Op::LocalDeclare(slot));
        self.emit(Op::LocalInit(slot, value));
        let result = f(self);
        self.scopes.pop();
        result
    }

    /// `super.x` or `super[k]` as an assignment place: `this` first (so a derived
    /// constructor before `super()` throws before the key runs), then the raw key.
    /// The prototype is read at the load and again at the write; conversion happens then.
    fn super_place(&mut self, member: &ast::SuperPropExpr) -> Result<Place> {
        if self.binding("%home").is_none() {
            return Err(self.error(member, "super outside a method"));
        }
        let receiver = self.this_value();
        self.live.push((receiver, Type::Value));
        let (key, named) = match &member.prop {
            ast::SuperProp::Ident(name) => {
                (self.value(Op::ConstString(name.sym.encode_utf16().collect()), Type::String).reg, true)
            }
            ast::SuperProp::Computed(computed) => (self.expr(&computed.expr)?.reg, false),
        };
        let home = self.home_object(member)?;
        self.live.push((home, Type::Value));
        Ok(Place::Super { home, receiver, key, named })
    }

    /// A copy of `key` converted for a super read; the raw key stays in the place.
    fn super_read_key(&mut self, key: Reg, named: bool) -> Reg {
        if named || self.context.prelude {
            key
        } else {
            self.value(Op::Native { name: "propertyKey".into(), args: vec![key] }, Type::Value).reg
        }
    }

    /// Reads `key` on the prototype of `home`, a getter run on `this`. A key that has to
    /// convert does so once the prototype has been read. A home is never a proxy.
    fn super_read(&mut self, home: Reg, key: Reg, named: bool, this: Reg) -> Reg {
        let (name, args) = if named {
            ("superGetNamed", vec![home, key, this])
        } else {
            let prototype = self.emit(Op::Native { name: "prototypeOf".into(), args: vec![home] });
            ("superGet", vec![prototype, self.super_read_key(key, named), this])
        };
        self.emit(Op::Native { name: name.into(), args })
    }

    /// `super.name`: `this`, the key, `[[GetPrototypeOf]](%home)`, then ToPropertyKey, then get.
    fn super_get(&mut self, member: &ast::SuperPropExpr) -> Result<Reg> {
        if self.binding("%home").is_none() {
            return Err(self.error(member, "super outside a method"));
        }
        // Read on the home's prototype, but a getter there runs with this `this`.
        let this = self.this_value();
        // A computed key may branch.
        self.live.push((this, Type::Value));
        let (raw, named) = match &member.prop {
            ast::SuperProp::Ident(name) => (self.emit(Op::ConstString(name.sym.encode_utf16().collect())), true),
            ast::SuperProp::Computed(computed) => (self.expr(&computed.expr)?.reg, false),
        };
        let home = self.home_object(member)?;
        Ok(self.super_read(home, raw, named, this))
    }

    /// `super(args)`: runs the parent constructor on this object, then this class's
    /// fields. Its value is `this`. The parent cell is read after the arguments, so a
    /// `setPrototypeOf` in an argument is the constructor `super()` runs.
    fn super_call(&mut self, call: &ast::CallExpr) -> Result<ExprValue> {
        if self.binding("%parent").is_none() {
            return Err(self.no_super(call));
        }
        let receiver = self.binding("%receiver").ok_or_else(|| self.no_super(call))?;
        let receiver = self.emit(Op::LocalGet(receiver.slot));
        let result = self.super_construct(receiver, &call.args)?.reg;
        let this = self.super_result(receiver, result);
        if let Some(binding) = self.binding("this") {
            // Fails when an earlier `super()` set it.
            self.emit(Op::LocalInit(binding.slot, this));
        }
        self.after_super()?;
        Ok(ExprValue {
            reg: this,
            ty: Type::Value,
        })
    }

    /// After `super(...)`: the object the parent constructor returned, when it returned
    /// one, is `this` from then on (`Array`'s array, a function's own object).
    fn super_result(&mut self, this: Reg, result: Reg) -> Reg {
        self.emit(Op::ConstructResult(result, this))
    }

    fn after_super(&mut self) -> Result<()> {
        let fields = self.class_fields.clone();
        self.init_fields(&fields)
    }

    /// Sets up `this` as its class says: private methods added, then each field defined
    /// (`this.name = value`, `#name` added) in order.
    ///
    /// Their names mean what they do in the class body: the constructor's parameters and
    /// variables are not in scope, only its `this`.
    fn init_fields(&mut self, fields: &[FieldInit]) -> Result<()> {
        let constructor = self.scopes.split_off(self.function_scope);
        let this = constructor.iter().rev().find_map(|scope| scope.get(&THIS));
        self.scopes.push(this.map(|&binding| (THIS, binding)).into_iter().collect());
        let result = self.define_fields(fields);
        self.scopes.truncate(self.function_scope);
        self.scopes.extend(constructor);
        result
    }

    fn define_fields(&mut self, fields: &[FieldInit]) -> Result<()> {
        for field in fields {
            match field {
                FieldInit::Public(field) => {
                    let key = self.key(&field.key)?;
                    let value = match &field.value {
                        Some(value) => {
                            let named = anonymous_function(value);
                            if named {
                                self.name_next(static_key(&field.key));
                            }
                            let value = self.expr(value)?.reg;
                            if let (true, Key::Value(key), None) = (named, &key, static_key(&field.key)) {
                                self.name_by_key(value, *key, "");
                            }
                            value
                        }
                        None => self.emit(Op::Undefined),
                    };
                    let this = self.this_value();
                    self.define_field(this, key, value, field);
                }
                FieldInit::Private(prop) => {
                    let value = match &prop.value {
                        Some(value) => {
                            if anonymous_function(value) {
                                self.name_next(Some(format!("#{}", prop.key.name)));
                            }
                            self.expr(value)?.reg
                        }
                        None => self.emit(Op::Undefined),
                    };
                    let this = self.this_value();
                    let symbol = self.read_hidden(&format!("%#{}", prop.key.name));
                    self.emit(Op::Native {
                        name: "privateAdd".into(),
                        args: vec![this, symbol, value],
                    });
                }
                FieldInit::Method { name, method, getter, setter } => {
                    let this = self.this_value();
                    let symbol = self.read_hidden(&format!("%#{name}"));
                    if *method {
                        let function = self.read_hidden(&private_function(name, ast::MethodKind::Method));
                        let method = self.emit(Op::ConstBoolean(true));
                        self.emit(Op::Native {
                            name: "privateAdd".into(),
                            args: vec![this, symbol, function, method],
                        });
                    } else {
                        let get = if *getter {
                            self.read_hidden(&private_function(name, ast::MethodKind::Getter))
                        } else {
                            self.emit(Op::Undefined)
                        };
                        let set = if *setter {
                            self.read_hidden(&private_function(name, ast::MethodKind::Setter))
                        } else {
                            self.emit(Op::Undefined)
                        };
                        self.emit(Op::Native {
                            name: "privateAddAccessor".into(),
                            args: vec![this, symbol, get, set],
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// A class declaration or expression. The class is an object holding its constructor;
    /// methods live on `prototype`, static members on the class itself.
    /// A class, named `name` when it has one: inside it, `name` is the class itself.
    fn class(&mut self, class: &ast::Class, name: Option<&ast::Ident>) -> Result<ExprValue> {
        if !class.decorators.is_empty() {
            return Err(self.error(&class.decorators[0], "decorators are unsupported"));
        }
        self.scopes.push(Scope::default());
        // All of a class is strict code: its parent, computed keys and fields too.
        let sloppy = std::mem::replace(&mut self.meta.sloppy, false);
        let result = self.class_body(class, name);
        self.meta.sloppy = sloppy;
        self.scopes.pop();
        result
    }

    fn class_body(&mut self, class: &ast::Class, inner_name: Option<&ast::Ident>) -> Result<ExprValue> {
        // A class's inner name is bound inside the class body (both for static fields/blocks
        // and for named class expressions like `var A = class B { clone() { return new B(); } }`).
        let inner_slot = inner_name.map(|name| self.hidden_binding(name.sym.as_str()));
        // A class names itself below; `exact_class_name` is `Some("")` for an inferred
        // member assignment so `cls.name` stays `""` while traces show `class_name`.
        let exact_class_name = self.js_name_next.take();
        let class_name = self
            .name_hint
            .take()
            .unwrap_or_else(|| "<anonymous>".into());
        // Its private names: a new symbol each per evaluation of the class (`%#x`).
        // A method's or accessor's says whose it is too, for the error where an object is not.
        let mut private_names: Vec<(String, String)> = Vec::new();
        for member in &class.body {
            let (name, owner) = match member {
                ast::ClassMember::PrivateProp(prop) => (&prop.key.name, String::new()),
                ast::ClassMember::PrivateMethod(method) => {
                    let class = inner_name.map(|name| name.sym.as_str());
                    (&method.key.name, match method.is_static {
                        true => format!("\0class {}", class.unwrap_or(".")),
                        false => format!("\0an instance of class {}", class.unwrap_or("anonymous")),
                    })
                }
                _ => continue,
            };
            if !private_names.iter().any(|(known, _)| known == name.as_str()) {
                private_names.push((name.to_string(), owner));
            }
        }
        let derived = class.super_class.is_some();
        let instance_home = class_instance_home(self.context.names, class);
        let static_home = class_static_home(self.context.names, class);
        let mut parent_class = None;
        let prototype = match &class.super_class {
            Some(parent) => {
                let parent = self.expr(parent)?.reg;
                parent_class = Some(parent);
                let slot = self.hidden_binding("%parent");
                // Filled with the class's `[[Prototype]]` once `classParent` has set it
                // (`extends null` is `Function.prototype`).
                self.emit(Op::LocalInit(slot, parent));
                // A constructor or `null`, with an object or `null` as its `prototype`.
                let outer = self.loc;
                if let Some(written) = &class.super_class {
                    self.loc = self.context.source.position(written).unwrap_or(outer);
                }
                let inherited = self.emit(Op::Native {
                    name: "classHeritage".into(),
                    args: vec![parent],
                });
                self.loc = outer;
                self.emit(Op::Native {
                    name: "createObject".into(),
                    args: vec![inherited],
                })
            }
            None => self.emit(Op::NewObject),
        };
        // What the class extends does not see them.
        for (name, owner) in &private_names {
            let description = self.emit(Op::ConstString(units(&format!("#{name}{owner}"))));
            let symbol = self.emit(Op::Native {
                name: "newPrivateSymbol".into(),
                args: vec![description],
            });
            let slot = self.hidden_binding(&format!("%#{name}"));
            self.emit(Op::LocalInit(slot, symbol));
        }
        // Live: a computed member key may branch before the last method that uses it.
        self.live.push((prototype, Type::Value));
        // The bindings the constructor reads, declared before it is made: computed field
        // keys (`%fkey<n>`, evaluated with the class) and instance private methods.
        let mut constructor = None;
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        let mut field_keys = HashMap::default();
        for (at, member) in class.body.iter().enumerate() {
            match member {
                ast::ClassMember::Constructor(ctor) => constructor = Some(ctor),
                ast::ClassMember::ClassProp(field) if field.declare || field.is_abstract => {}
                ast::ClassMember::ClassProp(field) if !field.is_static => {
                    let mut field = field.clone();
                    if let ast::PropName::Computed(key) = &mut field.key
                        && static_key(&ast::PropName::Computed(key.clone())).is_none()
                    {
                        let name = format!("%fkey{at}");
                        self.hidden_binding(&name);
                        *key.expr = ast::Expr::Ident(ast::Ident::new_no_ctxt(name.as_str().into(), DUMMY_SP));
                        field_keys.insert(at, name);
                    }
                    fields.push(FieldInit::Public(field));
                }
                ast::ClassMember::PrivateProp(prop) if !prop.is_static => fields.push(FieldInit::Private(prop.clone())),
                ast::ClassMember::PrivateMethod(method) if !method.is_static && !method.is_abstract => {
                    let name = method.key.name.to_string();
                    let (getter, setter) = match method.kind {
                        ast::MethodKind::Method => (false, false),
                        ast::MethodKind::Getter => (true, false),
                        ast::MethodKind::Setter => (false, true),
                    };
                    self.hidden_binding(&private_function(&name, method.kind));
                    match methods.iter_mut().find(|known: &&mut (String, bool, bool, bool)| known.0 == name) {
                        Some(known) => {
                            known.2 |= getter;
                            known.3 |= setter;
                        }
                        None => methods.push((name, !getter && !setter, getter, setter)),
                    }
                }
                ast::ClassMember::ClassProp(_)
                | ast::ClassMember::PrivateProp(_)
                | ast::ClassMember::PrivateMethod(_)
                | ast::ClassMember::Method(_)
                | ast::ClassMember::StaticBlock(_)
                | ast::ClassMember::Empty(_)
                | ast::ClassMember::TsIndexSignature(_) => {}
                other => return Err(self.error(other, "unsupported class member")),
            }
        }
        // Each instance gets the private methods first, then its fields in order.
        let mut inits: Vec<FieldInit> = methods
            .into_iter()
            .map(|(name, method, getter, setter)| FieldInit::Method { name, method, getter, setter })
            .collect();
        inits.extend(fields);
        let fields = inits;
        self.name_hint = Some(format!("new {class_name}"));
        if exact_class_name.as_deref() == Some("") {
            self.js_name_next = Some(String::new());
        }
        self.source_next = Some(class.span);
        let ctor = if instance_home {
            self.with_home(prototype, |this| this.class_constructor(constructor, &fields, derived, class.span))?
        } else {
            self.class_constructor(constructor, &fields, derived, class.span)?
        };
        let class_value = self.value(Op::MakeClass(ctor.reg), Type::Value);
        let cls = class_value.reg;
        // As JavaScript has them, in V8's order: `length` and `name`, then `prototype`
        // (fixed); `constructor` and methods not enumerable. A subclass inherits its
        // parent's static members; a base class, `Function.prototype`'s.
        let length = constructor.map_or(0, |ctor| {
            // Desugaring rewrote the parameters of one that reads `arguments` or has patterns.
            if let Some(&length) = self.context.source.lengths.get(&ctor.span.lo) {
                return length as usize;
            }
            ctor.params
                .iter()
                .take_while(|param| match param {
                    ast::ParamOrTsParamProp::Param(param) => {
                        !matches!(param.pat, ast::Pat::Assign(_) | ast::Pat::Rest(_))
                    }
                    ast::ParamOrTsParamProp::TsParamProp(prop) => {
                        matches!(prop.param, ast::TsParamPropParam::Ident(_))
                    }
                })
                .count()
        });
        let length = self.emit(Op::ConstNumber(length as f64));
        self.define_with(cls, Key::Name(units("length")), length, 4);
        let shown = match exact_class_name.as_deref() {
            Some(exact) => exact,
            None if class_name == "<anonymous>" => "",
            None => class_name.as_str(),
        };
        let name = self.emit(Op::ConstString(units(shown)));
        self.define_with(cls, Key::Name(units("name")), name, 4);
        self.define_with(cls, Key::Name(units("prototype")), prototype, 0);
        let parent = match parent_class {
            Some(parent) => parent,
            None => self.emit(Op::Undefined),
        };
        self.emit(Op::Native {
            name: "classParent".into(),
            args: vec![cls, parent],
        });
        if derived {
            let actual = self.emit(Op::Native {
                name: "prototypeOf".into(),
                args: vec![cls],
            });
            let slot = self.binding("%parent").expect("a derived class binds its parent").slot;
            self.emit(Op::LocalSet(slot, actual));
        }
        self.define_with(prototype, Key::Name(units("constructor")), cls, METHOD);
        // The elements in order: methods defined, field keys evaluated. Static fields and
        // blocks run after, in order, each as a method of the class.
        let mut statics = Vec::new();
        let mut static_privates: Vec<(String, ast::MethodKind)> = Vec::new();
        for (at, member) in class.body.iter().enumerate() {
            match member {
                ast::ClassMember::Method(method) if !method.is_abstract => {
                    let function = &method.function;
                    let key = self.key(&method.key)?;
                    if let Some(name) = static_key(&method.key) {
                        // As V8 shows them in a stack: `Point.norm`, but `get x`.
                        let (hint, js_name) = match method.kind {
                            // V8's own names for these functions.
                            ast::MethodKind::Method if self.context.prelude && class_name == "DataView" => {
                                (format!("DataView.prototype.{name}"), name)
                            }
                            ast::MethodKind::Getter if self.context.prelude && class_name == "DataView" => {
                                (format!("get DataView.prototype.{name}"), format!("get {name}"))
                            }
                            ast::MethodKind::Method => (format!("{class_name}.{name}"), name),
                            ast::MethodKind::Getter => (format!("get {name}"), format!("get {name}")),
                            ast::MethodKind::Setter => (format!("set {name}"), format!("set {name}")),
                        };
                        self.name_hint = Some(hint);
                        self.js_name_next = Some(js_name);
                    }
                    self.method_source(method.key.span(), function.span.hi);
                    let closure = if method.is_static {
                        self.in_static(cls, static_home, |this| this.method(function, late::Form::Member))?
                    } else if instance_home {
                        self.with_home(prototype, |this| this.method(function, late::Form::Member))?
                    } else {
                        self.method(function, late::Form::Member)?
                    };
                    let prefix = match method.kind {
                        ast::MethodKind::Method => "",
                        ast::MethodKind::Getter => "get",
                        ast::MethodKind::Setter => "set",
                    };
                    let key = self.computed_name(&method.key, key, closure.reg, prefix);
                    let target = if method.is_static { cls } else { prototype };
                    match method.kind {
                        ast::MethodKind::Method => self.define_with(target, key, closure.reg, METHOD),
                        // Accessors on a class: configurable, not enumerable.
                        ast::MethodKind::Getter => self.define_accessor(target, key, Some(closure.reg), None, 4),
                        ast::MethodKind::Setter => self.define_accessor(target, key, None, Some(closure.reg), 4),
                    }
                }
                ast::ClassMember::PrivateMethod(method) if !method.is_abstract => {
                    let name = method.key.name.to_string();
                    let shown = match method.kind {
                        ast::MethodKind::Method => format!("#{name}"),
                        ast::MethodKind::Getter => format!("get #{name}"),
                        ast::MethodKind::Setter => format!("set #{name}"),
                    };
                    self.name_hint = Some(shown.clone());
                    self.js_name_next = Some(shown);
                    self.method_source(method.key.span, method.function.span.hi);
                    let closure = if method.is_static {
                        self.in_static(cls, static_home, |this| this.method(&method.function, late::Form::Member))?
                    } else if instance_home {
                        self.with_home(prototype, |this| this.method(&method.function, late::Form::Member))?
                    } else {
                        self.method(&method.function, late::Form::Member)?
                    };
                    let binding = private_function(&name, method.kind);
                    let slot = match self.binding(&binding) {
                        Some(binding) => binding.slot,
                        None => self.hidden_binding(&binding),
                    };
                    self.emit(Op::LocalInit(slot, closure.reg));
                    if method.is_static {
                        static_privates.push((name, method.kind));
                    }
                }
                ast::ClassMember::ClassProp(field) if !field.declare && !field.is_abstract => {
                    let computed = match &field.key {
                        ast::PropName::Computed(key) if static_key(&field.key).is_none() => {
                            Some(self.property_key(&key.expr)?)
                        }
                        _ => None,
                    };
                    if field.is_static {
                        let key = match computed {
                            Some(key) => Key::Value(key),
                            None => self.key(&field.key)?,
                        };
                        statics.push(StaticElement::Field(key, field));
                    } else if let (Some(key), Some(name)) = (computed, field_keys.get(&at)) {
                        let slot = self.binding(name).expect("declared above").slot;
                        self.emit(Op::LocalInit(slot, key));
                    }
                }
                ast::ClassMember::PrivateProp(prop) if prop.is_static => statics.push(StaticElement::Private(prop)),
                ast::ClassMember::StaticBlock(block) => statics.push(StaticElement::Block(block)),
                _ => {}
            }
        }
        if let Some(slot) = inner_slot {
            self.emit(Op::LocalInit(slot, cls));
        }
        // Static private methods, on the class before its static fields.
        let mut added: Vec<String> = Vec::new();
        for (name, _) in &static_privates {
            if added.contains(name) {
                continue;
            }
            added.push(name.clone());
            let symbol = self.read_hidden(&format!("%#{name}"));
            let kinds: Vec<ast::MethodKind> = static_privates.iter().filter(|(n, _)| n == name).map(|(_, kind)| *kind).collect();
            if kinds.contains(&ast::MethodKind::Method) {
                let function = self.read_hidden(&private_function(name, ast::MethodKind::Method));
                let method = self.emit(Op::ConstBoolean(true));
                self.emit(Op::Native {
                    name: "privateAdd".into(),
                    args: vec![cls, symbol, function, method],
                });
            } else {
                let mut pair = Vec::new();
                for kind in [ast::MethodKind::Getter, ast::MethodKind::Setter] {
                    pair.push(if kinds.contains(&kind) {
                        self.read_hidden(&private_function(name, kind))
                    } else {
                        self.emit(Op::Undefined)
                    });
                }
                self.emit(Op::Native {
                    name: "privateAddAccessor".into(),
                    args: vec![cls, symbol, pair[0], pair[1]],
                });
            }
        }
        for element in statics {
            match element {
                StaticElement::Field(key, field) => {
                    let value = self.static_value(cls, static_home, field.value.as_deref(), static_key(&field.key))?;
                    // Under a computed key, an anonymous function takes the key's name.
                    if let (Key::Value(key), Some(initializer)) = (&key, field.value.as_deref())
                        && anonymous_function(initializer)
                        && static_key(&field.key).is_none()
                    {
                        self.name_by_key(value, *key, "");
                    }
                    // Defined, not set: `static name` replaces the class's read-only own
                    // `name`, and an inherited setter does not run.
                    self.define_field(cls, key, value, field);
                }
                StaticElement::Private(prop) => {
                    let value = self.static_value(cls, static_home, prop.value.as_deref(), Some(format!("#{}", prop.key.name)))?;
                    let symbol = self.read_hidden(&format!("%#{}", prop.key.name));
                    self.emit(Op::Native {
                        name: "privateAdd".into(),
                        args: vec![cls, symbol, value],
                    });
                }
                StaticElement::Block(block) => {
                    self.name_hint = Some("<static_initializer>".into());
                    let statements = block.body.stmts.clone();
                    self.in_static(cls, static_home, |this| {
                        let mentions = Mentions::of(this.context.names, |names| {
                            names.closure(|names| {
                                names.functions += 1;
                                names.body(&statements)
                            })
                        });
                        let closure = this.closure(&[], mentions.map(Into::into), true, &|child| child.statements(&statements))?;
                        this.emit(Op::CallThis {
                            callee: closure.reg,
                            this: cls,
                            args: Vec::new(),
                        });
                        Ok(())
                    })?;
                }
            }
        }
        Ok(class_value)
    }

    /// Runs `f` where static `super` uses the class itself as the home object.
    fn in_static<T>(&mut self, cls: Reg, home: bool, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if home {
            self.with_home(cls, f)
        } else {
            f(self)
        }
    }

    /// A static field's value: its initializer run as a method of class `cls` (`this`
    /// the class), named `name` when it is an anonymous function; `undefined` without one.
    fn static_value(&mut self, cls: Reg, home: bool, value: Option<&ast::Expr>, name: Option<String>) -> Result<Reg> {
        let Some(value) = value else {
            return Ok(self.emit(Op::Undefined));
        };
        let statement = ast::Stmt::Return(ast::ReturnStmt {
            span: DUMMY_SP,
            arg: Some(Box::new(value.clone())),
        });
        let named = anonymous_function(value).then_some(name).flatten();
        self.in_static(cls, home, |this| {
            let statements = [statement];
            let mentions = Mentions::of(this.context.names, |names| {
                names.closure(|names| {
                    names.functions += 1;
                    names.body(&statements)
                })
            });
            this.name_hint = Some("<static_initializer>".into());
            let closure = this.closure(&[], mentions.map(Into::into), true, &|child| {
                child.name_next(named.clone());
                child.statements(&statements)
            })?;
            Ok(this.emit(Op::CallThis {
                callee: closure.reg,
                this: cls,
                args: Vec::new(),
            }))
        })
    }

    /// A method: a function with its own `this`.
    fn method(&mut self, function: &ast::Function, form: late::Form) -> Result<ExprValue> {
        let body = function
            .body
            .as_ref()
            .ok_or_else(|| self.error(function, "method requires a body"))?;
        self.generator_next = function.is_generator;
        self.async_next = function.is_async;
        let params: Vec<_> = function.params.iter().map(|parameter| &parameter.pat).collect();
        let mentions = function_names(self.context.names, function);
        self.length_hint(function.span);
        self.source_next.get_or_insert(function.span);
        self.new_target_next = self.context.source.new_target && uses_new_target(&body.stmts);
        self.callee_next = desugar::reads_callee(&body.stmts);
        let node = late::Node::Function(function, form);
        self.strict_method_next = matches!(form, late::Form::Member) || opens_strict(&self.context.source, body.span);
        self.closure_of(Some(node), &params, mentions, true, &|child| child.statements(&body.stmts))
    }

    /// The next closure's source text: a method's, from its key (with `async`, `*`,
    /// `get` or `set` before it, as V8 shows it; not `static`) to `hi`.
    fn method_source(&mut self, key: Span, hi: BytePos) {
        let source = &self.context.source;
        if key.is_dummy() || key.lo < source.file.start {
            return;
        }
        let text = source.text.as_bytes();
        let mut lo = (key.lo.0 - source.file.start.0) as usize;
        let skip_space = |at: usize| {
            let mut at = at;
            while at > 0 && text[at - 1].is_ascii_whitespace() {
                at -= 1;
            }
            at
        };
        let at = skip_space(lo);
        if at > 0 && text[at - 1] == b'*' {
            lo = at - 1;
        }
        let at = skip_space(lo);
        for word in [&b"async"[..], b"get", b"set"] {
            if at >= word.len()
                && &text[at - word.len()..at] == word
                && (at == word.len() || !(text[at - word.len() - 1].is_ascii_alphanumeric() || text[at - word.len() - 1] == b'_' || text[at - word.len() - 1] == b'$'))
            {
                lo = at - word.len();
                break;
            }
        }
        self.source_next = Some(Span::new(BytePos(lo as u32 + source.file.start.0), hi));
    }

    /// The next closure's `length`, when desugaring rewrote the parameters of the
    /// function at `span`.
    fn length_hint(&mut self, span: Span) {
        self.length_next = self.context.source.lengths.get(&span.lo).copied();
    }

    /// The constructor, written or default. A derived class's default constructor passes
    /// all its arguments to the parent's.
    fn class_constructor(
        &mut self,
        ctor: Option<&ast::Constructor>,
        fields: &[FieldInit],
        derived: bool,
        class: Span,
    ) -> Result<ExprValue> {
        let Some(ctor) = ctor else {
            // `constructor(...args) { super(...args); }`.
            let params: Vec<ast::Pat> = if derived {
                vec![ast::Pat::Rest(ast::RestPat {
                    span: swc_common::DUMMY_SP,
                    dot3_token: swc_common::DUMMY_SP,
                    arg: Box::new(ast::Pat::Ident(ast::BindingIdent::from(
                        ast::Ident::new_no_ctxt("%args".into(), swc_common::DUMMY_SP),
                    ))),
                    type_ann: None,
                })]
            } else {
                Vec::new()
            };
            let params: Vec<&ast::Pat> = params.iter().collect();
            let mentions = Mentions::of(self.context.names, |names| {
                if derived {
                    names.mention("%parent");
                }
                names.class_fields(fields)
            });
            return self.closure(&params, mentions.map(Into::into), true, &|child| {
                child.class_fields = fields.to_vec();
                if !derived {
                    return child.init_fields(fields);
                }
                // Where V8 places what a constructor without code does: at the class.
                child.loc = child.context.source.locate(class).unwrap_or(child.loc);
                let slot = child
                    .binding("%parent")
                    .expect("a derived class binds its parent")
                    .slot;
                child.parent_cell = Some(slot);
                let parent = child.emit(Op::LocalGet(slot));
                let this = child.this_value();
                let args = child.binding("%args").expect("rest parameter").slot;
                let args = child.emit(Op::LocalGet(args));
                if fields.is_empty() {
                    child.forwarding = true;
                    let result = child.emit(Op::CallForward { callee: parent, this, given: args });
                    let result = child.emit(Op::ConstructResult(result, this));
                    child.seal(Terminator::Return(result));
                    return Ok(());
                }
                child.emit(Op::ArmSuper);
                let result = child.emit(Op::CallSpread {
                    callee: parent,
                    this,
                    args,
                    lead: Vec::new(),
                });
                child.derived_ctor = true;
                let this = child.super_result(this, result);
                if let Some(binding) = child.binding("this") {
                    child.emit(Op::LocalSet(binding.slot, this));
                }
                child.after_super()
            });
        };
        let body = ctor
            .body
            .as_ref()
            .ok_or_else(|| self.error(ctor, "constructor requires a body"))?;
        // Parameter properties are gone: the TypeScript pass made them `this.x = x`.
        let mut params = Vec::new();
        for param in &ctor.params {
            match param {
                ast::ParamOrTsParamProp::Param(param) => params.push(&param.pat),
                ast::ParamOrTsParamProp::TsParamProp(param) => {
                    return Err(self.error(param, "parameter properties are only allowed in TypeScript"));
                }
            }
        }
        let mentions = Mentions::of(self.context.names, |names| {
            names.class_fields(fields)?;
            names.closure(|names| {
                names.functions += 1;
                names.with_params(params.iter().copied(), |names| names.body(&body.stmts))
            })
        });
        let assigned = !derived && assigned_first(self.context.names, fields, &body.stmts);
        // A derived constructor that may construct something before `super()` passes its
        // `new.target` on to the parent itself: the `new` that entered here is no longer
        // the last one recorded, and `Error` (callable without `new`) would make another
        // object and drop this class's prototype.
        self.new_target_next = (self.context.source.new_target && uses_new_target(&body.stmts))
            || (derived && may_run_before_super(&params, &body.stmts));
        self.length_hint(ctor.span);
        self.strict_method_next = true;
        self.derived_next = derived;
        self.closure(&params, mentions.map(Into::into), true, &|child| {
            child.class_fields = fields.to_vec();
            child.derived_ctor = derived;
            if derived {
                child.parent_cell = child.binding("%parent").map(|binding| binding.slot);
            }
            if !derived && !assigned {
                child.init_fields(fields)?;
            }
            child.statements(&body.stmts)?;
            if derived {
                // Falling off the end returns `this`: where V8 has that fail, at what ran
                // last, or at the parameters.
                let ran = child.blocks.iter().map(|block| &block.instructions).chain([&child.current.instructions]);
                let last = ran.rev().flat_map(|instructions| instructions.iter().rev()).map(|instruction| instruction.loc).find(|loc| loc.is_known());
                let start = || child.context.source.locate(Span::new(ctor.key.span().hi, ctor.span.hi));
                child.loc = last.or_else(start).unwrap_or(child.loc);
            }
            Ok(())
        })
    }

    /// A call with receiver `this`, its arguments spread when any is `...x`.
    fn call_with_this(
        &mut self,
        callee: Reg,
        this: Reg,
        args: &[ast::ExprOrSpread],
    ) -> Result<ExprValue> {
        // The arguments may branch (a spread's `%is_array(x) ? x : %iterable(x)`, a
        // conditional): keep both across.
        for reg in [callee, this] {
            if !self.live.iter().any(|&(live, _)| live == reg) {
                self.live.push((reg, Type::Value));
            }
        }
        let op = if has_spread(args) {
            if let Some((last, before)) = args.split_last()
                && last.spread.is_some()
                && !has_spread(before)
            {
                let mut lead = Vec::with_capacity(before.len());
                for arg in before {
                    let ExprValue { reg, ty } = self.expr(&arg.expr)?;
                    if !self.live.iter().any(|&(live, _)| live == reg) {
                        self.live.push((reg, ty));
                    }
                    lead.push(reg);
                }
                let array = self.expr(&last.expr)?.reg;
                Op::CallSpread {
                    callee,
                    this,
                    args: array,
                    lead,
                }
            } else {
                let array = self.call_array(args)?;
                Op::CallSpread {
                    callee,
                    this,
                    args: array,
                    lead: Vec::new(),
                }
            }
        } else {
            let args = self.arguments(args)?;
            Op::CallThis { callee, this, args }
        };
        Ok(self.value(op, Type::Value))
    }

    /// `super(...)`: the arguments run first, then the parent cell is read, then the call
    /// is armed: once they have run (and perhaps used `new`), the parent initializes this
    /// object instead of making another. `new.target` is passed on when this constructor
    /// saved it; otherwise the `new` that entered here is still the one recorded.
    fn super_construct(&mut self, this: Reg, args: &[ast::ExprOrSpread]) -> Result<ExprValue> {
        // `super(c ? a : b)` reads `this` before the arguments branch: keep it across.
        if !self.live.iter().any(|&(live, _)| live == this) {
            self.live.push((this, Type::Value));
        }
        let parent = self.binding("%parent").expect("checked by super_call").slot;
        let arm = |builder: &mut Self| {
            if let Some(binding) = builder.binding("%new_target") {
                let target = builder.emit(Op::LocalGet(binding.slot));
                builder.emit(Op::Native {
                    name: "armNewTarget".into(),
                    args: vec![this, target],
                });
            } else {
                builder.emit(Op::ArmSuper);
            }
        };
        let op = if has_spread(args) {
            let array = self.call_array(args)?;
            let callee = self.emit(Op::LocalGet(parent));
            arm(self);
            Op::CallSpread {
                callee,
                this,
                args: array,
                lead: Vec::new(),
            }
        } else {
            let args = self.arguments(args)?;
            let callee = self.emit(Op::LocalGet(parent));
            arm(self);
            Op::CallThis { callee, this, args }
        };
        Ok(self.value(op, Type::Value))
    }

    /// The array a call spreads for `args`, one of which is `...x`. For a lone one that is
    /// `x`, as it is an array by now: nothing runs before the call reads it.
    fn call_array(&mut self, args: &[ast::ExprOrSpread]) -> Result<Reg> {
        match args {
            [only] if only.spread.is_some() => Ok(self.expr(&only.expr)?.reg),
            _ => self.spread_array(args.iter().map(Some), None),
        }
    }

    /// A new array of `items` in order, `...x` items spread into it.
    fn spread_array<'e>(
        &mut self,
        items: impl Iterator<Item = Option<&'e ast::ExprOrSpread>>,
        inferred: Option<&str>,
    ) -> Result<Reg> {
        let mut leading = Vec::new();
        let mut array = None;
        for item in items {
            let Some(item) = item else {
                // A hole: `[1, , 3]`.
                let target = match array {
                    Some(array) => array,
                    None => {
                        let created = std::mem::take(&mut leading);
                        let created = self.value(Op::NewArray(created), Type::Value).reg;
                        array = Some(created);
                        created
                    }
                };
                self.emit(Op::Native {
                    name: "pushHole".into(),
                    args: vec![target],
                });
                continue;
            };
            if item.spread.is_none() {
                self.inferred_name = inferred.map(str::to_string);
            }
            let value = self.expr(&item.expr)?.reg;
            match (array, item.spread.is_some()) {
                (None, false) if leading.len() >= 256 => {
                    let created = self.value(Op::NewArray(std::mem::take(&mut leading)), Type::Value).reg;
                    self.emit(Op::ArrayPush(created, value));
                    array = Some(created);
                }
                (None, false) => leading.push(value),
                (made, true) => {
                    let array_ = match made {
                        Some(array) => array,
                        None => self.value(Op::NewArray(std::mem::take(&mut leading)), Type::Value).reg,
                    };
                    let outer = self.loc;
                    self.loc = self.context.source.position(&item.expr).unwrap_or(outer);
                    self.emit(Op::ArrayExtend(array_, value));
                    self.loc = outer;
                    array = Some(array_);
                }
                (Some(array), false) => {
                    self.emit(Op::ArrayPush(array, value));
                }
            }
        }
        Ok(match array {
            Some(array) => array,
            None => self.emit(Op::NewArray(leading)),
        })
    }

    /// The front end's own calls, which desugaring emits: `%iter_len(x)` (fails unless
    /// `x` is iterable), `%destructured(o)` (fails for `undefined` and `null`) and
    /// `%rest(o, "a", ...)` (`o`'s own properties but those).
    fn intrinsic(&mut self, name: &ast::Ident, args: &[ast::ExprOrSpread]) -> Result<ExprValue> {
        match name.sym.as_str() {
            // Whether the `f.apply` this is an argument of is the prelude's.
            "%applies" => {
                let applied = self.applied.expect("asked in the arguments of an apply");
                let apply = self.read_hidden("%function_apply");
                Ok(self.value(Op::StrictEq(applied, apply), Type::Boolean))
            }
            "%iter_len" => {
                let value = self.expr(&args[0].expr)?.reg;
                Ok(self.value(Op::IterLen(value), Type::Number))
            }
            // A module namespace object: no prototype, a getter per export, not extensible.
            "%namespace_object" => {
                let null = self.emit(Op::Null);
                let op = Op::Native {
                    name: "createObject".into(),
                    args: vec![null],
                };
                Ok(self.value(op, Type::Value))
            }
            "%define_getter" => {
                let object = self.expr(&args[0].expr)?.reg;
                let key = self.expr(&args[1].expr)?.reg;
                let getter = self.expr(&args[2].expr)?.reg;
                let setter = self.emit(Op::Undefined);
                // A getter only (1); enumerable (2) and an export (16): described as a
                // writable data property.
                let which = self.emit(Op::ConstNumber(1.0));
                let flags = self.emit(Op::ConstNumber(18.0));
                let op = Op::Native {
                    name: "defineAccessor".into(),
                    args: vec![object, key, getter, setter, which, flags],
                };
                Ok(self.value(op, Type::Value))
            }
            "%seal_namespace" | "%seal_deferred" => {
                let object = self.expr(&args[0].expr)?.reg;
                let deferred = self.emit(if name.sym == *"%seal_deferred" { Op::ConstNumber(1.0) } else { Op::Undefined });
                let op = Op::Native {
                    name: "sealNamespace".into(),
                    args: vec![object, deferred],
                };
                Ok(self.value(op, Type::Value))
            }
            // `%call(f, this, ...args)`: `f` called with that `this`.
            "%call" => {
                let [callee, this, rest @ ..] = args else {
                    return Err(self.error(name, "%call needs a function and a receiver"));
                };
                let callee = self.expr(&callee.expr)?.reg;
                let this = self.expr(&this.expr)?.reg;
                self.call_with_this(callee, this, rest)
            }
            "%with_has" => {
                let [object, text] = args else {
                    return Err(self.error(name, "%with_has needs an object and a name"));
                };
                let ast::Expr::Lit(ast::Lit::Str(text)) = &*text.expr else {
                    return Err(self.error(name, "%with_has needs a literal name"));
                };
                let text = text.value.to_string_lossy().encode_utf16().collect();
                let object = self.expr(&object.expr)?.reg;
                Ok(self.value(Op::WithHas(object, text), Type::Boolean))
            }
            "%is_array" => {
                let value = self.expr(&args[0].expr)?.reg;
                let op = Op::Native {
                    name: self.context.array_check().into(),
                    args: vec![value],
                };
                Ok(self.value(op, Type::Value))
            }
            "%elements_after" => {
                let list = self.expr(&args[0].expr)?.reg;
                let from = self.expr(&args[1].expr)?.reg;
                let op = Op::Native { name: "elementsAfter".into(), args: vec![list, from] };
                Ok(self.value(op, Type::Value))
            }
            "%spread_array" => {
                let value = self.expr(&args[0].expr)?.reg;
                let op = Op::Native {
                    name: self.context.spread_check().into(),
                    args: vec![value],
                };
                Ok(self.value(op, Type::Value))
            }
            // The prelude's iterator helpers, called with `this` undefined.
            "%iterable" | "%get_iterator" | "%arguments_object" | "%mapped_arguments" | "%arguments_view" | "%argument_at" | "%sync_parameter" | "%with_object"
            | "%with_target" | "%eval_vars" | "%eval_declare" | "%eval_var" | "%eval_scope" | "%eval_given" | "%eval_object" | "%scope_objects"
            | "%runtime" | "%script_declare" | "%script_function" | "%script_vars" | "%script_let" => {
                let (op, _) = self.read(name)?;
                let callee = self.value(op, Type::Value).reg;
                let this = self.value(Op::Undefined, Type::Value).reg;
                self.call_with_this(callee, this, args)
            }
            "%named" => {
                let [text, value] = args else {
                    return Err(self.error(name, "%named needs a name and a value"));
                };
                if let ast::Expr::Lit(ast::Lit::Str(text)) = &*text.expr {
                    self.hint_name(&text.value.to_string_lossy(), &value.expr);
                }
                self.expr(&value.expr)
            }
            "%closing" => {
                let [record, value] = args else {
                    return Err(self.error(name, "%closing needs a record and a value"));
                };
                self.closing(&record.expr, &value.expr)
            }
            // The first, where the other names are declared and have no value yet.
            "%unread" => {
                let [value, names @ ..] = args else {
                    return Err(self.error(name, "%unread needs a value"));
                };
                self.scopes.push(Scope::default());
                for name in names {
                    if let ast::Expr::Ident(name) = &*name.expr {
                        self.declare(name, None, false)?;
                    }
                }
                let value = self.expr(&value.expr);
                self.scopes.pop();
                value
            }
            "%property_key" => {
                let key = self.property_key(&args[0].expr)?;
                Ok(ExprValue { reg: key, ty: Type::Value })
            }
            "%destructured" => {
                let value = self.expr(&args[0].expr)?.reg;
                let op = Op::Native {
                    name: "destructured".into(),
                    args: vec![value],
                };
                Ok(self.value(op, Type::Value))
            }
            "%rest" => {
                let src = self.expr(&args[0].expr)?.reg;
                let mut excluded = Vec::new();
                let mut dynamic_keys = Vec::new();
                for arg in &args[1..] {
                    match &*arg.expr {
                        ast::Expr::Lit(ast::Lit::Str(name)) => {
                            excluded.push(name.value.as_wtf8().to_ill_formed_utf16().collect());
                        }
                        other => {
                            dynamic_keys.push(self.expr(other)?.reg);
                        }
                    }
                }
                let target = self.emit(Op::NewObject);
                let result = self.emit(Op::CopyProps {
                    target,
                    src,
                    excluded,
                });
                for key in dynamic_keys {
                    self.emit(Op::Native {
                        name: "deleteProperty".into(),
                        args: vec![result, key],
                    });
                }
                Ok(ExprValue {
                    reg: result,
                    ty: Type::Value,
                })
            }
            "__vela_intrinsics" => {
                let classes = self.arguments(args)?;
                Ok(self.value(Op::Intrinsics(classes), Type::Value))
            }
            "__vela_stack" => Ok(self.value(Op::Stack, Type::String)),
            // `__vela_resume(generator, value, mode)`: runs a suspended generator.
            "__vela_resume" => {
                let [generator, value, mode] = args else {
                    return Err(self.error(name, "__vela_resume needs a generator, a value and a mode"));
                };
                let generator = self.expr(&generator.expr)?.reg;
                let value = self.expr(&value.expr)?.reg;
                let mode = self.expr(&mode.expr)?.reg;
                Ok(self.value(Op::Resume(generator, value, mode), Type::Value))
            }
            // `__vela_call(f, thisArg, ...args)`: `f` called with `this` = `thisArg`.
            "__vela_call" | "%with_call" => {
                let [callee, this, rest @ ..] = args else {
                    return Err(self.error(name, "__vela_call needs a function and a receiver"));
                };
                let written = with::called_name(&callee.expr);
                let mut callee = self.expr(&callee.expr)?.reg;
                let this = self.expr(&this.expr)?.reg;
                // An error about it says what the program wrote.
                if let Some(name) = written {
                    let slot = self.hidden_binding("%called");
                    self.name_slot(slot, name);
                    self.emit(Op::LocalInit(slot, callee));
                    callee = self.emit(Op::LocalGet(slot));
                }
                self.call_with_this(callee, this, rest)
            }
            "__vela_native" => {
                let Some((first, rest)) = args.split_first() else {
                    return Err(self.error(name, "__vela_native needs a name"));
                };
                let ast::Expr::Lit(ast::Lit::Str(native)) = &*first.expr else {
                    return Err(self.error(name, "__vela_native needs a literal name"));
                };
                let native = native.value.to_string_lossy().into_owned();
                if native == "callee" {
                    return Ok(self.value(Op::Callee, Type::Value));
                }
                let args = self.arguments(rest)?;
                if let ("isPrimitive", [value]) = (native.as_str(), args.as_slice()) {
                    return Ok(self.value(Op::Primitive(*value), Type::Boolean));
                }
                Ok(self.value(Op::Native { name: native, args }, Type::Value))
            }
            _ => Err(self.error(name, "unknown name")),
        }
    }

    /// `[a, b]`: elements in order. With holes, spread, or very large literals, built step by step.
    fn array_literal(&mut self, literal: &ast::ArrayLit, inferred: Option<String>) -> Result<ExprValue> {
        if literal.elems.len() > 256
            || literal
                .elems
                .iter()
                .any(|element| element.as_ref().is_none_or(|element| element.spread.is_some()))
        {
            let array = self.spread_array(literal.elems.iter().map(Option::as_ref), inferred.as_deref())?;
            return Ok(ExprValue {
                reg: array,
                ty: Type::Value,
            });
        }
        let mut items = Vec::with_capacity(literal.elems.len());
        for element in literal.elems.iter().flatten() {
            if element.spread.is_some() {
                return Err(self.error(element, "array spread is unsupported"));
            }
            self.inferred_name = inferred.clone();
            items.push(self.expr(&element.expr)?.reg);
        }
        Ok(self.value(Op::NewArray(items), Type::Value))
    }

    /// Constructor-like enclosing function name (upper-case first letter, or a class
    /// constructor without `"new "`), prefixed onto inferred member-assignment names.
    fn enclosing_ctor_prefix(&self) -> Option<&str> {
        if let Some(class_name) = self.display.strip_prefix("new ") {
            let last = class_name.rsplit('.').next().unwrap_or(class_name);
            return (class_name != "<anonymous>" && last.starts_with(|c: char| c.is_uppercase()))
                .then_some(class_name);
        }
        (!self.display.contains('.')
            && !self.display.contains(' ')
            && self.display.starts_with(|c: char| c.is_uppercase()))
        .then_some(self.display.as_str())
    }

    /// Dotted trace name inferred from assigning to `member`, chained onto `outer` (or
    /// prefixed with the enclosing constructor's name).
    fn member_inferred(&self, outer: Option<String>, member: &ast::MemberExpr) -> Option<String> {
        let mut parts = Vec::new();
        inferred_member_segments(member, &mut parts);
        if parts.is_empty() {
            return outer;
        }
        let joined = parts.join(".");
        Some(match outer {
            Some(prefix) => format!("{prefix}.{joined}"),
            None => match self.enclosing_ctor_prefix() {
                Some(ctor) => format!("{ctor}.{joined}"),
                None => joined,
            },
        })
    }

    /// `object.name` or `object[key]`, with the object and key evaluated.
    fn member_place(&mut self, member: &ast::MemberExpr) -> Result<Place> {
        let object = self.expr(&member.obj)?.reg;
        self.place_on(object, &member.prop)
    }

    /// The place `prop` names on `object`; a computed key is evaluated here.
    fn place_on(&mut self, object: Reg, prop: &ast::MemberProp) -> Result<Place> {
        Ok(match prop {
            ast::MemberProp::Ident(name) => Place::Prop(object, name.sym.encode_utf16().collect()),
            ast::MemberProp::Computed(computed) => match &*computed.expr {
                // `o["a"]` is `o.a`: a named site with an inline cache.
                ast::Expr::Lit(ast::Lit::Str(name)) => {
                    Place::Prop(object, name.value.as_wtf8().to_ill_formed_utf16().collect())
                }
                key => Place::Index(object, self.expr(key)?.reg),
            },
            ast::MemberProp::PrivateName(name) => Place::Private(object, self.private_key(name)?),
        })
    }

    /// Reads `place` as an expression value.
    fn load(&mut self, place: &Place) -> Result<ExprValue> {
        Ok(match place {
            Place::Local(name) => {
                let (op, ty) = self.read(name)?;
                self.value(op, ty)
            }
            Place::Prop(object, name) => self.value(Op::GetProp(*object, name.clone()), Type::Value),
            Place::Index(object, key) => self.value(Op::GetIndex(*object, *key), Type::Value),
            Place::Private(object, key) => self.value(
                Op::Native {
                    name: "privateGet".into(),
                    args: vec![*object, *key],
                },
                Type::Value,
            ),
            Place::Super { home, receiver, key, named } => {
                let reg = self.super_read(*home, *key, *named, *receiver);
                ExprValue { reg, ty: Type::Value }
            }
        })
    }

    /// `delete o.x`, `delete o[k]`: `true`, or for what cannot be deleted a `TypeError`
    /// (`false` in sloppy code).
    /// Deleting anything but a property is `true` and does nothing but evaluate it.
    fn delete(&mut self, unary: &ast::UnaryExpr) -> Result<ExprValue> {
        let target = unary.arg.unwrap_parens();
        if let ast::Expr::OptChain(chain) = target
            && let ast::OptChainBase::Member(member) = &*chain.base
        {
            let kept = self.live.len();
            let mut nullish = Way { block: self.block(), live: self.live.clone() };
            let object = match &*member.obj {
                ast::Expr::OptChain(inner) => self.chain_or(inner, &mut nullish)?,
                object => self.expr(object)?,
            };
            if chain.optional {
                self.unless_nullish(object.reg, &mut nullish);
            }
            let deleted = self.delete_member(object.reg, member)?;
            let join = self.block();
            let mut arms = vec![self.arm_end(kept, deleted, join)];
            self.follow(nullish);
            let nothing = self.value(Op::ConstBoolean(true), Type::Boolean);
            arms.push(self.arm_end(kept, nothing, join));
            return Ok(self.join(join, &arms));
        }
        let ast::Expr::Member(member) = target else {
            // A `ReferenceError`, once the key is worked out.
            if let ast::Expr::SuperProp(member) = target {
                self.super_place(member)?;
                let key_place = match &member.prop {
                    ast::SuperProp::Computed(key) => self.last_place(&key.expr),
                    ast::SuperProp::Ident(_) => None,
                };
                self.loc = key_place.unwrap_or(self.started);
                let op = Op::CallValue { callee: self.read_hidden("%delete_super"), args: vec![] };
                return Ok(self.value(op, Type::Value));
            }
            if let ast::Expr::Ident(name) = target {
                if !self.context.source.sloppy {
                    return Err(self.error(name, "deleting a variable is not allowed in strict mode"));
                }
                // A local `var`, `let`, `const` or parameter is not configurable, so
                // sloppy `delete` returns false and leaves the binding.
                if self.binding(name.sym.as_str()).is_some_and(|binding| !binding.global) {
                    return Ok(self.value(Op::ConstBoolean(false), Type::Boolean));
                }
                let helper = self.read_hidden("%delete_name");
                let key = self.emit(Op::ConstString(name.sym.encode_utf16().collect()));
                let op = Op::CallValue {
                    callee: helper,
                    args: vec![key],
                };
                return Ok(self.value(op, Type::Boolean));
            }
            self.expr(target)?;
            return Ok(self.value(Op::ConstBoolean(true), Type::Boolean));
        };
        let object = self.expr(&member.obj)?.reg;
        self.delete_member(object, member)
    }

    /// Deletes the property `member` names from `object`.
    fn delete_member(&mut self, object: Reg, member: &ast::MemberExpr) -> Result<ExprValue> {
        let key = match self.place_on(object, &member.prop)? {
            Place::Prop(_, name) => self.emit(Op::ConstString(name)),
            Place::Index(_, key) => key,
            Place::Local(_) => unreachable!("a member is never a local"),
            Place::Private(..) => return Err(self.error(member, "SyntaxError: Private fields can not be deleted")),
            Place::Super { .. } => unreachable!("delete is not a super property"),
        };
        let key_place = member.prop.as_computed().and_then(|key| self.last_place(&key.expr));
        self.loc = key_place.or_else(|| self.last_place(&member.obj)).unwrap_or(self.started);
        let op = Op::CallValue {
            callee: self.read_hidden(if self.meta.sloppy { "%delete_sloppy" } else { "%delete_strict" }),
            args: vec![object, key],
        };
        Ok(self.value(op, Type::Value))
    }

    /// `a?.b`, `a?.[k]`, `f?.(x)` and the chains they start: when the value before a `?.`
    /// is `null` or `undefined`, the whole chain is `undefined` and the rest of it is not
    /// evaluated.
    fn opt_chain(&mut self, chain: &ast::OptChainExpr) -> Result<ExprValue> {
        let kept = self.live.len();
        let mut nullish = Way { block: self.block(), live: self.live.clone() };
        let join = self.block();
        let value = self.chain_or(chain, &mut nullish)?;
        let mut arms = vec![self.arm_end(kept, value, join)];
        self.follow(nullish);
        let undefined = self.value(Op::Undefined, Type::Value);
        arms.push(self.arm_end(kept, undefined, join));
        Ok(self.join(join, &arms))
    }

    /// The function `(a?.b)` is as a callee, and the object it was read from: it is called
    /// with that, though the parentheses end the chain.
    fn grouped_chain(&mut self, callee: &ast::Expr) -> Result<Option<(Reg, Reg)>> {
        let ast::Expr::OptChain(chain) = callee else { return Ok(None) };
        let ast::OptChainBase::Member(member) = &*chain.base else { return Ok(None) };
        let way = |this: &mut Self| Way { block: this.block(), live: this.live.clone() };
        let (mut nullish, mut join) = (way(self), way(self));
        let object = match &*member.obj {
            ast::Expr::OptChain(inner) => self.chain_or(inner, &mut nullish)?,
            object => self.expr(object)?,
        };
        if chain.optional {
            self.unless_nullish(object.reg, &mut nullish);
        }
        let place = self.place_on(object.reg, &member.prop)?;
        self.loc = self.context.source.dot_before(member.prop.span()).unwrap_or(self.loc);
        let method = self.load(&place)?.reg;
        let mut found = self.way(&mut join);
        found.args.extend([method, object.reg]);
        self.seal(Terminator::Jump(found));
        self.follow(nullish);
        let undefined = self.emit(Op::Undefined);
        let mut nothing = self.way(&mut join);
        nothing.args.extend([undefined, undefined]);
        self.seal(Terminator::Jump(nothing));
        let (method, this) = (self.reg(), self.reg());
        join.live.extend([(method, Type::Value), (this, Type::Value)]);
        self.follow(join);
        Ok(Some((method, this)))
    }

    /// The value of `chain` when nothing before a `?.` in it is `null` or `undefined`:
    /// `nullish` is where it goes otherwise.
    fn chain_or(&mut self, chain: &ast::OptChainExpr, nullish: &mut Way) -> Result<ExprValue> {
        // swc nests the chain outside in: each link after the first `?.` is its own
        // `OptChainExpr`. Collect the links back to the base, then reverse them.
        let mut links = Vec::new();
        let mut node = chain;
        let base = loop {
            let next = match &*node.base {
                ast::OptChainBase::Member(member) => {
                    links.push((node.optional, Link::Member(&member.prop)));
                    &*member.obj
                }
                ast::OptChainBase::Call(call) => {
                    let at = if node.optional {
                        self.context.source.operator_after(call.callee.span())
                    } else {
                        self.context.source.call_position(&call.callee)
                    };
                    links.push((node.optional, Link::Call(&call.args, at)));
                    &*call.callee
                }
            };
            match next {
                ast::Expr::OptChain(inner) => node = inner,
                base => break base,
            }
        };
        // `o.m?.()` calls with `this` = `o`: start the chain at `o`. So does `(o.m)?.()`.
        let called = matches!(links.last(), Some((_, Link::Call(..))));
        if called
            && let Some((method, this)) = self.grouped_chain(base.unwrap_parens())?
        {
            links.reverse();
            return self.chain_links(ExprValue { reg: method, ty: Type::Value }, Some(this), &links, nullish);
        }
        if called
            && let ast::Expr::SuperProp(member) = base.unwrap_parens()
        {
            links.reverse();
            let method = self.super_get(member)?;
            let this = self.this_value();
            return self.chain_links(ExprValue { reg: method, ty: Type::Value }, Some(this), &links, nullish);
        }
        let base = match (if called { base.unwrap_parens() } else { base }, links.last()) {
            (ast::Expr::Member(member), Some((_, Link::Call(..)))) => {
                links.push((false, Link::Member(&member.prop)));
                &*member.obj
            }
            _ => base,
        };
        links.reverse();
        let value = self.expr(base)?;
        self.chain_links(value, None, &links, nullish)
    }

    /// Goes to `nullish` when `value` is `null` or `undefined`.
    fn unless_nullish(&mut self, value: Reg, nullish: &mut Way) {
        // `== null` holds for exactly those two.
        let null = self.emit(Op::Null);
        let condition = self.emit(Op::LooseEq(value, null));
        let next = self.block();
        let on_true = self.way(nullish);
        let on_false = Target { block: next, args: self.live.iter().map(|&(reg, _)| reg).collect() };
        self.seal(Terminator::Branch { condition, on_true, on_false });
        self.open_with(next, self.live.clone());
    }

    /// Applies `links` to `value`, which was read from `this` when it came from a member.
    fn chain_links(
        &mut self,
        value: ExprValue,
        this: Option<Reg>,
        links: &[(bool, Link<'_>)],
        nullish: &mut Way,
    ) -> Result<ExprValue> {
        let Some(((optional, link), rest)) = links.split_first() else {
            return Ok(value);
        };
        if *optional {
            self.unless_nullish(value.reg, nullish);
        }
        self.chain_link(value, this, link, rest, nullish)
    }

    fn chain_link(
        &mut self,
        value: ExprValue,
        this: Option<Reg>,
        link: &Link<'_>,
        rest: &[(bool, Link<'_>)],
        nullish: &mut Way,
    ) -> Result<ExprValue> {
        match *link {
            Link::Member(prop) => {
                let place = self.place_on(value.reg, prop)?;
                self.loc = self.context.source.dot_before(prop.span()).unwrap_or(self.loc);
                // `.name(...)` without `?.` between: a method call, as outside chains.
                if let (Place::Prop(object, name), Some(((false, Link::Call(args, _)), after))) =
                    (&place, rest.split_first())
                {
                    let (object, name) = (*object, name.clone());
                    let source = &self.context.source;
                    let at = match prop {
                        ast::MemberProp::Ident(name) => source.method_position(name, true),
                        prop => source.locate(prop.span()),
                    };
                    let at = at.unwrap_or(self.loc);
                    if source.apart_from_call(prop, true) || !self.calm(args) {
                        let method = self.load(&place)?.reg;
                        self.loc = at;
                        let result = self.call_with_this(method, object, args)?;
                        return self.chain_links(result, None, after, nullish);
                    }
                    self.loc = at;
                    let op = if has_spread(args) {
                        let args = self.call_array(args)?;
                        Op::CallMethodSpread { object, name, args }
                    } else {
                        let args = self.arguments(args)?;
                        Op::CallMethod { object, name, args }
                    };
                    let result = self.value(op, Type::Value);
                    return self.chain_links(result, None, after, nullish);
                }
                let read = self.load(&place)?;
                self.chain_links(read, Some(value.reg), rest, nullish)
            }
            Link::Call(args, at) => {
                self.loc = at.unwrap_or(self.loc);
                let this = match this {
                    Some(this) => this,
                    None => self.emit(Op::Undefined),
                };
                let result = self.call_with_this(value.reg, this, args)?;
                self.chain_links(result, None, rest, nullish)
            }
        }
    }

    /// Writes `value` (the last live value) to `place`; the result is `value`.
    fn assign(&mut self, place: &Place, value: ExprValue) -> ExprValue {
        match place {
            // Assigning a name nothing declares, or a `const`, throws when it runs.
            Place::Local(name) => match self.binding(name.sym.as_str()) {
                // A function of another module.
                None if self.context.symbols.contains_key(name.sym.as_str()) => {
                    self.fail_at_runtime("assignConst", &name.sym);
                    value
                }
                // The global object's property, when it has one.
                None if self.context.global("%global_set").is_some() => {
                    self.write_free(&name.sym, value.reg);
                    value
                }
                None => {
                    self.fail_at_runtime("notDefined", &name.sym);
                    value
                }
                // The prelude's own binding is fixed; the global object's property is not.
                Some(binding) if !binding.mutable && !(binding.global && self.live_global(name.sym.as_str())) => {
                    if binding.kind != Declared::OwnName || !self.meta.sloppy {
                        // One that has no value yet fails as a read of it does.
                        if binding.kind != Declared::OwnName {
                            let live = self.live.len();
                            if let Ok(value) = self.load(place) {
                                self.emit(Op::Truthy(value.reg));
                            }
                            self.live.truncate(live);
                        }
                        self.fail_at_runtime("assignConst", &name.sym);
                    }
                    value
                }
                Some(_) => self.store(name.sym.as_str(), value, false),
            },
            Place::Prop(object, name) => {
                // In sloppy code the VM passes over a write that fails (`Vm::skip_sloppy_write`).
                self.emit(Op::SetProp(*object, name.clone(), value.reg));
                value
            }
            Place::Index(object, key) => {
                self.emit(Op::SetIndex(*object, *key, value.reg));
                value
            }
            Place::Private(object, key) => {
                self.emit(Op::Native {
                    name: "privateSet".into(),
                    args: vec![*object, *key, value.reg],
                });
                value
            }
            Place::Super { home, receiver, key, .. } => {
                let helper = self.read_hidden("%super_set");
                let strict = self.emit(Op::ConstBoolean(!self.meta.sloppy));
                self.emit(Op::CallValue {
                    callee: helper,
                    args: vec![*home, *key, value.reg, *receiver, strict],
                });
                value
            }
        }
    }

    /// `{ a: 1, b, "c": 2, [k]: 3 }`: properties are added in source order.
    fn object_literal(&mut self, literal: &ast::ObjectLit) -> Result<ExprValue> {
        // `{ __proto__: null, ... }` creates a null-prototype object directly instead of
        // allocating with `Object.prototype` and invoking the `__proto__` setter.
        let is_proto_key = |key: &ast::PropName| match key {
            ast::PropName::Ident(name) => name.sym == "__proto__",
            ast::PropName::Str(name) => name.value.as_wtf8().to_ill_formed_utf16().eq("__proto__".encode_utf16()),
            _ => false,
        };
        let mut proto_null = None;
        let mut proto_count = 0usize;
        for (at, property) in literal.props.iter().enumerate() {
            if let ast::PropOrSpread::Prop(property) = property
                && let ast::Prop::KeyValue(pair) = &**property
                && is_proto_key(&pair.key)
            {
                proto_count += 1;
                if matches!(pair.value.unwrap_parens(), ast::Expr::Lit(ast::Lit::Null(_))) {
                    proto_null = Some(at);
                }
            }
        }
        let null_proto = if proto_count == 1 { proto_null } else { None };
        // One that comes first is there from the start too.
        let first = literal.props.first().and_then(|property| match property {
            ast::PropOrSpread::Prop(property) => match &**property {
                ast::Prop::KeyValue(pair) if proto_count == 1 && is_proto_key(&pair.key) => Some(&pair.value),
                _ => None,
            },
            ast::PropOrSpread::Spread(_) => None,
        });
        let object = if let (None, Some(proto)) = (null_proto, first) {
            let proto = self.expr(proto)?.reg;
            let made = self.value(Op::NewObjectProto(proto), Type::Value);
            // The object takes the place of the prototype among the live values.
            self.live.remove(self.live.len() - 2);
            made
        } else if null_proto.is_some() {
            let null = self.emit(Op::Null);
            self.value(Op::NewObjectProto(null), Type::Value)
        } else {
            self.value(Op::NewObject, Type::Value)
        };
        let home = literal_home(self.context.names, literal);
        for (at, property) in literal.props.iter().enumerate() {
            if null_proto == Some(at) || at == 0 && first.is_some() {
                continue;
            }
            let property = match property {
                ast::PropOrSpread::Prop(property) => property,
                ast::PropOrSpread::Spread(spread) => {
                    let src = self.expr(&spread.expr)?.reg;
                    self.emit(Op::CopyProps {
                        target: object.reg,
                        src,
                        excluded: Vec::new(),
                    });
                    continue;
                }
            };
            match &**property {
                // `{ __proto__ }` is an own property; only `__proto__: value` (below) is not.
                ast::Prop::Shorthand(name) if name.sym == "__proto__" => {
                    let (op, ty) = self.read(name)?;
                    let value = self.value(op, ty);
                    self.define_with(object.reg, Key::Name(name.sym.encode_utf16().collect()), value.reg, 7);
                }
                ast::Prop::Shorthand(name) => {
                    let (op, ty) = self.read(name)?;
                    let value = self.value(op, ty);
                    let name = name.sym.encode_utf16().collect();
                    // Defined, so a getter on the prototype does not intercept it.
                    self.define_with(object.reg, Key::Name(name), value.reg, 7);
                }
                ast::Prop::KeyValue(property) => {
                    let name: Option<Vec<u16>> = match &property.key {
                        ast::PropName::Ident(name) => Some(name.sym.encode_utf16().collect()),
                        ast::PropName::Str(name) => {
                            Some(name.value.as_wtf8().to_ill_formed_utf16().collect())
                        }
                        _ => None,
                    };
                    match name {
                        // `__proto__: value` sets the prototype to an object or null and
                        // ignores anything else, without the `__proto__` setter.
                        Some(name) => {
                            let proto = is_proto_key(&property.key);
                            if !proto && anonymous_function(&property.value) {
                                self.name_next(Some(String::from_utf16_lossy(&name)));
                            }
                            let value = self.expr(&property.value)?;
                            // Any other name is an own data property, even if the prototype
                            // has a getter.
                            if proto {
                                self.emit(Op::Native { name: "literalPrototype".into(), args: vec![object.reg, value.reg] });
                            } else {
                                self.define_with(object.reg, Key::Name(name), value.reg, 7);
                            }
                        }
                        None => {
                            let key = match &property.key {
                                // The VM converts the number to its name.
                                ast::PropName::Num(n) => self.value(Op::ConstNumber(n.value), Type::Number).reg,
                                ast::PropName::Computed(computed) => self.property_key(&computed.expr)?,
                                key => return Err(self.error(key, "unsupported property name")),
                            };
                            let named = anonymous_function(&property.value);
                            if named {
                                self.name_next(static_key(&property.key));
                            }
                            let value = self.expr(&property.value)?;
                            let key = match &property.key {
                                ast::PropName::Computed(_) if named && static_key(&property.key).is_none() => {
                                    self.name_by_key(value.reg, key, "")
                                }
                                _ => key,
                            };
                            // Defined, so a computed `"__proto__"` is an own property.
                            self.define_with(object.reg, Key::Value(key), value.reg, 7);
                        }
                    }
                }
                ast::Prop::Method(method) => {
                    let key = self.key(&method.key)?;
                    self.name_next(static_key(&method.key));
                    self.method_source(method.key.span(), method.function.span.hi);
                    let closure = if home {
                        self.with_home(object.reg, |this| this.method(&method.function, late::Form::Property))?
                    } else {
                        self.method(&method.function, late::Form::Property)?
                    };
                    let key = self.computed_name(&method.key, key, closure.reg, "");
                    self.define_with(object.reg, key, closure.reg, 7);
                }
                // Accessors in a literal: enumerable and configurable.
                ast::Prop::Getter(getter) => {
                    let key = self.key(&getter.key)?;
                    self.name_next(static_key(&getter.key).map(|name| format!("get {name}")));
                    self.source_next = Some(getter.span);
                    let closure = if home {
                        self.with_home(object.reg, |this| this.method(&getter.function, late::Form::Property))?
                    } else {
                        self.method(&getter.function, late::Form::Property)?
                    };
                    let key = self.computed_name(&getter.key, key, closure.reg, "get");
                    self.define_accessor(object.reg, key, Some(closure.reg), None, 2 | 4);
                }
                ast::Prop::Setter(setter) => {
                    let key = self.key(&setter.key)?;
                    self.name_next(static_key(&setter.key).map(|name| format!("set {name}")));
                    self.source_next = Some(setter.span);
                    let closure = if home {
                        self.with_home(object.reg, |this| this.method(&setter.function, late::Form::Property))?
                    } else {
                        self.method(&setter.function, late::Form::Property)?
                    };
                    let key = self.computed_name(&setter.key, key, closure.reg, "set");
                    self.define_accessor(object.reg, key, None, Some(closure.reg), 2 | 4);
                }
                other => return Err(self.error(other, "unsupported property")),
            }
        }
        Ok(object)
    }

    fn expr(&mut self, expression: &ast::Expr) -> Result<ExprValue> {
        let outer = self.loc;
        let first = expression.as_ident().and_then(|name| self.first_place(name));
        if let Some(loc) = first.or_else(|| self.context.source.locate(expression.span())) {
            self.loc = loc;
        }
        let result = self.expr_at(expression);
        self.loc = outer;
        result
    }

    fn expr_at(&mut self, expression: &ast::Expr) -> Result<ExprValue> {
        // Consumed only by anonymous functions/arrows/classes or passed through wrappers.
        let inferred = self.inferred_name.take();
        if let Some(value) = constant::of_operator(expression) {
            let (op, ty) = match value {
                Constant::Number(value) => (Op::ConstNumber(value), Type::Number),
                Constant::Boolean(value) => (Op::ConstBoolean(value), Type::Boolean),
                Constant::String(units) => (Op::ConstString(units), Type::String),
            };
            return Ok(self.value(op, ty));
        }
        let (op, ty) = match expression {
            ast::Expr::Ident(ident) => self.read(ident)?,
            ast::Expr::Lit(ast::Lit::Num(value)) => (Op::ConstNumber(value.value), Type::Number),
            ast::Expr::Lit(ast::Lit::BigInt(value)) => (Op::ConstBigInt(value.value.to_string()), Type::Value),
            ast::Expr::Lit(ast::Lit::Str(value)) => (
                Op::ConstString(value.value.as_wtf8().to_ill_formed_utf16().collect()),
                Type::String,
            ),
            ast::Expr::Lit(ast::Lit::Bool(value)) => (Op::ConstBoolean(value.value), Type::Boolean),
            ast::Expr::Lit(ast::Lit::Null(_)) => (Op::Null, Type::Value),
            // A new RegExp each time it is evaluated (the prelude's `regexpLiteral`).
            ast::Expr::Lit(ast::Lit::Regex(regex)) => {
                let helper = self.read_hidden("%regexp_literal");
                let pattern = self.value(Op::ConstString(regex.exp.as_str().encode_utf16().collect()), Type::String).reg;
                let flags = self.value(Op::ConstString(regex.flags.as_str().encode_utf16().collect()), Type::String).reg;
                (
                    Op::CallValue {
                        callee: helper,
                        args: vec![pattern, flags],
                    },
                    Type::Value,
                )
            }
            ast::Expr::Paren(value) => {
                self.inferred_name = inferred;
                return self.expr(&value.expr);
            }
            ast::Expr::TsAs(value) => {
                self.inferred_name = inferred;
                return self.expr(&value.expr);
            }
            ast::Expr::TsNonNull(value) => {
                self.inferred_name = inferred;
                return self.expr(&value.expr);
            }
            ast::Expr::TsSatisfies(value) => {
                self.inferred_name = inferred;
                return self.expr(&value.expr);
            }
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::Delete => {
                return self.delete(unary);
            }
            // `typeof x` for a name nothing declares, or a live global, is "undefined"
            // when that global is absent, not an error. A vm sandbox hides Node globals
            // such as `process`, and `typeof process` there must not throw.
            ast::Expr::Unary(unary)
                if unary.op == ast::UnaryOp::TypeOf
                    && matches!(unary.arg.unwrap_parens(), ast::Expr::Ident(name) if self.typeof_reads_global(&name.sym)) =>
            {
                match unary.arg.unwrap_parens() {
                    ast::Expr::Ident(name) if self.context.global("%global_peek").is_some() && !self.context.source.host => {
                        let read = self.read_free(&name.sym, "%global_peek");
                        let value = self.emit(read);
                        (Op::TypeOf(value), Type::String)
                    }
                    ast::Expr::Ident(name) if self.context.global("%main_global_typeof").is_some() => {
                        let helper = self.read_hidden("%main_global_typeof");
                        let key = self.emit(Op::ConstString(name.sym.encode_utf16().collect()));
                        (
                            Op::CallValue {
                                callee: helper,
                                args: vec![key],
                            },
                            Type::Value,
                        )
                    }
                    _ => (Op::ConstString("undefined".encode_utf16().collect()), Type::String),
                }
            }
            ast::Expr::Unary(unary) => {
                let value = self.expr(&unary.arg)?;
                let number = value.ty == Type::Number;
                match unary.op {
                    ast::UnaryOp::Minus if number => (Op::NumberNeg(value.reg), Type::Number),
                    // A BigInt negates to a BigInt.
                    ast::UnaryOp::Minus => (Op::JsNeg(value.reg), Type::Value),
                    // `+x` is ToNumber(x), and `x - 0` is exactly that, -0 and NaN included.
                    ast::UnaryOp::Plus if number => {
                        let zero = self.emit(Op::ConstNumber(0.0));
                        (Op::NumberSub(value.reg, zero), Type::Number)
                    }
                    ast::UnaryOp::Plus => (Op::JsUnary(UnaryOp::ToNumber, value.reg), Type::Number),
                    ast::UnaryOp::Bang => (Op::Not(value.reg), Type::Boolean),
                    ast::UnaryOp::TypeOf => (Op::TypeOf(value.reg), Type::String),
                    ast::UnaryOp::Void => (Op::Undefined, Type::Value),
                    ast::UnaryOp::Tilde => (Op::JsBitNot(value.reg), vela_ir::arithmetic(value.ty, Type::Value)),
                    _ => return Err(self.error(unary, "unsupported unary operator")),
                }
            }
            ast::Expr::Cond(conditional) => return self.conditional(conditional, inferred),
            ast::Expr::Yield(expression) => return self.yield_expr(expression),
            ast::Expr::Await(expression) => return self.await_expr(expression),
            ast::Expr::Tpl(template) => return self.template(template),
            ast::Expr::TaggedTpl(tagged) => return self.tagged_template(tagged),
            ast::Expr::MetaProp(meta) if meta.kind == ast::MetaPropKind::NewTarget => {
                return Ok(match self.binding("%new_target") {
                    Some(binding) => self.value(Op::LocalGet(binding.slot), Type::Value),
                    // Outside a function (a class field's initializer, say): undefined.
                    None => self.value(Op::Undefined, Type::Value),
                });
            }
            // `a, b`: evaluates both, the value is `b`.
            ast::Expr::Seq(sequence) => {
                let (last, before) = sequence.exprs.split_last().expect("a sequence has at least one expression");
                self.effects(before, 0)?;
                if !before.is_empty() {
                    self.starts_with(last.span(), last);
                }
                self.inferred_name = inferred;
                return self.expr(last);
            }
            ast::Expr::Update(update) => return self.update(update),
            ast::Expr::Arrow(arrow) if !arrow.is_generator => {
                if self.name_hint.is_none()
                    && let Some(name) = inferred
                {
                    self.name_hint = Some(name);
                    self.js_name_next = Some(String::new());
                }
                let params: Vec<_> = arrow.params.iter().collect();
                let names = self.context.names;
                let mentions: Option<NameSet> = match names.arrow(arrow) {
                    Some(known) => known.map(Into::into),
                    None => Mentions::of(names, |names| names.arrow_body(arrow)).map(Into::into),
                };
                self.length_hint(arrow.span);
                self.source_next = Some(arrow.span);
                self.async_next = arrow.is_async;
                self.strict_method_next =
                    matches!(&*arrow.body, ast::ArrowFunctionBody::FunctionBody(body) if opens_strict(&self.context.source, body.span));
                return self.closure_of(Some(arrow.into()), &params, mentions, false, &|child| child.arrow_body(arrow));
            }
            ast::Expr::Fn(function) => match &function.ident {
                None => {
                    if self.name_hint.is_none()
                        && let Some(name) = inferred
                    {
                        self.name_hint = Some(name);
                        self.js_name_next = Some(String::new());
                    }
                    return self.function_expr(&function.function);
                }
                Some(name) => return self.named_function_expr(name, &function.function),
            },
            ast::Expr::Bin(binary)
                if matches!(
                    binary.op,
                    ast::BinaryOp::LogicalAnd
                        | ast::BinaryOp::LogicalOr
                        | ast::BinaryOp::NullishCoalescing
                ) =>
            {
                return self.logical(binary, inferred);
            }
            // `#x in object`: whether the object has that private member.
            ast::Expr::Bin(binary)
                if binary.op == ast::BinaryOp::In && matches!(&*binary.left, ast::Expr::PrivateName(_)) =>
            {
                let ast::Expr::PrivateName(name) = &*binary.left else {
                    unreachable!("matched above")
                };
                let object = self.expr(&binary.right)?.reg;
                let key = self.private_key(name)?;
                // A native call's result is a Value to the IR; `Truthy` makes the boolean it
                // is one, so a `&&` or `?:` that joins it with other booleans type-checks.
                let has = self.emit(Op::Native {
                    name: "privateHas".into(),
                    args: vec![object, key],
                });
                (Op::Truthy(has), Type::Boolean)
            }
            ast::Expr::Bin(binary) => {
                if let Some(joined) = self.addition(binary)? {
                    return Ok(joined);
                }
                let left = self.expr(&binary.left)?;
                let right = self.expr(&binary.right)?;
                // At the operator, as V8 places it in stack traces; `expr` restores `loc`.
                if let Some(loc) = self.context.source.operator_after(binary.left.span()) {
                    self.loc = loc;
                }
                self.binary(binary.op, left, right, binary)?
            }
            ast::Expr::Assign(assignment) if assignment.op == ast::AssignOp::Assign => {
                let place = self.place(&assignment.left, assignment)?;
                if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) = &assignment.left {
                    self.inferred_name = self.member_inferred(inferred, member);
                }
                self.name_assigned(assignment);
                let value = self.expr(&assignment.right)?;
                self.loc = self.context.source.position(expression).unwrap_or(self.loc);
                return Ok(self.assign(&place, value));
            }
            ast::Expr::Object(literal) => return self.object_literal(literal),
            ast::Expr::Array(literal) => return self.array_literal(literal, inferred),
            ast::Expr::This(_) => {
                let this = self.this_value();
                // Live like any value, so a later `?:` or `&&` in the statement carries it.
                self.live.push((this, Type::Value));
                return Ok(ExprValue {
                    reg: this,
                    ty: Type::Value,
                });
            }
            ast::Expr::SuperProp(member) => {
                let value = self.super_get(member)?;
                self.live.push((value, Type::Value));
                return Ok(ExprValue {
                    reg: value,
                    ty: Type::Value,
                });
            }
            ast::Expr::Class(class) => {
                if let Some(name) = &class.ident {
                    self.name_hint = Some(name.sym.to_string());
                } else if self.name_hint.is_none()
                    && let Some(name) = inferred
                {
                    self.name_hint = Some(name);
                    self.js_name_next = Some(String::new());
                }
                return self.class(&class.class, class.ident.as_ref());
            }
            ast::Expr::New(new) => {
                let callee = self.expr(&new.callee)?.reg;
                let args = new.args.as_deref().unwrap_or_default();
                if let Some(site) = self.made_site(new.span) {
                    return self.made_call(site, new.span, callee, None, args);
                }
                let spread = has_spread(args);
                let regs = if spread {
                    vec![self.spread_array(args.iter().map(Some), None)?]
                } else {
                    self.arguments(args)?
                };
                let prototype = self.emit(Op::NewPrototype(callee));
                let object = self.emit(Op::NewInstance(callee, prototype));
                let result = if spread {
                    self.emit(Op::CallSpread {
                        callee,
                        this: object,
                        args: regs[0],
                        lead: Vec::new(),
                    })
                } else {
                    self.emit(Op::CallThis {
                        callee,
                        this: object,
                        args: regs,
                    })
                };
                (Op::ConstructResult(result, object), Type::Value)
            }
            ast::Expr::Member(member) => {
                let place = self.member_place(member)?;
                self.loc = self.context.source.position(expression).unwrap_or(self.loc);
                return self.load(&place);
            }
            ast::Expr::OptChain(chain) => return self.opt_chain(chain),
            ast::Expr::Assign(assignment) => return self.compound_assignment(assignment, inferred),
            ast::Expr::Call(call) => {
                if let ast::Callee::Super(_) = &call.callee {
                    return self.super_call(call);
                }
                let ast::Callee::Expr(callee) = &call.callee else {
                    return Err(self.error(call, "unsupported call target"));
                };
                if let Some(site) = self.made_site(call.span) {
                    let (this, function) = match callee.unwrap_parens() {
                        ast::Expr::Member(member) => {
                            let object = self.expr(&member.obj)?.reg;
                            let name = "Function".encode_utf16().collect();
                            (object, self.value(Op::GetProp(object, name), Type::Value).reg)
                        }
                        callee => {
                            let function = self.expr(callee)?.reg;
                            (self.value(Op::Undefined, Type::Value).reg, function)
                        }
                    };
                    self.loc = self.context.source.call_position(callee).unwrap_or(self.loc);
                    return self.made_call(site, call.span, function, Some(this), &call.args);
                }
                // `(o.f)()` is called with `o`, as `o.f()` is.
                let written = callee;
                let callee = written.unwrap_parens();
                if let Some((method, this)) = self.grouped_chain(callee)? {
                    self.loc = self.context.source.call_position(written).unwrap_or(self.loc);
                    return self.call_with_this(method, this, &call.args);
                }
                // The compiler's own operations; a `%` name it declared (CommonJS's
                // `%cjs_load`) is an ordinary call. Host built-ins call `__vela_native`
                // the way the prelude does.
                let host_builtin = self.context.prelude || self.context.source.name.starts_with("host:");
                if let ast::Expr::Ident(name) = callee
                    && ((name.sym.starts_with('%')
                        && self.binding(name.sym.as_str()).is_none()
                        && !self.context.symbols.contains_key(name.sym.as_str()))
                        || (host_builtin && name.sym.starts_with("__vela_")))
                {
                    return self.intrinsic(name, &call.args);
                }
                if let ast::Expr::SuperProp(member) = callee {
                    let method = self.super_get(member)?;
                    let this = self.this_value();
                    return self.call_with_this(method, this, &call.args);
                }
                // `object.name(...)`: a method call, which arrays and strings answer
                // themselves.
                if let ast::Expr::Member(member) = callee
                    && let Some(name) = Self::property_name(member)
                    && (has_spread(&call.args) || self.direct_callee(callee).is_none())
                {
                    let object = self.expr(&member.obj)?.reg;
                    let at = self.context.source.call_position(written);
                    let asks = desugar::asks_what_applies(&call.args);
                    // In parentheses the read and the call have places of their own.
                    let grouped = callee.span() != written.span() || self.context.source.apart_from_call(&member.prop, after_call(&member.obj));
                    if asks || grouped && !has_spread(&call.args) || !self.calm(&call.args) {
                        let outer = self.loc;
                        self.loc = self.context.source.position(callee).unwrap_or(outer);
                        let method = self.value(Op::GetProp(object, name), Type::Value).reg;
                        self.loc = at.unwrap_or(outer);
                        let around = if asks { self.applied.replace(method) } else { self.applied };
                        let value = self.call_with_this(method, object, &call.args);
                        self.applied = around;
                        self.loc = outer;
                        return value;
                    }
                    if has_spread(&call.args) {
                        let args = self.call_array(&call.args)?;
                        let outer = self.loc;
                        self.loc = at.unwrap_or(outer);
                        let op = Op::CallMethodSpread { object, name, args };
                        let value = self.value(op, Type::Value);
                        self.loc = outer;
                        return Ok(value);
                    }
                    let args = self.arguments(&call.args)?;
                    let outer = self.loc;
                    self.loc = at.unwrap_or(outer);
                    let value = self.value(Op::CallMethod { object, name, args }, Type::Value);
                    self.loc = outer;
                    return Ok(value);
                }
                // `object.#m(...)`: the private method, called with `object` as `this`.
                if let ast::Expr::Member(member) = callee
                    && let ast::MemberProp::PrivateName(name) = &member.prop
                {
                    let object = self.expr(&member.obj)?.reg;
                    let key = self.private_key(name)?;
                    self.loc = self.context.source.position(callee).unwrap_or(self.loc);
                    let method = self
                        .value(
                            Op::Native {
                                name: "privateGet".into(),
                                args: vec![object, key],
                            },
                            Type::Value,
                        )
                        .reg;
                    self.loc = self.context.source.call_position(written).unwrap_or(self.loc);
                    return self.call_with_this(method, object, &call.args);
                }
                // `object[key](...)`: the method is called with `object` as `this`.
                if let ast::Expr::Member(member) = callee
                    && let ast::MemberProp::Computed(key) = &member.prop
                {
                    let object = self.expr(&member.obj)?.reg;
                    let key = self.expr(&key.expr)?.reg;
                    self.loc = self.context.source.position(callee).unwrap_or(self.loc);
                    let method = self.value(Op::GetIndex(object, key), Type::Value).reg;
                    self.loc = self.context.source.call_position(written).unwrap_or(self.loc);
                    return self.call_with_this(method, object, &call.args);
                }
                if callee.span() == written.span()
                    && let Some(value) = self.read_call(callee, call)?
                {
                    return Ok(value);
                }
                if has_spread(&call.args) {
                    // A host function's value takes them (`value_uses` had it made).
                    let function = self.expr(callee)?.reg;
                    let this = self.value(Op::Undefined, Type::Value).reg;
                    self.loc = self.context.source.call_position(written).unwrap_or(self.loc);
                    return self.call_with_this(function, this, &call.args);
                }
                let direct = self.direct_callee(callee);
                let dynamic = if direct.is_none() {
                    Some(self.expr(callee)?.reg)
                } else {
                    None
                };
                let args = self.arguments(&call.args)?;
                self.loc = self.context.source.call_position(written).unwrap_or(self.loc);
                (call_op(direct, dynamic, args), Type::Value)
            }
            ast::Expr::PrivateName(name) => {
                let said = format!("Private field '#{}' must be declared in an enclosing class", name.name);
                return Err(self.error_as(name, said.clone(), said));
            }
            _ => return Err(self.error(expression, "unsupported expression")),
        };
        Ok(self.value(op, ty))
    }
}

/// Segments of a member target for inferred trace names: drops `this` and `prototype`,
/// unwraps calls to their callee chain, and uses `<computed>` for non-string computed keys.
fn inferred_member_segments(member: &ast::MemberExpr, out: &mut Vec<String>) {
    inferred_expr_segments(&member.obj, out);
    match &member.prop {
        ast::MemberProp::Ident(ident) => {
            if ident.sym != "prototype" {
                out.push(ident.sym.to_string());
            }
        }
        ast::MemberProp::PrivateName(name) => out.push(format!("#{}", name.name)),
        ast::MemberProp::Computed(computed) => match computed.expr.unwrap_parens() {
            ast::Expr::Lit(ast::Lit::Str(s)) => {
                let text = s.value.to_string_lossy();
                if text != "prototype" {
                    out.push(text.into_owned());
                }
            }
            _ => out.push("<computed>".into()),
        },
    }
}

fn inferred_expr_segments(expr: &ast::Expr, out: &mut Vec<String>) {
    match expr {
        ast::Expr::Ident(ident) => out.push(ident.sym.to_string()),
        ast::Expr::This(_) => {}
        ast::Expr::Paren(p) => inferred_expr_segments(&p.expr, out),
        ast::Expr::TsAs(t) => inferred_expr_segments(&t.expr, out),
        ast::Expr::TsNonNull(t) => inferred_expr_segments(&t.expr, out),
        ast::Expr::TsSatisfies(t) => inferred_expr_segments(&t.expr, out),
        ast::Expr::Call(call) => {
            if let ast::Callee::Expr(callee) = &call.callee {
                inferred_expr_segments(callee, out);
            }
        }
        ast::Expr::Member(member) => inferred_member_segments(member, out),
        _ => {}
    }
}

/// One link of an optional chain after its base.
enum Link<'a> {
    /// `.name` or `[key]`.
    Member(&'a ast::MemberProp),
    /// `(args)`, and where V8 places the call.
    Call(&'a [ast::ExprOrSpread], Option<Loc>),
}

/// The names code uses and does not declare: what a closure captures, of those around it.
/// Scopes are the ones lowering makes. A name too many is a needless capture; one too few
/// is a wrong program, which debug builds check for (see [Inherited]). Each method returns
/// None when it meets syntax this scan does not cover; the closure then captures everything.
struct Mentions<'n> {
    names: &'n Names,
    /// The names met, as often as they are.
    found: Vec<NameId>,
    /// How many closures the scan is inside.
    depth: u32,
    /// The names mentioned inside nested closures.
    in_closures: Vec<NameId>,
    /// How many non-arrow functions the scan is inside: `this` there is their own.
    functions: u32,
}

impl<'n> Mentions<'n> {
    fn new(names: &'n Names) -> Self {
        Self { names, found: Vec::new(), depth: 0, in_closures: Vec::new(), functions: 0 }
    }

    /// In order, without repeats.
    fn set(mut names: Vec<NameId>) -> Vec<NameId> {
        names.sort_unstable();
        names.dedup();
        names
    }

    fn of(names: &'n Names, body: impl FnOnce(&mut Self) -> Option<()>) -> Option<Vec<NameId>> {
        let mut mentions = Self::new(names);
        body(&mut mentions).map(|()| Self::set(mentions.found))
    }

    /// The names closures inside the scanned code mention: the bindings they may capture.
    fn in_closures(names: &'n Names, body: impl FnOnce(&mut Self) -> Option<()>) -> Option<Vec<NameId>> {
        let mut mentions = Self::new(names);
        body(&mut mentions).map(|()| Self::set(mentions.in_closures))
    }

    fn mention(&mut self, name: &str) {
        let name = self.names.intern(name);
        if self.depth > 0 {
            self.in_closures.push(name);
        }
        self.found.push(name);
    }

    fn closure(&mut self, body: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        self.depth += 1;
        let result = body(self);
        self.depth -= 1;
        result
    }

    /// `body`, where `declared` are in scope: they are not names used from outside it.
    fn scoped(&mut self, mut declared: Vec<NameId>, body: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        let (found, in_closures) = (self.found.len(), self.in_closures.len());
        body(self)?;
        if !declared.is_empty() {
            // A bundle's one function declares thousands.
            declared.sort_unstable();
            let outside = |names: &mut Vec<NameId>, start: usize| {
                let mut kept = start;
                for at in start..names.len() {
                    if declared.binary_search(&names[at]).is_err() {
                        names[kept] = names[at];
                        kept += 1;
                    }
                }
                names.truncate(kept);
            };
            outside(&mut self.found, found);
            outside(&mut self.in_closures, in_closures);
        }
        Some(())
    }

    fn ids(&self, names: &[&ast::Ident]) -> Vec<NameId> {
        names.iter().map(|name| self.names.intern(&name.sym)).collect()
    }

    /// Statements in a scope of their own.
    fn block(&mut self, statements: &[ast::Stmt]) -> Option<()> {
        let mut declared = Vec::new();
        lexical_names(statements, &mut declared);
        self.scoped(self.ids(&declared), |names| names.stmts(statements))
    }

    /// One statement in a scope of its own, as a loop's body is.
    fn scoped_stmt(&mut self, statement: &ast::Stmt) -> Option<()> {
        self.block(std::slice::from_ref(statement))
    }

    /// A function's statements: its `var`s are in scope too.
    fn body(&mut self, statements: &[ast::Stmt]) -> Option<()> {
        let mut declared = Vec::new();
        var_names(statements, &mut declared);
        lexical_names(statements, &mut declared);
        self.scoped(self.ids(&declared), |names| names.stmts(statements))
    }

    /// Code that runs as a method: `this` there is its own.
    fn as_method(&mut self, body: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        self.closure(|names| {
            names.functions += 1;
            let result = body(names);
            names.functions -= 1;
            result
        })
    }

    /// Parameters, their defaults, and the body that sees them.
    fn with_params<'p>(
        &mut self,
        params: impl IntoIterator<Item = &'p ast::Pat>,
        body: impl FnOnce(&mut Self) -> Option<()>,
    ) -> Option<()> {
        let params: Vec<&ast::Pat> = params.into_iter().collect();
        let mut declared = Vec::new();
        for param in &params {
            let param = match param {
                ast::Pat::Assign(assign) => &*assign.left,
                ast::Pat::Rest(rest) => &*rest.arg,
                param => param,
            };
            if let ast::Pat::Ident(binding) = param {
                declared.push(&binding.id);
            }
        }
        self.scoped(self.ids(&declared), |names| {
            names.params(params)?;
            body(names)
        })
    }

    fn key(&mut self, key: &ast::PropName) -> Option<()> {
        match key {
            ast::PropName::Computed(key) => self.expr(&key.expr),
            _ => Some(()),
        }
    }

    /// A class, as `class_body` lowers it.
    fn class(&mut self, class: &ast::Class, name: Option<&ast::Ident>) -> Option<()> {
        let mut declared: Vec<NameId> = name.iter().map(|name| self.names.intern(&name.sym)).collect();
        for member in &class.body {
            match member {
                ast::ClassMember::PrivateProp(prop) => declared.push(self.names.intern(&format!("%#{}", prop.key.name))),
                ast::ClassMember::PrivateMethod(method) => {
                    declared.push(self.names.intern(&format!("%#{}", method.key.name)));
                }
                _ => {}
            }
        }
        let derived = class.super_class.is_some();
        self.scoped(declared, |names| {
            if let Some(parent) = &class.super_class {
                names.expr(parent)?;
            }
            let parent = derived.then(|| names.names.intern("%parent"));
            names.scoped(parent.into_iter().collect(), |names| {
                class.body.iter().try_for_each(|member| names.class_member(member))
            })
        })
    }

    fn class_member(&mut self, member: &ast::ClassMember) -> Option<()> {
        match member {
            ast::ClassMember::Constructor(ctor) => {
                let body = ctor.body.as_ref()?;
                let params: Vec<&ast::Pat> = ctor
                    .params
                    .iter()
                    .map(|param| match param {
                        ast::ParamOrTsParamProp::Param(param) => Some(&param.pat),
                        ast::ParamOrTsParamProp::TsParamProp(_) => None,
                    })
                    .collect::<Option<_>>()?;
                let home = self.names.intern("%home");
                self.scoped(vec![home], |names| {
                    names.as_method(|names| names.with_params(params, |names| names.body(&body.stmts)))
                })
            }
            ast::ClassMember::Method(method) if !method.is_abstract => {
                self.key(&method.key)?;
                self.in_home(|names| names.function(&method.function))
            }
            ast::ClassMember::PrivateMethod(method) if !method.is_abstract => {
                self.in_home(|names| names.function(&method.function))
            }
            ast::ClassMember::ClassProp(field) if !field.declare && !field.is_abstract => {
                self.key(&field.key)?;
                self.field(field.value.as_deref())
            }
            ast::ClassMember::PrivateProp(prop) => self.field(prop.value.as_deref()),
            ast::ClassMember::StaticBlock(block) => {
                self.in_home(|names| names.as_method(|names| names.body(&block.body.stmts)))
            }
            ast::ClassMember::Method(_)
            | ast::ClassMember::PrivateMethod(_)
            | ast::ClassMember::ClassProp(_)
            | ast::ClassMember::Empty(_)
            | ast::ClassMember::TsIndexSignature(_) => Some(()),
            _ => None,
        }
    }

    fn field(&mut self, value: Option<&ast::Expr>) -> Option<()> {
        let Some(value) = value else {
            return Some(());
        };
        self.in_home(|names| names.as_method(|names| names.expr(value)))
    }

    /// Method, accessor, field initializer or static block: `%home` is in scope there.
    fn in_home(&mut self, body: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        let home = self.names.intern("%home");
        self.scoped(vec![home], body)
    }

    /// A nested closure whose names are known. `own_this`: its `this` is not the scanned
    /// code's.
    fn known(&mut self, names: &[NameId], own_this: bool) {
        let skip = usize::from((own_this || self.functions > 0) && names.first() == Some(&THIS));
        self.in_closures.extend_from_slice(&names[skip..]);
        self.found.extend_from_slice(&names[skip..]);
    }

    fn for_stmt(&mut self, statement: &ast::ForStmt) -> Option<()> {
        match &statement.init {
            Some(ast::VarDeclOrExpr::VarDecl(declaration)) => {
                for item in &declaration.decls {
                    if let Some(init) = &item.init {
                        self.expr(init)?;
                    }
                }
            }
            Some(ast::VarDeclOrExpr::Expr(expression)) => self.expr(expression)?,
            None => {}
        }
        if let Some(test) = &statement.test {
            self.expr(test)?;
        }
        if let Some(update) = &statement.update {
            self.expr(update)?;
        }
        self.scoped_stmt(&statement.body)
    }

    fn expr(&mut self, expression: &ast::Expr) -> Option<()> {
        match expression {
            ast::Expr::Ident(ident) => self.mention(&ident.sym),
            ast::Expr::Lit(_) => {}
            ast::Expr::Yield(expression) => {
                if let Some(argument) = &expression.arg {
                    self.expr(argument)?;
                }
            }
            ast::Expr::Await(expression) => self.expr(&expression.arg)?,
            ast::Expr::Paren(value) => self.expr(&value.expr)?,
            ast::Expr::TsAs(value) => self.expr(&value.expr)?,
            ast::Expr::TsNonNull(value) => self.expr(&value.expr)?,
            ast::Expr::Unary(unary) => self.expr(&unary.arg)?,
            ast::Expr::Bin(binary) => {
                match &*binary.left {
                    ast::Expr::PrivateName(name) => self.mention(&format!("%#{}", name.name)),
                    left => self.expr(left)?,
                }
                self.expr(&binary.right)?;
            }
            ast::Expr::Assign(assignment) => {
                match &assignment.left {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => {
                        self.mention(&name.id.sym)
                    }
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
                        self.member(member)?
                    }
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::SuperProp(member)) => {
                        self.super_use();
                        if let ast::SuperProp::Computed(computed) = &member.prop {
                            self.expr(&computed.expr)?;
                        }
                    }
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(paren))
                        if matches!(paren.expr.unwrap_parens(), ast::Expr::SuperProp(_)) =>
                    {
                        self.expr(&paren.expr)?;
                    }
                    _ => return None,
                }
                self.expr(&assignment.right)?;
            }
            ast::Expr::Member(member) => self.member(member)?,
            ast::Expr::Array(literal) => {
                for element in literal.elems.iter().flatten() {
                    self.expr(&element.expr)?;
                }
            }
            ast::Expr::Object(literal) => {
                for property in &literal.props {
                    let property = match property {
                        ast::PropOrSpread::Prop(property) => property,
                        ast::PropOrSpread::Spread(spread) => {
                            self.expr(&spread.expr)?;
                            continue;
                        }
                    };
                    match &**property {
                        ast::Prop::Shorthand(name) => self.mention(&name.sym),
                        ast::Prop::Method(method) => {
                            if let ast::PropName::Computed(computed) = &method.key {
                                self.expr(&computed.expr)?;
                            }
                            self.in_home(|names| names.function(&method.function))?;
                        }
                        ast::Prop::KeyValue(property) => {
                            if let ast::PropName::Computed(computed) = &property.key {
                                self.expr(&computed.expr)?;
                            }
                            self.expr(&property.value)?;
                        }
                        ast::Prop::Getter(getter) => {
                            self.key(&getter.key)?;
                            self.in_home(|names| names.function(&getter.function))?;
                        }
                        ast::Prop::Setter(setter) => {
                            self.key(&setter.key)?;
                            self.in_home(|names| names.function(&setter.function))?;
                        }
                        _ => return None,
                    }
                }
            }
            ast::Expr::Update(update) => self.expr(&update.arg)?,
            ast::Expr::OptChain(chain) => match &*chain.base {
                ast::OptChainBase::Member(member) => self.member(member)?,
                ast::OptChainBase::Call(call) => {
                    self.expr(&call.callee)?;
                    for arg in &call.args {
                        self.expr(&arg.expr)?;
                    }
                }
            },
            ast::Expr::Seq(sequence) => {
                for expression in &sequence.exprs {
                    self.expr(expression)?;
                }
            }
            ast::Expr::Cond(conditional) => {
                self.expr(&conditional.test)?;
                self.expr(&conditional.cons)?;
                self.expr(&conditional.alt)?;
            }
            ast::Expr::Call(call) => {
                match &call.callee {
                    ast::Callee::Expr(callee) => self.expr(callee)?,
                    ast::Callee::Super(_) => {
                        self.mention("%parent");
                        self.this();
                        self.mention("%receiver");
                        // Passed on to the parent when the constructor has it.
                        self.mention("%new_target");
                    }
                    ast::Callee::Import(_) => return None,
                }
                for arg in &call.args {
                    self.expr(&arg.expr)?;
                }
            }
            ast::Expr::This(_) => self.this(),
            ast::Expr::SuperProp(member) => {
                self.super_use();
                if let ast::SuperProp::Computed(computed) = &member.prop {
                    self.expr(&computed.expr)?;
                }
            }
            ast::Expr::New(new) => {
                self.expr(&new.callee)?;
                for arg in new.args.iter().flatten() {
                    self.expr(&arg.expr)?;
                }
            }
            ast::Expr::Arrow(arrow) => match self.names.arrow(arrow) {
                Some(known) => self.known(known?, false),
                None => self.closure(|names| names.arrow_body(arrow))?,
            },
            ast::Expr::Tpl(template) => {
                for expression in &template.exprs {
                    self.expr(expression)?;
                }
            }
            ast::Expr::TaggedTpl(tagged) => {
                self.expr(&tagged.tag)?;
                for expression in &tagged.tpl.exprs {
                    self.expr(expression)?;
                }
            }
            ast::Expr::MetaProp(meta) if meta.kind == ast::MetaPropKind::NewTarget => self.mention("%new_target"),
            ast::Expr::Fn(function) => {
                let name = self.ids(&function.ident.iter().collect::<Vec<_>>());
                self.scoped(name, |names| names.function(&function.function))?;
            }
            ast::Expr::Class(class) => self.class(&class.class, class.ident.as_ref())?,
            _ => return None,
        }
        Some(())
    }

    fn member(&mut self, member: &ast::MemberExpr) -> Option<()> {
        self.expr(&member.obj)?;
        match &member.prop {
            ast::MemberProp::Computed(computed) => self.expr(&computed.expr)?,
            ast::MemberProp::PrivateName(name) => self.mention(&format!("%#{}", name.name)),
            ast::MemberProp::Ident(_) => {}
        }
        Some(())
    }

    fn function(&mut self, function: &ast::Function) -> Option<()> {
        if let Some(known) = self.names.function(function) {
            self.known(known?, true);
            return Some(());
        }
        self.as_method(|names| names.function_body(function))
    }

    /// A function's parameters and body, as the scanned code itself.
    fn function_body(&mut self, function: &ast::Function) -> Option<()> {
        let body = function.body.as_ref()?;
        let params = function.params.iter().map(|parameter| &parameter.pat);
        self.with_params(params, |names| names.body(&body.stmts))
    }

    fn arrow_body(&mut self, arrow: &ast::ArrowExpr) -> Option<()> {
        self.with_params(arrow.params.iter(), |names| match &*arrow.body {
            ast::ArrowFunctionBody::FunctionBody(block) => names.body(&block.stmts),
            ast::ArrowFunctionBody::Expr(expression) => names.expr(expression),
        })
    }

    /// `this`, when it is the scanned code's own (seen through arrows).
    fn this(&mut self) {
        if self.functions == 0 {
            self.mention("this");
        }
    }

    /// A `super` property: the home object, and `this`.
    fn super_use(&mut self) {
        self.mention("%home");
        self.this();
    }

    /// A class's instance field initializers, which run in its constructor.
    fn class_fields(&mut self, fields: &[FieldInit]) -> Option<()> {
        self.closure(|names| {
            names.functions += 1;
            let result = fields.iter().try_for_each(|field| match field {
                FieldInit::Public(field) => {
                    if let ast::PropName::Computed(key) = &field.key {
                        names.expr(&key.expr)?;
                    }
                    field.value.as_deref().map_or(Some(()), |value| names.expr(value))
                }
                FieldInit::Private(prop) => {
                    names.mention(&format!("%#{}", prop.key.name));
                    prop.value.as_deref().map_or(Some(()), |value| names.expr(value))
                }
                FieldInit::Method { name, method, getter, setter } => {
                    names.mention(&format!("%#{name}"));
                    for (has, kind) in [
                        (*method, ast::MethodKind::Method),
                        (*getter, ast::MethodKind::Getter),
                        (*setter, ast::MethodKind::Setter),
                    ] {
                        if has {
                            names.mention(&private_function(name, kind));
                        }
                    }
                    Some(())
                }
            });
            names.functions -= 1;
            result
        })
    }

    /// Default values in a parameter list.
    fn params<'p>(&mut self, params: impl IntoIterator<Item = &'p ast::Pat>) -> Option<()> {
        for parameter in params {
            match parameter {
                ast::Pat::Ident(_) => {}
                ast::Pat::Rest(rest) if matches!(&*rest.arg, ast::Pat::Ident(_)) => {}
                ast::Pat::Assign(assign) => self.expr(&assign.right)?,
                _ => return None,
            }
        }
        Some(())
    }

    fn stmts(&mut self, statements: &[ast::Stmt]) -> Option<()> {
        statements
            .iter()
            .try_for_each(|statement| self.stmt(statement))
    }

    fn stmt(&mut self, statement: &ast::Stmt) -> Option<()> {
        match statement {
            ast::Stmt::Empty(_) => {}
            ast::Stmt::Debugger(_) => {}
            statement if desugar::is_generator_start(statement) => {}
            ast::Stmt::Block(block) => self.block(&block.stmts)?,
            ast::Stmt::Decl(ast::Decl::Class(declaration)) if declaration.declare => {}
            ast::Stmt::Decl(ast::Decl::Class(declaration)) => {
                self.class(&declaration.class, Some(&declaration.ident))?;
            }
            ast::Stmt::Decl(ast::Decl::Var(declaration)) => {
                for item in &declaration.decls {
                    if let Some(init) = &item.init {
                        self.expr(init)?;
                    }
                }
            }
            ast::Stmt::Decl(ast::Decl::Fn(declaration)) => self.function(&declaration.function)?,
            ast::Stmt::Expr(expression) => self.expr(&expression.expr)?,
            ast::Stmt::Return(statement) => {
                if let Some(arg) = &statement.arg {
                    self.expr(arg)?;
                }
            }
            ast::Stmt::If(statement) => {
                self.expr(&statement.test)?;
                self.scoped_stmt(&statement.cons)?;
                if let Some(alternate) = &statement.alt {
                    self.scoped_stmt(alternate)?;
                }
            }
            ast::Stmt::While(statement) => {
                self.expr(&statement.test)?;
                self.scoped_stmt(&statement.body)?;
            }
            ast::Stmt::DoWhile(statement) => {
                self.scoped_stmt(&statement.body)?;
                self.expr(&statement.test)?;
            }
            ast::Stmt::For(statement) => {
                let mut declared = Vec::new();
                if let Some(ast::VarDeclOrExpr::VarDecl(declaration)) = &statement.init
                    && declaration.kind != ast::VarDeclKind::Var
                {
                    declared.extend(declaration.decls.iter().filter_map(|item| item.name.as_ident().map(|name| &name.id)));
                }
                self.scoped(self.ids(&declared), |names| names.for_stmt(statement))?;
            }
            ast::Stmt::ForOf(statement) => {
                if let ast::ForHead::Pat(pattern) = &statement.left {
                    match &**pattern {
                        ast::Pat::Ident(name) => self.mention(name.id.sym.as_str()),
                        ast::Pat::Expr(expr) if matches!(expr.unwrap_parens(), ast::Expr::SuperProp(_)) => {
                            self.expr(expr)?;
                        }
                        _ => return None,
                    }
                }
                self.expr(&statement.right)?;
                let mut declared = Vec::new();
                if let ast::ForHead::VarDecl(declaration) = &statement.left
                    && declaration.kind != ast::VarDeclKind::Var
                {
                    declared.extend(declaration.decls.iter().filter_map(|item| item.name.as_ident().map(|name| &name.id)));
                }
                self.scoped(self.ids(&declared), |names| names.scoped_stmt(&statement.body))?;
            }
            ast::Stmt::Switch(statement) => {
                self.expr(&statement.discriminant)?;
                let mut declared = Vec::new();
                lexical_names(statement.cases.iter().flat_map(|case| &case.cons), &mut declared);
                self.scoped(self.ids(&declared), |names| {
                    statement.cases.iter().try_for_each(|case| {
                        if let Some(test) = &case.test {
                            names.expr(test)?;
                        }
                        names.stmts(&case.cons)
                    })
                })?;
            }
            ast::Stmt::Break(_) | ast::Stmt::Continue(_) => {}
            ast::Stmt::Labeled(statement) => self.stmt(&statement.body)?,
            ast::Stmt::Throw(statement) => self.expr(&statement.arg)?,
            ast::Stmt::Try(statement) => {
                self.block(&statement.block.stmts)?;
                if let Some(catch) = &statement.handler {
                    let mut declared = Vec::new();
                    declared.extend(catch.param.iter().filter_map(|param| param.as_ident().map(|name| &name.id)));
                    self.scoped(self.ids(&declared), |names| names.block(&catch.body.stmts))?;
                }
                if let Some(finally) = &statement.finalizer {
                    self.block(&finally.stmts)?;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

fn annotation(binding: &ast::BindingIdent) -> Option<Type> {
    let ast::TsType::TsKeywordType(ty) = &*binding.type_ann.as_ref()?.type_ann else {
        return None;
    };
    match ty.kind {
        ast::TsKeywordTypeKind::TsNumberKeyword => Some(Type::Number),
        ast::TsKeywordTypeKind::TsStringKeyword => Some(Type::String),
        ast::TsKeywordTypeKind::TsBooleanKeyword => Some(Type::Boolean),
        _ => None,
    }
}

/// The names the prelude's `installGlobals({ ... }, flags)` calls put on `globalThis`.
fn public_globals(body: &[ast::ModuleItem]) -> HashSet<String> {
    let mut names = HashSet::default();
    for item in body {
        let ast::ModuleItem::Stmt(ast::Stmt::Expr(statement)) = item else { continue };
        let ast::Expr::Call(call) = &*statement.expr else { continue };
        let ast::Callee::Expr(callee) = &call.callee else { continue };
        if !matches!(&**callee, ast::Expr::Ident(name) if name.sym == "installGlobals") {
            continue;
        }
        let Some(ast::Expr::Object(object)) = call.args.first().map(|arg| &*arg.expr) else { continue };
        for property in &object.props {
            let ast::PropOrSpread::Prop(property) = property else { continue };
            match &**property {
                ast::Prop::Shorthand(name) => {
                    names.insert(name.sym.to_string());
                }
                ast::Prop::KeyValue(pair) => {
                    if let ast::PropName::Ident(name) = &pair.key {
                        names.insert(name.sym.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    names
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    fn parsed_names() -> HashSet<String> {
        let mut names: HashSet<String> = HashSet::from_iter(["try".to_string(), "globalThis".to_string()]);
        let map = SourceMap::default();
        let file = map.new_source_file(
            FileName::Custom("prelude.ts".into()).into(),
            PRELUDE_SOURCE.to_string(),
        );
        let module = parse_file_as_module(
            &file,
            Syntax::Typescript(Default::default()),
            ast::EsVersion::latest(),
            None,
            &mut Vec::new(),
        )
        .expect("the prelude parses");
        for item in &module.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Class(class))) => {
                    names.insert(class.ident.sym.to_string());
                    for member in &class.class.body {
                        // Static methods are reached through the class's name.
                        if let ast::ClassMember::Method(method) = member
                            && !method.is_static
                            && let ast::PropName::Ident(name) = &method.key
                        {
                            names.insert(name.sym.to_string());
                        }
                        // A `declare`d method the prelude installs another way (`String#split`).
                        if let ast::ClassMember::ClassProp(prop) = member
                            && prop.declare
                            && !prop.is_static
                            && let ast::PropName::Ident(name) = &prop.key
                        {
                            names.insert(name.sym.to_string());
                        }
                    }
                }
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Var(declaration))) => {
                    for declarator in &declaration.decls {
                        if let ast::Pat::Ident(binding) = &declarator.name {
                            names.insert(binding.id.sym.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        names
    }

    fn parsed_global_names() -> HashSet<String> {
        let map = SourceMap::default();
        let file = map.new_source_file(
            FileName::Custom("prelude.ts".into()).into(),
            PRELUDE_SOURCE.to_string(),
        );
        let module = parse_file_as_module(
            &file,
            Syntax::Typescript(Default::default()),
            ast::EsVersion::latest(),
            None,
            &mut Vec::new(),
        )
        .expect("the prelude parses");
        // `globalThis` is the prelude's `globalObject`.
        let mut names = HashSet::from_iter(["globalThis".to_string()]);
        for item in &module.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Class(class))) => {
                    names.insert(class.ident.sym.to_string());
                }
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Var(declaration))) => {
                    for declarator in &declaration.decls {
                        if let ast::Pat::Ident(binding) = &declarator.name {
                            names.insert(binding.id.sym.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        names
    }

    #[test]
    fn scan_matches_parse() {
        let diff = |parsed: &HashSet<String>, scanned: &HashSet<String>| {
            let mut missing: Vec<String> = parsed.difference(scanned).cloned().collect();
            let mut extra: Vec<String> = scanned.difference(parsed).cloned().collect();
            missing.sort();
            extra.sort();
            (missing, extra)
        };
        let none = (Vec::<String>::new(), Vec::<String>::new());
        assert_eq!(diff(&parsed_names(), &prelude_names()), none, "names: (missing, extra)");
        assert_eq!(diff(&parsed_global_names(), prelude_global_names()), none, "globals: (missing, extra)");
    }
}
