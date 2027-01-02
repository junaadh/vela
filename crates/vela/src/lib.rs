//! Embedding API for the Vela prototype.

// The command line is written as any other user of this crate.
#[cfg(feature = "cli")]
extern crate self as vela;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use vela_front::Origin;
use vela_vm::Shift;
use vela_front::lint::repl::ScriptKind;
use vela_host::{Completion, Registry};
pub use vela_host::{
    Array, ArrayBuffer, ArrayExt, Callback, CallbackFn, Cx, Element, ElementKind, Declarations, ErrorKind, Export, FromArgs, FromJs, Function, HostClass, HostError, HostFn, Interrupter,
    IntoArgs, IntoJs, JsString, JsValue, Kind, Member, MemberKind, Methods, Module, Object, ObjectExt, Persistent,
    RegistrationError, Resolver, Task,
    Throw, Typed, TypedArray,
};
pub use vela_vm::{BigInt, Fault, Limits, Program, RunError, StackFrame, Stats, Vm};

pub use vela_front::{ENTRY, Gates, LoaderConfig, Options, TargetConfig, asked, lint};
pub use vela_vm::Value;
#[cfg(feature = "jit")]
pub use vela_vm::tier::LeftOut;

#[cfg(feature = "cli")]
#[doc(hidden)]
pub mod cli;
pub mod diagnostic;
#[cfg(feature = "ffi")]
mod foreign;

/// The symbol by which an executable says that the C library `name` is linked into it.
#[cfg(any(feature = "ffi", all(feature = "cli", feature = "node")))]
pub(crate) fn linked_marker(name: &str) -> String {
    let mut symbol = String::from("vela_linked_");
    for c in name.chars() {
        match c {
            '_' => symbol.push_str("__"),
            c if c.is_ascii_alphanumeric() => symbol.push(c),
            c => symbol.push_str(&format!("_{:x}_", u32::from(c))),
        }
    }
    symbol
}
#[cfg(feature = "cli")]
pub mod session;

/// Rust bindings and TypeScript declarations for values, functions, classes and traits.
pub use vela_macros::{abstract_class, class, function, interface, methods, module, object};

#[doc(hidden)]
pub use vela_host::__class;
pub use vela_host::sleep_until;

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
        Array, ArrayBuffer, ArrayExt, Callback, Cx, ErrorKind, FromJs, Function, Handle, IntoJs, Invocation, JsString, JsValue, Kind,
        NativeFn, Object, ObjectExt,
        Persistent, Resolver, Throw, Typed, TypedArray,
    };
    pub use vela_vm::BigInt;
}
mod event_loop;
pub use event_loop::{Job, Poll, Run};
#[cfg(feature = "compile")]
mod native_library;
#[cfg(feature = "compile")]
pub use native_library::NativeLibrary;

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
    /// The loader of code compiled at runtime, which `vela:eval`'s functions hold too.
    runtime_loader: std::rc::Rc<RefCell<vela_front::lint::repl::EvalLoader>>,
    /// What the lints reported in the last compile.
    diagnostics: RefCell<Vec<lint::Diagnostic>>,
    limits: Limits,
    vm: RefCell<Vm>,
    /// Text of sources given as strings, for showing their code in errors.
    sources: RefCell<HashMap<String, String>>,
    /// The exit code the last run's program ended with, once its loop ran out of work and
    /// ran Node's 'exit' (see [Rt::exit_code]).
    exit_code: std::cell::Cell<Option<i32>>,
    /// The thread writing compiled code, or removing what is old (see [Rt::cache_code]).
    writing: RefCell<Option<std::thread::JoinHandle<()>>>,
    /// The machine code of earlier runs, and of this one for the next.
    #[cfg(feature = "compile")]
    machine_code: Option<std::rc::Rc<vela_jit::Kept>>,
    /// The code made ahead of time, which `vela:foreign` calls C functions with.
    #[cfg(feature = "ffi")]
    calls: foreign::Calls,
}

impl Default for Rt {
    fn default() -> Self {
        Self::new()
    }
}

/// What code made from text is called when nothing names it.
/// The Node whose library this is.
pub const NODE_VERSION: &str = "v26.12.1";

const EVAL_FILE: &str = "<eval>.js";

/// What asks for code to be compiled from text.
#[derive(PartialEq, Eq, Hash)]
enum Asked {
    /// A direct `eval`: what it gives the code, and what frames call it, which says where it is.
    Direct { scope: String, objects: String, file: String },
    /// An indirect one.
    Indirect,
    /// `Function` and its kin: where the body starts.
    Function(u32),
}

/// What it compiled, by the text. Frames name it after the first place that asked, as V8's do.
type KeptEvals = HashMap<(String, Asked), KeptEval>;

#[derive(Clone)]
struct KeptEval {
    loaded: vela_vm::Loaded,
    text: std::sync::Arc<str>,
    file: std::rc::Rc<str>,
}

/// What frames call code that runs now: what it calls itself, or where it was asked for.
fn eval_name(cx: &Cx, code: &str) -> String {
    magic_comment(code, "sourceURL")
        .unwrap_or_else(|| format!("eval at {}, <anonymous>", cx.caller_place().as_deref().unwrap_or("<anonymous>")))
}

/// Runs `code`, and compiles it unless it was here before and makes new bindings each time.
fn run_eval(
    cx: &mut Cx,
    loader: &RefCell<vela_front::lint::repl::EvalLoader>,
    kept: &RefCell<KeptEvals>,
    code: String,
    asked: Asked,
) -> Result<JsValue, Throw> {
    let key = (code, asked);
    let found = kept.borrow().get(&key).filter(|kept| cx.has_loaded(kept.loaded)).cloned();
    if let Some(found) = found {
        vela_vm::note_eval_source(&found.file, &found.text, Shift::default());
        return cx.run_loaded(found.loaded);
    }
    let (code, asked) = &key;
    let (kind, name) = match asked {
        Asked::Direct { scope, objects, file } => (ScriptKind::DirectEval { scope, objects }, file.clone()),
        Asked::Indirect => (ScriptKind::IndirectEval, eval_name(cx, code)),
        Asked::Function(body_at) => (ScriptKind::Function(*body_at), eval_name(cx, code)),
    };
    let compiled = compile_script(cx, &loader.borrow(), code, &name, false, Some(kind)).map_err(|error| compile_error(cx, error, None))?;
    vela_vm::note_eval_source(&compiled.file, &compiled.text, Shift::default());
    let loaded = cx.load_ir_module(compiled.module, compiled.prelude_globals, compiled.late, compiled.shares)?;
    if compiled.again && code.len() <= KEPT_CODE {
        let mut kept = kept.borrow_mut();
        if kept.len() >= KEPT_EVALS {
            kept.clear();
        }
        kept.insert(key, KeptEval { loaded, text: compiled.text, file: compiled.file.into() });
    }
    cx.run_loaded(loaded)
}

/// How many texts keep their code, each of at most [KEPT_CODE] bytes.
const KEPT_EVALS: usize = 512;
const KEPT_CODE: usize = 64 << 10;

/// Compiles `code`, named `file`, while a program runs, and runs it: its completion value,
/// or with `wrapper` the function Node runs the CommonJS module it is in.
fn evaluate(
    cx: &mut Cx,
    loader: &vela_front::lint::repl::EvalLoader,
    code: &str,
    file: &str,
    wrapper: bool,
) -> Result<Result<JsValue, Throw>, Box<vela_front::CompileError>> {
    evaluate_script(cx, loader, code, file, wrapper, None)
}

/// With `script`, a classic script of that kind, run within those bounds.
fn evaluate_script(
    cx: &mut Cx,
    loader: &vela_front::lint::repl::EvalLoader,
    code: &str,
    file: &str,
    wrapper: bool,
    script: Option<(ScriptKind<'_>, Bounds)>,
) -> Result<Result<JsValue, Throw>, Box<vela_front::CompileError>> {
    let compiled = compile_script(cx, loader, code, file, wrapper, script.as_ref().map(|(kind, _)| *kind))?;
    vela_vm::note_eval_source(&compiled.file, &compiled.text, Shift::default());
    let run = |cx: &mut Cx| cx.eval_ir_module(compiled.module, compiled.prelude_globals, compiled.late, compiled.shares);
    Ok(match script {
        Some((_, bounds)) if bounds.any() => bounded(cx, bounds, run),
        _ => run(cx),
    })
}

/// Whether `code` may ask whose it is, as an `import()` in evaluated code does.
fn asks_caller(code: &str) -> bool {
    code.contains("import")
}

fn compile_script(
    cx: &Cx,
    loader: &vela_front::lint::repl::EvalLoader,
    code: &str,
    file: &str,
    wrapper: bool,
    kind: Option<ScriptKind<'_>>,
) -> Result<vela_front::lint::repl::Evaluated, Box<vela_front::CompileError>> {
    let evaluated = (file == EVAL_FILE || kind.is_some_and(ScriptKind::is_eval)) && asks_caller(code);
    let referrer = evaluated.then(|| cx.caller_file()).flatten().map(PathBuf::from);
    vela_front::lint::repl::compile_eval_script(Path::new(file), code, loader, wrapper, kind, referrer.as_deref())
}

/// What `evalHooked` was given (see `typings/vela.d.ts`).
fn hooked_modules(given: Vec<String>) -> vela_front::hooked::Hooked {
    let mut given = given.into_iter();
    let mut modules = vela_front::hooked::Hooked::default();
    while let (Some(url), Some(format), Some(source), Some(count)) = (given.next(), given.next(), given.next(), given.next()) {
        let count = count.parse().unwrap_or(0);
        let imports = (0..count).filter_map(|_| Some((given.next()?, given.next()?))).collect();
        if let Some(format) = vela_front::hooked::Format::named(&format) {
            modules.insert(url, vela_front::hooked::HookedModule { format, source: source.into(), imports, vm: None });
        }
    }
    modules
}

/// What `linkVmModules` was given: the same of the modules of `vm`.
fn vm_modules(given: Vec<String>) -> vela_front::hooked::Hooked {
    let mut given = given.into_iter();
    let mut modules = vela_front::hooked::Hooked::default();
    while let (Some(url), Some(name), Some(asks), Some(line), Some(column), Some(source), Some(count)) =
        (given.next(), given.next(), given.next(), given.next(), given.next(), given.next(), given.next())
    {
        let count = count.parse().unwrap_or(0);
        let imports = (0..count).filter_map(|_| Some((given.next()?, given.next()?))).collect();
        let origin = Origin { line: line.parse().unwrap_or(0), column: column.parse().unwrap_or(0), first: 0, imports: asks.parse().ok() };
        let format = vela_front::hooked::Format::Module;
        modules.insert(url, vela_front::hooked::HookedModule { format, source: source.into(), imports, vm: Some((name, origin)) });
    }
    modules
}

/// How many texts `vm` finds compiled: V8's compilation cache.
const FOUND_SCRIPTS: usize = 256;

/// What a script or function of `vm` is compiled from.
#[derive(PartialEq, Eq, Hash)]
struct ScriptKey {
    code: String,
    file: String,
    origin: Origin,
    /// A function's parameters, and how many objects its names are looked up in first.
    params: Option<(String, usize)>,
}

#[derive(Clone)]
struct KeptScript {
    loaded: vela_vm::Loaded,
    /// What its frames name it.
    file: String,
    text: std::sync::Arc<str>,
    shift: Shift,
    source_url: Option<String>,
    source_map_url: Option<String>,
}

impl KeptScript {
    /// Stack frames of this name are in this text from here on.
    fn note(&self) {
        vela_vm::note_eval_source(&self.file, &self.text, self.shift);
    }
}

/// The scripts of `vm`, by id. Their code lives as long as the program does.
#[derive(Default)]
struct Scripts {
    kept: Vec<KeptScript>,
    found: HashMap<ScriptKey, u32>,
}

impl Scripts {
    /// The id of the script `key` says, compiled in the context of `realm` unless it is there,
    /// and whether it was.
    fn script(&mut self, cx: &mut Cx, loader: &vela_front::lint::repl::EvalLoader, mut key: ScriptKey, realm: Option<JsValue>) -> Result<(u32, bool), Throw> {
        if !asks_caller(&key.code) {
            key.origin.imports = None;
        }
        if let Some(&id) = self.found.get(&key)
            && cx.has_loaded(self.kept[id as usize].loaded)
        {
            return Ok((id, true));
        }
        let realm = realm.unwrap_or_else(|| cx.undefined());
        let made = cx.in_realm(realm, |cx| {
            let made = Self::compile(cx, loader, &key).map_err(|error| compile_error(cx, error, Some(key.origin)))?;
            let loaded = cx.load_ir_module(made.module, made.prelude_globals, made.late, made.shares)?;
            Ok::<_, Throw>(KeptScript {
                loaded,
                source_url: magic_comment(&key.code, "sourceURL"),
                source_map_url: magic_comment(&key.code, "sourceMappingURL"),
                file: made.file,
                text: made.text,
                shift: Shift { lines: key.origin.line, columns: key.origin.column, first: key.origin.first },
            })
        })??;
        made.note();
        let id = self.kept.len() as u32;
        self.kept.push(made);
        if self.found.len() >= FOUND_SCRIPTS {
            self.found.clear();
        }
        self.found.insert(key, id);
        Ok((id, false))
    }

    fn compile(
        cx: &Cx,
        loader: &vela_front::lint::repl::EvalLoader,
        key: &ScriptKey,
    ) -> Result<vela_front::lint::repl::Evaluated, Box<vela_front::CompileError>> {
        let ScriptKey { code, file, origin, params } = key;
        let url = magic_comment(code, "sourceURL");
        let file = url.as_deref().unwrap_or(if file.is_empty() { "<anonymous>" } else { file });
        let Some((params, extensions)) = params else {
            return compile_script(cx, loader, code, file, false, Some(ScriptKind::Vm(*origin)));
        };
        let head = format!("(function ({params}) ");
        let body_at = head.len() as u32;
        let text = head + "{\n" + code + "\n})";
        let kind = |body_at| Some(ScriptKind::VmFunction(body_at, *origin));
        // An error in the body is V8's for a function's statements: a `}` too many is one there.
        let plain = compile_script(cx, loader, &text, file, false, kind(Some(body_at))).map_err(|error| {
            let alone = compile_script(cx, loader, code, file, true, None);
            alone.err().filter(|alone| !alone.module_syntax).map_or(error, |mut alone| {
                // Its line is under the function's first.
                if let Some(range) = alone.thrown.as_mut().and_then(|thrown| thrown.range.as_mut()) {
                    *range = range.start + body_at as usize + 2..range.end + body_at as usize + 2;
                }
                alone.text = Some(text.as_str().into());
                alone
            })
        })?;
        if *extensions == 0 {
            return Ok(plain);
        }
        let scopes: String = (0..*extensions).rev().map(|at| format!("with (arguments[{at}]) ")).collect();
        compile_script(cx, loader, &format!("(function () {{ {scopes}return {text} }})"), file, false, kind(None))
    }
}

/// `[value, sourceURL, sourceMapURL, found]`, for the `vm` module.
fn described(cx: &mut Cx, script: &KeptScript, value: JsValue, found: bool) -> Result<JsValue, Throw> {
    let mut parts = vec![value];
    for url in [&script.source_url, &script.source_map_url] {
        parts.push(match url {
            Some(url) => cx.string(url)?.into(),
            None => cx.undefined(),
        });
    }
    parts.push(cx.boolean(found));
    Ok(cx.array_of(&parts)?.value())
}

/// The value of the last `//# name=value` comment of `code` (V8's `TryToParseMagicComment`).
fn magic_comment(code: &str, name: &str) -> Option<String> {
    let mut found = None;
    for (at, _) in code.match_indices(name) {
        let Some(before) = code[..at].strip_suffix([' ', '\t']) else { continue };
        let before = before.trim_end_matches([' ', '\t']);
        let Some(rest) = code[at + name.len()..].strip_prefix('=').filter(|_| before.ends_with("//#") || before.ends_with("//@")) else { continue };
        let line = rest.lines().next().unwrap_or_default().trim();
        found = Some(line).filter(|line| !line.is_empty() && !line.contains(|c: char| c.is_whitespace() || c == '"' || c == '\''));
    }
    found.map(str::to_string)
}

/// Node's `CompileCacheEnableStatus`.
#[derive(Clone, Copy)]
#[repr(u8)]
enum CompileCacheStatus {
    Failed = 0,
    #[cfg(feature = "node")]
    Enabled = 1,
    #[cfg(feature = "node")]
    AlreadyEnabled = 2,
    Disabled = 3,
}

fn debugs_compile_cache() -> bool {
    std::env::var("NODE_DEBUG_NATIVE").is_ok_and(|wanted| wanted.split(',').any(|name| name.eq_ignore_ascii_case("COMPILE_CACHE")))
}

fn compile_cache_disabled() -> (CompileCacheStatus, String, String) {
    let message = "Disabled by NODE_DISABLE_COMPILE_CACHE";
    if debugs_compile_cache() {
        eprintln!("[compile cache] {message}.");
    }
    (CompileCacheStatus::Disabled, message.into(), String::new())
}

/// Node's `Environment::EnableCompileCache`: its status, message and directory.
#[cfg(feature = "node")]
fn enable_compile_cache(
    code: &vela_front::lint::repl::cache::Cache,
    dir: &str,
    portable: bool,
    read_only: bool,
) -> (CompileCacheStatus, String, String) {
    use vela_front::lint::repl::cache::{Place, System};
    if let Some((_, used)) = code.directory() {
        return (CompileCacheStatus::AlreadyEnabled, String::new(), used);
    }
    let debug = debugs_compile_cache();
    let enabled = code.use_directory(Place {
        given: dir.into(),
        dir: vela_node::resolved(Path::new(dir)),
        tag: format!("{NODE_VERSION}-{}", vela_node::arch()),
        user: vela_node::user(),
        portable,
        read_only,
        debug,
        system: System {
            crc32: vela_sys::compress::zlib::crc32,
            mkdir: vela_node::make_directories,
            allowed: vela_node::permission::may_use,
            describe: |error| vela_sys::errors::uv_error(error.raw_os_error().unwrap_or_default()).2.into(),
        },
    });
    match enabled {
        Ok(()) => (CompileCacheStatus::Enabled, String::new(), code.directory().map(|(asked, _)| asked).unwrap_or_default()),
        Err(message) => {
            if debug {
                eprintln!("[compile cache] {message}");
            }
            (CompileCacheStatus::Failed, message, String::new())
        }
    }
}

#[cfg(not(feature = "node"))]
fn enable_compile_cache(_: &vela_front::lint::repl::cache::Cache, _: &str, _: bool, _: bool) -> (CompileCacheStatus, String, String) {
    (CompileCacheStatus::Failed, "This build has no compile cache".into(), String::new())
}

/// The version of this build and what text it is, in hexadecimal digits.
fn cache_key(code: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (env!("CARGO_PKG_VERSION"), code).hash(&mut hasher);
    format!("{:016x}{:016x}", code.len(), hasher.finish())
}

/// What `vm` runs a script with.
#[derive(Default)]
struct Bounds {
    /// Milliseconds after which it is stopped.
    timeout: Option<f64>,
    /// SIGINT stops it.
    sigint: bool,
    /// It has a microtask queue of its own, which this function runs.
    checkpoint: Option<JsValue>,
}

impl Bounds {
    fn any(&self) -> bool {
        self.timeout.is_some() || self.sigint || self.checkpoint.is_some()
    }
}

/// Runs a script within `bounds` (Node's `ContextifyScript::EvalMachine`).
fn bounded(cx: &mut Cx, bounds: Bounds, run: impl FnOnce(&mut Cx) -> Result<JsValue, Throw>) -> Result<JsValue, Throw> {
    let handles = cx.handles_len();
    // JavaScript running spends the values given as arguments.
    let checkpoint = bounds.checkpoint.map(|function| cx.push_handle(function)).transpose()?;
    #[cfg(feature = "node")]
    let (_listening, signal) = if bounds.sigint {
        (vela_sys::signal::Break::start().ok(), Some(vela_sys::signal::Break::came as fn() -> bool))
    } else {
        (None, None)
    };
    #[cfg(not(feature = "node"))]
    let signal = None;
    let timeout = bounds.timeout.map(|ms| std::time::Duration::from_secs_f64(ms.max(0.0) / 1e3));
    let (result, stop) = vela_host::watched(timeout, signal, || {
        cx.isolated(checkpoint.is_some(), |cx| {
            let value = run(cx)?;
            let Some(checkpoint) = checkpoint else {
                return Ok(value);
            };
            let value = cx.push_handle(value)?;
            let (function, this) = (cx.handle_at(checkpoint)?, cx.undefined());
            cx.call(function, this, &[])?;
            cx.handle_at(value)
        })
    });
    cx.truncate_handles(handles);
    let (code, message) = match stop {
        None => return result,
        Some(vela_host::Stop::Timeout) => (
            "ERR_SCRIPT_EXECUTION_TIMEOUT",
            format!("Script execution timed out after {}ms", bounds.timeout.unwrap_or_default()),
        ),
        Some(vela_host::Stop::Signal) => {
            #[cfg(feature = "node")]
            vela_sys::signal::Break::take();
            ("ERR_SCRIPT_EXECUTION_INTERRUPTED", "Script execution was interrupted by `SIGINT`".to_string())
        }
    };
    let error = cx.new_error(ErrorKind::Error, &message)?;
    let code = cx.string(code)?;
    cx.set(error, "code", code)?;
    Err(Throw::Value(error.value()))
}

/// What code that does not compile throws: Node's error for a module that is not there, else
/// a `SyntaxError` with V8's message. For what Node compiles itself (`marked`: scripts and
/// modules, not `eval` or `Function`) also where it is, under Node's private symbol.
fn compile_error(cx: &mut Cx, error: Box<vela_front::CompileError>, marked: Option<Origin>) -> Throw {
    marked_error(cx, error, marked, false, false)
}

/// `shown`: an error with a `code`, whose `stack` has no source line in Node, has one for the
/// report of what nothing caught. `imports`: what `import()` loads, where a CommonJS module that
/// does not parse has its source line in the `stack`, as from `require`.
fn marked_error(cx: &mut Cx, error: Box<vela_front::CompileError>, marked: Option<Origin>, shown: bool, imports: bool) -> Throw {
    let (kind, vela_front::Thrown { code, message, range, linking, url, cause, .. }) = node_error(&error);
    let vela_front::CompileError { source, text, shown: place, .. } = *error;
    let made = cx.new_error(kind, &message).and_then(|made| {
        if let Some(code) = code {
            let code = cx.string(code)?;
            cx.set(made, "code", code)?;
        }
        if let Some(url) = url {
            let url = cx.string(&url)?;
            cx.set(made, "url", url)?;
        }
        if let Some(cause) = cause {
            let kind = match cause {
                vela_front::Cause::Read(..) => ErrorKind::Error,
                vela_front::Cause::Json(_) => ErrorKind::SyntaxError,
                vela_front::Cause::Url(..) | vela_front::Cause::FileUrl(_) => ErrorKind::TypeError,
            };
            let cause = cx.new_error(kind, &cause.text())?;
            cx.set(made, "cause", cause)?;
        }
        if code == Some(vela_front::ACCESS_DENIED) {
            for (name, value) in [("permission", "FileSystemRead"), ("resource", source.as_str())] {
                let value = cx.string(value)?;
                cx.set(made, name, value)?;
            }
        }
        let commonjs = imports && place == source && Path::new(&place).is_absolute();
        match (text, range) {
            (Some(text), Some(range)) if linking || (commonjs && code.is_none()) => {
                let gap = if linking { "" } else { "\n" };
                cx.place_in_stack(made, &(arrow(&place, &text, range, Origin::default()) + gap), &format!("{kind:?}: {message}"))?;
            }
            (Some(text), Some(range)) if (code.is_none() || shown) && let Some(origin) = marked => {
                cx.set_arrow(made, &arrow(&source, &text, range, origin))?;
            }
            _ => {}
        }
        if let Some(code) = code.filter(|code| *code != vela_front::SOURCE_PHASE) {
            cx.place_in_stack(made, "", &format!("{kind:?} [{code}]: {message}"))?;
        }
        Ok(Throw::Value(made.value()))
    });
    made.unwrap_or_else(|failed| failed)
}

/// What Node throws for `error`.
pub(crate) fn node_error(error: &vela_front::CompileError) -> (ErrorKind, vela_front::Thrown) {
    let Some(thrown) = &error.thrown else {
        let message = error.message.strip_prefix("SyntaxError: ").unwrap_or(&error.message).to_string();
        return (ErrorKind::SyntaxError, vela_front::Thrown { code: None, message, type_error: false, range: error.span.clone(), ..Default::default() });
    };
    let kind = match thrown.code {
        None | Some(vela_front::SOURCE_PHASE | vela_front::INVALID_PACKAGE_MAP) => ErrorKind::SyntaxError,
        Some(_) if thrown.type_error => ErrorKind::TypeError,
        Some(_) => ErrorKind::Error,
    };
    let mut thrown = thrown.clone();
    thrown.range = thrown.range.or_else(|| error.span.clone());
    (kind, thrown)
}

/// Node's `GetErrorSource`: where `range` of `text` is, its line, and a caret under each
/// character.
pub(crate) fn arrow(file: &str, text: &str, range: std::ops::Range<usize>, origin: Origin) -> String {
    let start = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let line = text[start..].lines().next().unwrap_or_default();
    let number = text[..start].matches('\n').count() as i64 + 1 + i64::from(origin.line);
    let (from, to) = ((range.start - start).min(line.len()), (range.end - start).min(line.len()));
    let carets = "^".repeat(line[from..to].chars().count());
    format!("{file}:{number}\n{line}\n{}{carets}\n", blank(&line[..from]))
}

/// As wide as `text` where it is shown.
fn blank(text: &str) -> String {
    text.chars().map(|c| if c == '\t' { '\t' } else { ' ' }).collect()
}

/// Shows where `thrown`, which a script threw, was thrown: its source line and a caret, unless
/// it has them.
fn show_place(cx: &mut Cx, thrown: JsValue) -> Result<(), Throw> {
    let Some(object) = cx.as_object(thrown)? else { return Ok(()) };
    if cx.has_arrow(object)? {
        return Ok(());
    }
    let Some(place) = cx.thrown_place(thrown)? else { return Ok(()) };
    let line = vela_vm::eval_place(&place.file, place.line as usize).or_else(|| {
        vela_front::read_to_string(Path::new(&diagnostic::path_of(&place.file))).ok()?.lines().nth(place.line.checked_sub(1)? as usize).map(|line| (line.to_string(), 0))
    });
    let Some((line, shift)) = line else { return Ok(()) };
    let before: String = char::decode_utf16(line.encode_utf16().take((place.column.saturating_add_signed(-shift) as usize).saturating_sub(1))).map(|c| c.unwrap_or(' ')).collect();
    cx.set_arrow(object, &format!("{}:{}\n{line}\n{}^\n", place.file, place.line, blank(&before)))
}

/// When JavaScript becomes machine code.
#[cfg(feature = "jit")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Jit {
    /// Never: the interpreter runs all of it.
    Off,
    /// A loop once it is hot.
    #[default]
    Hot,
    /// Every loop within a few times round, and back in the interpreter as often: slow, for
    /// testing that the two do the same.
    Always,
    /// A hot loop, if its code was made ahead of time ([Rt::embedded_native]). None is made here.
    Ahead,
    /// Every function before it first runs, for a program that runs without the interpreter's
    /// dispatch loop: `strict` ends the process where that is still needed. With `ahead` only code
    /// that was made ahead of time is run, and none is made here.
    Only { strict: bool, ahead: bool },
}

/// What a runtime starts with: `--jitless` sets it.
#[cfg(feature = "jit")]
pub static JITLESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "jit")]
impl Jit {
    /// What `--jitless` or `VELA_JIT` says, the latter for comparing them: `0`, `ahead`, `always`,
    /// `only` or `only-strict`.
    pub fn asked() -> Self {
        match std::env::var("VELA_JIT").as_deref() {
            _ if JITLESS.load(std::sync::atomic::Ordering::Relaxed) => Jit::Off,
            Ok("0") => Jit::Off,
            Ok("always") => Jit::Always,
            Ok("ahead") => Jit::Ahead,
            Ok("only") => Jit::Only { strict: false, ahead: false },
            Ok("only-strict") => Jit::Only { strict: true, ahead: false },
            _ => Jit::Hot,
        }
    }

    /// How an executable that was built with `--native=only` runs, whatever [Jit::asked] says: that
    /// only adds `strict`.
    pub fn built_only() -> Self {
        Jit::Only { strict: matches!(Self::asked(), Jit::Only { strict: true, .. }), ahead: true }
    }
}

impl Rt {
    pub fn new() -> Self {
        preset_prelude();
        #[allow(unused_mut)] // Without addons or Node's modules, nothing more is registered.
        let mut rt = Self {
            host: Registry::default(),
            options: Options {
                use_type_evidence: true,
            },
            lints: lint::LintConfig::new(),
            target: TargetConfig::new(),
            loader: LoaderConfig::default(),
            runtime_loader: std::rc::Rc::new(RefCell::new(vela_front::lint::repl::EvalLoader::new(
                LoaderConfig::default(),
                Options { use_type_evidence: true },
            ))),
            diagnostics: RefCell::default(),
            limits: Limits::default(),
            vm: RefCell::new(Vm::new()),
            sources: RefCell::default(),
            exit_code: std::cell::Cell::new(None),
            writing: RefCell::default(),
            #[cfg(feature = "compile")]
            machine_code: None,
            #[cfg(feature = "ffi")]
            calls: Default::default(),
        };
        #[cfg(feature = "napi")]
        rt.register_addons();
        #[cfg(feature = "ffi")]
        foreign::register(&mut rt.host, rt.calls.clone());
        #[cfg(feature = "node")]
        vela_node::install(&mut rt.host);
        rt.register_eval();
        #[cfg(feature = "jit")]
        rt.set_jit(Jit::asked());
        rt
    }

    /// When loops become machine code from now on.
    #[cfg(feature = "jit")]
    pub fn set_jit(&self, jit: Jit) {
        self.set_compiler(jit, None);
    }

    #[cfg(feature = "jit")]
    fn set_compiler(&self, jit: Jit, archive: Option<vela_jit::Archive>) {
        let archive = archive.map(std::rc::Rc::new);
        // It also has the code for the calls of C functions.
        #[cfg(feature = "ffi")]
        if let Some(archive) = &archive {
            // The first stays: an executable has one.
            let _ = self.calls.set(archive.clone());
        }
        use vela_vm::tier::{Compiler, When};
        let when = match jit {
            Jit::Always => When::Always,
            Jit::Only { strict, .. } => When::Only { strict },
            Jit::Off | Jit::Hot | Jit::Ahead => When::Hot,
        };
        let compiler: Option<Box<dyn Compiler>> = match jit {
            Jit::Off => None,
            Jit::Ahead | Jit::Only { ahead: true, .. } => Some(Box::new(vela_jit::Ahead::new(archive))),
            #[cfg(feature = "compile")]
            Jit::Hot | Jit::Always | Jit::Only { ahead: false, .. } => Some(Box::new(vela_jit::Jit::new(archive))),
            // Without a compiler there is only what was made ahead of time.
            #[cfg(not(feature = "compile"))]
            Jit::Hot | Jit::Always | Jit::Only { ahead: false, .. } => Some(Box::new(vela_jit::Ahead::new(archive))),
        };
        self.vm.borrow_mut().set_compiler(compiler, when);
    }

    /// [Rt::set_jit], which takes the loops that `archive` has from there: [Rt::embeddable_native]
    /// made it. One for another Vela or processor is no error: the program runs without it.
    ///
    /// # Safety
    ///
    /// `archive` is what that gave, unchanged: it is run as it is.
    #[cfg(feature = "jit")]
    pub unsafe fn embedded_native(&self, jit: Jit, archive: &'static [u8]) {
        // SAFETY: the caller's.
        if let Some(archive) = unsafe { vela_jit::Archive::read(archive) } {
            self.set_compiler(jit, Some(archive));
        }
    }

    /// [Rt::embedded_native] with the code that was linked into this executable, if any was:
    /// `false` when there is none for this Vela.
    ///
    /// # Safety
    ///
    /// A symbol `vela_native_table` of this process is from an object of [Rt::embeddable_object].
    #[cfg(feature = "jit")]
    pub unsafe fn linked_native(&self, jit: Jit) -> bool {
        #[cfg(unix)]
        {
            let Some(table) = vela_sys::library::in_process(vela_sys::native_table::TABLE) else { return false };
            // SAFETY: the caller's, and the executable is never unloaded.
            let Some(table) = (unsafe { vela_sys::native_table::Table::at(table.as_ptr().cast()) }) else { return false };
            // SAFETY: the caller's.
            if let Some(archive) = unsafe { vela_jit::Archive::of_parts(table.stamp(), table.stubs(), table.iter()) } {
                self.set_compiler(jit, Some(archive));
                return true;
            }
        }
        #[cfg(not(unix))]
        let _ = jit;
        false
    }

    /// The machine code of the functions and loops in the programs whose main files are `roots`, or
    /// that load them with `require`, and how many that is. What is of Vela's own library is not in
    /// it ([Rt::native_library]).
    #[cfg(feature = "compile")]
    pub fn embeddable_native(&self, roots: &[PathBuf]) -> Option<(Vec<u8>, usize)> {
        self.embeddable_native_with(roots, &NativeLibrary::default(), &[])
    }

    /// [Rt::embeddable_native] with the code of `library`.
    /// With it is the code for calls of C functions with `signatures`.
    #[cfg(feature = "compile")]
    pub fn embeddable_native_with(&self, roots: &[PathBuf], library: &NativeLibrary, signatures: &[vela_ir::ffi::Signature]) -> Option<(Vec<u8>, usize)> {
        vela_jit::Archive::build_with(&self.regions_of(roots), &library.functions, signatures)
    }

    /// [Rt::embeddable_native_with] as an object file for a linker, whose table [Rt::linked_native] reads.
    #[cfg(feature = "compile")]
    pub fn embeddable_object(&self, roots: &[PathBuf], library: &NativeLibrary, signatures: &[vela_ir::ffi::Signature]) -> Option<(Vec<u8>, usize)> {
        let mut codegen = vela_jit::Codegen::new(vela_jit::Processor::Any)?;
        let stamp = vela_jit::stamp();
        let mut writer = vela_object::Writer::new(vela_object::Target::host()?, stamp.as_bytes(), &codegen.stubs()?);
        for (at, region) in self.regions_of(roots).iter().enumerate() {
            if let Some(code) = codegen.compile(region, None) {
                // Regions have no names to give.
                let kind = if region.function.is_some() { "function" } else { "loop" };
                writer.add(&format!("{kind}{at}"), vela_jit::name_of(region), &code);
            }
        }
        for (at, (found_by, code)) in library.functions.iter().enumerate() {
            writer.add(&format!("library{at}"), *found_by, code);
        }
        // The last of the library's is the list of them.
        let count = writer.len() - usize::from(!library.functions.is_empty());
        for (at, (found_by, code)) in codegen.calls(signatures).iter().enumerate() {
            writer.add(&format!("call{at}"), *found_by, code);
        }
        Some((writer.finish().ok()?, count))
    }

    #[cfg(feature = "compile")]
    fn regions_of(&self, roots: &[PathBuf]) -> Vec<vela_vm::tier::Region> {
        let mut regions = Vec::new();
        for root in roots {
            // One that does not compile says so when it is loaded.
            if let Ok(program) = self.load(root) {
                regions.extend(program.regions());
            }
        }
        let required = self.look_at_required(roots, |vm, program, made| vm.regions_of_loaded(program, &self.host, made.module, made.prelude_globals, made.late, made.shares));
        // One that does not compile says so when it is loaded.
        regions.extend(required.into_iter().flatten().flat_map(Result::unwrap_or_default));
        regions
    }

    /// Which functions the program of `graph` can run: of its main file, with all of Vela's library.
    /// It is an error when the graph has no modules.
    pub fn reach(&self, graph: &vela_front::graph::Graph) -> Result<Reach, Error> {
        let (main, _) = graph.modules.first().ok_or("the program has no modules")?;
        let module = self.compile(main)?.into_module();
        let asked = vela_front::asked::asked(graph, &self.loader_config());
        use vela_ir::reach::Start;
        let mut globals: std::collections::BTreeSet<String> = asked.globals.union(&asked.names).cloned().collect();
        let globals_known = !asked.any_global() && !asked.loose_this;
        // A child process and `process.execve` start this program again with options of their own.
        let again = asked.any_module() || ["node:child_process", "node:cluster"].iter().any(|&name| asked.modules.contains(name)) || globals.contains("execve");
        let mut starts = Vec::new();
        // Any executable can be started with a channel, and finds its files by `node:fs`.
        starts.extend([Start::Channel, Start::ClusterWorker, Start::Files]);
        // A worker runs code, with options of its own as well.
        let works = asked.modules.contains("node:worker_threads") || !globals_known || globals.contains("Worker");
        if works {
            starts.extend([Start::Worker, Start::Evaluated, Start::EvalGlobals, Start::WebWorker, Start::FrozenIntrinsics]);
        }
        if self.loader_config().frozen_intrinsics {
            starts.push(Start::FrozenIntrinsics);
        }
        // Other options, and what other starts run, come to more than the program names.
        if again || works || asked.computed {
            globals.insert(vela_ir::reach::ANY_NAME.into());
        }
        let reached = vela_ir::reach::reachable(&module, &vela_ir::reach::Asked {
            modules: (!asked.any_module()).then_some(&asked.modules),
            globals: globals_known.then_some(&globals),
            starts: (!again).then_some(&starts),
        });
        Ok(Reach { module, reached, asked })
    }

    /// What compiled code leaves to the interpreter in the program of `graph`.
    #[cfg(feature = "jit")]
    pub fn left_out(&mut self, graph: &vela_front::graph::Graph) -> Result<ProgramLeftOut, Error> {
        // As such a program has its functions ([vela_vm::Vm::set_compiler]): also those get code
        // that the interpreter would do better, and are long.
        vela_vm::tier::enter_everywhere(true);
        let Reach { module, reached, asked } = self.reach(graph)?;
        let modules = &graph.modules;
        // What Vela made of no file has no place.
        let of_program = |left: &LeftOut| left.place.as_ref().is_some_and(|(file, ..)| !file.starts_with("node:") && !file.starts_with("vela:"));
        // With all of the library, of which [Rt::load] reads a function when it first runs.
        let library = Program::new(module)?.left_out_of(|func| reached.contains(func));
        let library = library.iter().filter(|left| !of_program(left)).count();
        let mut found = Vec::new();
        for root in self.embeddable_code(modules)?.1 {
            if !modules.iter().any(|(path, is_commonjs)| *path == root && *is_commonjs) {
                found.extend(self.load(&root)?.left_out());
            }
        }
        let commonjs: Vec<PathBuf> = modules.iter().filter(|(_, is_commonjs)| *is_commonjs).map(|(path, _)| path.clone()).collect();
        for left in self.look_at_required(&commonjs, |vm, program, made| vm.left_out_of_loaded(program, &self.host, made.module, made.prelude_globals, made.late, made.shares))? {
            found.extend(left?);
        }
        // A module can be in more than one of these programs.
        let mut seen = std::collections::HashSet::new();
        found.retain(|left| of_program(left) && seen.insert(left.clone()));
        Ok(ProgramLeftOut { functions: found, library, asked })
    }

    /// What `look` finds in each of the CommonJS files `paths`, loaded as a program that runs loads
    /// them, or why it cannot be.
    #[cfg(feature = "jit")]
    fn look_at_required<T>(
        &self,
        paths: &[PathBuf],
        look: impl Fn(&mut Vm, &Program, vela_front::lint::repl::Evaluated) -> Result<Vec<T>, RunError>,
    ) -> Result<Vec<Result<Vec<T>, Error>>, Error> {
        // They are loaded beside a program that is running.
        let program = self.load_source("vela-build.mjs", "")?;
        drop(self.start(&program)?);
        let loader = self.runtime_loader.borrow();
        let found = paths.iter().map(|path| {
            let made = vela_front::lint::repl::required(path, &loader)?.ok_or_else(|| format!("cannot read {}", path.display()))?;
            Ok(look(&mut *self.vm()?, &program, made)?)
        });
        Ok(found.collect())
    }

    /// `vela:eval`, which compiles and evaluates JavaScript source at runtime (`eval`, `Function`,
    /// dynamic `require` of `.js`/`.cjs` files).
    fn register_eval(&mut self) {
        let mut loader = self.loader_config();
        loader.hosts.as_mut().unwrap().push("vela:eval".into());
        loader.host_exports.as_mut().unwrap().insert(
            "vela:eval".into(),
            vela_front::EVAL_EXPORTS.map(String::from).to_vec(),
        );
        let loader = vela_front::lint::repl::EvalLoader::new(loader, Options { use_type_evidence: true });
        // For comparing the two: `1` compiles all of a file when it loads, `0` leaves what
        // it can of every file until it is called.
        let loader = match std::env::var("VELA_EAGER").as_deref() {
            Ok("1") => loader.waits_from(usize::MAX),
            Ok("0") => loader.waits_from(0),
            _ => loader,
        };
        *self.runtime_loader.borrow_mut() = loader;
        let evals = std::rc::Rc::new(RefCell::new(KeptEvals::default()));
        let (made, direct_evals) = (evals.clone(), evals.clone());
        let [known, names, hooked, imports, requires, loader, scripts, globals, functions, wrappers, compiler, enabling, directory, flushing, direct, linked, asked] = std::array::from_fn(|_| self.runtime_loader.clone());
        let compiled = std::rc::Rc::new(RefCell::new(Scripts::default()));
        let (run, made_functions, keys) = (compiled.clone(), compiled.clone(), compiled.clone());
        self.host
            .module("vela:eval")
            // The URL, or why there is none: the error's code and message. `kind`: the
            // `type` attribute, `""` without one; none for `import.meta.resolve`.
            .function("resolveImport", move |specifier: String, filename: String, kind: Option<String>, conditions: Option<Vec<String>>| -> Vec<String> {
                let loader = imports.borrow();
                let kind = kind.as_deref().map(|kind| Some(kind).filter(|kind| !kind.is_empty()));
                let conditions: Option<Vec<&str>> = conditions.as_ref().map(|given| given.iter().map(String::as_str).collect());
                match vela_front::resolve_import(loader.config(), loader.files(), &specifier, &filename, kind, conditions.as_deref()) {
                    Ok(url) => vec![url],
                    Err(problem) => problem.parts(),
                }
            })
            .expect("resolveImport registers once")
            .function("resolveRequire", move |specifier: String, parent_dir: String, conditions: Option<Vec<String>>, from: Option<String>| -> Vec<String> {
                let loader = requires.borrow();
                let conditions: Option<Vec<&str>> = conditions.as_ref().map(|given| given.iter().map(String::as_str).collect());
                let found =
                    vela_front::resolve_require(loader.config(), loader.files(), &specifier, &parent_dir, conditions.as_deref(), from.as_deref());
                match found {
                    Ok(found) => found.into_iter().collect(),
                    Err(problem) => problem.parts(),
                }
            })
            .expect("resolveRequire registers once")
            // What the search for modules warns of, since the last call: each one's type, code and message.
            .function("takeNotices", || -> Vec<String> {
                let notices = vela_front::take_notices().into_iter();
                notices.flat_map(|(kind, code, message)| [kind.into(), code.unwrap_or_default().into(), message]).collect()
            })
            .expect("takeNotices registers once")
            // For `module.registerHooks`, which walks the graph of imports itself.
            .function("moduleRequests", |url: String, format: String, source: String| -> Option<Vec<String>> {
                let format = vela_front::hooked::Format::named(&format)?;
                let Ok(requests) = vela_front::hooked::module_requests(&url, format, &source) else { return Some(Vec::new()) };
                requests.map(|requests| requests.into_iter().flat_map(|(specifier, kind)| [specifier, kind.name().into()]).collect())
            })
            .expect("moduleRequests registers once")
            .function("stripTypes", |code: String| -> Vec<String> {
                match vela_front::strip::strip_types(&code) {
                    Ok(code) => vec![code],
                    Err(problem) => {
                        let kind = if problem.unsupported { "UnsupportedSyntax" } else { "InvalidSyntax" };
                        vec![kind.into(), problem.message, problem.line.to_string(), problem.snippet]
                    }
                }
            })
            .expect("stripTypes registers once")
            .function("topLevelAwaits", |url: String, format: String, source: String| -> Vec<String> {
                let awaits = vela_front::hooked::Format::named(&format).and_then(|format| vela_front::hooked::top_level_awaits(&url, format, &source).ok());
                awaits.into_iter().flatten().flat_map(|(line, column, text)| [line.to_string(), column.to_string(), text]).collect()
            })
            .expect("topLevelAwaits registers once")
            .function("packageScope", |filename: String| -> Vec<String> {
                vela_front::hooked::package_scope(&filename).map_or_else(Vec::new, |(file, kind)| std::iter::once(file).chain(kind).collect())
            })
            .expect("packageScope registers once")
            .function("hasModule", move |url: String| known.borrow().has_module(&url))
            .expect("hasModule registers once")
            .function("commonjsNames", move |filename: String| names.borrow().commonjs_names(&filename))
            .expect("commonjsNames registers once")
            .function("mapSources", vela_vm::map_sources)
            .expect("mapSources registers once")
            .function("evalHooked", move |cx: &mut Cx, code: String, filename: String, given: Vec<String>| -> Result<JsValue, Throw> {
                let loader = hooked.borrow();
                let modules = hooked_modules(given);
                loader.with_hooked(modules, || compile_script(cx, &loader, &code, &filename, false, None))
                    .map_err(|error| marked_error(cx, error, Some(Origin::default()), false, true))
                    .and_then(|compiled| {
                        drop(loader);
                        vela_vm::note_eval_source(&compiled.file, &compiled.text, Shift::default());
                        cx.eval_ir_module(compiled.module, compiled.prelude_globals, compiled.late, compiled.shares)
                    })
            })
            .expect("evalHooked registers once")
            .function("evalCode", move |cx: &mut Cx, code: String, filename: Option<String>| -> Result<JsValue, Throw> {
                let file = filename.as_deref().unwrap_or(EVAL_FILE);
                evaluate(cx, &loader.borrow(), &code, file, false)
                    .map_err(|error| marked_error(cx, error, filename.is_some().then(Origin::default), file == vela_front::ENTRY_EVAL, true))?
            })
            .expect("evalCode registers once")
            // `vm.Script`: the id of a script compiled and kept, and what its `sourceURL` and
            // `sourceMappingURL` comments say. `imports` is whom its `import()`s are asked of.
            .function(
                "compileScript",
                move |cx: &mut Cx, code: String, file: String, line: f64, column: f64, imports: f64, realm: Option<JsValue>| -> Result<JsValue, Throw> {
                    let origin = Origin { line: line as i32, column: column as i32, first: 0, imports: Some(imports as u32) };
                    let (id, found) = compiled.borrow_mut().script(cx, &scripts.borrow(), ScriptKey { code, file, origin, params: None }, realm)?;
                    let value = cx.number(f64::from(id));
                    described(cx, &compiled.borrow().kept[id as usize], value, found)
                },
            )
            .expect("compileScript registers once")
            // Runs one: in the `vm` context of `realm`, else the main one. It is stopped after
            // `timeout` ms, or by SIGINT with `sigint`. `checkpoint` runs the microtask queue of
            // its own that it has then. With `display` what it throws gets its source line.
            .function(
                "runScript",
                move |cx: &mut Cx, id: f64, realm: Option<JsValue>, timeout: Option<f64>, sigint: bool, checkpoint: Option<JsValue>, display: bool| -> Result<JsValue, Throw> {
                    let script = run.borrow().kept.get(id as usize).cloned();
                    let Some(script) = script.filter(|script| cx.has_loaded(script.loaded)) else {
                        return Err(Throw::Error { kind: ErrorKind::TypeError, message: "Illegal invocation".into() });
                    };
                    script.note();
                    let bounds = Bounds { timeout, sigint, checkpoint };
                    let realm = realm.unwrap_or_else(|| cx.undefined());
                    let result = cx.in_realm(realm, |cx| match bounds.any() {
                        true => bounded(cx, bounds, |cx| cx.run_loaded(script.loaded)),
                        false => cx.run_loaded(script.loaded),
                    })?;
                    if let (true, Err(Throw::Value(thrown))) = (display, &result) {
                        show_place(cx, *thrown)?;
                    }
                    result
                },
            )
            .expect("runScript registers once")
            // `vm.compileFunction`: a function with these parameters, in the context of `realm`,
            // whose free names are first looked up in `extensions`.
            .function(
                "compileFunction",
                move |cx: &mut Cx,
                      code: String,
                      params: Vec<String>,
                      file: String,
                      line: f64,
                      column: f64,
                      imports: f64,
                      realm: Option<JsValue>,
                      extensions: Vec<JsValue>|
                      -> Result<JsValue, Throw> {
                    let origin = Origin { line: (line as i32).saturating_sub(1), column: column as i32, first: 1, imports: Some(imports as u32) };
                    let key = ScriptKey { code, file, origin, params: Some((params.join(", "), extensions.len())) };
                    let (id, _) = made_functions.borrow_mut().script(cx, &compiler.borrow(), key, realm)?;
                    let script = made_functions.borrow().kept[id as usize].clone();
                    let realm = realm.unwrap_or_else(|| cx.undefined());
                    let handles = cx.handles_len();
                    let given = extensions.iter().map(|extension| cx.push_handle(*extension)).collect::<Result<Vec<_>, _>>()?;
                    let function = cx.in_realm(realm, |cx| {
                        let function = cx.run_loaded(script.loaded)?;
                        if given.is_empty() {
                            return Ok(function);
                        }
                        let extensions = given.iter().map(|extension| cx.handle_at(*extension)).collect::<Result<Vec<_>, _>>()?;
                        let this = cx.undefined();
                        cx.call(function, this, &extensions)
                    })?;
                    cx.truncate_handles(handles);
                    described(cx, &script, function?, false)
                },
            )
            .expect("compileFunction registers once")
            // `vm.SourceTextModule`: whether its code awaits at its top level (`1`), and of each of
            // its imports the specifier, the phase as Node numbers it, how many attributes, and those.
            .function(
                "vmModule",
                move |cx: &mut Cx, code: String, name: String, line: f64, column: f64, realm: Option<JsValue>| -> Result<Vec<String>, Throw> {
                    let origin = Origin { line: line as i32, column: column as i32, ..Origin::default() };
                    let name = magic_comment(&code, "sourceURL").unwrap_or(name);
                    let realm = realm.unwrap_or_else(|| cx.undefined());
                    let gates = asked.borrow().config().gates;
                    let (requests, awaits) = cx.in_realm(realm, |cx| {
                        vela_front::hooked::vm_module(gates, &name, origin, &code).map_err(|error| compile_error(cx, error, Some(origin)))
                    })??;
                    let mut told = vec![String::from(if awaits { "1" } else { "" })];
                    for request in requests {
                        told.extend([request.specifier, request.phase.to_string(), request.attributes.len().to_string()]);
                        told.extend(request.attributes.into_iter().flat_map(|(key, value)| [key, value]));
                    }
                    Ok(told)
                },
            )
            .expect("vmModule registers once")
            // Links the modules `given` (see [vm_modules]) with each other and those linked before.
            .function("linkVmModules", move |cx: &mut Cx, given: Vec<String>, realm: Option<JsValue>| -> Result<JsValue, Throw> {
                let modules = vm_modules(given);
                for (name, origin, text) in modules.values().filter_map(|module| module.vm.as_ref().map(|(name, origin)| (name, origin, &module.source))) {
                    vela_vm::note_eval_source(name, text, Shift { lines: origin.line, columns: origin.column, first: origin.first });
                }
                let realm = realm.unwrap_or_else(|| cx.undefined());
                cx.in_realm(realm, |cx| {
                    let loader = linked.borrow();
                    let made = loader.with_hooked(modules, || compile_script(cx, &loader, "0", "<import>.mjs", false, None));
                    let made = made.map_err(|mut error| {
                        // Where it is is for the report of what nothing caught.
                        if let Some(thrown) = &mut error.thrown {
                            thrown.linking = false;
                        }
                        compile_error(cx, error, Some(Origin::default()))
                    })?;
                    drop(loader);
                    cx.eval_ir_module(made.module, made.prelude_globals, made.late, made.shares)
                })?
            })
            .expect("linkVmModules registers once")
            // Calls `run` in the context of `realm`; stopped as a script is ([Bounds]).
            .function(
                "runInRealm",
                |cx: &mut Cx, run: JsValue, realm: Option<JsValue>, timeout: Option<f64>, sigint: bool, checkpoint: Option<JsValue>| -> Result<JsValue, Throw> {
                    let bounds = Bounds { timeout, sigint, checkpoint };
                    let realm = realm.unwrap_or_else(|| cx.undefined());
                    let this = cx.undefined();
                    cx.in_realm(realm, |cx| match bounds.any() {
                        true => bounded(cx, bounds, |cx| cx.call(run, this, &[])),
                        false => cx.call(run, this, &[]),
                    })?
                },
            )
            .expect("runInRealm registers once")
            // What a script's `cachedData` says: this build, and the text it is for.
            .function("cacheKey", move |_: &mut Cx, script: Option<f64>, code: Option<String>| -> String {
                let kept = keys.borrow();
                let text = script.and_then(|id| Some(&*kept.kept.get(id as usize)?.text));
                cache_key(text.or(code.as_deref()).unwrap_or_default())
            })
            .expect("cacheKey registers once")
            // Indirect `eval`: global code whose lexical bindings are its own.
            .function("evalGlobal", move |cx: &mut Cx, code: String| -> Result<JsValue, Throw> {
                run_eval(cx, &globals, &evals, code, Asked::Indirect)
            })
            .expect("evalGlobal registers once")
            .function("evalDirect", move |cx: &mut Cx, code: String, scope: String, objects: String| -> Result<JsValue, Throw> {
                let file = eval_name(cx, &code);
                run_eval(cx, &direct, &direct_evals, code, Asked::Direct { scope, objects, file })
            })
            .expect("evalDirect registers once")
            // `Function` and its kin: `kind` is `function`, `async function*` and so on. The
            // code is one function expression: nothing at the top level that two runs would share.
            .function("evalFunction", move |cx: &mut Cx, kind: String, params: String, body: String| -> Result<JsValue, Throw> {
                let (code, body_at) = vela_front::lint::repl::function_text(&kind, &params, &body);
                run_eval(cx, &functions, &made, code, Asked::Function(body_at))
            })
            .expect("evalFunction registers once")
            // `module.enableCompileCache`: Node's `CompileCacheEnableStatus`, the message and the
            // directory. `disabled`: `NODE_DISABLE_COMPILE_CACHE` is set.
            .function(
                "enableCompileCache",
                move |cx: &mut Cx, dir: String, portable: bool, read_only: bool, disabled: bool| -> Result<JsValue, Throw> {
                    let (status, message, directory) = match disabled {
                        true => compile_cache_disabled(),
                        false => enable_compile_cache(enabling.borrow().cache(), &dir, portable, read_only),
                    };
                    let parts = [cx.number(f64::from(status as u8)), cx.string(&message)?.into(), cx.string(&directory)?.into()];
                    Ok(cx.array_of(&parts)?.value())
                },
            )
            .expect("enableCompileCache registers once")
            .function("compileCacheDirectory", move |_: &mut Cx| -> String {
                directory.borrow().cache().directory().map(|(_, used)| used).unwrap_or_default()
            })
            .expect("compileCacheDirectory registers once")
            .function("flushCompileCache", move |_: &mut Cx| {
                let debugs = debugs_compile_cache();
                if debugs {
                    eprintln!("[compile cache] module.flushCompileCache() requested.");
                }
                flushing.borrow().cache().flush();
                if debugs {
                    eprintln!("[compile cache] module.flushCompileCache() finished.");
                }
            })
            .expect("flushCompileCache registers once")
            .function("compileWrapper", move |cx: &mut Cx, code: String, filename: String, format: Option<String>| -> Result<Option<JsValue>, Throw> {
                use vela_front::hooked::Format;
                let loader = wrappers.borrow();
                let named = format.as_deref().and_then(Format::named);
                let format = named.unwrap_or_else(|| loader.files().format(std::path::Path::new(&filename)));
                if format == Format::Module {
                    return Ok(None);
                }
                match loader.with_format(format, || evaluate(cx, &loader, &code, &filename, true)) {
                    Ok(function) => function.map(Some),
                    Err(error) if error.module_syntax && matches!(format, Format::Detect | Format::DetectTypescript) => Ok(None),
                    Err(error) => Err(compile_error(cx, error, Some(Origin::default()))),
                }
            })
            .expect("vela:eval registers once");
    }

    /// `vela:addons`, which loads native addons (`require` of a `.node` file): Node-API,
    /// from `vela-napi`.
    #[cfg(feature = "napi")]
    fn register_addons(&mut self) {
        let library = std::rc::Rc::new(std::cell::Cell::new(None));
        let given = library.clone();
        let scripts = self.runtime_loader.clone();
        let script: vela_napi::Script = std::rc::Rc::new(move |cx, code| {
            let kind = Some((ScriptKind::Vm(Origin::default()), Bounds::default()));
            evaluate_script(cx, &scripts.borrow(), &code, "<anonymous>", false, kind).map_err(|error| compile_error(cx, error, None))?
        });
        self.host
            .module("vela:addons")
            .function("load", move |cx: &mut Cx, path: String, global: JsValue, node: f64| {
                #[cfg(feature = "node")]
                let global = vela_node::permission::check_addon(cx, global)?;
                vela_napi::load(cx, &path, global, library.get(), node as u32, script.clone())
            })
            .expect("vela:addons registers once")
            .function("version", |_: &mut Cx| vela_napi::NAPI_VERSION.to_string())
            .expect("vela:addons version registers once")
            .function("setLibrary", move |cx: &mut Cx, primordials: JsValue, buffer_proto: JsValue, node_api: JsValue| -> Result<(), Throw> {
                given.set(Some(vela_napi::Library::new(cx, primordials, buffer_proto, node_api)?));
                Ok(())
            })
            .expect("vela:addons setLibrary registers once");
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

    /// How modules are found, when a program compiles and while it runs: Node's
    /// `--conditions`, `--no-addons` and `--preserve-symlinks` flags.
    pub fn set_loader(&mut self, loader: LoaderConfig) {
        self.runtime_loader.borrow_mut().set_flags(&loader);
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

    /// The files of the program with main file `main`, and of `others` (see [vela_front::graph]).
    pub fn graph(&self, main: &Path, others: &[std::path::PathBuf]) -> Result<vela_front::graph::Graph, Error> {
        Ok(vela_front::graph::graph(main, others, &self.loader_config())?)
    }

    /// What the lints reported in the last compile, warnings and denied lints; emptied.
    pub fn take_diagnostics(&self) -> Vec<lint::Diagnostic> {
        std::mem::take(&mut self.diagnostics.borrow_mut())
    }

    /// Keeps `compiled`'s reports, and fails when one is a denied lint.
    fn checked(&self, path: &Path, mut compiled: vela_front::Compiled) -> Result<vela_front::Compiled, Error> {
        let denied = compiled.denied();
        *self.diagnostics.borrow_mut() = std::mem::take(&mut compiled.diagnostics);
        if denied > 0 {
            return Err(Box::new(LintsDenied {
                source: diagnostic::shown(&path.display().to_string()),
                count: denied,
            }));
        }
        Ok(compiled)
    }

    /// What the heap holds, and the most it may keep. `None` while a program runs.
    pub fn heap_statistics(&self) -> Option<(vela_vm::HeapStatistics, usize)> {
        Some((self.vm.try_borrow().ok()?.heap_statistics(), self.limits.heap_bytes))
    }

    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    pub fn module(&mut self, name: impl Into<String>) -> Module<'_> {
        self.host.module(name)
    }

    /// A module given as TypeScript source (see [`Registry::add_source`]): it sees the
    /// prelude's internals, `primordials` among them, as Node's own library does.
    pub fn add_source(&mut self, name: impl Into<String>, text: impl Into<vela_vm::HostText>) {
        self.host.add_source(name, text);
    }

    pub fn declaration(&self, module: &str) -> Option<String> {
        self.host.declaration(module)
    }

    /// The program at `path` compiled, with the prelude's functions when it uses them:
    /// one module, as `dump ir` prints it.
    pub fn compile_file(&self, path: impl AsRef<Path>) -> Result<vela_ir::Module, Error> {
        Ok(self.compile(path)?.into_module())
    }

    /// The program at `path` compiled, its functions apart from the prelude's: what
    /// [Rt::link] makes a [Program] of.
    pub fn compile(&self, path: impl AsRef<Path>) -> Result<vela_front::Compiled, Error> {
        self.compile_waiting(path.as_ref(), usize::MAX)
    }

    /// [Rt::compile] for [Rt::run_compiled]: functions of long files are compiled when they
    /// are first called.
    pub fn compile_to_run(&self, path: impl AsRef<Path>) -> Result<vela_front::Compiled, Error> {
        self.compile_waiting(path.as_ref(), self.runtime_loader.borrow().waiting_from())
    }

    fn compile_waiting(&self, path: &Path, waits_from: usize) -> Result<vela_front::Compiled, Error> {
        // What it is kept as says nothing of the options.
        let code = Some(self.code()).filter(|code| self.options.use_type_evidence && code.is_on());
        let compiled = vela_front::compile_with(path, None, self.options, &self.lints, &self.target, &self.loader_config(), code.as_ref(), waits_from);
        if compiled.is_err() {
            self.save_code(true);
        }
        let compiled = compiled.map_err(|error| error as Error)?;
        self.checked(path, compiled)
    }

    /// A compiled program ready to run, linked with the prelude when it uses it. The
    /// prelude is lowered once per process and shared.
    pub fn link(&self, compiled: vela_front::Compiled) -> Result<Program, Error> {
        let compiled = compiled.whole()?;
        let mut program = if !compiled.prelude {
            return Ok(Program::new(compiled.module)?);
        } else if let Some(base) = embedded_base() {
            // A base of its own, read from the embedded bytes (little is read up front):
            // nothing to copy.
            Program::link_owned(base, compiled.module)?
        } else {
            Program::link(prelude_base(self)?, compiled.module)?
        };
        program.keep(compiled.modules);
        Ok(program)
    }

    /// Runs the program at `path` and its event loop until nothing keeps it alive: its
    /// entry's result, read once the loop is done.
    pub fn run(&self, path: impl AsRef<Path>) -> Result<Value, Error> {
        self.run_compiled(self.compile_to_run(path)?)
    }

    /// [Rt::link] and [Rt::run_program] for a program that runs once: a function is lowered
    /// when it is first called.
    pub fn run_compiled(&self, compiled: vela_front::Compiled) -> Result<Value, Error> {
        let Some(base) = embedded_base().filter(|_| compiled.prelude) else {
            return self.run_program(&self.link(compiled)?, vela_front::ENTRY);
        };
        let (mut program, waiting) = Program::link_waiting(base, compiled.module, compiled.late)?;
        program.keep(compiled.modules);
        self.vm()?.wait_with(waiting);
        self.run_program(&program, vela_front::ENTRY)
    }

    /// Compiles `source`, shown as `path`, to [Rt::start] it.
    pub fn load_source(&self, path: impl AsRef<Path>, source: &str) -> Result<Program, Error> {
        self.link(self.compile_source(path.as_ref(), source)?)
    }

    /// Compiles `source`, shown as `path` (which need not exist): `-e` code, as Node runs
    /// it beside the working directory.
    pub fn compile_source(&self, path: &Path, source: &str) -> Result<vela_front::Compiled, Error> {
        self.compile_source_waiting(path, source, usize::MAX)
    }

    fn compile_source_waiting(&self, path: &Path, source: &str, waits_from: usize) -> Result<vela_front::Compiled, Error> {
        self.sources
            .borrow_mut()
            .insert(path.display().to_string(), source.to_string());
        let compiled = vela_front::compile_with(path, Some(source), self.options, &self.lints, &self.target, &self.loader_config(), None, waits_from)
            .map_err(|error| error as Error)?;
        self.checked(path, compiled)
    }

    /// Compiles the program at `path`, to [Rt::start] it.
    pub fn load(&self, path: impl AsRef<Path>) -> Result<Program, Error> {
        self.link(self.compile(path)?)
    }

    /// Runs `program`'s main module and the job queues after it. Its event loop runs
    /// from the [Run]: [Run::run_until_idle], or a turn at a time with [Run::poll].
    pub fn start<'rt>(&'rt self, program: &'rt Program) -> Result<Run<'rt>, Error> {
        Run::start(self, program, vela_front::ENTRY)
    }

    /// Goes on with `program`, which [Rt::start] started last on this runtime, after its [Run]
    /// was dropped: a host that keeps a program to call back into need not keep the [Run].
    /// What it calls has all of [Limits::steps] again.
    pub fn resume<'rt>(&'rt self, program: &'rt Program) -> Result<Run<'rt>, Error> {
        self.vm()?.set_steps(self.limits.steps);
        Ok(Run::new(self, program, true))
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
                .or_else(|| vela_front::read_to_string(path.as_ref()).ok())
        })
    }

    pub fn run_source(&self, path: impl AsRef<Path>, source: &str) -> Result<Value, Error> {
        let waits_from = self.runtime_loader.borrow().waiting_from();
        self.run_compiled(self.compile_source_waiting(path.as_ref(), source, waits_from)?)
    }

    /// Runs `entry` of `module`, then its event loop until nothing keeps it alive.
    pub fn run_ir(&self, module: vela_ir::Module, entry: &str) -> Result<Value, Error> {
        self.run_program(&Program::new(module)?, entry)
    }

    /// The exit code the last run ended with: what Node's 'exit' gave once its event loop
    /// ran out of work (`process.exitCode`). `None` while it runs, for a program without
    /// Node's `process`, and when the run failed: `process.exit` fails it with
    /// [RunError::Exit] (see [RunError::exit_code]).
    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code.get()
    }

    /// Keeps the compiled code of the files the program with main file `main` loads in
    /// directory `dir`, and uses what an earlier run left there. To be called before [Rt::compile].
    pub fn cache_code(&mut self, dir: &Path, main: &Path) {
        let code = self.code();
        code.open(dir, main);
        *self.writing.borrow_mut() = code.sweep();
        #[cfg(feature = "compile")]
        self.keep_machine_code();
    }

    /// Begins with the machine code that an earlier run of the program made, and keeps what this one
    /// makes. Only for one that runs as programs do: the other ways are for tests and for comparing.
    #[cfg(feature = "compile")]
    fn keep_machine_code(&mut self) {
        if Jit::asked() != Jit::Hot {
            return;
        }
        let Some((pack, build)) = self.code().pack() else { return };
        self.machine_code = vela_jit::Kept::open(pack.with_extension(vela_front::lint::repl::cache::MACHINE), build);
        if let Some(kept) = &self.machine_code {
            self.vm.borrow_mut().set_compiler(Some(Box::new(kept.jit())), vela_vm::tier::When::Hot);
        }
    }

    /// Uses the compiled code in `pack`, which [Rt::embeddable_code] made.
    pub fn embedded_code(&mut self, pack: &'static [u8]) {
        self.code().embed(pack);
    }

    /// The compiled code of `modules` (and whether each is a CommonJS one), the main one first. One
    /// that does not compile says so when it is loaded. With it, those of `modules` that together
    /// load all of them.
    pub fn embeddable_code(&mut self, modules: &[(std::path::PathBuf, bool)]) -> std::io::Result<(Vec<u8>, Vec<PathBuf>)> {
        let code = self.code();
        code.embed(&[]);
        let mut roots = Vec::new();
        for (at, (path, is_commonjs)) in modules.iter().enumerate() {
            let root = at == 0 || !is_commonjs && !code.has_module(path);
            if root {
                let _ = self.compile_to_run(path);
            }
            if root || *is_commonjs {
                roots.push(path.clone());
            }
            if *is_commonjs {
                let _ = vela_front::lint::repl::compile_required(path, &self.runtime_loader.borrow());
            }
        }
        Ok((code.embeddable()?, roots))
    }

    /// Node's `NODE_COMPILE_CACHE`, in place of [Rt::cache_code]: the compiled code of all files
    /// goes to `dir`, for this program and others. Why it cannot is no error.
    #[cfg(feature = "node")]
    pub fn compile_cache(&mut self, dir: &str, portable: bool, read_only: bool) {
        if std::env::var_os("NODE_DISABLE_COMPILE_CACHE").is_some() {
            compile_cache_disabled();
            return;
        }
        if portable && debugs_compile_cache() {
            eprintln!("[compile cache] using relative path");
        }
        enable_compile_cache(&self.code(), dir, portable, read_only);
    }

    fn code(&self) -> std::rc::Rc<vela_front::lint::repl::cache::Cache> {
        self.runtime_loader.borrow().cache().clone()
    }

    /// Writes new compiled code, when it is due: beside the program, or at its end
    /// (`last`) before this returns. A cache that cannot be written is no error.
    fn save_code(&self, last: bool) {
        let code = self.code();
        if last {
            code.flush();
        }
        let mut writing = self.writing.borrow_mut();
        if !last && writing.as_ref().is_some_and(|thread| !thread.is_finished()) {
            return;
        }
        if last && let Some(thread) = writing.take() {
            let _ = thread.join();
        }
        // The thread that makes machine code writes that, meanwhile.
        #[cfg(feature = "compile")]
        let machine = self.machine_code.as_ref().and_then(|kept| kept.save(last));
        if let Some(pack) = code.save(last) {
            if last {
                let _ = pack.write();
            } else {
                *writing = std::thread::Builder::new().name("code cache".into()).spawn(move || drop(pack.write())).ok();
            }
        }
        #[cfg(feature = "compile")]
        if let Some(machine) = machine {
            machine.wait();
        }
    }

    /// Runs `entry` of `program`, then its event loop until nothing keeps it alive.
    pub fn run_program(&self, program: &Program, entry: &str) -> Result<Value, Error> {
        // What the main module asks for begins while it runs.
        self.host.run_work(true);
        let result = Run::start(self, program, entry).and_then(|mut run| {
            run.run_until_idle()?;
            let result = run.result();
            #[cfg(feature = "napi")]
            run.enter(|cx| vela_napi::close(cx))?;
            result
        });
        self.host.run_work(false);
        self.save_code(true);
        if let Some(file) = std::env::var_os("VELA_RAN").filter(|file| !file.is_empty()) {
            write_ran(Path::new(&file), program);
        }
        #[cfg(feature = "pairs")]
        eprintln!("{}", program.ran());
        // For seeing whether code that was made ahead of time is run.
        #[cfg(feature = "jit")]
        if std::env::var_os("VELA_JIT_COUNT").is_some() {
            for (count, what) in self.vm.borrow().left_to_loop() {
                eprintln!("vela: {count} times the interpreter for {what}");
            }
            for (count, what) in self.vm.borrow().done_alone() {
                eprintln!("vela: {count} times without machine code: {what}");
            }
            eprintln!("vela: {} functions and loops had machine code", program.native_functions() + program.native_loops());
        }
        result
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

/// What a program can run ([Rt::reach]).
pub struct Reach {
    /// The program's main file, with what it loads at once and all of Vela's library.
    pub module: vela_ir::Module,
    /// Which of its functions can run.
    pub reached: vela_ir::reach::Reached,
    /// What the whole program asks the library for.
    pub asked: vela_front::asked::Asked,
}

/// What compiled code leaves to the interpreter in a program ([Rt::left_out]).
#[cfg(feature = "jit")]
pub struct ProgramLeftOut {
    /// Of the program's own functions.
    pub functions: Vec<LeftOut>,
    /// In how many functions of Vela's library that the program can reach.
    pub library: usize,
    /// What the program asks the library for.
    pub asked: vela_front::asked::Asked,
}

/// Appends the library functions that ran in `program` to `file`, one a line, and an empty line
/// after them: a program and each of its workers write such a block, in one write each.
fn write_ran(file: &Path, program: &Program) {
    use std::io::Write;
    let mut text: String = program.ran_functions().into_iter().map(|name| name + "\n").collect();
    text.push('\n');
    let opened = std::fs::OpenOptions::new().append(true).create(true).open(file);
    if let Err(error) = opened.and_then(|mut opened| opened.write_all(text.as_bytes())) {
        eprintln!("vela: VELA_RAN: {error}");
    }
}

/// The prelude as Vela's build compiled it (see build.rs): what programs compile against,
/// and its bytecode. Statics, each of which is in the executable once.
static PRELUDE_META: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/prelude.meta"));
static PRELUDE_BASE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/prelude.base"));
/// Node's library as the build compiled it (with the `node` feature; else empty): its
/// bytecode is in `PRELUDE_BASE`.
static LIBRARY_META: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/library.meta"));

/// [PRELUDE_BASE] read, whose functions' source texts are in the prelude's and the library's
/// sources: in the order build.rs gave them.
fn embedded_base() -> Option<vela_vm::Base> {
    #[allow(unused_mut)]
    let mut texts = vec![vela_front::prelude_source()];
    #[cfg(feature = "node")]
    texts.extend(vela_node::SOURCES.iter().map(|(_, text)| text));
    vela_vm::Base::from_bytes_beside(PRELUDE_BASE, &texts)
}

/// Makes the prelude Vela's build compiled the one programs compile against, once per
/// process.
fn preset_prelude() {
    static PRESET: std::sync::Once = std::sync::Once::new();
    PRESET.call_once(|| {
        // The library's bytecode is the prelude's (see `prelude_base`).
        if vela_front::Prelude::preset(PRELUDE_META) {
            vela_front::Library::preset(LIBRARY_META);
        }
    });
}

/// The prelude's bytecode lowered in this process, once, for when the embedded copy does
/// not read (see [Rt::link]).
fn prelude_base(rt: &Rt) -> Result<&'static vela_vm::Base, Error> {
    static BASE: std::sync::OnceLock<Result<vela_vm::Base, String>> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        // The embedded bytes did not read (see `Rt::link`): the library was not preset (see `preset_prelude`): programs do not use it.
        let prelude = vela_front::Prelude::shared().map_err(|error| error.to_string())?;
        let mut module = prelude.module().map_err(|error| error.to_string())?.clone();
        // With the library's functions, compiled from the sources this runtime has.
        if let Some(library) = vela_front::Library::preset_one() {
            let functions = library.module(&rt.loader_config(), rt.options).map_err(|error| error.to_string())?;
            module.functions.extend(functions.functions.iter().cloned());
        }
        vela_vm::Base::new(module).map_err(|error| error.to_string())
    })
    .as_ref()
    .map_err(|message| message.clone().into())
}

#[cfg(all(test, feature = "node"))]
mod tests {
    /// Otherwise every program compiles Node's library again, and an interactive session
    /// gets modules of its own beside the ones its bootstrap ran.
    #[test]
    fn the_library_of_the_build_is_the_one_programs_use() {
        let rt = super::Rt::new();
        let library = vela_front::Library::preset_one().expect("the build has a library");
        assert!(library.fits(&rt.loader_config(), rt.options), "build.rs and Rt tell the compiler different things");
    }
}
