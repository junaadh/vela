//! The declarations of Vela's own modules (`.vela/types/vela.d.ts`), cut from their sources so that
//! there is no second copy to keep. Part of build.rs.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use swc_common::{BytePos, FileName, SourceMap, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::{Syntax, TsSyntax, parse_file_as_module};
use swc_ecma_visit::{Visit, VisitWith};

/// The modules, each with what it is for where not every export is: what those reach is public too.
const MODULES: [(&str, &[&str]); 3] = [("vela:build", &["defineBuild", "defineWorkspace"]), ("vela:ffi", &[]), ("vela:sea", &[])];

/// A declaration as it is written here, and the names its types say.
struct Declared {
    at: usize,
    comment: String,
    text: String,
    exported: bool,
    names: BTreeSet<String>,
    class: bool,
}

#[derive(Default)]
struct Module {
    declared: HashMap<String, Vec<Declared>>,
    /// By the local name: from which module, by which name.
    imported: HashMap<String, (String, String)>,
    exports: Vec<String>,
    /// The names of `const exported = { ... }`, the default export.
    object: Vec<String>,
}

#[derive(Default)]
struct Names(BTreeSet<String>);

impl Visit for Names {
    fn visit_ts_entity_name(&mut self, name: &ast::TsEntityName) {
        match name {
            ast::TsEntityName::Ident(name) => {
                self.0.insert(name.sym.to_string());
            }
            ast::TsEntityName::TsQualifiedName(name) => self.visit_ts_entity_name(&name.left),
        }
    }

    fn visit_ts_expr_with_type_args(&mut self, of: &ast::TsExprWithTypeArgs) {
        if let ast::Expr::Ident(name) = &*of.expr {
            self.0.insert(name.sym.to_string());
        }
        of.visit_children_with(self);
    }

    /// `readonly [pointee]: Name`.
    fn visit_ts_property_signature(&mut self, property: &ast::TsPropertySignature) {
        if let (true, ast::Expr::Ident(name)) = (property.computed, &*property.key) {
            self.0.insert(name.sym.to_string());
        }
        property.visit_children_with(self);
    }
}

struct File<'a> {
    text: &'a str,
    start: BytePos,
    /// Where what was last read ends.
    end: usize,
}

impl File<'_> {
    fn at(&self, at: BytePos) -> usize {
        (at.0 - self.start.0) as usize
    }

    fn written(&self, span: Span) -> &str {
        &self.text[self.at(span.lo)..self.at(span.hi)]
    }

    /// The comment right before `at`.
    fn comment(&self, at: usize) -> String {
        let before = self.text[self.end..at].trim_end();
        if before.ends_with("*/") {
            return before.rfind("/*").map_or_else(String::new, |from| format!("{}\n", &before[from..]));
        }
        let lines: Vec<_> = before.lines().rev().take_while(|line| line.trim_start().starts_with("//")).collect();
        lines.iter().rev().map(|line| format!("{}\n", line.trim_start())).collect()
    }

    fn item(&mut self, module: &mut Module, item: &ast::ModuleItem) {
        let span = item.span();
        let start = self.at(span.lo);
        let comment = self.comment(start);
        match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => {
                let from = import.src.value.to_string_lossy().into_owned();
                for specifier in &import.specifiers {
                    let ast::ImportSpecifier::Named(named) = specifier else { continue };
                    let local = named.local.sym.to_string();
                    let name = match &named.imported {
                        Some(ast::ModuleExportName::Ident(name)) => name.sym.to_string(),
                        _ => local.clone(),
                    };
                    module.imported.insert(local, (from.clone(), name));
                }
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                self.declaration(module, &export.decl, true, start, &comment);
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(export)) if export.src.is_none() => {
                for specifier in &export.specifiers {
                    if let ast::ExportSpecifier::Named(named) = specifier
                        && named.exported.is_none()
                        && let ast::ModuleExportName::Ident(name) = &named.orig
                    {
                        module.exports.push(name.sym.to_string());
                    }
                }
            }
            ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => self.declaration(module, decl, false, start, &comment),
            _ => {}
        }
        self.end = self.at(span.hi);
    }

    fn declaration(&mut self, module: &mut Module, decl: &ast::Decl, exported: bool, at: usize, comment: &str) {
        let mut names = Names::default();
        let mut class = false;
        let (name, text) = match decl {
            ast::Decl::TsTypeAlias(alias) => {
                alias.visit_with(&mut names);
                (alias.id.sym.to_string(), self.written(alias.span).to_owned())
            }
            ast::Decl::TsInterface(interface) => {
                interface.visit_with(&mut names);
                (interface.id.sym.to_string(), self.written(interface.span).to_owned())
            }
            ast::Decl::Fn(declared) => {
                let function = &declared.function;
                function.params.visit_with(&mut names);
                function.return_type.visit_with(&mut names);
                function.type_params.visit_with(&mut names);
                let end = function.body.as_ref().map_or(function.span.hi, |body| body.span.lo);
                let text = self.text[at..self.at(end)].trim_end().trim_end_matches(';');
                // What has overloads is them, and not the one with the body.
                let name = declared.ident.sym.to_string();
                if function.body.is_some() && module.declared.contains_key(&name) {
                    return;
                }
                (name, format!("{text};"))
            }
            ast::Decl::Class(declared) => {
                class = true;
                (declared.ident.sym.to_string(), String::new())
            }
            ast::Decl::Var(var) => {
                for declarator in &var.decls {
                    match (&declarator.name, declarator.init.as_deref()) {
                        (ast::Pat::Ident(name), _) if name.type_ann.is_some() => {
                            let of = name.type_ann.as_deref().unwrap();
                            of.visit_with(&mut names);
                            let text = format!("const {};", &self.text[self.at(name.id.span.lo)..self.at(of.span.hi)]);
                            let names = std::mem::take(&mut names.0);
                            let declared = Declared { at, comment: comment.to_owned(), text, exported, names, class };
                            module.declared.entry(name.sym.to_string()).or_default().push(declared);
                        }
                        (ast::Pat::Ident(name), Some(ast::Expr::Object(object))) if &*name.sym == "exported" => {
                            for property in &object.props {
                                if let ast::PropOrSpread::Prop(property) = property
                                    && let ast::Prop::Shorthand(name) = &**property
                                {
                                    module.object.push(name.sym.to_string());
                                }
                            }
                        }
                        _ => {}
                    }
                }
                return;
            }
            _ => return,
        };
        let text = text.strip_prefix("export ").unwrap_or(&text);
        let text = text.strip_prefix("declare ").unwrap_or(text);
        let declared = Declared { at, comment: comment.to_owned(), text: text.to_owned(), exported, names: names.0, class };
        module.declared.entry(name).or_default().push(declared);
    }
}

struct Sources {
    root: PathBuf,
    map: SourceMap,
    read: HashMap<String, Module>,
}

impl Sources {
    fn module(&mut self, name: &str) -> &Module {
        if !self.read.contains_key(name) {
            let module = self.parse(name);
            self.read.insert(name.to_owned(), module);
        }
        &self.read[name]
    }

    fn parse(&self, name: &str) -> Module {
        // Vela's host functions are declared in one file of typings, the others are their own.
        let (path, within) = if name.starts_with("vela:node/") {
            (self.root.join("typings/vela.d.ts"), Some(name))
        } else if let Some(own) = name.strip_prefix("vela:") {
            (self.root.join(format!("own/{own}.ts")), None)
        } else if let Some(node) = name.strip_prefix("node:") {
            (self.root.join(format!("lib/{node}.ts")), None)
        } else {
            panic!("the types of Vela's modules: no source for {name}");
        };
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let file = self.map.new_source_file(FileName::Real(path.clone()).into(), text.clone());
        let syntax = Syntax::Typescript(TsSyntax { dts: within.is_some(), ..Default::default() });
        let parsed = parse_file_as_module(&file, syntax, ast::EsVersion::latest(), None, &mut Vec::new())
            .unwrap_or_else(|error| panic!("{}: {}", path.display(), error.kind().msg()));
        let mut module = Module::default();
        let mut source = File { text: &text, start: file.start_pos, end: 0 };
        let items = match within {
            None => &parsed.body,
            Some(wanted) => parsed
                .body
                .iter()
                .find_map(|item| match item {
                    ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::TsModule(declared))) => {
                        let ast::TsModuleName::Str(of) = &declared.id else { return None };
                        let Some(ast::TsNamespaceBody::TsModuleBlock(block)) = &declared.body else { return None };
                        (of.value.to_string_lossy() == wanted).then(|| {
                            source.end = source.at(block.span.lo) + 1;
                            &block.body
                        })
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{} does not declare {wanted}", path.display())),
        };
        for item in items {
            source.item(&mut module, item);
        }
        module
    }
}

/// The text of the declarations of all the modules, from the sources in the crate at `root`.
pub fn declarations(root: &Path) -> String {
    let mut sources = Sources { root: root.to_owned(), map: SourceMap::default(), read: HashMap::new() };
    let mut out = String::from("// Vela's own modules, written by `vela build`: see docs/build.md.\n");
    let mut globals = BTreeSet::new();
    for (name, roots) in MODULES {
        let module = sources.module(name);
        let roots: Vec<String> =
            if roots.is_empty() { module.exports.iter().cloned().chain(exported(module)).collect() } else { roots.iter().map(|&name| name.to_owned()).collect() };
        let default = module.object.clone();
        let mut wanted: Vec<(String, String)> = roots.into_iter().map(|root| (name.to_owned(), root)).collect();
        let mut seen = BTreeSet::new();
        // By module and place, so that they stand as in their sources.
        let mut found = BTreeMap::new();
        let mut given = BTreeSet::new();
        while let Some((mut from, mut local)) = wanted.pop() {
            while let Some((source, imported)) = sources.module(&from).imported.get(&local).cloned() {
                (from, local) = (source, imported);
                // Through a module that only passes it on.
                sources.module(&from);
            }
            if !seen.insert((from.clone(), local.clone())) {
                continue;
            }
            // A name that is nowhere is TypeScript's own, or a type parameter.
            let Some(declarations) = sources.module(&from).declared.get(&local) else { continue };
            for (nth, declared) in declarations.iter().enumerate() {
                if declared.class {
                    globals.insert(local.clone());
                    continue;
                }
                given.insert(local.clone());
                let export = if declared.exported || default.contains(&local) { "export " } else { "" };
                let text = format!("{}{export}{}", declared.comment, declared.text);
                found.insert((from != name, from.clone(), declared.at, nth), text);
                wanted.extend(declared.names.iter().map(|name| (from.clone(), name.clone())));
            }
        }
        out.push_str(&format!("\ndeclare module '{name}' {{\n"));
        let mut text: Vec<String> = found.into_values().collect();
        if !default.is_empty() && default.iter().all(|name| given.contains(name)) {
            let fields: Vec<_> = default.iter().map(|name| format!("readonly {name}: typeof {name};")).collect();
            text.push(format!("const exported: {{ {} }};\nexport default exported;", fields.join(" ")));
        }
        // Without it, all that is declared would be exported.
        text.push("export {};".into());
        for line in text.join("\n").lines() {
            if !line.is_empty() {
                out.push_str("  ");
                out.push_str(line);
            }
            out.push('\n');
        }
        out.push_str("}\n");
    }
    // A class of the web's that a signature names: merged with the one there is, if any.
    for name in globals {
        out.push_str(&format!("\ninterface {name} {{}}\n"));
    }
    out
}

/// What `module` exports where it declares it.
fn exported(module: &Module) -> impl Iterator<Item = String> + '_ {
    module.declared.iter().filter(|(_, declared)| declared.iter().any(|declared| declared.exported)).map(|(name, _)| name.clone())
}
