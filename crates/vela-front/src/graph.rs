//! All files a program is made of, for `vela build`: those its modules name, whichever way they
//! are loaded, and those that say how they are found and what they mean (`package.json`,
//! `tsconfig.json`, declaration files, links). What a program only computes the name of cannot be
//! known: `Graph::problems` tells of the imports, and the caller names the rest.

use crate::commonjs::CommonJs;
use crate::files;
use crate::packages::Files;
use crate::{CompileError, LoaderConfig, Result, Source, modules, resolve_import, resolve_require};
use rustc_hash::FxHashSet as HashSet;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use swc_common::Span;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

pub struct Graph {
    /// Every file and folder that was there when it was looked for, by the path it was asked by.
    pub files: BTreeSet<PathBuf>,
    /// The modules among them, and whether each is a CommonJS one.
    pub modules: Vec<(PathBuf, bool)>,
    /// What the program asks for and is not there. It may do without.
    pub problems: Vec<Box<CompileError>>,
    /// Where code makes a WebAssembly module of bytes that it has: the file, line and column.
    pub wasm_made: Vec<(PathBuf, usize, usize)>,
}

/// The files of the program with main file `main`, and of `others` that it has as well: files, or
/// folders with all in them.
pub fn graph(main: &Path, others: &[PathBuf], loader: &LoaderConfig) -> Result<Graph> {
    let (walked, files) = files::seen(|| -> Result<_> {
        let mut walk = Walk { loader, files: Files::of(loader), known: HashSet::default(), left: Vec::new(), modules: Vec::new(), problems: Vec::new(), wasm_made: Vec::new() };
        // What says which Node it follows, its workspace's `package.json` too. One that is wrong is
        // told of when the program is compiled.
        let _ = crate::target::Target::resolve(main.parent().unwrap_or(Path::new("/")), &Default::default());
        walk.known.insert(main.to_owned());
        walk.module(main)?;
        for other in others {
            walk.whole(other);
        }
        while let Some(path) = walk.left.pop() {
            // It says so when it is loaded, if it is.
            if let Err(problem) = walk.module(&path) {
                walk.problems.push(problem);
            }
        }
        Ok((walk.modules, walk.problems, walk.wasm_made))
    });
    let (modules, problems, wasm_made) = walked?;
    Ok(Graph { files, modules, problems, wasm_made })
}

struct Walk<'a> {
    loader: &'a LoaderConfig,
    files: Files,
    known: HashSet<PathBuf>,
    /// Modules to look into.
    left: Vec<PathBuf>,
    modules: Vec<(PathBuf, bool)>,
    problems: Vec<Box<CompileError>>,
    wasm_made: Vec<(PathBuf, usize, usize)>,
}

/// Whether a file of this name is code that may ask for others.
fn is_code(path: &Path) -> bool {
    let code = ["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"];
    path.extension().is_none_or(|extension| code.iter().any(|known| extension == *known)) && !modules::is_declaration_file(path)
}

impl Walk<'_> {
    /// The program has the file at `path`.
    fn add(&mut self, path: PathBuf) {
        if files::is_file(&path) && self.known.insert(path.clone()) && is_code(&path) {
            self.left.push(path);
        }
    }

    /// The program has all of the file or folder at `path`.
    fn whole(&mut self, path: &Path) {
        if !files::is_dir(path) {
            return self.add(path.to_owned());
        }
        for (name, is_folder) in files::list(path).unwrap_or_default() {
            let path = path.join(name);
            if is_folder { self.whole(&path) } else { self.add(path) }
        }
    }

    fn module(&mut self, path: &Path) -> Result<()> {
        // One without an extension can be anything.
        let Ok(text) = files::read_to_string(path) else { return Ok(()) };
        if path.extension().is_none() && !text.starts_with("#!") && Source::parse(path, text.as_str().into(), None, true).is_err() {
            return Ok(());
        }
        let mut source = Source::parse(path, text.into(), None, true)?;
        self.modules.push((path.to_owned(), source.commonjs));
        // Its types say how it is compiled.
        if let Some(types) = modules::declaration_file(path) {
            files::is_file(types);
        }
        // Before what it asks for is read: what only left out code names is not followed.
        crate::constant::leave_out_by_options(&mut source, self.loader, &self.files);
        let folder = path.parent().unwrap_or(Path::new("/"));
        let requires = CommonJs::read(&source.body, &source.text, source.file.start, true).requires;
        let dynamic = modules::dynamic_imports(&mut source.body);
        for item in &source.body {
            let (from, with) = match item {
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => (&import.src, &import.with),
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(ast::NamedExport { src: Some(from), with, .. })) => (from, with),
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(export)) => (&export.src, &export.with),
                _ => continue,
            };
            let Some(specifier) = from.value.as_str() else { continue };
            let kind = with.as_ref().and_then(|with| with.as_import_with()).and_then(|with| with.get("type").and_then(|kind| kind.value.as_str().map(str::to_owned)));
            self.import(&source, path, specifier, kind.as_deref(), from.span);
        }
        for (specifier, span) in &dynamic.imports {
            let Some(specifier) = specifier else { continue };
            let text = specifier.strip_suffix(modules::TEXT);
            let json = dynamic.json.contains(specifier).then_some("json");
            self.import(&source, path, text.unwrap_or(specifier), text.map(|_| "text").or(json), *span);
        }
        for (at, parts) in &dynamic.patterns {
            for specifier in modules::pattern_files(folder, parts) {
                self.import(&source, path, &specifier, None, dynamic.imports[*at].1);
            }
        }
        for specifier in &dynamic.resolves {
            self.import(&source, path, specifier, None, dynamic.meta.unwrap_or_default());
        }
        for (specifier, span) in &requires {
            match resolve_require(self.loader, &self.files, specifier, &folder.display().to_string(), None, Some(&path.display().to_string())) {
                Ok(Some(found)) if found.starts_with("node:") => {}
                Ok(Some(found)) => self.add(found.into()),
                Ok(None) if self.loader.is_builtin(specifier) || self.loader.host_sources.contains_key(specifier) => {}
                Ok(None) => self.missing(&source, *span, specifier, None),
                Err(problem) => self.missing(&source, *span, specifier, Some(problem.message)),
            }
        }
        let mut named = Named::default();
        source.body.visit_with(&mut named);
        for span in &named.wasm {
            let at = source.map.lookup_char_pos(span.lo);
            self.wasm_made.push((path.to_owned(), at.line, at.col.0 + 1));
        }
        for parts in &named.required {
            for specifier in modules::pattern_files(folder, parts) {
                self.add(folder.join(specifier));
            }
        }
        for (written, whole) in named.found {
            let target = folder.join(written);
            // A folder is all in it, unless that would be the program's own.
            if files::is_file(&target) {
                self.add(target);
            } else if whole && files::is_dir(&target) && !path.starts_with(&target) {
                self.whole(&target);
            }
        }
        Ok(())
    }

    fn import(&mut self, source: &Source, path: &Path, specifier: &str, kind: Option<&str>, span: Span) {
        match resolve_import(self.loader, &self.files, specifier, &path.display().to_string(), Some(kind), None) {
            Ok(url) if url.starts_with("file:") => {
                let file = crate::hooked::key(&url).0;
                // Text is no code, whatever the file is called.
                if kind == Some("text") { self.known.insert(file); } else { self.add(file); }
            }
            Ok(_) => {}
            Err(problem) => self.missing(source, span, specifier, Some(problem.message)),
        }
    }

    fn missing(&mut self, source: &Source, span: Span, specifier: &str, why: Option<String>) {
        let mut problem = source.error(Some(span), why.unwrap_or_else(|| format!("Cannot find module '{specifier}'")));
        problem.help = Some("the executable is made without it: loading it there fails as it does here".into());
        self.problems.push(problem);
    }
}

/// The files that code names next to its own: `new URL("./x", import.meta.url)`,
/// `path.join(__dirname, "x")` and the like.
#[derive(Default)]
struct Named {
    /// Each, and whether it can be a folder.
    found: Vec<(String, bool)>,
    /// What `require(`./commands/${name}.js`)` can name (see [modules::pattern]).
    required: Vec<Vec<String>>,
    /// The calls that make a module of bytes: `new WebAssembly.Module`, `WebAssembly.compile`
    /// and `WebAssembly.instantiate`.
    wasm: Vec<Span>,
}

/// Whether `expr` is `WebAssembly.name` for one of `names`.
fn is_wasm(expr: &ast::Expr, names: &[&str]) -> bool {
    let ast::Expr::Member(member) = expr else { return false };
    matches!(&*member.obj, ast::Expr::Ident(object) if object.sym == "WebAssembly")
        && matches!(&member.prop, ast::MemberProp::Ident(prop) if names.iter().any(|name| prop.sym == **name))
}

/// `import.meta.name`, after [modules::dynamic_imports].
fn is_meta(expr: &ast::Expr, name: &str) -> bool {
    let ast::Expr::Member(member) = expr else { return false };
    matches!(&*member.obj, ast::Expr::Ident(object) if object.sym == "%import_meta") && matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == name)
}

/// The folder of the file, as either kind of module has it.
fn is_folder(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Ident(name) if name.sym == "__dirname") || is_meta(expr, "dirname")
}

impl Named {
    /// `rest` is what follows the folder's name: only what is below it is taken.
    fn below(&mut self, rest: &str) {
        let written = rest.trim_start_matches('/');
        if !written.is_empty() {
            self.found.push((written.to_owned(), !written.starts_with('.') || written.starts_with("./") && written.len() > 2));
        }
    }
}

impl Visit for Named {
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        if is_wasm(&new.callee, &["Module"]) {
            self.wasm.push(new.span);
        }
        if let ast::Expr::Ident(class) = &*new.callee
            && class.sym == "URL"
            && let Some([written, base]) = new.args.as_deref()
            && is_meta(&base.expr, "url")
            && let Some(written) = modules::literal(&written.expr)
            && modules::is_relative(&written)
        {
            let end = written.find(['?', '#']).unwrap_or(written.len());
            self.found.push((written[..end].to_owned(), !written.starts_with("..") && !written[..end].trim_matches(['.', '/']).is_empty()));
        }
        new.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &call.callee
            && is_wasm(callee, &["compile", "instantiate", "compileStreaming", "instantiateStreaming"])
        {
            self.wasm.push(call.span);
        }
        // `path.join(__dirname, "a", "b")` or `resolve(...)`.
        if let ast::Callee::Expr(callee) = &call.callee
            && let Some(name) = match &**callee {
                ast::Expr::Ident(name) => Some(&name.sym),
                ast::Expr::Member(ast::MemberExpr { prop: ast::MemberProp::Ident(name), .. }) => Some(&name.sym),
                _ => None,
            }
            && (name == "join" || name == "resolve")
            && let [first, rest @ ..] = &call.args[..]
            && is_folder(&first.expr)
            && let Some(parts) = rest.iter().map(|part| modules::literal(&part.expr)).collect::<Option<Vec<_>>>()
        {
            self.below(&parts.join("/"));
        }
        if let ast::Callee::Expr(callee) = &call.callee
            && matches!(&**callee, ast::Expr::Ident(name) if name.sym == "require")
            && let [asked] = &call.args[..]
            && let Some(parts) = modules::pattern(&asked.expr)
        {
            self.required.push(parts);
        }
        call.visit_children_with(self);
    }

    fn visit_bin_expr(&mut self, sum: &ast::BinExpr) {
        if sum.op == ast::BinaryOp::Add
            && is_folder(&sum.left)
            && let Some(rest) = modules::literal(&sum.right)
        {
            self.below(&rest);
        }
        sum.visit_children_with(self);
    }

    fn visit_tpl(&mut self, template: &ast::Tpl) {
        if let ([folder], [start, rest]) = (&template.exprs[..], &template.quasis[..])
            && start.raw.is_empty()
            && is_folder(folder)
            && let Some(rest) = rest.cooked.as_ref().and_then(|rest| rest.as_str())
        {
            self.below(rest);
        }
        template.visit_children_with(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a build warns of a module that is made of bytes.
    #[test]
    fn the_places_that_make_a_module_of_bytes_are_found() {
        let main = std::env::temp_dir().join(format!("vela-graph-wasm-{}.cjs", std::process::id()));
        std::fs::write(&main, "WebAssembly.compile(x);\n  new WebAssembly.Module(x);\nWebAssembly.validate(x); other.compile(x);\n").unwrap();
        let found = graph(&main, &[], &LoaderConfig::default()).unwrap().wasm_made;
        let _ = std::fs::remove_file(&main);
        assert_eq!(found.iter().map(|&(_, line, column)| (line, column)).collect::<Vec<_>>(), [(1, 1), (2, 3)]);
    }
}
