//! ES modules: export forms normalized after parsing, import specifiers resolved as
//! TypeScript resolves them, and a JavaScript file's `.d.ts` applied to it as type
//! evidence.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use crate::packages::Problem;
use swc_common::{BytePos, DUMMY_SP, Span, Spanned, SyntaxContext};
use swc_ecma_ast as ast;

/// The local name of an anonymous default export. `default` is a reserved word, so no
/// program declares it, and it is the name JavaScript gives such a function or class.
pub(crate) const DEFAULT: &str = "default";

/// Rewrites every exporting declaration into the declaration and an export list:
/// `export const a = 1` is `const a = 1; export { a }`, `export default x` is
/// `const default = x; export { default as default }`. Afterwards only `export { ... }`,
/// `export { ... } from` and `export * from` remain.
pub(crate) fn normalize_exports(
    body: &mut Vec<ast::ModuleItem>,
) -> Result<(), (Span, &'static str)> {
    let items = std::mem::take(body);
    for item in items {
        let ast::ModuleItem::ModuleDecl(declaration) = item else {
            body.push(item);
            continue;
        };
        match declaration {
            ast::ModuleDecl::ExportDecl(export) => {
                let names = declared_names(&export.decl);
                if names.is_empty() {
                    // Types only (`export interface`), already gone, or `declare`.
                    if !is_declare(&export.decl) {
                        body.push(ast::ModuleItem::Stmt(ast::Stmt::Decl(export.decl)));
                    }
                    continue;
                }
                body.push(ast::ModuleItem::Stmt(ast::Stmt::Decl(export.decl)));
                body.push(export_list(
                    export.span,
                    names.into_iter().map(|name| (name.clone(), name)),
                ));
            }
            ast::ModuleDecl::ExportDefaultDecl(export) => match export.decl {
                ast::DefaultDecl::Fn(function) => {
                    let ident = function.ident.unwrap_or_else(|| ident(DEFAULT));
                    let name = ident.sym.to_string();
                    body.push(ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(
                        ast::FnDecl {
                            ident,
                            declare: false,
                            function: function.function,
                        },
                    ))));
                    body.push(export_list(export.span, [(name, DEFAULT.to_string())]));
                }
                ast::DefaultDecl::Class(class) => {
                    let ident = class.ident.unwrap_or_else(|| ident(DEFAULT));
                    let name = ident.sym.to_string();
                    body.push(ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Class(
                        ast::ClassDecl {
                            ident,
                            declare: false,
                            class: class.class,
                        },
                    ))));
                    body.push(export_list(export.span, [(name, DEFAULT.to_string())]));
                }
                ast::DefaultDecl::TsInterfaceDecl(_) => {}
            },
            ast::ModuleDecl::ExportDefaultExpr(export) => {
                body.push(ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Var(
                    Box::new(ast::VarDecl {
                        span: export.span,
                        ctxt: SyntaxContext::empty(),
                        kind: ast::VarDeclKind::Const,
                        declare: false,
                        decls: vec![ast::VarDeclarator {
                            span: export.span,
                            name: ast::Pat::Ident(ident(DEFAULT).into()),
                            init: Some(export.expr),
                            definite: false,
                        }],
                    }),
                ))));
                body.push(export_list(
                    export.span,
                    [(DEFAULT.to_string(), DEFAULT.to_string())],
                ));
            }
            ast::ModuleDecl::ExportNamed(export) if export.type_only => {}
            ast::ModuleDecl::ExportAll(export) if export.type_only => {}
            ast::ModuleDecl::TsExportAssignment(export) => {
                return Err((export.span, "`export =` is CommonJS: use `export default`"));
            }
            ast::ModuleDecl::TsImportEquals(import) if !import.is_type_only => {
                return Err((
                    import.span,
                    "`import x = require(...)` is CommonJS: use `import`",
                ));
            }
            ast::ModuleDecl::TsNamespaceExport(_) | ast::ModuleDecl::TsImportEquals(_) => {}
            other => body.push(ast::ModuleItem::ModuleDecl(other)),
        }
    }
    Ok(())
}

/// A CommonJS file's imports that the JSX transform added (`import { jsx as _jsx } from
/// "react/jsx-runtime"`) as `require`s, as tsc writes them for CommonJS:
/// `const { jsx: _jsx } = require("react/jsx-runtime");`. The names keep their contexts.
pub(crate) fn jsx_requires(body: &mut [ast::ModuleItem]) {
    for item in body {
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item else { continue };
        if !import.span.is_dummy() || import.type_only {
            continue;
        }
        let require = Box::new(ast::Expr::Call(ast::CallExpr {
            span: DUMMY_SP,
            ctxt: SyntaxContext::empty(),
            callee: ast::Callee::Expr(Box::new(ast::Expr::Ident(ident("require")))),
            args: vec![ast::ExprOrSpread {
                spread: None,
                expr: Box::new(ast::Expr::Lit(ast::Lit::Str((*import.src).clone()))),
            }],
            type_args: None,
        }));
        let mut props = Vec::new();
        let mut whole = None;
        for specifier in &import.specifiers {
            match specifier {
                ast::ImportSpecifier::Named(named) => {
                    let key = match &named.imported {
                        Some(ast::ModuleExportName::Ident(name)) => ast::PropName::Ident(name.clone().into()),
                        Some(ast::ModuleExportName::Str(name)) => ast::PropName::Str(name.clone()),
                        None => ast::PropName::Ident(named.local.clone().into()),
                    };
                    props.push(ast::ObjectPatProp::KeyValue(ast::KeyValuePatProp {
                        key,
                        value: Box::new(ast::Pat::Ident(named.local.clone().into())),
                    }));
                }
                ast::ImportSpecifier::Namespace(namespace) => whole = Some(namespace.local.clone()),
                ast::ImportSpecifier::Default(_) => return,
            }
        }
        let name = match whole {
            Some(local) if props.is_empty() => ast::Pat::Ident(local.into()),
            None => ast::Pat::Object(ast::ObjectPat {
                span: DUMMY_SP,
                props,
                optional: false,
                type_ann: None,
            }),
            Some(_) => continue,
        };
        *item = ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Var(Box::new(ast::VarDecl {
            span: DUMMY_SP,
            ctxt: SyntaxContext::empty(),
            kind: ast::VarDeclKind::Const,
            declare: false,
            decls: vec![ast::VarDeclarator {
                span: DUMMY_SP,
                name,
                init: Some(require),
                definite: false,
            }],
        }))));
    }
}

/// The global a module's namespace object lives in, inside that module.
pub(crate) const NAMESPACE: &str = "%namespace";

/// `const %namespace = %namespace_object(); %define_getter(%namespace, "name", () => alias);
/// ... %seal_namespace(%namespace);`: the statements that build a namespace object whose
/// property `name` reads the binding `alias`, for each `(name, alias)`.
pub(crate) fn namespace_statements(exports: &[(String, String)]) -> Vec<ast::Stmt> {
    let call = |callee: &str, args: Vec<Box<ast::Expr>>| -> Box<ast::Expr> {
        Box::new(ast::Expr::Call(ast::CallExpr {
            span: DUMMY_SP,
            ctxt: SyntaxContext::empty(),
            callee: ast::Callee::Expr(Box::new(ast::Expr::Ident(ident(callee)))),
            args: args
                .into_iter()
                .map(|expr| ast::ExprOrSpread { spread: None, expr })
                .collect(),
            type_args: None,
        }))
    };
    let namespace = || Box::new(ast::Expr::Ident(ident(NAMESPACE)));
    let mut statements = vec![ast::Stmt::Decl(ast::Decl::Var(Box::new(ast::VarDecl {
        span: DUMMY_SP,
        ctxt: SyntaxContext::empty(),
        kind: ast::VarDeclKind::Const,
        declare: false,
        decls: vec![ast::VarDeclarator {
            span: DUMMY_SP,
            name: ast::Pat::Ident(ident(NAMESPACE).into()),
            init: Some(call("%namespace_object", Vec::new())),
            definite: false,
        }],
    })))];
    for (name, alias) in exports {
        let getter = expression_getter(Box::new(ast::Expr::Ident(ident(alias))));
        let key = Box::new(ast::Expr::Lit(ast::Lit::Str(ast::Str {
            span: DUMMY_SP,
            value: name.as_str().into(),
            raw: None,
        })));
        statements.push(ast::Stmt::Expr(ast::ExprStmt {
            span: DUMMY_SP,
            expr: call("%define_getter", vec![namespace(), key, getter]),
        }));
    }
    statements.push(ast::Stmt::Expr(ast::ExprStmt {
        span: DUMMY_SP,
        expr: call("%seal_namespace", vec![namespace()]),
    }));
    statements
}

fn expression_getter(expr: Box<ast::Expr>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Arrow(ast::ArrowExpr {
        span: DUMMY_SP,
        ctxt: SyntaxContext::empty(),
        params: Vec::new(),
        body: Box::new(ast::ArrowFunctionBody::Expr(expr)),
        is_async: false,
        is_generator: false,
        type_params: None,
        return_type: None,
    }))
}

fn ident(name: &str) -> ast::Ident {
    ast::Ident::new_no_ctxt(name.into(), DUMMY_SP)
}

fn is_declare(declaration: &ast::Decl) -> bool {
    match declaration {
        ast::Decl::Fn(function) => function.declare,
        ast::Decl::Class(class) => class.declare,
        ast::Decl::Var(var) => var.declare,
        _ => true,
    }
}

/// `export { local as exported, ... }`.
fn export_list(span: Span, names: impl IntoIterator<Item = (String, String)>) -> ast::ModuleItem {
    let specifiers = names
        .into_iter()
        .map(|(local, exported)| {
            ast::ExportSpecifier::Named(ast::ExportNamedSpecifier {
                span,
                orig: ast::ModuleExportName::Ident(ident(&local)),
                exported: (local != exported)
                    .then(|| ast::ModuleExportName::Ident(ident(&exported))),
                is_type_only: false,
            })
        })
        .collect();
    ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(ast::NamedExport {
        span,
        specifiers,
        src: None,
        type_only: false,
        with: None,
    }))
}

/// The names a declaration binds, for its export list.
fn declared_names(declaration: &ast::Decl) -> Vec<String> {
    match declaration {
        ast::Decl::Fn(function) if !function.declare => vec![function.ident.sym.to_string()],
        ast::Decl::Class(class) if !class.declare => vec![class.ident.sym.to_string()],
        ast::Decl::Var(var) if !var.declare => {
            let mut names = Vec::new();
            for item in &var.decls {
                pattern_names(&item.name, &mut names);
            }
            names
        }
        _ => Vec::new(),
    }
}

fn pattern_names(pattern: &ast::Pat, out: &mut Vec<String>) {
    match pattern {
        ast::Pat::Ident(binding) => out.push(binding.id.sym.to_string()),
        ast::Pat::Array(array) => array
            .elems
            .iter()
            .flatten()
            .for_each(|item| pattern_names(item, out)),
        ast::Pat::Object(object) => {
            for property in &object.props {
                match property {
                    ast::ObjectPatProp::KeyValue(pair) => pattern_names(&pair.value, out),
                    ast::ObjectPatProp::Assign(assign) => out.push(assign.key.sym.to_string()),
                    ast::ObjectPatProp::Rest(rest) => pattern_names(&rest.arg, out),
                }
            }
        }
        ast::Pat::Rest(rest) => pattern_names(&rest.arg, out),
        ast::Pat::Assign(assign) => pattern_names(&assign.left, out),
        ast::Pat::Expr(_) | ast::Pat::Invalid(_) => {}
    }
}

/// What an import specifier names on disk.
#[derive(Clone)]
pub(crate) enum Found {
    /// A file to compile.
    Code(PathBuf),
    /// Only a declaration file: types, nothing to run.
    Types(PathBuf),
}

/// TypeScript resolves an exact mapping first, then the wildcard with
/// the longest matching prefix. Only that mapping's fallbacks are tried.
#[derive(Default)]
pub(crate) struct Paths {
    pub base: PathBuf,
    pub mappings: Vec<(String, Vec<String>)>,
    pub base_url: bool,
    pub probe_extensions: bool,
}

impl Paths {
    pub fn lookup(&self, specifier: &str) -> Option<Found> {
        let best = self.mappings.iter().filter_map(|(key, targets)| {
            if key == specifier {
                return Some((usize::MAX, targets, ""));
            }
            let (prefix, suffix) = key.split_once('*')?;
            let matched = specifier.strip_prefix(prefix)?.strip_suffix(suffix)?;
            Some((prefix.len(), targets, matched))
        }).max_by_key(|(length, _, _)| *length);
        if let Some((_, targets, matched)) = best {
            for target in targets {
                if let Some(found) = resolve(&self.base, &target.replacen('*', matched, 1)) {
                    return Some(found);
                }
            }
        }
        if self.base_url { resolve(&self.base, specifier) } else { None }
    }
}

/// The file a `file:` URL names: on WebAssembly there are none.
pub(crate) fn file_path(url: &url::Url) -> Option<PathBuf> {
    #[cfg(not(target_family = "wasm"))]
    return url.to_file_path().ok();
    #[cfg(target_family = "wasm")]
    {
        let _ = url;
        None
    }
}

/// The `file:` URL of an absolute path, likewise.
fn url_of(path: PathBuf) -> Option<url::Url> {
    #[cfg(not(target_family = "wasm"))]
    return url::Url::from_file_path(path).ok();
    #[cfg(target_family = "wasm")]
    {
        let _ = path;
        None
    }
}

/// Where `import` of `specifier`, a path or `file:` URL ([is_relative]), leads from
/// directory `dir`: the file, and its URL's query and fragment (`?a#b`), which make it a
/// module of its own. A path is a URL reference, as in Node: `%20` is a space. `guesses`:
/// a missing extension is added and a directory's index file found, as TypeScript and
/// bundlers do; Node refuses both.
pub(crate) fn resolve_import(dir: &Path, specifier: &str, guesses: bool) -> std::result::Result<(Found, String), Problem> {
    let missing = |path: &str| Problem::new("ERR_MODULE_NOT_FOUND", format!("Cannot find module '{path}'"));
    let url = std::path::absolute(dir.join("_"))
        .ok()
        .and_then(url_of)
        .and_then(|from| from.join(specifier).ok())
        .ok_or_else(|| missing(specifier))?;
    let encoded = url.path().to_ascii_lowercase();
    if encoded.contains("%2f") || encoded.contains("%5c") {
        return Err(Problem {
            type_error: true,
            ..Problem::new(
                "ERR_INVALID_MODULE_SPECIFIER",
                format!("Invalid module \"{}\" must not include encoded \"/\" or \"\\\" characters", url.path()),
            )
        });
    }
    let target = file_path(&url).ok_or_else(|| missing(specifier))?;
    let shown = target.display().to_string();
    let part = |mark: char, text: Option<&str>| text.map_or_else(String::new, |text| format!("{mark}{text}"));
    let query = part('?', url.query()) + &part('#', url.fragment());
    if target.is_file() && !shown.ends_with('/') && !is_declaration_file(&target) {
        return Ok((Found::Code(target), query));
    }
    let named = target.extension().and_then(|extension| extension.to_str());
    let swaps = matches!(named, Some("js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx"));
    if (guesses || swaps)
        && let Some(found) = resolve(dir, &shown)
    {
        return Ok((found, query));
    }
    let mut problem = if target.is_dir() {
        Problem::new(
            "ERR_UNSUPPORTED_DIR_IMPORT",
            format!("Directory import '{shown}' is not supported resolving ES modules"),
        )
    } else {
        missing(&shown)
    };
    problem.url = Some(url.into());
    Err(problem)
}

/// Whether imports in the file at `path` may leave out extensions: TypeScript's, whose
/// authors write them so.
pub(crate) fn guesses_extensions(path: Option<&Path>) -> bool {
    let extension = path.and_then(|path| path.extension()).and_then(|extension| extension.to_str());
    matches!(extension, Some("ts" | "tsx" | "mts" | "cts" | "jsx"))
}

/// Resolves a relative specifier from `dir` as TypeScript (`moduleResolution: bundler`)
/// does: the file itself; `./a.js` written for `a.ts` (and `.mjs` for `.mts`, `.cjs`
/// for `.cts`); without an extension, `a.ts`, `a.tsx`, `a.mts`, `a.js`, `a.jsx`, `a.mjs`,
/// then `a/index.ts` and `a/index.js` (and `.tsx`, `.jsx`); failing those, `a.d.ts` (types only).
pub(crate) fn resolve(dir: &Path, specifier: &str) -> Option<Found> {
    if specifier.starts_with("file:") {
        let path = file_path(&url::Url::parse(specifier).ok()?)?;
        return path.is_file().then_some(Found::Code(path));
    }
    // `.`, `..` and `x/`: a directory (Node's LOAD_AS_DIRECTORY), so its index file.
    if specifier == "." || specifier == ".." || specifier.ends_with('/') {
        let mut directory = PathBuf::new();
        for component in dir.join(specifier).components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    directory.pop();
                }
                other => directory.push(other),
            }
        }
        return ["index.ts", "index.tsx", "index.js", "index.jsx", "index.mjs", "index.json"]
            .iter()
            .map(|index| directory.join(index))
            .find(|path| path.is_file())
            .map(Found::Code);
    }
    let target = dir.join(specifier);
    if target.is_file() && !is_declaration_file(&target) {
        return Some(Found::Code(target));
    }
    let file_name = target.file_name()?.to_str()?.to_string();
    let swap = |from: &str, to: &str| {
        file_name
            .strip_suffix(from)
            .map(|stem| target.with_file_name(format!("{stem}{to}")))
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    for (from, to) in [
        (".js", ".ts"),
        (".js", ".tsx"),
        (".mjs", ".mts"),
        (".cjs", ".cts"),
        (".jsx", ".tsx"),
    ] {
        candidates.extend(swap(from, to));
    }
    let has_extension = [".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".tsx", ".jsx"]
        .iter()
        .any(|extension| file_name.ends_with(extension));
    if !has_extension {
        for extension in [".ts", ".tsx", ".mts", ".js", ".jsx", ".mjs", ".cjs", ".json"] {
            candidates.push(target.with_file_name(format!("{file_name}{extension}")));
        }
        for index in ["index.ts", "index.tsx", "index.js", "index.jsx", "index.mjs", "index.json"] {
            candidates.push(target.join(index));
        }
    }
    if let Some(found) = candidates.into_iter().find(|path| path.is_file()) {
        return Some(Found::Code(found));
    }
    declaration_file(&target).map(Found::Types)
}

/// The declaration file that types `path`: `a.d.ts` for `a.js` or `a`, `a.d.mts` for
/// `a.mjs`, `a.d.cts` for `a.cjs`.
pub(crate) fn declaration_file(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let stem_and_extension = [
        (".mjs", ".d.mts"),
        (".cjs", ".d.cts"),
        (".jsx", ".d.ts"),
        (".js", ".d.ts"),
    ]
    .iter()
    .find_map(|(extension, declaration)| {
        name.strip_suffix(extension)
            .map(|stem| (stem, *declaration))
    });
    let candidate = match stem_and_extension {
        Some((stem, declaration)) => path.with_file_name(format!("{stem}{declaration}")),
        None if !name.contains('.') => path.with_file_name(format!("{name}.d.ts")),
        None => return None,
    };
    candidate.is_file().then_some(candidate)
}

pub(crate) fn is_declaration_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            [".d.ts", ".d.mts", ".d.cts"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
        })
}

/// One declared signature's parameters, as written in the declaration file.
type Signature = Vec<ast::Pat>;

/// What a declaration file says about a module's values.
#[derive(Default)]
pub(crate) struct Declarations {
    functions: HashMap<String, Signature>,
    classes: HashMap<String, ClassDeclarations>,
}

#[derive(Default)]
struct ClassDeclarations {
    constructor: Option<Signature>,
    methods: HashMap<(String, bool), Signature>,
}

impl Declarations {
    /// The declarations in `module` (a parsed `.d.ts`). A name declared with more than
    /// one signature (overloads) gives no evidence: its parameters' types vary by call.
    pub(crate) fn collect(module: &ast::Module) -> Declarations {
        let mut declarations = Declarations::default();
        let mut overloaded = Vec::new();
        for item in &module.body {
            let declaration = match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(declaration)) => declaration,
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => &export.decl,
                _ => continue,
            };
            match declaration {
                ast::Decl::Fn(function) => {
                    let name = function.ident.sym.to_string();
                    let params = function
                        .function
                        .params
                        .iter()
                        .map(|param| param.pat.clone())
                        .collect();
                    if declarations
                        .functions
                        .insert(name.clone(), params)
                        .is_some()
                    {
                        overloaded.push(name);
                    }
                }
                ast::Decl::Var(var) => {
                    // `declare const f: (a: number) => number`
                    for item in &var.decls {
                        let ast::Pat::Ident(binding) = &item.name else {
                            continue;
                        };
                        let Some(annotation) = &binding.type_ann else {
                            continue;
                        };
                        let ast::TsType::TsFnOrConstructorType(
                            ast::TsFnOrConstructorType::TsFnType(function),
                        ) = &*annotation.type_ann
                        else {
                            continue;
                        };
                        let params = function.params.iter().map(fn_param_pattern).collect();
                        declarations
                            .functions
                            .insert(binding.id.sym.to_string(), params);
                    }
                }
                ast::Decl::Class(class) => {
                    let entry = declarations
                        .classes
                        .entry(class.ident.sym.to_string())
                        .or_default();
                    let mut seen = Vec::new();
                    for member in &class.class.body {
                        match member {
                            ast::ClassMember::Constructor(constructor) => {
                                let params = constructor
                                    .params
                                    .iter()
                                    .map(|param| match param {
                                        ast::ParamOrTsParamProp::Param(param) => param.pat.clone(),
                                        ast::ParamOrTsParamProp::TsParamProp(prop) => {
                                            match &prop.param {
                                                ast::TsParamPropParam::Ident(binding) => {
                                                    ast::Pat::Ident(binding.clone())
                                                }
                                                ast::TsParamPropParam::Assign(assign) => {
                                                    ast::Pat::Assign(assign.clone())
                                                }
                                            }
                                        }
                                    })
                                    .collect();
                                if entry.constructor.replace(params).is_some() {
                                    entry.constructor = Some(Vec::new());
                                }
                            }
                            ast::ClassMember::Method(method) => {
                                let Some(name) = prop_name(&method.key) else {
                                    continue;
                                };
                                let key = (name, method.is_static);
                                let params = method
                                    .function
                                    .params
                                    .iter()
                                    .map(|param| param.pat.clone())
                                    .collect();
                                if entry.methods.insert(key.clone(), params).is_some() {
                                    seen.push(key);
                                }
                            }
                            _ => {}
                        }
                    }
                    for key in seen {
                        entry.methods.remove(&key);
                    }
                }
                _ => {}
            }
        }
        for name in overloaded {
            declarations.functions.remove(&name);
        }
        declarations
    }

    /// Gives the functions, classes and function-valued `const`s of `body` (a JavaScript
    /// module) the parameter types their declarations state, where the JavaScript has
    /// none. Only evidence: a call with other types takes the generic path.
    pub(crate) fn apply(&self, body: &mut [ast::ModuleItem]) {
        for item in body {
            let declaration = match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(declaration)) => declaration,
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                    &mut export.decl
                }
                _ => continue,
            };
            match declaration {
                ast::Decl::Fn(function) => {
                    if let Some(signature) = self.functions.get(function.ident.sym.as_str()) {
                        annotate(
                            function
                                .function
                                .params
                                .iter_mut()
                                .map(|param| &mut param.pat),
                            signature,
                        );
                    }
                }
                ast::Decl::Var(var) => {
                    for item in &mut var.decls {
                        let ast::Pat::Ident(binding) = &item.name else {
                            continue;
                        };
                        let Some(signature) = self.functions.get(binding.id.sym.as_str()) else {
                            continue;
                        };
                        match item.init.as_deref_mut() {
                            Some(ast::Expr::Arrow(arrow)) => {
                                annotate(arrow.params.iter_mut(), signature)
                            }
                            Some(ast::Expr::Fn(function)) => annotate(
                                function
                                    .function
                                    .params
                                    .iter_mut()
                                    .map(|param| &mut param.pat),
                                signature,
                            ),
                            _ => {}
                        }
                    }
                }
                ast::Decl::Class(class) => {
                    let Some(declared) = self.classes.get(class.ident.sym.as_str()) else {
                        continue;
                    };
                    for member in &mut class.class.body {
                        match member {
                            ast::ClassMember::Constructor(constructor) => {
                                let Some(signature) = &declared.constructor else {
                                    continue;
                                };
                                let params =
                                    constructor
                                        .params
                                        .iter_mut()
                                        .filter_map(|param| match param {
                                            ast::ParamOrTsParamProp::Param(param) => {
                                                Some(&mut param.pat)
                                            }
                                            ast::ParamOrTsParamProp::TsParamProp(_) => None,
                                        });
                                annotate(params, signature);
                            }
                            ast::ClassMember::Method(method) => {
                                let Some(name) = prop_name(&method.key) else {
                                    continue;
                                };
                                if let Some(signature) =
                                    declared.methods.get(&(name, method.is_static))
                                {
                                    annotate(
                                        method
                                            .function
                                            .params
                                            .iter_mut()
                                            .map(|param| &mut param.pat),
                                        signature,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn prop_name(key: &ast::PropName) -> Option<String> {
    match key {
        ast::PropName::Ident(name) => Some(name.sym.to_string()),
        ast::PropName::Str(name) => name.value.as_str().map(str::to_string),
        _ => None,
    }
}

/// A function type's parameter as a pattern (`(a: number) => ...`).
fn fn_param_pattern(param: &ast::TsFnParam) -> ast::Pat {
    match param {
        ast::TsFnParam::Ident(binding) => ast::Pat::Ident(binding.clone()),
        ast::TsFnParam::Array(array) => ast::Pat::Array(array.clone()),
        ast::TsFnParam::Rest(rest) => ast::Pat::Rest(rest.clone()),
        ast::TsFnParam::Object(object) => ast::Pat::Object(object.clone()),
    }
}

/// Copies each declared parameter's annotation to the JavaScript parameter in the same
/// position, when both are plain names, the JavaScript one unannotated and the declared
/// one required (an optional one may be `undefined`).
fn annotate<'a>(params: impl Iterator<Item = &'a mut ast::Pat>, signature: &Signature) {
    for (param, declared) in params.zip(signature) {
        let (ast::Pat::Ident(binding), ast::Pat::Ident(declared)) = (param, declared) else {
            continue;
        };
        if binding.type_ann.is_none() && !declared.id.optional && declared.id.sym != "this" {
            binding.type_ann = declared.type_ann.clone();
        }
    }
}

/// How a source file is loaded, before its syntax is known.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Kind {
    /// An ES module: `.mjs`, `.mts`, or `"type": "module"`.
    Module,
    /// CommonJS: `.cjs`, `.cts`, or a `.js` under `"type": "commonjs"`.
    CommonJs,
    /// Neither said: the syntax decides, as Node's detection does. A file with `import`
    /// or `export` is a module; one that uses `require`, `module` or `exports` and
    /// neither is CommonJS.
    Detect,
}

/// How `path` loads: by extension, then the nearest `package.json`'s `"type"`. A
/// TypeScript file with module syntax is a module whatever the package says, as `tsc`
/// compiles it.
pub(crate) fn kind(path: &Path) -> Kind {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if name.ends_with(".cjs") || name.ends_with(".cts") {
        return Kind::CommonJs;
    }
    if name.ends_with(".mjs") || name.ends_with(".mts") {
        return Kind::Module;
    }
    let typescript = name.ends_with(".ts");
    match package_type(path.parent()) {
        Some(kind) if kind == "module" => Kind::Module,
        Some(kind) if kind == "commonjs" && !typescript => Kind::CommonJs,
        _ => Kind::Detect,
    }
}

/// The `"type"` of the nearest `package.json` above `dir`.
pub(crate) fn package_type(dir: Option<&Path>) -> Option<String> {
    package_field(&package_file(dir)?, "type")
}

/// The nearest `package.json` above `dir`, not looking past a `node_modules` directory.
pub(crate) fn package_file(mut dir: Option<&Path>) -> Option<PathBuf> {
    while let Some(here) = dir.filter(|here| here.file_name().is_none_or(|name| name != "node_modules")) {
        let manifest = here.join("package.json");
        if manifest.is_file() {
            return Some(manifest);
        }
        dir = here.parent();
    }
    None
}

/// A top-level string field of the JSON object at `path` (a `package.json`).
pub(crate) fn package_field(path: &Path, field: &str) -> Option<String> {
    let object = json_object(path)?;
    object.props.iter().find_map(|prop| {
        let ast::PropOrSpread::Prop(prop) = prop else { return None };
        let ast::Prop::KeyValue(pair) = &**prop else { return None };
        let ast::PropName::Str(key) = &pair.key else { return None };
        if key.value.as_str()? != field {
            return None;
        }
        match &*pair.value {
            ast::Expr::Lit(ast::Lit::Str(value)) => value.value.as_str().map(str::to_string),
            _ => None,
        }
    })
}

/// The JSON object in the file at `path`, parsed as a JavaScript expression.
pub(crate) fn json_object(path: &Path) -> Option<ast::ObjectLit> {
    let text = crate::files::read_to_string(path).ok()?;
    match *json_value(&text)? {
        ast::Expr::Object(object) => Some(object),
        _ => None,
    }
}

/// `text` (JSON) as the expression it reads as.
pub(crate) fn json_value(text: &str) -> Option<Box<ast::Expr>> {
    let map: swc_common::sync::Lrc<swc_common::SourceMap> = Default::default();
    let file = map.new_source_file(swc_common::FileName::Anon.into(), format!("({text})"));
    let mut errors = Vec::new();
    let expr = swc_ecma_parser::parse_file_as_expr(
        &file,
        swc_ecma_parser::Syntax::Es(Default::default()),
        ast::EsVersion::latest(),
        None,
        &mut errors,
    )
    .ok()?;
    if !errors.is_empty() {
        return None;
    }
    match *expr {
        ast::Expr::Paren(paren) => Some(paren.expr),
        other => Some(Box::new(other)),
    }
}

/// Whether `body` has module syntax (`import`, `export`).
pub(crate) fn has_module_syntax(body: &[ast::ModuleItem]) -> bool {
    body.iter().any(|item| matches!(item, ast::ModuleItem::ModuleDecl(_)))
}

/// Whether `body` has `await` or `for await` outside every function: a top-level await.
pub(crate) fn has_top_level_await(body: &[ast::ModuleItem]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_await_expr(&mut self, _: &ast::AwaitExpr) {
            self.0 = true;
        }
        fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
            self.0 |= statement.is_await;
            statement.visit_children_with(self);
        }
        // Their bodies are functions of their own.
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        fn visit_constructor(&mut self, _: &ast::Constructor) {}
        fn visit_getter_prop(&mut self, _: &ast::GetterProp) {}
        fn visit_setter_prop(&mut self, _: &ast::SetterProp) {}
        fn visit_class_prop(&mut self, property: &ast::ClassProp) {
            property.key.visit_with(self);
        }
        fn visit_private_prop(&mut self, _: &ast::PrivateProp) {}
        fn visit_static_block(&mut self, _: &ast::StaticBlock) {}
    }
    let mut finder = Finder(false);
    body.visit_with(&mut finder);
    finder.0
}

/// Which of `names` `body` reads as values rather than only calls (`f` in `[1].map(f)`,
/// not in `f(1)`). Shadowing is not looked at: a name it counts may never need it.
pub(crate) fn value_uses(body: &[ast::ModuleItem], names: &HashSet<String>) -> HashSet<String> {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder<'a> {
        names: &'a HashSet<String>,
        found: HashSet<String>,
    }
    impl Visit for Finder<'_> {
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            match &call.callee {
                // Spread arguments are passed to the value.
                ast::Callee::Expr(callee)
                    if matches!(&**callee, ast::Expr::Ident(_)) && call.args.iter().all(|arg| arg.spread.is_none()) =>
                {
                    call.args.visit_with(self)
                }
                _ => call.visit_children_with(self),
            }
        }
        fn visit_ident(&mut self, ident: &ast::Ident) {
            if self.names.contains(ident.sym.as_str()) {
                self.found.insert(ident.sym.to_string());
            }
        }
        // Not reads: an import's own names, and property names.
        fn visit_import_decl(&mut self, _: &ast::ImportDecl) {}
        fn visit_ident_name(&mut self, _: &ast::IdentName) {}
    }
    let mut finder = Finder {
        names,
        found: HashSet::new(),
    };
    if !names.is_empty() {
        body.visit_with(&mut finder);
    }
    finder.found
}

/// What the code of a file does that decides how others of its code are lowered.
#[derive(Default)]
pub(crate) struct Uses {
    /// The names it assigns anywhere (`x = 1`, `x += 1`, `x++`, `[x] = a`, `for (x of a)`),
    /// whatever binding each means: a cheap, conservative test.
    pub assigned: HashSet<String>,
    /// It mentions `eval`, whose code may assign to any name.
    pub evals: bool,
    /// Where the callees are of calls whose value an error may be about, which then says how it
    /// was written: `f(...) is not a function` for `f()()`.
    pub told: HashSet<BytePos>,
}

pub(crate) fn uses(body: &[ast::ModuleItem]) -> Uses {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(Uses);
    impl Finder {
        /// An error may show `value` as it is written.
        fn told(&mut self, value: &ast::Expr) {
            match value {
                ast::Expr::Paren(inner) => self.told(&inner.expr),
                ast::Expr::Member(member) => {
                    self.told(&member.obj);
                    if let ast::MemberProp::Computed(key) = &member.prop {
                        self.told(&key.expr);
                    }
                }
                ast::Expr::OptChain(chain) => match &*chain.base {
                    ast::OptChainBase::Member(member) => self.told(&member.obj),
                    ast::OptChainBase::Call(call) => self.told(&call.callee),
                },
                ast::Expr::Array(array) => array.elems.iter().flatten().for_each(|item| self.told(&item.expr)),
                ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), .. }) => {
                    if let ast::Expr::Ident(name) = callee.unwrap_parens() {
                        self.0.told.insert(name.span.lo);
                    }
                }
                _ => {}
            }
        }
        fn pattern(&mut self, pattern: &ast::Pat) {
            match pattern {
                ast::Pat::Ident(name) => {
                    self.0.assigned.insert(name.id.sym.to_string());
                }
                ast::Pat::Array(array) => array.elems.iter().flatten().for_each(|item| self.pattern(item)),
                ast::Pat::Object(object) => {
                    for prop in &object.props {
                        match prop {
                            ast::ObjectPatProp::KeyValue(pair) => self.pattern(&pair.value),
                            ast::ObjectPatProp::Assign(short) => {
                                self.0.assigned.insert(short.key.sym.to_string());
                            }
                            ast::ObjectPatProp::Rest(rest) => self.pattern(&rest.arg),
                        }
                    }
                }
                ast::Pat::Rest(rest) => self.pattern(&rest.arg),
                ast::Pat::Assign(assign) => self.pattern(&assign.left),
                _ => {}
            }
        }
    }
    impl Visit for Finder {
        fn visit_ident(&mut self, name: &ast::Ident) {
            self.0.evals |= name.sym == "eval";
        }
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            if let ast::Callee::Expr(callee) = &call.callee {
                match &**callee {
                    // A helper the compiler calls, with what the program wrote.
                    ast::Expr::Ident(name) if name.sym.starts_with('%') => call.args.iter().for_each(|arg| self.told(&arg.expr)),
                    ast::Expr::Ident(_) => {}
                    callee => self.told(callee),
                }
            }
            call.visit_children_with(self);
        }
        fn visit_opt_call(&mut self, call: &ast::OptCall) {
            self.told(&call.callee);
            call.visit_children_with(self);
        }
        fn visit_expr_or_spread(&mut self, item: &ast::ExprOrSpread) {
            if item.spread.is_some() {
                self.told(&item.expr);
            }
            item.visit_children_with(self);
        }
        fn visit_new_expr(&mut self, new: &ast::NewExpr) {
            self.told(&new.callee);
            new.visit_children_with(self);
        }
        fn visit_tagged_tpl(&mut self, tagged: &ast::TaggedTpl) {
            self.told(&tagged.tag);
            tagged.visit_children_with(self);
        }
        fn visit_var_declarator(&mut self, item: &ast::VarDeclarator) {
            if let Some(value) = &item.init
                && !matches!(&item.name, ast::Pat::Ident(name) if !name.id.sym.starts_with('%'))
            {
                self.told(value);
            }
            item.visit_children_with(self);
        }
        fn visit_assign_expr(&mut self, assignment: &ast::AssignExpr) {
            if matches!(&assignment.left, ast::AssignTarget::Pat(_)) || assignment.left.as_ident().is_some_and(|name| name.id.sym.starts_with('%')) {
                self.told(&assignment.right);
            }
            assignment.visit_children_with(self);
        }
        fn visit_assign_pat(&mut self, pattern: &ast::AssignPat) {
            if !pattern.left.is_ident() {
                self.told(&pattern.right);
            }
            pattern.visit_children_with(self);
        }
        fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
            self.told(&statement.right);
            statement.visit_children_with(self);
        }
        fn visit_yield_expr(&mut self, value: &ast::YieldExpr) {
            if let Some(value) = value.arg.as_ref().filter(|_| value.delegate) {
                self.told(value);
            }
            value.visit_children_with(self);
        }
        fn visit_assign_target(&mut self, target: &ast::AssignTarget) {
            match target {
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => {
                    self.0.assigned.insert(name.id.sym.to_string());
                }
                ast::AssignTarget::Pat(pattern) => {
                    let pattern: ast::Pat = pattern.clone().into();
                    self.pattern(&pattern);
                }
                _ => {}
            }
            target.visit_children_with(self);
        }
        fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
            if let ast::Expr::Ident(name) = &*update.arg {
                self.0.assigned.insert(name.sym.to_string());
            }
            update.visit_children_with(self);
        }
        fn visit_for_head(&mut self, head: &ast::ForHead) {
            if let ast::ForHead::Pat(pattern) = head {
                self.pattern(pattern);
            }
            head.visit_children_with(self);
        }
    }
    let mut finder = Finder(Uses::default());
    body.visit_with(&mut finder);
    finder.0
}

/// What the module of a native addon calls to load it: `load` of the host's `vela:addons`.
pub(crate) const ADDON_LOAD: &str = "$$vela_addon_load";

/// The module a native addon (`.node`) is: CommonJS whose `module.exports` is what the
/// host's `vela:addons` loads from `path`, given `globalThis` (the built-ins Node-API
/// calls) and the target Node version (`major * 10000 + minor * 100 + patch`).
pub(crate) fn addon_module(path: &str, node: u32) -> String {
    let path = serde_json::to_string(path).unwrap_or_default();
    format!("module.exports = {ADDON_LOAD}({path}, globalThis, {node});\n")
}

/// Whether `body` puts a function under a computed key (`{ [k]() {} }`, `{ [k]: () => {} }`,
/// a class's `[k]() {}`): it takes the key as its name through the prelude's `nameByKey`.
pub(crate) fn has_computed_function_key(body: &[ast::ModuleItem]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    fn function_value(value: &ast::Expr) -> bool {
        match value {
            ast::Expr::Arrow(_) | ast::Expr::Fn(_) | ast::Expr::Class(_) => true,
            ast::Expr::Paren(inner) => function_value(&inner.expr),
            _ => false,
        }
    }
    impl Visit for Finder {
        // Found: nothing more to look for.
        fn visit_expr(&mut self, expr: &ast::Expr) {
            if !self.0 {
                expr.visit_children_with(self);
            }
        }
        fn visit_prop(&mut self, prop: &ast::Prop) {
            let computed = |key: &ast::PropName| match key {
                // A literal key names it when it compiles.
                ast::PropName::Computed(key) => !matches!(&*key.expr, ast::Expr::Lit(ast::Lit::Str(_) | ast::Lit::Num(_))),
                _ => false,
            };
            self.0 |= match prop {
                ast::Prop::Method(method) => computed(&method.key),
                ast::Prop::Getter(getter) => computed(&getter.key),
                ast::Prop::Setter(setter) => computed(&setter.key),
                ast::Prop::KeyValue(property) => computed(&property.key) && function_value(&property.value),
                _ => false,
            };
            prop.visit_children_with(self);
        }
        // A tagged template's strings object comes from the prelude's `templateObject`.
        fn visit_tagged_tpl(&mut self, tagged: &ast::TaggedTpl) {
            self.0 = true;
            tagged.visit_children_with(self);
        }
        // `using` disposes through `Symbol.dispose` and `SuppressedError`.
        fn visit_using_decl(&mut self, _: &ast::UsingDecl) {
            self.0 = true;
        }
        // A computed field key is converted once, by the prelude's `toPropertyKey`.
        fn visit_class_prop(&mut self, prop: &ast::ClassProp) {
            self.0 |= matches!(&prop.key, ast::PropName::Computed(key)
                if !matches!(&*key.expr, ast::Expr::Lit(ast::Lit::Str(_) | ast::Lit::Num(_))));
            prop.visit_children_with(self);
        }
        fn visit_class_method(&mut self, method: &ast::ClassMethod) {
            self.0 |= matches!(&method.key, ast::PropName::Computed(key)
                if !matches!(&*key.expr, ast::Expr::Lit(ast::Lit::Str(_) | ast::Lit::Num(_))));
            method.visit_children_with(self);
        }
    }
    let mut finder = Finder(false);
    body.visit_with(&mut finder);
    finder.0
}

/// The syntax few files have that takes a pass of its own, found in one walk.
#[derive(Default)]
pub(crate) struct Special {
    /// Something is decorated (`@dec class`, `@dec method()`, ...) or is an `accessor`
    /// field: the decorators pass lowers both.
    pub decorators: bool,
    /// `using` or `await using`.
    pub using: bool,
    pub new_target: bool,
    /// What [`dynamic_imports`] rewrites: `import(...)`, `import.meta` or a call of `eval`.
    pub dynamic: bool,
    /// `import(...)` or `import.meta` is there.
    pub imports: bool,
    pub regex: bool,
    /// The first regular expression literal that is not a pattern (or has flags JavaScript
    /// does not have), with the reason: an early `SyntaxError`, as in JavaScript.
    pub invalid_regex: Option<(swc_common::Span, String)>,
    /// The first `import(...x)` or `new import(x)`, which swc parses and JavaScript refuses.
    pub invalid_import: Option<(swc_common::Span, &'static str)>,
}

/// Whether `callee` of a `new` starts with an `import()` that is not in parentheses.
fn news_import(mut callee: &ast::Expr) -> bool {
    loop {
        callee = match callee {
            ast::Expr::Call(call) => return matches!(call.callee, ast::Callee::Import(_)),
            ast::Expr::Member(member) => &member.obj,
            ast::Expr::TaggedTpl(tagged) => &tagged.tag,
            _ => return false,
        };
    }
}

/// Whether a body's directive prologue, `statements`, has `"use strict"`.
pub(crate) fn opens_strict(statements: &[ast::Stmt]) -> bool {
    strict_directive(statements).is_some()
}

/// The `"use strict"` of a file just parsed; `in_wrapper`: as [wrapped] gives it.
pub(crate) fn file_directive(body: &[ast::ModuleItem], in_wrapper: bool) -> Option<Span> {
    if in_wrapper
        && let [ast::ModuleItem::Stmt(ast::Stmt::Expr(wrapper))] = body
        && let ast::Expr::Fn(wrapper) = &*wrapper.expr
    {
        return strict_directive(&wrapper.function.body.as_ref()?.stmts);
    }
    strict_directive(body.iter().map_while(ast::ModuleItem::as_stmt))
}

fn strict_directive<'a>(statements: impl IntoIterator<Item = &'a ast::Stmt>) -> Option<Span> {
    for statement in statements {
        let ast::Stmt::Expr(expression) = statement else { return None };
        let ast::Expr::Lit(ast::Lit::Str(text)) = &*expression.expr else { return None };
        // A directive is the literal as written: an escaped `"use\x20strict"` is not one.
        if text.raw.as_deref().is_some_and(|raw| raw.len() == 12 && &raw[1..11] == "use strict") {
            return Some(text.span);
        }
    }
    None
}

impl Special {
    pub(crate) fn of(body: &[ast::ModuleItem]) -> Self {
        use swc_ecma_visit::VisitWith;
        let mut found = Self::default();
        body.visit_with(&mut found);
        found
    }
}

impl swc_ecma_visit::Visit for Special {
    fn visit_decorator(&mut self, decorator: &ast::Decorator) {
        use swc_ecma_visit::VisitWith;
        self.decorators = true;
        decorator.visit_children_with(self);
    }
    fn visit_auto_accessor(&mut self, accessor: &ast::AutoAccessor) {
        use swc_ecma_visit::VisitWith;
        self.decorators = true;
        accessor.visit_children_with(self);
    }
    fn visit_using_decl(&mut self, using: &ast::UsingDecl) {
        use swc_ecma_visit::VisitWith;
        self.using = true;
        using.visit_children_with(self);
    }
    fn visit_meta_prop_expr(&mut self, meta: &ast::MetaPropExpr) {
        self.new_target |= meta.kind == ast::MetaPropKind::NewTarget;
        self.dynamic |= meta.kind == ast::MetaPropKind::ImportMeta;
        self.imports |= meta.kind == ast::MetaPropKind::ImportMeta;
    }
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        use swc_ecma_visit::VisitWith;
        if matches!(call.callee, ast::Callee::Import(_)) {
            self.imports = true;
            if let Some(spread) = call.args.iter().find_map(|arg| arg.spread) {
                self.invalid_import.get_or_insert((spread, "Unexpected token '...'"));
            }
        }
        self.dynamic |= match &call.callee {
            ast::Callee::Import(_) => true,
            ast::Callee::Expr(callee) => matches!(&**callee, ast::Expr::Ident(name) if name.sym == "eval"),
            ast::Callee::Super(_) => false,
        };
        call.visit_children_with(self);
    }
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        use swc_ecma_visit::VisitWith;
        if news_import(&new.callee) {
            self.invalid_import.get_or_insert((new.span, "Cannot use new with import"));
        }
        new.visit_children_with(self);
    }
    fn visit_regex(&mut self, regex: &ast::Regex) {
        self.regex = true;
        if self.invalid_regex.is_none() {
            self.invalid_regex = regex_error(&regex.exp, &regex.flags).map(|reason| (regex.span, reason));
        }
    }
}

/// An early error.
pub(crate) struct Early {
    pub span: swc_common::Span,
    /// V8's, which a program sees.
    pub message: std::borrow::Cow<'static, str>,
    /// What our report says instead.
    pub report: Option<&'static str>,
}

/// The early errors swc's parser leaves out: a `super` where there can be none, and in code
/// parsed as a script or as CommonJS those of strict code (a `"use strict"` directive does not
/// make swc check them) and a few of sloppy code. The first.
/// `in_method`: the text of a direct `eval`, whose `super` is that of the code around it.
pub(crate) fn early_error(body: &[ast::ModuleItem], strict: bool, typescript: bool, in_method: bool) -> Option<Early> {
    use swc_ecma_visit::VisitWith;
    let place = Super { calls: in_method, properties: in_method };
    let mut check = EarlyErrors { strict, typescript, place, derived: false, error: None };
    body.visit_with(&mut check);
    check.error
}

struct EarlyErrors {
    strict: bool,
    /// Only `super` is checked: swc finds the others there.
    typescript: bool,
    place: Super,
    /// The class around extends another.
    derived: bool,
    error: Option<Early>,
}

/// Whether `super()` and `super.x` can be at a place.
#[derive(Clone, Copy)]
struct Super {
    calls: bool,
    properties: bool,
}

impl Super {
    /// In a function that is no method.
    const NONE: Self = Self { calls: false, properties: false };
    /// In a method, an accessor, a field's value or a static block.
    const METHOD: Self = Self { calls: false, properties: true };
}

/// Names strict code may not bind or assign.
fn restricted(name: &str) -> bool {
    matches!(name, "eval" | "arguments")
}

/// Words reserved in strict code only.
pub(crate) fn strict_reserved(name: &str) -> bool {
    matches!(
        name,
        "implements" | "interface" | "let" | "package" | "private" | "protected" | "public" | "static" | "yield"
    )
}

/// Whether string literal source `raw` has a legacy octal escape (`\\1`, `\\01`) or
/// `\\8`/`\\9`.
fn legacy_escape(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            match bytes.get(i + 1) {
                Some(b'1'..=b'9') => return true,
                Some(b'0') if bytes.get(i + 2).is_some_and(u8::is_ascii_digit) => return true,
                _ => {}
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    false
}

/// The statement inside any labels on `statement`.
fn unlabelled(mut statement: &ast::Stmt) -> (&ast::Stmt, bool) {
    let mut labelled = false;
    while let ast::Stmt::Labeled(label) = statement {
        statement = &label.body;
        labelled = true;
    }
    (statement, labelled)
}

/// Whether expression statement `expression` starts with `let [`, which a statement may not.
fn starts_with_let_bracket(mut expression: &ast::Expr) -> bool {
    loop {
        expression = match expression {
            ast::Expr::Member(member) => {
                if let ast::Expr::Ident(object) = &*member.obj
                    && &*object.sym == "let"
                    && member.prop.is_computed()
                {
                    return true;
                }
                &member.obj
            }
            ast::Expr::Assign(assign) => match &assign.left {
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
                    if let ast::Expr::Ident(object) = &*member.obj
                        && &*object.sym == "let"
                        && member.prop.is_computed()
                    {
                        return true;
                    }
                    &member.obj
                }
                _ => return false,
            },
            ast::Expr::Call(call) => match &call.callee {
                ast::Callee::Expr(callee) => callee,
                _ => return false,
            },
            ast::Expr::Bin(binary) => &binary.left,
            ast::Expr::Seq(sequence) => match sequence.exprs.first() {
                Some(first) => first,
                None => return false,
            },
            ast::Expr::Cond(condition) => &condition.test,
            ast::Expr::Update(update) if !update.prefix => &update.arg,
            ast::Expr::TaggedTpl(tagged) => &tagged.tag,
            _ => return false,
        };
    }
}

impl EarlyErrors {
    fn fail(&mut self, span: swc_common::Span, message: impl Into<std::borrow::Cow<'static, str>>) {
        if !self.typescript {
            self.error.get_or_insert_with(|| Early { span, message: message.into(), report: None });
        }
    }

    fn unexpected_super(&mut self, span: swc_common::Span, report: &'static str) {
        self.error.get_or_insert_with(|| Early { span, message: "'super' keyword unexpected here".into(), report: Some(report) });
    }

    /// Reads `node`, where `super` can be what `place` says.
    fn placed(&mut self, place: Super, node: &impl swc_ecma_visit::VisitWith<Self>) {
        let outer = std::mem::replace(&mut self.place, place);
        node.visit_with(self);
        self.place = outer;
    }

    /// A function's `name` and `params`, under its own strictness.
    fn names(&mut self, name: Option<&ast::Ident>, params: &[&ast::Pat]) {
        if !self.strict {
            return;
        }
        if let Some(name) = name
            && restricted(&name.sym)
        {
            self.fail(name.span, "Unexpected eval or arguments in strict mode");
        }
        self.distinct(params);
    }

    fn distinct(&mut self, params: &[&ast::Pat]) {
        let mut seen = Vec::new();
        for ident in params.iter().flat_map(|param| crate::lint::pattern_names(param)) {
            if seen.contains(&ident.sym) {
                self.fail(ident.span, "Duplicate parameter name not allowed in this context");
            }
            seen.push(ident.sym.clone());
        }
    }

    /// A class may declare a private name once, or as one getter and one setter that are both
    /// static or both not.
    fn private_names(&mut self, class: &ast::Class) {
        let mut seen: Vec<(&str, Option<(ast::MethodKind, bool)>)> = Vec::new();
        for member in &class.body {
            let (key, accessor) = match member {
                ast::ClassMember::PrivateMethod(method) if method.kind != ast::MethodKind::Method => (&method.key, Some((method.kind, method.is_static))),
                ast::ClassMember::PrivateMethod(method) => (&method.key, None),
                ast::ClassMember::PrivateProp(prop) => (&prop.key, None),
                _ => continue,
            };
            let clash = seen.iter().any(|(name, other)| {
                *name == &*key.name
                    && !matches!((other, &accessor), (Some((one, one_static)), Some((two, two_static))) if one != two && one_static == two_static)
            });
            if clash {
                self.fail(key.span, format!("Identifier '#{}' has already been declared", key.name));
            }
            seen.push((&*key.name, accessor));
        }
    }

    /// A loop or `if` body: not a labelled function declaration.
    fn body(&mut self, statement: &ast::Stmt) {
        if let (ast::Stmt::Decl(ast::Decl::Fn(function)), true) = unlabelled(statement) {
            self.fail(function.ident.span, "Labelled function declarations are not allowed here");
        }
    }
}

impl swc_ecma_visit::Visit for EarlyErrors {
    fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
        self.visit_named_function(Some(&declaration.ident), &declaration.function, Super::NONE);
    }
    fn visit_fn_expr(&mut self, expression: &ast::FnExpr) {
        self.visit_named_function(expression.ident.as_ref(), &expression.function, Super::NONE);
    }
    /// A method's: the others are read by the two above.
    fn visit_function(&mut self, function: &ast::Function) {
        self.visit_named_function(None, function, Super::METHOD);
    }
    fn visit_constructor(&mut self, constructor: &ast::Constructor) {
        let place = Super { calls: self.derived, properties: true };
        self.placed(place, &constructor.params);
        self.placed(place, &constructor.body);
    }
    fn visit_class_prop(&mut self, field: &ast::ClassProp) {
        use swc_ecma_visit::VisitWith;
        field.key.visit_with(self);
        field.decorators.visit_with(self);
        self.placed(Super::METHOD, &field.value);
    }
    fn visit_private_prop(&mut self, field: &ast::PrivateProp) {
        use swc_ecma_visit::VisitWith;
        field.decorators.visit_with(self);
        self.placed(Super::METHOD, &field.value);
    }
    fn visit_auto_accessor(&mut self, accessor: &ast::AutoAccessor) {
        use swc_ecma_visit::VisitWith;
        accessor.key.visit_with(self);
        accessor.decorators.visit_with(self);
        self.placed(Super::METHOD, &accessor.value);
    }
    fn visit_static_block(&mut self, block: &ast::StaticBlock) {
        self.placed(Super::METHOD, &block.body);
    }
    fn visit_callee(&mut self, callee: &ast::Callee) {
        use swc_ecma_visit::VisitWith;
        if let ast::Callee::Super(call) = callee
            && !self.place.calls
        {
            self.unexpected_super(call.span, "super outside a derived class");
        }
        callee.visit_children_with(self);
    }
    fn visit_super_prop_expr(&mut self, member: &ast::SuperPropExpr) {
        use swc_ecma_visit::VisitWith;
        if !self.place.properties {
            self.unexpected_super(member.obj.span, "super outside a method");
        }
        member.visit_children_with(self);
    }
    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        use swc_ecma_visit::VisitWith;
        let outer = self.strict;
        if let ast::ArrowFunctionBody::FunctionBody(block) = &*arrow.body {
            self.strict |= opens_strict(&block.stmts);
        }
        let params: Vec<_> = arrow.params.iter().collect();
        self.names(None, &params);
        self.distinct(&params);
        arrow.visit_children_with(self);
        self.strict = outer;
    }
    fn visit_class(&mut self, class: &ast::Class) {
        use swc_ecma_visit::VisitWith;
        let outer = std::mem::replace(&mut self.strict, true);
        self.private_names(class);
        let outside = std::mem::replace(&mut self.derived, class.super_class.is_some());
        class.visit_children_with(self);
        self.derived = outside;
        self.strict = outer;
    }
    fn visit_class_decl(&mut self, declaration: &ast::ClassDecl) {
        use swc_ecma_visit::VisitWith;
        let outer = std::mem::replace(&mut self.strict, true);
        declaration.visit_children_with(self);
        self.strict = outer;
    }
    fn visit_class_expr(&mut self, expression: &ast::ClassExpr) {
        use swc_ecma_visit::VisitWith;
        let outer = std::mem::replace(&mut self.strict, true);
        expression.visit_children_with(self);
        self.strict = outer;
    }
    fn visit_object_lit(&mut self, object: &ast::ObjectLit) {
        use swc_ecma_visit::VisitWith;
        let mut protos = object.props.iter().filter_map(|prop| match prop {
            ast::PropOrSpread::Prop(prop) => prop.as_key_value().filter(|prop| match &prop.key {
                ast::PropName::Ident(name) => &*name.sym == "__proto__",
                ast::PropName::Str(name) => name.value.as_str() == Some("__proto__"),
                _ => false,
            }),
            ast::PropOrSpread::Spread(_) => None,
        });
        if let Some(second) = protos.nth(1) {
            self.fail(second.key.span(), "Duplicate __proto__ fields are not allowed in object literals");
        }
        object.visit_children_with(self);
    }
    fn visit_str(&mut self, text: &ast::Str) {
        if self.strict && text.raw.as_deref().is_some_and(legacy_escape) {
            self.fail(text.span, "Octal escape sequences are not allowed in strict mode.");
        }
    }
    fn visit_number(&mut self, number: &ast::Number) {
        let raw = number.raw.as_deref().unwrap_or_default().as_bytes();
        if self.strict && raw.len() > 1 && raw[0] == b'0' && raw[1].is_ascii_digit() {
            self.fail(number.span, "Octal literals are not allowed in strict mode.");
        }
    }
    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        use swc_ecma_visit::VisitWith;
        if self.strict && unary.op == ast::UnaryOp::Delete {
            let mut operand = &*unary.arg;
            while let ast::Expr::Paren(inner) = operand {
                operand = &inner.expr;
            }
            if let ast::Expr::Ident(ident) = operand {
                self.fail(ident.span, "Delete of an unqualified identifier in strict mode.");
            }
        }
        unary.visit_children_with(self);
    }
    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        use swc_ecma_visit::VisitWith;
        if self.strict
            && let ast::Expr::Ident(ident) = &*update.arg
            && restricted(&ident.sym)
        {
            self.fail(ident.span, "Unexpected eval or arguments in strict mode");
        }
        update.visit_children_with(self);
    }
    fn visit_binding_ident(&mut self, binding: &ast::BindingIdent) {
        use swc_ecma_visit::VisitWith;
        if self.strict && restricted(&binding.id.sym) {
            self.fail(binding.id.span, "Unexpected eval or arguments in strict mode");
        }
        binding.visit_children_with(self);
    }
    fn visit_ident(&mut self, ident: &ast::Ident) {
        if self.strict && strict_reserved(&ident.sym) {
            self.fail(ident.span, "Unexpected strict mode reserved word");
        }
    }
    fn visit_if_stmt(&mut self, statement: &ast::IfStmt) {
        use swc_ecma_visit::VisitWith;
        for arm in std::iter::once(&statement.cons).chain(statement.alt.as_ref()) {
            self.body(arm);
            // Annex B.3.3 lets only sloppy code have a function as an `if` branch.
            if self.strict
                && let ast::Stmt::Decl(ast::Decl::Fn(function)) = &**arm
            {
                self.fail(function.ident.span, "In strict mode code, functions can only be declared at top level or inside a block.");
            }
        }
        statement.visit_children_with(self);
    }
    fn visit_with_stmt(&mut self, statement: &ast::WithStmt) {
        use swc_ecma_visit::VisitWith;
        if self.strict {
            self.fail(statement.span, "Strict mode code may not include a with statement");
        }
        if let ast::Stmt::Decl(ast::Decl::Fn(function)) = &*statement.body {
            self.fail(function.ident.span, "In non-strict mode code, functions can only be declared at top level, inside a block, or as the body of an if statement.");
        }
        self.body(&statement.body);
        statement.visit_children_with(self);
    }
    fn visit_while_stmt(&mut self, statement: &ast::WhileStmt) {
        use swc_ecma_visit::VisitWith;
        self.body(&statement.body);
        statement.visit_children_with(self);
    }
    fn visit_do_while_stmt(&mut self, statement: &ast::DoWhileStmt) {
        use swc_ecma_visit::VisitWith;
        self.body(&statement.body);
        statement.visit_children_with(self);
    }
    fn visit_for_stmt(&mut self, statement: &ast::ForStmt) {
        use swc_ecma_visit::VisitWith;
        self.body(&statement.body);
        statement.visit_children_with(self);
    }
    fn visit_for_in_stmt(&mut self, statement: &ast::ForInStmt) {
        use swc_ecma_visit::VisitWith;
        self.body(&statement.body);
        statement.visit_children_with(self);
    }
    fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
        use swc_ecma_visit::VisitWith;
        self.body(&statement.body);
        if let ast::ForHead::UsingDecl(using) = &statement.left {
            for declarator in &using.decls {
                if let ast::Pat::Ident(binding) = &declarator.name
                    && &*binding.id.sym == "let"
                {
                    self.fail(binding.id.span, "let is disallowed as a lexically bound name");
                }
            }
        }
        statement.visit_children_with(self);
    }
    fn visit_expr_stmt(&mut self, statement: &ast::ExprStmt) {
        use swc_ecma_visit::VisitWith;
        if starts_with_let_bracket(&statement.expr) {
            self.fail(statement.span, "Lexical declaration cannot appear in a single-statement context");
        }
        statement.visit_children_with(self);
    }
}

impl EarlyErrors {
    fn visit_named_function(&mut self, name: Option<&ast::Ident>, function: &ast::Function, place: Super) {
        use swc_ecma_visit::VisitWith;
        let outer = self.strict;
        let around = std::mem::replace(&mut self.place, place);
        self.strict |= function.body.as_ref().is_some_and(|body| opens_strict(&body.stmts));
        let params: Vec<_> = function.params.iter().map(|param| &param.pat).collect();
        self.names(name, &params);
        // The name is checked above, under the function's strictness, not as a reference.
        function.visit_children_with(self);
        self.place = around;
        self.strict = outer;
    }
}

fn regex_error(pattern: &str, flags: &str) -> Option<String> {
    let mut seen = String::new();
    for flag in flags.chars() {
        if !"dgimsuvy".contains(flag) || seen.contains(flag) || (matches!(flag, 'u' | 'v') && seen.contains(['u', 'v'])) {
            return Some("Invalid regular expression flags".into());
        }
        seen.push(flag);
    }
    regress::v8::compile(&pattern.encode_utf16().collect::<Vec<_>>(), flags).err()
}

/// Whether `specifier` names a file relative to the module (or an absolute path), as
/// Node's resolvers read it: `/x`, `./x`, `../x`, and `.` and `..` themselves.
pub(crate) fn is_relative(specifier: &str) -> bool {
    specifier.starts_with("file:") || specifier.starts_with('/') || specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." || specifier == ".."
}

/// A string literal's text (`"x"`, or `\`x\`` with nothing substituted).
fn string_literal(expr: &ast::Expr) -> Option<String> {
    match expr {
        ast::Expr::Lit(ast::Lit::Str(text)) => text.value.as_str().map(str::to_owned),
        ast::Expr::Tpl(template) if template.exprs.is_empty() => {
            template.quasis.first().and_then(|quasi| quasi.cooked.as_ref()).and_then(|text| text.as_str().map(str::to_owned))
        }
        _ => None,
    }
}

/// What `created_requires` found: the specifiers the `require` functions an ES module made
/// with `createRequire` are called with (string literals), in source order.
pub(crate) struct CreatedRequires {
    pub(crate) requires: Vec<(String, Span)>,
}

/// An ES module's `createRequire` (imported from `module` or `node:module`, by name or
/// as `module.createRequire`): each call becomes `%create_require(filename)`, which the
/// compiler makes from the specifiers the functions it returns are called with:
/// `require("x")` and `require.resolve("x")` with a string literal, through a variable
/// it was assigned to. Those load with the module, as a CommonJS module's `require`s do.
/// The import of `createRequire` goes when nothing else uses it. `None` when the module
/// does not call it.
pub(crate) fn created_requires(body: &mut [ast::ModuleItem]) -> Option<CreatedRequires> {
    use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};
    const CREATE: &str = "%create_require";
    let module_specifier = |import: &ast::ImportDecl| matches!(import.src.value.as_str(), Some("module" | "node:module"));
    let mut direct: HashSet<String> = HashSet::new();
    let mut namespaces: HashSet<String> = HashSet::new();
    for item in body.iter() {
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item else { continue };
        if import.type_only || !module_specifier(import) {
            continue;
        }
        for specifier in &import.specifiers {
            match specifier {
                ast::ImportSpecifier::Named(named) if !named.is_type_only => {
                    let imported = match &named.imported {
                        Some(ast::ModuleExportName::Ident(name)) => name.sym.to_string(),
                        Some(ast::ModuleExportName::Str(name)) => name.value.as_str().unwrap_or_default().to_string(),
                        None => named.local.sym.to_string(),
                    };
                    if imported == "createRequire" {
                        direct.insert(named.local.sym.to_string());
                    }
                }
                ast::ImportSpecifier::Default(default) => {
                    namespaces.insert(default.local.sym.to_string());
                }
                ast::ImportSpecifier::Namespace(namespace) => {
                    namespaces.insert(namespace.local.sym.to_string());
                }
                ast::ImportSpecifier::Named(_) => {}
            }
        }
    }
    if direct.is_empty() && namespaces.is_empty() {
        return None;
    }
    // The calls, rewritten.
    struct Rewrite<'a> {
        direct: &'a HashSet<String>,
        namespaces: &'a HashSet<String>,
        found: bool,
    }
    impl VisitMut for Rewrite<'_> {
        fn visit_mut_call_expr(&mut self, call: &mut ast::CallExpr) {
            call.visit_mut_children_with(self);
            let ast::Callee::Expr(callee) = &call.callee else { return };
            let creates = match &**callee {
                ast::Expr::Ident(name) => self.direct.contains(&*name.sym),
                ast::Expr::Member(member) => {
                    matches!(&*member.obj, ast::Expr::Ident(name) if self.namespaces.contains(&*name.sym))
                        && matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == "createRequire")
                }
                _ => false,
            };
            if creates {
                call.callee = ast::Callee::Expr(Box::new(ast::Expr::Ident(ident(CREATE))));
                self.found = true;
            }
        }
    }
    let mut rewrite = Rewrite { direct: &direct, namespaces: &namespaces, found: false };
    for item in body.iter_mut() {
        if !matches!(item, ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(_))) {
            item.visit_mut_with(&mut rewrite);
        }
    }
    if !rewrite.found {
        return None;
    }
    // The variables holding a made `require`, and the specifiers they are called with.
    struct Calls {
        holders: HashSet<String>,
        requires: Vec<(String, Span)>,
        used: HashSet<String>,
    }
    impl Visit for Calls {
        fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
            if let ast::Pat::Ident(name) = &declarator.name
                && let Some(init) = &declarator.init
                && let ast::Expr::Call(call) = &**init
                && matches!(&call.callee, ast::Callee::Expr(callee) if matches!(&**callee, ast::Expr::Ident(i) if i.sym == CREATE))
            {
                self.holders.insert(name.id.sym.to_string());
            }
            declarator.visit_children_with(self);
        }
        fn visit_ident(&mut self, name: &ast::Ident) {
            self.used.insert(name.sym.to_string());
        }
    }
    let mut calls = Calls { holders: HashSet::new(), requires: Vec::new(), used: HashSet::new() };
    for item in body.iter() {
        if !matches!(item, ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(_))) {
            item.visit_with(&mut calls);
        }
    }
    struct Requires<'a> {
        holders: &'a HashSet<String>,
        requires: Vec<(String, Span)>,
    }
    impl Visit for Requires<'_> {
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            if let ast::Callee::Expr(callee) = &call.callee
                && match &**callee {
                    ast::Expr::Ident(name) => self.holders.contains(&*name.sym),
                    ast::Expr::Member(member) => {
                        matches!(&*member.obj, ast::Expr::Ident(name) if self.holders.contains(&*name.sym))
                            && matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == "resolve")
                    }
                    _ => false,
                }
                && let Some(specifier) = call.args.first().and_then(|first| string_literal(&first.expr))
                && !self.requires.iter().any(|(known, _)| *known == specifier)
            {
                self.requires.push((specifier, call.span));
            }
            call.visit_children_with(self);
        }
    }
    let mut requires = Requires { holders: &calls.holders, requires: std::mem::take(&mut calls.requires) };
    for item in body.iter() {
        item.visit_with(&mut requires);
    }
    // `createRequire` imported by name and now unused: its import goes, so that the
    // host's `module` is not asked for an export it does not have.
    for item in body.iter_mut() {
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item else { continue };
        if !module_specifier(import) {
            continue;
        }
        import.specifiers.retain(|specifier| match specifier {
            ast::ImportSpecifier::Named(named) => !(direct.contains(&*named.local.sym) && !calls.used.contains(&*named.local.sym)),
            _ => true,
        });
    }
    Some(CreatedRequires { requires: requires.requires })
}

/// Whether `body` uses CommonJS's bindings (`require`, `module`, `exports`,
/// `__filename`, `__dirname`) without declaring them.
pub(crate) fn uses_commonjs(body: &[ast::ModuleItem]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_ident(&mut self, ident: &ast::Ident) {
            if matches!(&*ident.sym, "require" | "module" | "exports" | "__filename" | "__dirname") {
                self.0 = true;
            }
        }
    }
    let mut finder = Finder(false);
    body.visit_with(&mut finder);
    finder.0
}

/// Whether a `let`, `const` or class of `body` has the name of a parameter of the function
/// Node runs a CommonJS module in. Such a file is an ES module when it parses as one.
pub(crate) fn redeclares_wrapper(body: &[ast::ModuleItem]) -> bool {
    let is_param = |name: &str| WRAPPER_PARAMS.contains(&name);
    body.iter().any(|item| match item {
        ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Var(var))) if var.kind != ast::VarDeclKind::Var => {
            let mut names = Vec::new();
            var.decls.iter().for_each(|declared| pattern_names(&declared.name, &mut names));
            names.iter().any(|name| is_param(name))
        }
        ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Class(class))) => is_param(&class.ident.sym),
        _ => false,
    })
}

const WRAPPER_PARAMS: [&str; 5] = ["exports", "require", "module", "__filename", "__dirname"];

/// The CommonJS module `module` as the function Node runs it in.
pub(crate) fn wrapped(module: ast::Module) -> ast::Module {
    let span = module.span;
    let ident = |name: &str| ast::Ident::new(name.into(), DUMMY_SP, Default::default());
    let function = ast::Function {
        params: WRAPPER_PARAMS.iter().map(|name| ast::Param::from(ast::Pat::from(ident(name)))).collect(),
        span,
        body: Some(ast::FunctionBody {
            span,
            stmts: module.body.into_iter().filter_map(ast::ModuleItem::stmt).collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    // As Node's traces name a module's code.
    let expr = ast::FnExpr { ident: Some(ident("Object.<anonymous>")), function: Box::new(function) };
    ast::Module {
        span,
        body: vec![ast::Stmt::from(ast::ExprStmt { span, expr: Box::new(expr.into()) }).into()],
        shebang: None,
    }
}

/// Statements parsed from `text`, a script in which every name starting `$$vela_` is
/// renamed to start with `%`: the compiler's own names, which no program can write.
pub(crate) fn synthesize(text: &str) -> Vec<ast::Stmt> {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    struct Rename;
    impl VisitMut for Rename {
        fn visit_mut_ident(&mut self, ident: &mut ast::Ident) {
            ident.span = DUMMY_SP;
            if let Some(rest) = ident.sym.strip_prefix("$$vela_") {
                ident.sym = format!("%{rest}").into();
            }
        }
        // Positions in a scratch file: none of the module's.
        fn visit_mut_span(&mut self, span: &mut Span) {
            *span = DUMMY_SP;
        }
    }
    let map: swc_common::sync::Lrc<swc_common::SourceMap> = Default::default();
    let file = map.new_source_file(swc_common::FileName::Anon.into(), text.to_string());
    let mut errors = Vec::new();
    let syntax = swc_ecma_parser::Syntax::Es(swc_ecma_parser::EsSyntax {
        // A module's initializer may end early (`Compiler::guard_evaluation`).
        allow_return_outside_function: true,
        ..Default::default()
    });
    let mut script = swc_ecma_parser::parse_file_as_script(
        &file,
        syntax,
        ast::EsVersion::latest(),
        None,
        &mut errors,
    )
    .unwrap_or_else(|error| panic!("synthesized code parses: {error:?}\n{text}"));
    assert!(errors.is_empty(), "synthesized code parses: {errors:?}\n{text}");
    script.visit_mut_with(&mut Rename);
    script.body
}

/// `text` as a JavaScript string literal.
pub(crate) fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A CommonJS module's TypeScript forms in CommonJS terms: `import x = require("m")` is
/// `const x = require("m")`, `export = value` is `module.exports = value`. Module syntax
/// is an error, as it is in Node.
pub(crate) fn commonjs_typescript(body: &mut [ast::ModuleItem]) -> Result<(), (Span, &'static str)> {
    for item in body.iter_mut() {
        let ast::ModuleItem::ModuleDecl(declaration) = item else {
            continue;
        };
        let replacement = match declaration {
            ast::ModuleDecl::TsImportEquals(import) if import.is_type_only => {
                ast::Stmt::Empty(ast::EmptyStmt { span: import.span })
            }
            ast::ModuleDecl::TsImportEquals(import) => {
                let ast::TsModuleRef::TsExternalModuleRef(reference) = &import.module_ref else {
                    return Err((import.span, "`import x = Namespace.Name` is unsupported"));
                };
                let mut statements = synthesize(&format!(
                    "const {} = require({});",
                    import.id.sym,
                    quote(reference.expr.value.as_str().unwrap_or_default())
                ));
                statements.remove(0)
            }
            ast::ModuleDecl::TsExportAssignment(export) => ast::Stmt::Expr(ast::ExprStmt {
                span: export.span,
                expr: Box::new(ast::Expr::Assign(ast::AssignExpr {
                    span: export.span,
                    op: ast::AssignOp::Assign,
                    left: ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(ast::MemberExpr {
                        span: export.span,
                        obj: Box::new(ast::Expr::Ident(ident("module"))),
                        prop: ast::MemberProp::Ident(ast::IdentName::new("exports".into(), DUMMY_SP)),
                    })),
                    right: export.expr.clone(),
                })),
            }),
            ast::ModuleDecl::ExportNamed(export) if export.type_only => ast::Stmt::Empty(ast::EmptyStmt { span: export.span }),
            ast::ModuleDecl::Import(import) if import.type_only => ast::Stmt::Empty(ast::EmptyStmt { span: import.span }),
            other => {
                return Err((
                    other.span(),
                    "`import` and `export` cannot be used in a CommonJS module (a .cjs or .cts file, or a .js file under \"type\": \"commonjs\")",
                ));
            }
        };
        *item = ast::ModuleItem::Stmt(replacement);
    }
    Ok(())
}

/// A `.json` file as a CommonJS module: `module.exports = (value);`, or when it is not
/// JSON, a module that throws the `SyntaxError` Node's `JSON.parse` would (`file: why`).
pub(crate) fn json_module(text: &str, file: &str) -> String {
    json_source(text, file, "module.exports = ")
}

/// `binding` followed by the file's value, read by `JSON.parse` (so `"__proto__"` is
/// a key like any other, as it is not in an object literal), or the `SyntaxError` the
/// file is.
fn json_source(text: &str, file: &str, binding: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match vela_ir::json::error(&text.encode_utf16().collect::<Vec<_>>()) {
        None => format!("{binding}JSON.parse({});", quote(text)),
        Some(why) => format!("throw new SyntaxError({});", quote(&format!("{file}: {why}"))),
    }
}

/// Whether import attributes `with` say `type: "json"`: the only attribute Node knows,
/// and the only type it takes besides none.
pub(crate) fn json_attribute(source: &crate::Source, with: Option<&ast::ObjectLit>) -> crate::Result<bool> {
    let Some(with) = with else {
        return Ok(false);
    };
    let mut json = false;
    for prop in &with.props {
        let ast::PropOrSpread::Prop(prop) = prop else {
            return Err(source.error(Some(with.span), "import attributes must be plain keys and strings"));
        };
        let ast::Prop::KeyValue(pair) = &**prop else {
            return Err(source.error(Some(with.span), "import attributes must be plain keys and strings"));
        };
        let key = match &pair.key {
            ast::PropName::Ident(name) => name.sym.to_string(),
            ast::PropName::Str(name) => name.value.to_string_lossy().into_owned(),
            _ => return Err(source.error(Some(with.span), "import attributes must be plain keys and strings")),
        };
        let ast::Expr::Lit(ast::Lit::Str(value)) = &*pair.value else {
            return Err(source.error(Some(with.span), "import attributes must be plain keys and strings"));
        };
        let value = value.value.to_string_lossy().into_owned();
        if key != "type" || value != "json" {
            return Err(source.error(
                Some(with.span),
                format!("Import attribute \"{key}\" with value \"{value}\" is not supported [ERR_IMPORT_ATTRIBUTE_UNSUPPORTED]"),
            ));
        }
        json = true;
    }
    Ok(json)
}

/// `"__proto__": value` in a JSON object is an own property, as `JSON.parse` makes
/// it, not the object's prototype: `["__proto__"]: value`.
pub(crate) fn own_proto_keys(body: &mut Vec<ast::ModuleItem>) {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    struct Keys;
    impl VisitMut for Keys {
        fn visit_mut_prop_name(&mut self, key: &mut ast::PropName) {
            if let ast::PropName::Str(text) = key
                && text.value.as_str() == Some("__proto__")
            {
                let span = text.span;
                *key = ast::PropName::Computed(ast::ComputedPropName {
                    span,
                    expr: Box::new(ast::Expr::Lit(ast::Lit::Str(text.clone()))),
                });
            }
        }
    }
    body.visit_mut_with(&mut Keys);
}

/// Whether `module` (marked by swc's resolver, types lowered away) reads or writes a name
/// nothing declares and `known` does not have: one only the global object could hold.
pub(crate) fn has_free_names(
    module: &ast::Module,
    unresolved: swc_common::Mark,
    known: &std::collections::HashSet<String>,
) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Free<'a> {
        unresolved: SyntaxContext,
        known: &'a std::collections::HashSet<String>,
        found: bool,
    }
    impl Visit for Free<'_> {
        // Found: nothing more to look for.
        fn visit_expr(&mut self, expr: &ast::Expr) {
            if !self.found {
                expr.visit_children_with(self);
            }
        }
        fn visit_ident(&mut self, ident: &ast::Ident) {
            if ident.ctxt == self.unresolved && ident.sym != "undefined" && !self.known.contains(ident.sym.as_str()) {
                self.found = true;
            }
        }
    }
    let mut free = Free {
        unresolved: SyntaxContext::empty().apply_mark(unresolved),
        known,
        found: false,
    };
    module.visit_with(&mut free);
    free.found
}

/// What a module's dynamic imports and `import.meta` became (see [`dynamic_imports`]).
#[derive(Default, Clone)]
pub(crate) struct Dynamic {
    /// Each `import(...)`, now a call to `%dyn:i`: its specifier when it is a string
    /// literal, and where it is.
    pub(crate) imports: Vec<(Option<String>, Span)>,
    /// The specifiers imported `with: { type: "json" }`.
    pub(crate) json: Vec<String>,
    /// Where `import.meta` is used, now `%import_meta`.
    pub(crate) meta: Option<Span>,
    /// The string literals `import.meta.resolve` is called with.
    pub(crate) resolves: Vec<String>,
    /// For an `import(...)` whose specifier is a pattern (`\`./locales/${lang}.js\``,
    /// `"./locales/" + lang + ".js"`) starting with `./` or `../`: its literal parts, with
    /// anything between each two, by the import's position.
    pub(crate) patterns: HashMap<usize, Vec<String>>,
}

/// Expressions, one or more statements of them, can use the enclosing capture analysis:
/// the code becomes one expression, whose value is the last one's. Leave declarations and unsupported syntax to runtime
/// eval, including malformed input that might never be executed.
fn eval_expression(code: &str, span: Span, map: &swc_common::SourceMap) -> Option<Box<ast::Expr>> {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    fn supported(expr: &ast::Expr) -> bool {
        match expr {
            ast::Expr::Ident(_) | ast::Expr::Lit(ast::Lit::Str(_) | ast::Lit::Bool(_) | ast::Lit::Num(_) | ast::Lit::Null(_)) => true,
            ast::Expr::Paren(inner) => supported(&inner.expr),
            ast::Expr::Member(member) => matches!(member.prop, ast::MemberProp::Ident(_)) && supported(&member.obj),
            ast::Expr::SuperProp(member) => matches!(member.prop, ast::SuperProp::Ident(_)),
            ast::Expr::Bin(bin) => supported(&bin.left) && supported(&bin.right),
            ast::Expr::Unary(unary) => unary.op != ast::UnaryOp::Delete && supported(&unary.arg),
            ast::Expr::Update(update) => supported(&update.arg),
            ast::Expr::Cond(cond) => supported(&cond.test) && supported(&cond.cons) && supported(&cond.alt),
            ast::Expr::Seq(seq) => seq.exprs.iter().all(|expr| supported(expr)),
            ast::Expr::Array(array) => array.elems.iter().flatten().all(|item| item.spread.is_none() && supported(&item.expr)),
            ast::Expr::Tpl(text) => text.exprs.iter().all(|expr| supported(expr)),
            ast::Expr::Assign(assign) => {
                let target = match &assign.left {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(_)) => true,
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
                        matches!(member.prop, ast::MemberProp::Ident(_)) && supported(&member.obj)
                    }
                    _ => false,
                };
                target && supported(&assign.right)
            }
            ast::Expr::Call(call) => {
                let callee = match &call.callee {
                    ast::Callee::Super(_) => true,
                    ast::Callee::Expr(callee) => supported(callee),
                    ast::Callee::Import(_) => false,
                };
                callee && call.args.iter().all(|arg| arg.spread.is_none() && supported(&arg.expr))
            }
            _ => false,
        }
    }
    let file = map.new_source_file(swc_common::FileName::Anon.into(), code.to_owned());
    let mut errors = Vec::new();
    let mut script = swc_ecma_parser::parse_file_as_script(
        &file,
        // Where the call stands decides whether `super` is legal (`super_legal`).
        swc_ecma_parser::Syntax::Es(swc_ecma_parser::EsSyntax { allow_super_outside_method: true, ..Default::default() }),
        ast::EsVersion::latest(), None, &mut errors,
    ).ok()?;
    if !errors.is_empty() || script.body.is_empty() {
        return None;
    }
    // A directive, which may make the code strict.
    if script.body.len() > 1 && matches!(&script.body[0], ast::Stmt::Expr(first) if matches!(&*first.expr, ast::Expr::Lit(ast::Lit::Str(_)))) {
        return None;
    }
    let mut exprs = Vec::new();
    for statement in std::mem::take(&mut script.body) {
        let ast::Stmt::Expr(statement) = statement else { return None };
        if !supported(&statement.expr) { return None; }
        exprs.push(statement.expr);
    }
    let mut code = match exprs.len() {
        1 => exprs.pop()?,
        _ => Box::new(ast::Expr::Seq(ast::SeqExpr { span, exprs })),
    };
    // The expression was parsed in a different file. Attribute it to the call.
    struct At(Span);
    impl VisitMut for At {
        fn visit_mut_span(&mut self, span: &mut Span) { *span = self.0; }
    }
    code.visit_mut_with(&mut At(span));
    Some(code)
}

/// `require("specifier")` in a built-in source, as Node's internal modules `require`
/// one another: the module is loaded with the program but runs the first time the call
/// does (once), and the call is its namespace object. Each becomes
/// `(%hreq_init:N(), %hreq_ns:N)`; the specifiers, in order.
pub(crate) fn host_requires(body: &mut [ast::ModuleItem]) -> Vec<(String, Span)> {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    struct Rewrite(Vec<(String, Span)>);
    impl VisitMut for Rewrite {
        fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
            expr.visit_mut_children_with(self);
            let ast::Expr::Call(call) = expr else { return };
            let ast::Callee::Expr(callee) = &call.callee else { return };
            let ast::Expr::Ident(name) = &**callee else { return };
            let [argument] = &call.args[..] else { return };
            let ast::Expr::Lit(ast::Lit::Str(text)) = &*argument.expr else { return };
            let Some(specifier) = text.value.as_str() else { return };
            if name.sym != "require" || argument.spread.is_some() {
                return;
            }
            let at = self.0.len();
            self.0.push((specifier.to_owned(), call.span));
            let ident = |name: String| Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(name.into(), DUMMY_SP)));
            let init = ast::Expr::Call(ast::CallExpr {
                span: DUMMY_SP,
                ctxt: swc_common::SyntaxContext::empty(),
                callee: ast::Callee::Expr(ident(format!("%hreq_init:{at}"))),
                args: Vec::new(),
                type_args: None,
            });
            *expr = ast::Expr::Paren(ast::ParenExpr {
                span: call.span,
                expr: Box::new(ast::Expr::Seq(ast::SeqExpr {
                    span: DUMMY_SP,
                    exprs: vec![Box::new(init), ident(format!("%hreq_ns:{at}"))],
                })),
            });
        }
    }
    let mut rewrite = Rewrite(Vec::new());
    for item in body.iter_mut() {
        item.visit_mut_with(&mut rewrite);
    }
    rewrite.0
}

/// Where a direct `eval` is written: whether `super.x` and `super()` are legal there.
#[derive(Clone, Copy, Default)]
struct SuperAt {
    property: bool,
    call: bool,
    derived: bool,
    method_like: bool,
}

/// Rewrites `import(x)` into `%dyn:i(x)` (the loader makes each what its specifier
/// resolved to) and `import.meta` into `%import_meta`.
/// Literal direct eval expressions also need their enclosing lexical bindings.
pub(crate) fn dynamic_imports(body: &mut [ast::ModuleItem], map: &swc_common::SourceMap) -> Dynamic {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    struct Rewrite<'a>(Dynamic, &'a swc_common::SourceMap, SuperAt);
    impl Rewrite<'_> {
        fn with_super<T>(&mut self, at: SuperAt, f: impl FnOnce(&mut Self) -> T) -> T {
            let saved = self.2;
            self.2 = at;
            let result = f(self);
            self.2 = saved;
            result
        }
    }
    impl VisitMut for Rewrite<'_> {
        fn visit_mut_function(&mut self, function: &mut ast::Function) {
            if self.2.method_like {
                self.2.method_like = false;
                function.visit_mut_children_with(self);
            } else {
                self.with_super(SuperAt::default(), |this| function.visit_mut_children_with(this));
            }
        }
        fn visit_mut_class(&mut self, class: &mut ast::Class) {
            let derived = class.super_class.is_some();
            let saved = self.2.derived;
            self.2.derived = derived;
            class.visit_mut_children_with(self);
            self.2.derived = saved;
        }
        fn visit_mut_constructor(&mut self, constructor: &mut ast::Constructor) {
            let at = SuperAt { property: true, call: self.2.derived, derived: self.2.derived, method_like: false };
            self.with_super(at, |this| constructor.visit_mut_children_with(this));
        }
        fn visit_mut_class_method(&mut self, method: &mut ast::ClassMethod) {
            method.key.visit_mut_with(self);
            let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: true };
            self.with_super(at, |this| method.function.visit_mut_with(this));
        }
        fn visit_mut_private_method(&mut self, method: &mut ast::PrivateMethod) {
            let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: true };
            self.with_super(at, |this| method.function.visit_mut_with(this));
        }
        fn visit_mut_static_block(&mut self, block: &mut ast::StaticBlock) {
            let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: false };
            self.with_super(at, |this| block.visit_mut_children_with(this));
        }
        fn visit_mut_class_prop(&mut self, prop: &mut ast::ClassProp) {
            prop.key.visit_mut_with(self);
            let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: false };
            self.with_super(at, |this| {
                prop.value.visit_mut_with(this);
                prop.decorators.visit_mut_with(this);
            });
        }
        fn visit_mut_private_prop(&mut self, prop: &mut ast::PrivateProp) {
            let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: false };
            self.with_super(at, |this| prop.value.visit_mut_with(this));
        }
        fn visit_mut_prop(&mut self, prop: &mut ast::Prop) {
            match prop {
                ast::Prop::Method(method) => {
                    method.key.visit_mut_with(self);
                    let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: true };
                    self.with_super(at, |this| method.function.visit_mut_with(this));
                }
                ast::Prop::Getter(getter) => {
                    getter.key.visit_mut_with(self);
                    let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: true };
                    self.with_super(at, |this| getter.function.visit_mut_with(this));
                }
                ast::Prop::Setter(setter) => {
                    setter.key.visit_mut_with(self);
                    let at = SuperAt { property: true, call: false, derived: self.2.derived, method_like: true };
                    self.with_super(at, |this| setter.function.visit_mut_with(this));
                }
                _ => prop.visit_mut_children_with(self),
            }
        }
        fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
            expr.visit_mut_children_with(self);
            match expr {
                ast::Expr::Call(call) if matches!(call.callee, ast::Callee::Import(_)) => {
                    // Options but `{ with: { type: "json" } }`, and spelled-out ones, are looked at
                    // when it runs.
                    let options = call.args.get(1).map(|options| json_option(&options.expr));
                    let specifier = call.args.first().and_then(|first| literal(&first.expr)).filter(|_| options != Some(false));
                    if let Some(specifier) = &specifier
                        && options == Some(true)
                    {
                        self.0.json.push(specifier.clone());
                    }
                    if specifier.is_none()
                        && options.is_none()
                        && let Some(parts) = call.args.first().and_then(|first| pattern(&first.expr))
                    {
                        self.0.patterns.insert(self.0.imports.len(), parts);
                    }
                    let name = format!("%dyn:{}", self.0.imports.len());
                    self.0.imports.push((specifier, call.span));
                    call.callee = ast::Callee::Expr(Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(name.into(), DUMMY_SP))));
                }
                ast::Expr::Call(call) => {
                    // Bundlers hide CommonJS wrapper parameters from static
                    // analysis with direct eval. Expose the read before capture
                    // analysis, even in a nested function compiled on demand.
                    if let ast::Callee::Expr(callee) = &mut call.callee
                        && matches!(&**callee, ast::Expr::Ident(id) if id.sym == "eval")
                        && let [arg] = call.args.as_slice()
                        && arg.spread.is_none()
                        && let Some(code) = literal(&arg.expr)
                        && let Some(expression) = eval_expression(&code, call.span, self.1)
                        && super_legal(&expression, self.2)
                    {
                        let function = std::mem::replace(callee, Box::new(ast::Expr::Ident(ident("%direct_eval"))));
                        call.args.insert(0, ast::ExprOrSpread { spread: None, expr: function });
                        call.args.push(ast::ExprOrSpread { spread: None, expr: expression_getter(expression) });
                    } else if let ast::Callee::Expr(callee) = &mut call.callee
                        && matches!(&**callee, ast::Expr::Ident(id) if id.sym == "eval")
                    {
                        // Any other direct eval: the global `eval` is indirect (global script
                        // code), so a direct one is told apart here, where it is written.
                        let function = std::mem::replace(callee, Box::new(ast::Expr::Ident(ident("%direct_eval_call"))));
                        call.args.insert(0, ast::ExprOrSpread { spread: None, expr: function });
                    }
                    if let ast::Callee::Expr(callee) = &call.callee
                        && let ast::Expr::Member(member) = &**callee
                        && let ast::Expr::Ident(object) = &*member.obj
                        && object.sym == "%import_meta"
                        && let ast::MemberProp::Ident(prop) = &member.prop
                        && prop.sym == "resolve"
                        && let Some(specifier) = call.args.first().and_then(|first| literal(&first.expr))
                    {
                        self.0.resolves.push(specifier);
                    }
                }
                ast::Expr::MetaProp(meta) if meta.kind == ast::MetaPropKind::ImportMeta => {
                    self.0.meta.get_or_insert(meta.span);
                    *expr = ast::Expr::Ident(ast::Ident::new_no_ctxt("%import_meta".into(), DUMMY_SP));
                }
                _ => {}
            }
        }
    }
    /// Whether `expr` is `{ with: { type: "json" } }`.
    fn json_option(expr: &ast::Expr) -> bool {
        fn only<'a>(expr: &'a ast::Expr, name: &str) -> Option<&'a ast::Expr> {
            let ast::Expr::Object(object) = expr else { return None };
            let [ast::PropOrSpread::Prop(prop)] = &object.props[..] else { return None };
            let ast::Prop::KeyValue(pair) = &**prop else { return None };
            let named = match &pair.key {
                ast::PropName::Ident(key) => key.sym == name,
                ast::PropName::Str(key) => key.value.as_str() == Some(name),
                _ => false,
            };
            named.then_some(&*pair.value)
        }
        only(expr, "with")
            .and_then(|with| only(with, "type"))
            .is_some_and(|kind| matches!(kind, ast::Expr::Lit(ast::Lit::Str(text)) if text.value.as_str() == Some("json")))
    }
    fn literal(expr: &ast::Expr) -> Option<String> {
        match expr {
            ast::Expr::Lit(ast::Lit::Str(text)) => text.value.as_str().map(str::to_owned),
            ast::Expr::Tpl(template) if template.exprs.is_empty() => {
                template.quasis.first().and_then(|quasi| quasi.cooked.as_ref()).and_then(|text| text.as_str().map(str::to_owned))
            }
            // `"./a" + "/b.js"`: a constant.
            ast::Expr::Bin(bin) if bin.op == ast::BinaryOp::Add => Some(literal(&bin.left)? + &literal(&bin.right)?),
            ast::Expr::Paren(inner) => literal(&inner.expr),
            _ => None,
        }
    }
    // A template or a `+` chain that starts with a relative path: its literal parts,
    // a wildcard between each two.
    fn pattern(expr: &ast::Expr) -> Option<Vec<String>> {
        let parts = match expr {
            ast::Expr::Tpl(template) => template
                .quasis
                .iter()
                .map(|quasi| quasi.cooked.as_ref().and_then(|text| text.as_str().map(str::to_owned)))
                .collect::<Option<Vec<String>>>()?,
            ast::Expr::Bin(_) => {
                // `"lit" + x + "lit"`: concatenation from the left, as the first term is
                // a string.
                fn terms<'a>(expr: &'a ast::Expr, out: &mut Vec<&'a ast::Expr>) {
                    match expr {
                        ast::Expr::Bin(bin) if bin.op == ast::BinaryOp::Add => {
                            terms(&bin.left, out);
                            out.push(&bin.right);
                        }
                        ast::Expr::Paren(inner) if out.is_empty() => terms(&inner.expr, out),
                        other => out.push(other),
                    }
                }
                let mut list = Vec::new();
                terms(expr, &mut list);
                // The first term is a string, so every `+` concatenates.
                literal(list.first()?)?;
                let mut parts = vec![String::new()];
                for term in list {
                    match literal(term) {
                        Some(text) => parts.last_mut().expect("never empty").push_str(&text),
                        None => parts.push(String::new()),
                    }
                }
                parts
            }
            _ => return None,
        };
        (parts.len() > 1 && (parts[0].starts_with("./") || parts[0].starts_with("../"))).then_some(parts)
    }
    let mut rewrite = Rewrite(Dynamic::default(), map, SuperAt::default());
    for item in body {
        item.visit_mut_with(&mut rewrite);
    }
    rewrite.0
}

/// Whether every `super` in `expr` is legal at this `eval` call: a property in a method
/// (through arrows), `super()` in a derived constructor (through arrows).
fn super_legal(expr: &ast::Expr, at: SuperAt) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Uses {
        property: bool,
        call: bool,
    }
    impl Visit for Uses {
        fn visit_super_prop_expr(&mut self, _: &ast::SuperPropExpr) {
            self.property = true;
        }
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            if matches!(call.callee, ast::Callee::Super(_)) {
                self.call = true;
            }
            call.visit_children_with(self);
        }
    }
    let mut uses = Uses { property: false, call: false };
    expr.visit_with(&mut uses);
    (!uses.property || at.property) && (!uses.call || at.call)
}

/// Whether `text` is `parts` with anything between each two (a dynamic import pattern).
pub(crate) fn pattern_matches(text: &str, parts: &[String]) -> bool {
    let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
        return false;
    };
    if parts.len() == 1 {
        return text == first;
    }
    let Some(mut rest) = text.strip_prefix(first.as_str()) else {
        return false;
    };
    let Some(end) = rest.len().checked_sub(last.len()).filter(|&end| rest.is_char_boundary(end) && rest[end..] == **last) else {
        return false;
    };
    rest = &rest[..end];
    for middle in &parts[1..parts.len() - 1] {
        match rest.find(middle.as_str()) {
            Some(at) => rest = &rest[at + middle.len()..],
            None => return false,
        }
    }
    true
}

/// The most files one dynamic import pattern may match.
const PATTERN_FILES: usize = 2000;

/// The specifiers of the files under `base` that dynamic import pattern `parts` can name:
/// those in or below the directory its first part names, outside `node_modules` and
/// hidden directories, that a module can be (not type declarations), sorted.
pub(crate) fn pattern_files(base: &std::path::Path, parts: &[String]) -> Vec<String> {
    let first = &parts[0];
    let prefix = &first[..first.rfind('/').map_or(0, |at| at + 1)];
    let mut found = Vec::new();
    let mut stack = vec![(base.join(prefix), prefix.to_string())];
    while let Some((dir, spec)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() {
                if name != "node_modules" && !name.starts_with('.') {
                    stack.push((path, format!("{spec}{name}/")));
                }
                continue;
            }
            let loadable = [".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".jsx", ".tsx", ".json"].iter().any(|ext| name.ends_with(ext))
                && ![".d.ts", ".d.mts", ".d.cts"].iter().any(|ext| name.ends_with(ext));
            let specifier = format!("{spec}{name}");
            if loadable && pattern_matches(&specifier, parts) {
                found.push(specifier);
                if found.len() >= PATTERN_FILES {
                    return found;
                }
            }
        }
    }
    found.sort();
    found
}

/// The URL of the module that is file `path` (or `data:` URL `path`): see `Unit::query`.
pub(crate) fn module_url(path: &Path, query: &str) -> String {
    match path.to_str() {
        Some(url) if is_data(path) => url.into(),
        _ => file_url(&path.display().to_string()) + query,
    }
}

/// Whether a module's `path` is a URL that names no file: `data:`, or one that hooks load.
pub(crate) fn is_data(path: &Path) -> bool {
    let scheme = path.to_str().and_then(|path| path.split_once(':')).map(|(scheme, _)| scheme);
    scheme.is_some_and(|scheme| scheme.len() > 1 && scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte)))
}

/// The code in `specifier` when it is a `data:text/javascript` URL.
pub(crate) fn data_module(specifier: &str) -> Option<String> {
    let (head, body) = specifier.strip_prefix("data:")?.split_once(',')?;
    let mut parts = head.split(';').map(str::trim);
    if !matches!(parts.next()?.to_ascii_lowercase().as_str(), "text/javascript" | "application/javascript") {
        return None;
    }
    let mut bytes = Vec::with_capacity(body.len());
    let mut rest = body.split('#').next()?.as_bytes();
    while let [first, tail @ ..] = rest {
        let digit = |at: usize| tail.get(at).and_then(|&byte| char::from(byte).to_digit(16));
        if *first == b'%'
            && let (Some(high), Some(low)) = (digit(0), digit(1))
        {
            bytes.push((high * 16 + low) as u8);
            rest = &tail[2..];
        } else {
            bytes.push(*first);
            rest = tail;
        }
    }
    if parts.any(|part| part.eq_ignore_ascii_case("base64")) {
        bytes = base64(&bytes)?;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Decodes base64, either alphabet, padding and white space left out.
fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for &byte in text {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// `path` as a `file:` URL, encoded as Node's `pathToFileURL` encodes it.
pub(crate) fn file_url(path: &str) -> String {
    let mut url = String::from("file://");
    if !path.starts_with('/') {
        url.push('/');
    }
    for byte in path.bytes() {
        let plain = byte.is_ascii_graphic() && !b"\"#%<>?[\\]^`{|}~".contains(&byte);
        if plain {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// Where the plain functions that are an `if` statement's branches start: sloppy code may
/// have them (Annex B.3.3), which swc's parser reports.
pub(crate) fn if_functions(statements: &[ast::Stmt]) -> Vec<swc_common::BytePos> {
    struct Finder(Vec<swc_common::BytePos>);
    impl swc_ecma_visit::Visit for Finder {
        fn visit_if_stmt(&mut self, statement: &ast::IfStmt) {
            use swc_ecma_visit::VisitWith;
            for arm in std::iter::once(&statement.cons).chain(statement.alt.as_ref()) {
                if let ast::Stmt::Decl(ast::Decl::Fn(function)) = &**arm
                    && !function.function.is_generator
                    && !function.function.is_async
                {
                    self.0.push(function.function.span.lo);
                }
            }
            statement.visit_children_with(self);
        }
    }
    use swc_ecma_visit::VisitWith;
    let mut finder = Finder(Vec::new());
    statements.visit_with(&mut finder);
    finder.0
}
