//! ES modules: export forms normalized after parsing, import specifiers resolved as
//! TypeScript resolves them, and a JavaScript file's `.d.ts` applied to it as type
//! evidence.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use swc_common::{DUMMY_SP, Span, SyntaxContext};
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
/// for `.cts`); without an extension, `a.ts`, `a.tsx`, `a.mts`, `a.js`, `a.mjs`, then
/// `a/index.ts` and `a/index.js`; failing those, `a.d.ts` (types only).
pub(crate) fn resolve(dir: &Path, specifier: &str) -> Option<Found> {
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
        for extension in [".ts", ".tsx", ".mts", ".js", ".mjs", ".cjs"] {
            candidates.push(target.with_file_name(format!("{file_name}{extension}")));
        }
        for index in ["index.ts", "index.tsx", "index.js", "index.mjs"] {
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
