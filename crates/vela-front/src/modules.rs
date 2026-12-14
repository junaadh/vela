//! ES modules: export forms normalized after parsing, import specifiers resolved as
//! TypeScript resolves them, and a JavaScript file's `.d.ts` applied to it as type
//! evidence.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use swc_common::{DUMMY_SP, Span, Spanned, SyntaxContext};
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
        let getter = Box::new(ast::Expr::Arrow(ast::ArrowExpr {
            span: DUMMY_SP,
            ctxt: SyntaxContext::empty(),
            params: Vec::new(),
            body: Box::new(ast::ArrowFunctionBody::Expr(Box::new(ast::Expr::Ident(
                ident(alias),
            )))),
            is_async: false,
            is_generator: false,
            type_params: None,
            return_type: None,
        }));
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
pub(crate) enum Found {
    /// A file to compile.
    Code(PathBuf),
    /// Only a declaration file: types, nothing to run.
    Types(PathBuf),
}

/// Resolves a relative specifier from `dir` as TypeScript (`moduleResolution: bundler`)
/// does: the file itself; `./a.js` written for `a.ts` (and `.mjs` for `.mts`, `.cjs`
/// for `.cts`); without an extension, `a.ts`, `a.tsx`, `a.mts`, `a.js`, `a.jsx`, `a.mjs`,
/// then `a/index.ts` and `a/index.js` (and `.tsx`, `.jsx`); failing those, `a.d.ts` (types only).
pub(crate) fn resolve(dir: &Path, specifier: &str) -> Option<Found> {
    if specifier.starts_with("file:") {
        let path = url::Url::parse(specifier).ok()?.to_file_path().ok()?;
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
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
pub(crate) fn package_type(mut dir: Option<&Path>) -> Option<String> {
    while let Some(here) = dir {
        let manifest = here.join("package.json");
        if manifest.is_file() {
            return package_field(&manifest, "type");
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
    let text = std::fs::read_to_string(path).ok()?;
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

/// Whether `body` has a regular expression literal.
pub(crate) fn has_regex_literal(body: &[ast::ModuleItem]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_regex(&mut self, _: &ast::Regex) {
            self.0 = true;
        }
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
                ast::Callee::Expr(callee) if matches!(&**callee, ast::Expr::Ident(_)) => call.args.visit_with(self),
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
    body.visit_with(&mut finder);
    finder.found
}

/// The names `body` assigns anywhere (`x = 1`, `x += 1`, `x++`, `[x] = a`,
/// `for (x of a)`), whatever binding each means: a cheap, conservative test.
pub(crate) fn assigned_names(body: &[ast::ModuleItem]) -> HashSet<String> {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(HashSet<String>);
    impl Finder {
        fn pattern(&mut self, pattern: &ast::Pat) {
            match pattern {
                ast::Pat::Ident(name) => {
                    self.0.insert(name.id.sym.to_string());
                }
                ast::Pat::Array(array) => array.elems.iter().flatten().for_each(|item| self.pattern(item)),
                ast::Pat::Object(object) => {
                    for prop in &object.props {
                        match prop {
                            ast::ObjectPatProp::KeyValue(pair) => self.pattern(&pair.value),
                            ast::ObjectPatProp::Assign(short) => {
                                self.0.insert(short.key.sym.to_string());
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
        fn visit_assign_target(&mut self, target: &ast::AssignTarget) {
            match target {
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => {
                    self.0.insert(name.id.sym.to_string());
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
                self.0.insert(name.sym.to_string());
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
    let mut finder = Finder(HashSet::new());
    body.visit_with(&mut finder);
    finder.0
}

/// Whether anything is decorated (`@dec class`, `@dec method()`, ...) or is an
/// `accessor` field: the decorators pass lowers both.
pub(crate) fn has_decorators(module: &ast::Module) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_decorator(&mut self, _: &ast::Decorator) {
            self.0 = true;
        }
        fn visit_auto_accessor(&mut self, _: &ast::AutoAccessor) {
            self.0 = true;
        }
    }
    let mut finder = Finder(false);
    module.visit_with(&mut finder);
    finder.0
}

/// Whether `module` declares with `using` or `await using`.
pub(crate) fn has_using(module: &ast::Module) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_using_decl(&mut self, _: &ast::UsingDecl) {
            self.0 = true;
        }
    }
    let mut finder = Finder(false);
    module.visit_with(&mut finder);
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

/// The first regular expression literal in `body` that is not a pattern (or has flags
/// JavaScript does not have), with the reason: an early `SyntaxError`, as in JavaScript.
pub(crate) fn invalid_regex(body: &[ast::ModuleItem]) -> Option<(swc_common::Span, String)> {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Finder(Option<(swc_common::Span, String)>);
    impl Visit for Finder {
        fn visit_regex(&mut self, regex: &ast::Regex) {
            if self.0.is_none() {
                self.0 = regex_error(&regex.exp, &regex.flags).map(|reason| (regex.span, reason));
            }
        }
    }
    let mut finder = Finder(None);
    body.visit_with(&mut finder);
    finder.0
}

/// Why `/pattern/flags` is not a regular expression, if it is not.
fn regex_error(pattern: &str, flags: &str) -> Option<String> {
    let mut engine = regress::Flags::default();
    let mut seen = String::new();
    for flag in flags.chars() {
        if !"dgimsuvy".contains(flag) || seen.contains(flag) {
            return Some(format!("Invalid regular expression flags '{flags}'"));
        }
        seen.push(flag);
        match flag {
            'i' => engine.icase = true,
            'm' => engine.multiline = true,
            's' => engine.dot_all = true,
            'u' => engine.unicode = true,
            'v' => engine.unicode_sets = true,
            _ => {}
        }
    }
    if engine.unicode && engine.unicode_sets {
        return Some(format!("Invalid regular expression flags '{flags}': 'u' and 'v' exclude each other"));
    }
    regress::Regex::with_flags(pattern, engine)
        .err()
        .map(|error| format!("Invalid regular expression: /{pattern}/{flags}: {}", error.text))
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
    .expect("synthesized code parses");
    assert!(errors.is_empty(), "synthesized code parses");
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
    match json_error(text) {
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

/// Why `text` is not JSON (RFC 8259, as `JSON.parse` reads it), in V8's words, if
/// it is not.
pub(crate) fn json_error(text: &str) -> Option<String> {
    enum Problem {
        End,
        Token,
        At(&'static str),
    }
    struct Reader<'a> {
        bytes: &'a [u8],
        at: usize,
    }
    impl Reader<'_> {
        fn peek(&self) -> Option<u8> {
            self.bytes.get(self.at).copied()
        }
        fn unexpected(&self) -> Problem {
            if self.at >= self.bytes.len() { Problem::End } else { Problem::Token }
        }
        fn white(&mut self) {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.at += 1;
            }
        }
        fn literal(&mut self, word: &str) -> Result<(), Problem> {
            for &expected in word.as_bytes() {
                if self.peek() != Some(expected) {
                    return Err(self.unexpected());
                }
                self.at += 1;
            }
            Ok(())
        }
        fn digits(&mut self, missing: &'static str) -> Result<(), Problem> {
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(Problem::At(missing));
            }
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.at += 1;
            }
            Ok(())
        }
        fn number(&mut self) -> Result<(), Problem> {
            if self.peek() == Some(b'-') {
                self.at += 1;
            }
            match self.peek() {
                Some(b'0') => {
                    self.at += 1;
                    if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                        return Err(Problem::At("Unexpected number"));
                    }
                }
                _ => self.digits("No number after minus sign")?,
            }
            if self.peek() == Some(b'.') {
                self.at += 1;
                self.digits("Unterminated fractional number")?;
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                self.at += 1;
                if matches!(self.peek(), Some(b'+' | b'-')) {
                    self.at += 1;
                }
                self.digits("Exponent part is missing a number")?;
            }
            Ok(())
        }
        fn string(&mut self) -> Result<(), Problem> {
            self.at += 1;
            loop {
                match self.peek() {
                    None => return Err(Problem::At("Unterminated string")),
                    Some(b'"') => {
                        self.at += 1;
                        return Ok(());
                    }
                    Some(b'\\') => {
                        self.at += 1;
                        match self.peek() {
                            Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.at += 1,
                            Some(b'u') => {
                                self.at += 1;
                                for _ in 0..4 {
                                    if !self.peek().is_some_and(|byte| byte.is_ascii_hexdigit()) {
                                        return Err(Problem::At("Bad Unicode escape"));
                                    }
                                    self.at += 1;
                                }
                            }
                            _ => return Err(Problem::At("Bad escaped character")),
                        }
                    }
                    Some(byte) if byte < 0x20 => return Err(Problem::At("Bad control character in string literal")),
                    Some(_) => self.at += 1,
                }
            }
        }
        fn value(&mut self) -> Result<(), Problem> {
            self.white();
            match self.peek() {
                Some(b'{') => {
                    self.at += 1;
                    self.white();
                    if self.peek() == Some(b'}') {
                        self.at += 1;
                        return Ok(());
                    }
                    loop {
                        self.white();
                        if self.peek() != Some(b'"') {
                            return Err(Problem::At("Expected double-quoted property name"));
                        }
                        self.string()?;
                        self.white();
                        if self.peek() != Some(b':') {
                            return Err(Problem::At("Expected ':' after property name"));
                        }
                        self.at += 1;
                        self.value()?;
                        self.white();
                        match self.peek() {
                            Some(b',') => self.at += 1,
                            Some(b'}') => {
                                self.at += 1;
                                return Ok(());
                            }
                            _ => return Err(Problem::At("Expected ',' or '}' after property value")),
                        }
                    }
                }
                Some(b'[') => {
                    self.at += 1;
                    self.white();
                    if self.peek() == Some(b']') {
                        self.at += 1;
                        return Ok(());
                    }
                    loop {
                        self.value()?;
                        self.white();
                        match self.peek() {
                            Some(b',') => self.at += 1,
                            Some(b']') => {
                                self.at += 1;
                                return Ok(());
                            }
                            _ => return Err(Problem::At("Expected ',' or ']' after array element")),
                        }
                    }
                }
                Some(b'"') => self.string(),
                Some(b't') => self.literal("true"),
                Some(b'f') => self.literal("false"),
                Some(b'n') => self.literal("null"),
                Some(b'-' | b'0'..=b'9') => self.number(),
                _ => Err(self.unexpected()),
            }
        }
    }
    let mut reader = Reader { bytes: text.as_bytes(), at: 0 };
    let problem = match reader.value() {
        Ok(()) => {
            reader.white();
            if reader.at == reader.bytes.len() {
                return None;
            }
            Problem::At("Unexpected non-whitespace character after JSON")
        }
        Err(problem) => problem,
    };
    // Positions count UTF-16 units, as JavaScript strings do.
    let units: Vec<u16> = text.encode_utf16().collect();
    let before = &text[..reader.at.min(text.len())];
    let at = before.encode_utf16().count();
    Some(match problem {
        Problem::End => "Unexpected end of JSON input".into(),
        Problem::At(what) => {
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().unwrap_or_default().encode_utf16().count() + 1;
            let what = if what.ends_with("JSON") { what.to_string() } else { format!("{what} in JSON") };
            format!("{what} at position {at} (line {line} column {column})")
        }
        Problem::Token => {
            let token = text[reader.at..].chars().next().unwrap_or_default();
            // V8 quotes the whole text when short, else ten units each side of the token.
            const CONTEXT: usize = 10;
            let slice = |from: usize, to: usize| String::from_utf16_lossy(&units[from..to]);
            let context = if units.len() < CONTEXT * 2 + 1 {
                format!("\"{}\"", slice(0, units.len()))
            } else {
                let from = at.saturating_sub(CONTEXT);
                let to = (at + CONTEXT).min(units.len());
                let prefix = if from == 0 { "" } else { "..." };
                let suffix = if to == units.len() { "" } else { "..." };
                format!("{prefix}\"{}\"{suffix}", slice(from, to))
            };
            format!("Unexpected token '{token}', {context} is not valid JSON")
        }
    })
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
    /// Where `import.meta` is used, now `%import_meta`.
    pub(crate) meta: Option<Span>,
    /// The string literals `import.meta.resolve` is called with.
    pub(crate) resolves: Vec<String>,
    /// For an `import(...)` whose specifier is a pattern (`\`./locales/${lang}.js\``,
    /// `"./locales/" + lang + ".js"`) starting with `./` or `../`: its literal parts, with
    /// anything between each two, by the import's position.
    pub(crate) patterns: HashMap<usize, Vec<String>>,
}

/// Rewrites `import(x)` into `%dyn:i(x)` (the loader makes each what its specifier
/// resolved to) and `import.meta` into `%import_meta`.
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

pub(crate) fn dynamic_imports(body: &mut [ast::ModuleItem]) -> Dynamic {
    use swc_ecma_visit::{VisitMut, VisitMutWith};
    struct Rewrite(Dynamic);
    impl VisitMut for Rewrite {
        fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
            expr.visit_mut_children_with(self);
            match expr {
                ast::Expr::Call(call) if matches!(call.callee, ast::Callee::Import(_)) => {
                    let specifier = call.args.first().and_then(|first| literal(&first.expr));
                    if specifier.is_none()
                        && let Some(parts) = call.args.first().and_then(|first| pattern(&first.expr))
                    {
                        self.0.patterns.insert(self.0.imports.len(), parts);
                    }
                    let name = format!("%dyn:{}", self.0.imports.len());
                    self.0.imports.push((specifier, call.span));
                    call.callee = ast::Callee::Expr(Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(name.into(), DUMMY_SP))));
                }
                ast::Expr::Call(call) => {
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
    let mut rewrite = Rewrite(Dynamic::default());
    for item in body {
        item.visit_mut_with(&mut rewrite);
    }
    rewrite.0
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

#[cfg(test)]
mod json_tests {
    use super::json_error;

    #[test]
    fn errors_read_as_v8_writes_them() {
        let cases = [
            ("{\"a\" 1}", "Expected ':' after property name in JSON at position 5 (line 1 column 6)"),
            ("[1 2]", "Expected ',' or ']' after array element in JSON at position 3 (line 1 column 4)"),
            ("tru", "Unexpected end of JSON input"),
            ("\"abc", "Unterminated string in JSON at position 4 (line 1 column 5)"),
            ("\"a\\qb\"", "Bad escaped character in JSON at position 3 (line 1 column 4)"),
            ("\"a\\u12g4\"", "Bad Unicode escape in JSON at position 6 (line 1 column 7)"),
            ("\"a\tb\"", "Bad control character in string literal in JSON at position 2 (line 1 column 3)"),
            ("01", "Unexpected number in JSON at position 1 (line 1 column 2)"),
            ("1.", "Unterminated fractional number in JSON at position 2 (line 1 column 3)"),
            ("-", "No number after minus sign in JSON at position 1 (line 1 column 2)"),
            ("{\"a\":1} x", "Unexpected non-whitespace character after JSON at position 8 (line 1 column 9)"),
            ("", "Unexpected end of JSON input"),
            ("  ", "Unexpected end of JSON input"),
            ("{\"a\":1", "Expected ',' or '}' after property value in JSON at position 6 (line 1 column 7)"),
            ("[1,]", "Unexpected token ']', \"[1,]\" is not valid JSON"),
            ("{\"x\":\n  @}", "Unexpected token '@', \"{\"x\":\n  @}\" is not valid JSON"),
            ("xxxxxabcdefghijklmnopqrstuvwxyz0123456789", "Unexpected token 'x', \"xxxxxabcde\"... is not valid JSON"),
        ];
        for (text, message) in cases {
            assert_eq!(json_error(text).as_deref(), Some(message), "{text:?}");
        }
        // Lone surrogates, `__proto__` and any number are JSON.
        assert_eq!(json_error("{\"s\": \"\\ud800\", \"__proto__\": [1e400, -0, {}]}"), None);
    }
}

