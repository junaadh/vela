//! `new Function` with a text that is known while the program is built: the function is compiled
//! with the program. What runs is the call as written, unless its callee is the global
//! `Function` then, and what it reads of a `const` is the text that was read when it was built: a
//! function made from these texts is what that gives, and it is here already.

use crate::constant::{self, Constant};
use crate::packages::LoaderConfig;
use crate::{Builder, Compiler, ExprValue, Result, Source, Sources, Unit, desugar, modules};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::path::Path;
use swc_common::Span;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};
use vela_ir::{Op, Reg, Type};

/// The number of the `Function` text that the function called `name` is of, whatever the module.
pub(crate) fn number(name: &str) -> Option<usize> {
    name.split_once(":%fn")?.1.split_once(':')?.0.parse().ok()
}

/// The calls of a module that are compiled ahead.
#[derive(Default)]
pub(crate) struct Made {
    /// The module's id, which the names of the functions begin with.
    pub(crate) unit: String,
    /// The function each call makes, by where the call starts and ends.
    sites: HashMap<(u32, u32), Site>,
}

/// A call that a function is compiled ahead for.
#[derive(Clone)]
pub(crate) struct Site {
    /// The number of the function's texts in the module.
    number: u32,
    /// The arguments that are not written as one string, by their places: what each has to be.
    checks: Vec<(usize, String)>,
}

/// What the names of the functions of text number `number` in module `unit` begin with.
pub(crate) fn id(unit: &str, number: u32) -> String {
    format!("{unit}:%fn{number}")
}

impl Made {
    fn site(&self, span: Span) -> Option<Site> {
        self.sites.get(&(span.lo.0, span.hi.0)).cloned()
    }
}

/// A call of what may be `Function`.
struct Call {
    span: Span,
    /// Its arguments, when all are texts that are known.
    texts: Option<Vec<String>>,
    /// See [Site::checks].
    checks: Vec<(usize, String)>,
}

/// The calls of `Function`, `globalThis.Function` and names that are declared as one of them.
fn calls(body: &[ast::ModuleItem]) -> Vec<Call> {
    let mut aliases = Aliases::default();
    body.iter().for_each(|item| item.visit_with(&mut aliases));
    let mut declared = Declared::default();
    body.iter().for_each(|item| item.visit_with(&mut declared));
    let mut found = Calls { aliases: aliases.0, declared: declared.0, consts: HashMap::default(), calls: Vec::new() };
    let statements = body.iter().filter_map(|item| match item {
        ast::ModuleItem::Stmt(statement) => Some(statement),
        ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
            found.declare(&export.decl);
            None
        }
        ast::ModuleItem::ModuleDecl(_) => None,
    });
    let statements: Vec<_> = statements.collect();
    statements.iter().for_each(|statement| found.declare_of(statement));
    body.iter().for_each(|item| item.visit_with(&mut found));
    found.calls
}

/// How many times each name is declared, or assigned by a pattern.
#[derive(Default)]
struct Declared(HashMap<String, u32>);

impl Declared {
    fn add(&mut self, name: &ast::Ident) {
        *self.0.entry(name.sym.to_string()).or_default() += 1;
    }
}

impl Visit for Declared {
    fn visit_binding_ident(&mut self, name: &ast::BindingIdent) {
        self.add(&name.id);
    }

    fn visit_fn_decl(&mut self, function: &ast::FnDecl) {
        self.add(&function.ident);
        function.visit_children_with(self);
    }

    fn visit_fn_expr(&mut self, function: &ast::FnExpr) {
        function.ident.iter().for_each(|name| self.add(name));
        function.visit_children_with(self);
    }

    fn visit_class_decl(&mut self, class: &ast::ClassDecl) {
        self.add(&class.ident);
        class.visit_children_with(self);
    }

    fn visit_class_expr(&mut self, class: &ast::ClassExpr) {
        class.ident.iter().for_each(|name| self.add(name));
        class.visit_children_with(self);
    }

    fn visit_import_specifier(&mut self, specifier: &ast::ImportSpecifier) {
        self.add(match specifier {
            ast::ImportSpecifier::Named(named) => &named.local,
            ast::ImportSpecifier::Default(default) => &default.local,
            ast::ImportSpecifier::Namespace(namespace) => &namespace.local,
        });
    }
}

fn is_function(expression: &ast::Expr, aliases: &HashSet<String>) -> bool {
    match unwrapped(expression) {
        ast::Expr::Ident(name) => &*name.sym == "Function" || aliases.contains(&*name.sym),
        ast::Expr::Member(member) => {
            matches!(unwrapped(&member.obj), ast::Expr::Ident(object) if &*object.sym == "globalThis")
                && matches!(&member.prop, ast::MemberProp::Ident(property) if &*property.sym == "Function")
        }
        _ => false,
    }
}

fn unwrapped(mut expression: &ast::Expr) -> &ast::Expr {
    loop {
        expression = match expression {
            ast::Expr::Paren(inner) => &inner.expr,
            ast::Expr::TsAs(inner) => &inner.expr,
            ast::Expr::TsNonNull(inner) => &inner.expr,
            ast::Expr::TsSatisfies(inner) => &inner.expr,
            ast::Expr::TsConstAssertion(inner) => &inner.expr,
            ast::Expr::TsTypeAssertion(inner) => &inner.expr,
            _ => return expression,
        };
    }
}

#[derive(Default)]
struct Aliases(HashSet<String>);

impl Visit for Aliases {
    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        if let (ast::Pat::Ident(name), Some(value)) = (&declarator.name, &declarator.init)
            && is_function(value, &self.0)
        {
            self.0.insert(name.sym.to_string());
        }
        declarator.visit_children_with(self);
    }
}

struct Calls {
    aliases: HashSet<String>,
    /// How many times each name is declared in the module.
    declared: HashMap<String, u32>,
    /// The `const`s in scope that are declared once and whose texts are known.
    consts: HashMap<String, String>,
    calls: Vec<Call>,
}

impl Calls {
    fn declare_of(&mut self, statement: &ast::Stmt) {
        if let ast::Stmt::Decl(declaration) = statement {
            self.declare(declaration);
        }
    }

    fn declare(&mut self, declaration: &ast::Decl) {
        let ast::Decl::Var(declaration) = declaration else { return };
        if declaration.kind != ast::VarDeclKind::Const {
            return;
        }
        for declarator in &declaration.decls {
            if let (ast::Pat::Ident(name), Some(value)) = (&declarator.name, &declarator.init)
                && self.declared.get(&*name.sym) == Some(&1)
                && let Some(value) = text(value, &self.consts)
            {
                self.consts.insert(name.sym.to_string(), value);
            }
        }
    }

    /// Visits what is in `block`, with the `const`s of its `statements`.
    fn scope<B: VisitWith<Self>>(&mut self, statements: &[ast::Stmt], block: &B) {
        let outside = self.consts.clone();
        statements.iter().for_each(|statement| self.declare_of(statement));
        block.visit_children_with(self);
        self.consts = outside;
    }

    fn found(&mut self, span: Span, arguments: &[ast::ExprOrSpread]) {
        let texts: Option<Vec<String>> =
            arguments.iter().map(|argument| argument.spread.is_none().then(|| text(&argument.expr, &self.consts)).flatten()).collect();
        let mut checks = Vec::new();
        for (at, (argument, text)) in arguments.iter().zip(texts.iter().flatten()).enumerate() {
            if !matches!(unwrapped(&argument.expr), ast::Expr::Lit(ast::Lit::Str(_))) {
                checks.push((at, text.clone()));
            }
        }
        self.calls.push(Call { span, texts, checks });
    }
}

impl Visit for Calls {
    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.scope(&block.stmts, block);
    }

    fn visit_function_body(&mut self, body: &ast::FunctionBody) {
        self.scope(&body.stmts, body);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &call.callee
            && is_function(callee, &self.aliases)
        {
            self.found(call.span, &call.args);
        }
        call.visit_children_with(self);
    }

    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        if is_function(&new.callee, &self.aliases) {
            self.found(new.span, new.args.as_deref().unwrap_or_default());
        }
        new.visit_children_with(self);
    }
}

/// The text `expression` is, when it is written out, with the `const`s whose texts are `consts`.
fn text(expression: &ast::Expr, consts: &HashMap<String, String>) -> Option<String> {
    match unwrapped(expression) {
        ast::Expr::Lit(ast::Lit::Str(text)) => text.value.as_str().map(str::to_owned),
        ast::Expr::Ident(name) => consts.get(&*name.sym).cloned(),
        ast::Expr::Tpl(template) => {
            let mut whole = String::new();
            for (at, part) in template.quasis.iter().enumerate() {
                whole.push_str(part.cooked.as_ref()?.as_str()?);
                if let Some(expression) = template.exprs.get(at) {
                    whole.push_str(&text(expression, consts)?);
                }
            }
            Some(whole)
        }
        ast::Expr::Bin(binary) if binary.op == ast::BinaryOp::Add => match (text(&binary.left, consts), text(&binary.right, consts)) {
            (Some(left), Some(right)) => Some(left + &right),
            _ => written(expression),
        },
        other => written(other),
    }
}

/// The string an operator over written values is.
fn written(expression: &ast::Expr) -> Option<String> {
    match constant::of_operator(expression)? {
        Constant::String(units) => String::from_utf16(&units).ok(),
        _ => None,
    }
}

/// The code a call with `texts` makes, parsed as the run does it. `None`: it is left to the run.
fn parse(sources: &mut Sources, texts: &[String]) -> Option<Source> {
    let (body, params) = match texts.split_last() {
        Some((body, params)) => (body.as_str(), params.join(",")),
        None => ("", String::new()),
    };
    let (code, body_at) = crate::lint::repl::function_text("function", &params, body);
    // A template's strings belong to the text of one run, and a comment can name the code.
    if code.contains('`') || code.contains("sourceURL") || code.contains("sourceMappingURL") {
        return None;
    }
    let shape = crate::Shape::Script(desugar::Script { lexical: false });
    let path = Path::new("anonymous.js");
    let parsed = sources.parse_as(shape, path, code.into(), None, true).and_then(|mut source| {
        crate::lint::repl::check_function(&source, body_at)?;
        source.eval = true;
        source.wants_prelude = true;
        Ok(source)
    });
    match parsed {
        // `import()` starts from the file that makes the function, which the run knows.
        Ok(source) => (!source.imports).then_some(source),
        // The text is wrong: a `SyntaxError` when the call runs.
        Err(error) if error.thrown.as_ref().is_none_or(|thrown| thrown.code.is_none() && !thrown.type_error) => {
            let message = match &error.thrown {
                Some(thrown) => &thrown.message,
                None => error.message.strip_prefix("SyntaxError: ").unwrap_or(&error.message),
            };
            let code = format!("throw new SyntaxError({});", modules::quote(message));
            let mut source = sources.parse_as(shape, path, code.into(), None, true).ok()?;
            source.eval = true;
            source.wants_prelude = true;
            Some(source)
        }
        Err(_) => None,
    }
}

impl Compiler<'_> {
    /// Finds the calls of the module `source`, number `unit`, that are compiled ahead: what
    /// their functions are compiled from.
    pub(crate) fn made_ahead(&mut self, source: &mut Source, unit: &str) -> Vec<Unit> {
        if !self.loader.functions_ahead || source.synthetic || source.host || source.eval || source.evaluated || source.json {
            return Vec::new();
        }
        let mut units = Vec::new();
        for call in calls(&source.body) {
            let Some(texts) = call.texts else { continue };
            let Some(code) = parse(&mut self.sources, &texts) else { continue };
            let number = units.len() as u32;
            source.made.sites.insert((call.span.lo.0, call.span.hi.0), Site { number, checks: call.checks });
            units.push(Unit { id: id(unit, number), source: code, ..Unit::default() });
        }
        if !units.is_empty() {
            source.made.unit = unit.to_owned();
            // A function of this module cannot be compiled from its text alone.
            source.rewritten = true;
            // Nor is any of them kept apart from these, so none is left for later.
            self.wait = false;
        }
        units
    }
}

impl Compiler<'_> {
    /// Says of each function of the texts of `unit`, among those from `first` on, where the call
    /// that makes it is.
    pub(crate) fn place_made(&mut self, unit: &Unit, first: usize) {
        for made in &unit.made {
            let init = format!("{}:@init", made.id);
            let functions = &self.module.functions[first..];
            let site = functions.iter().find_map(|function| {
                let instructions = function.blocks.iter().flat_map(|block| &block.instructions);
                let mut sites = instructions.filter(|made| matches!(&made.op, Op::Closure { function, .. } if *function == init));
                sites.next().map(|site| (function, site.loc))
            });
            let (caller, place) = match site {
                Some((function, place)) => {
                    // Its name without that of its class or object, as for `eval` code.
                    let name = function.display.rsplit('.').next().unwrap_or_default();
                    (if matches!(name, "" | "<module>") { "<anonymous>".to_owned() } else { name.to_owned() }, place)
                }
                // Its caller waits to be compiled.
                None => ("<anonymous>".to_owned(), vela_ir::Loc::default()),
            };
            // Code that is kept names its file as [crate::apart] does.
            let file = match unit.id.as_str() {
                crate::apart::OWN => crate::apart::OWN.to_owned(),
                // A `require`d file's frames name its path.
                _ if unit.source.wrapper => unit.source.name.clone(),
                _ => unit.source.file_shown(),
            };
            let origin = origin(&caller, &file, place);
            let prefix = format!("{}:", made.id);
            for function in &mut self.module.functions[first..] {
                if function.name.starts_with(&prefix) {
                    function.file.clone_from(&origin);
                }
            }
        }
    }
}

/// A call of `Function` in a program, whose texts are written out or not.
pub struct Place {
    /// Its line, from 1.
    pub line: usize,
    /// Its column, from 1.
    pub column: usize,
    /// Whether its function is compiled ahead, and no code it has is left to the run.
    pub compiled: bool,
}

/// The calls of `Function` in the file at `path`. One whose texts are not known or need the run is
/// not compiled ahead, nor one whose text calls `Function` again, nor any of a CommonJS file with
/// `import()`, whose code is not kept.
pub fn places(loader: &LoaderConfig, path: &Path, is_commonjs: bool) -> Vec<Place> {
    let Ok(text) = crate::files::read_to_string(path) else { return Vec::new() };
    let mut sources = Sources::default();
    sources.files = crate::packages::Files::of(loader);
    let Ok(mut source) = sources.parse(path, text.into(), None, true) else { return Vec::new() };
    crate::constant::leave_out_by_options(&mut source, loader, &sources.files);
    calls(&source.body)
        .into_iter()
        .filter_map(|call| {
            let code = call.texts.as_ref().filter(|_| !(is_commonjs && source.imports)).and_then(|texts| parse(&mut sources, texts));
            let compiled = code.is_some_and(|code| calls(&code.body).is_empty());
            let at = source.locate(call.span)?;
            Some(Place { line: at.line as usize, column: at.column as usize, compiled })
        })
        .collect()
}

impl<'a> Builder<'a> {
    /// What was compiled ahead for the call at `span`.
    pub(crate) fn made_site(&self, span: Span) -> Option<Site> {
        self.context.source.made.site(span)
    }

    /// The call of `callee` for which `site` was compiled, with `this`, or as `new` with none:
    /// the function compiled ahead when `callee` is `Function` and the arguments are the texts
    /// it was compiled from, and the call as written when not.
    pub(crate) fn made_call(
        &mut self,
        site: Site,
        at: Span,
        callee: Reg,
        this: Option<Reg>,
        args: &[ast::ExprOrSpread],
    ) -> Result<ExprValue> {
        // Each block after a branch is given what is read before it.
        for reg in [Some(callee), this].into_iter().flatten() {
            if !self.live.iter().any(|&(live, _)| live == reg) {
                self.live.push((reg, Type::Value));
            }
        }
        // The arguments are read as written, whichever way the call goes.
        let mut regs = Vec::with_capacity(args.len());
        for argument in args {
            let ExprValue { reg, ty } = self.expr(&argument.expr)?;
            if !self.live.iter().any(|&(live, _)| live == reg) {
                self.live.push((reg, ty));
            }
            regs.push(reg);
        }
        let args = regs;
        let made = format!("{}:@init", id(&self.context.source.made.unit, site.number));
        let (no, join) = (self.block(), self.block());
        let intrinsic = self.read_hidden("%function_constructor");
        let mut same = self.emit(Op::StrictEq(callee, intrinsic));
        let start = self.live.clone();
        let pass: Vec<Reg> = start.iter().map(|&(reg, _)| reg).collect();
        let mut checks = site.checks.iter();
        loop {
            let next = self.block();
            self.seal(vela_ir::Terminator::Branch {
                condition: same,
                on_true: vela_ir::Target { block: next, args: pass.clone() },
                on_false: vela_ir::Target { block: no, args: pass.clone() },
            });
            self.open_with(next, start.clone());
            self.live = start.clone();
            let Some((at, text)) = checks.next() else { break };
            let wanted = self.emit(Op::ConstString(text.encode_utf16().collect()));
            same = self.emit(Op::StrictEq(args[*at], wanted));
        }
        self.loc = self.context.source.locate(at).unwrap_or(self.loc);
        let init = self.emit(Op::Closure { function: made, captures: Vec::new() });
        let value = self.value(Op::CallValue { callee: init, args: Vec::new() }, Type::Value);
        let first = self.arm_end(start.len(), value, join);
        self.open_with(no, start.clone());
        self.live = start.clone();
        let value = match this {
            Some(this) => self.value(Op::CallThis { callee, this, args }, Type::Value),
            None => {
                let prototype = self.emit(Op::NewPrototype(callee));
                let object = self.emit(Op::NewInstance(callee, prototype));
                let result = self.emit(Op::CallThis { callee, this: object, args });
                self.value(Op::ConstructResult(result, object), Type::Value)
            }
        };
        let second = self.arm_end(start.len(), value, join);
        Ok(self.join(join, &[first, second]))
    }
}

/// What a compiled function made ahead is said to be from: what `eval` code is, made by
/// `caller` at `place` of `file`.
pub(crate) fn origin(caller: &str, file: &str, place: vela_ir::Loc) -> String {
    format!("eval at {caller} ({file}:{}:{}), <anonymous>", place.line, place.column)
}
