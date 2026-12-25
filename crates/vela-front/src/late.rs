//! Functions compiled when they are first called.
//!
//! Most of a large file's functions never run. For a file loaded at runtime, lowering
//! leaves a nested function as a stub, a [Function] without blocks, and keeps here what
//! compiling it needs. The VM asks for the rest when the stub is called
//! ([FunctionSource]). Only that function's text is parsed then, where it stands in the
//! file, so the file's syntax tree goes once the file is lowered.
//!
//! A file's errors still come when it loads: a function lowering might reject is never
//! left for later, nor is one around it (see [Risks]).

use crate::names::NameId;
use crate::{
    Binding, Callee, Context, Inherited, Meta, Options, Result, Source, Visible, apart, ast,
    compile_function,
};
use rustc_hash::FxHashSet;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use swc_common::{BytePos, Span};
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};
use vela_ir::{Function, FunctionSource};

use crate::names::Names;

/// How a function is written, which is what must be around its text to parse it alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// `function () {}`.
    Function,
    Arrow,
    /// A method or accessor of an object literal.
    Property,
    /// A method or accessor of a class.
    Member,
}

/// A function of the module's own tree.
#[derive(Clone, Copy)]
pub(crate) enum Node<'t> {
    Function(&'t ast::Function, Form),
    Arrow(&'t ast::ArrowExpr),
}

impl Node<'_> {
    fn address(self) -> usize {
        match self {
            Node::Function(node, _) => std::ptr::from_ref(node).addr(),
            Node::Arrow(node) => std::ptr::from_ref(node).addr(),
        }
    }

    fn span(self) -> Span {
        match self {
            Node::Function(node, _) => node.span,
            Node::Arrow(node) => node.span,
        }
    }
}

impl<'t> From<&'t ast::Function> for Node<'t> {
    fn from(node: &'t ast::Function) -> Self {
        Node::Function(node, Form::Function)
    }
}

impl<'t> From<&'t ast::ArrowExpr> for Node<'t> {
    fn from(node: &'t ast::ArrowExpr) -> Self {
        Node::Arrow(node)
    }
}

/// Where a function is in a tree that is in memory.
#[derive(Clone, Copy)]
enum InTree {
    Function(NonNull<ast::Function>),
    Arrow(NonNull<ast::ArrowExpr>),
}

/// Where a function is in its file's text, and what is known of it from around there.
struct InText {
    span: Span,
    form: Form,
    /// The types JSDoc before the function gives its parameters, by their place.
    types: Box<[(usize, ast::TsKeywordTypeKind)]>,
}

impl InText {
    fn of(node: Node<'_>) -> Self {
        let (form, params): (_, Vec<&ast::Pat>) = match node {
            Node::Function(function, form) => (form, function.params.iter().map(|param| &param.pat).collect()),
            Node::Arrow(arrow) => (Form::Arrow, arrow.params.iter().collect()),
        };
        let types = params.into_iter().enumerate().filter_map(|(at, param)| {
            let annotation = param.as_ident()?.type_ann.as_ref()?;
            Some((at, annotation.type_ann.as_ts_keyword_type()?.kind))
        });
        Self { span: node.span(), form, types: types.collect() }
    }

    /// The function as it was in the file's tree, in a small one of its own. `sloppy`: the
    /// function is, whatever the file around it.
    fn parse(&self, source: &Source, sloppy: bool) -> Result<Vec<ast::ModuleItem>> {
        let Span { lo, hi } = self.span;
        let start = source.file.start.0;
        let text = &source.text[(lo.0 - start) as usize..(hi.0 - start) as usize];
        // An arrow may use the `super` and `new.target` of a method around it. Nothing
        // before the text reaches back past position 0: what is written there in the file
        // is at least as long, except around an arrow without a method.
        let (before, after) = match self.form {
            Form::Arrow if lo.0 >= 7 => ("({m(){(", ")}})"),
            Form::Function | Form::Arrow => ("(", ")"),
            Form::Property => ("({", "})"),
            Form::Member => ("(class{", "})"),
        };
        let code = [before, text, after].concat();
        let mut body = source.parse_part(&code, BytePos(lo.0 - before.len() as u32), sloppy)?;
        if !self.types.is_empty() {
            body.visit_mut_with(&mut Annotate(self));
        }
        Ok(body)
    }

    /// The function in what `parse` gave.
    fn find(&self, body: &[ast::ModuleItem]) -> Option<InTree> {
        let mut finder = Finder { wanted: self, found: None };
        body.visit_with(&mut finder);
        finder.found
    }
}

struct Finder<'a> {
    wanted: &'a InText,
    found: Option<InTree>,
}

impl Visit for Finder<'_> {
    fn visit_function(&mut self, function: &ast::Function) {
        if self.wanted.form != Form::Arrow && function.span == self.wanted.span {
            self.found = Some(InTree::Function(function.into()));
        } else if self.found.is_none() {
            function.visit_children_with(self);
        }
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        if self.wanted.form == Form::Arrow && arrow.span == self.wanted.span {
            self.found = Some(InTree::Arrow(arrow.into()));
        } else if self.found.is_none() {
            arrow.visit_children_with(self);
        }
    }
}

/// Gives the function's parameters the types known from around it.
struct Annotate<'a>(&'a InText);

impl Annotate<'_> {
    fn params<'p>(&self, params: impl Iterator<Item = &'p mut ast::Pat>) {
        for (at, param) in params.enumerate() {
            if let ast::Pat::Ident(binding) = param
                && let Some(&(_, kind)) = self.0.types.iter().find(|&&(typed, _)| typed == at)
            {
                crate::jsdoc::annotate(binding, kind);
            }
        }
    }
}

impl VisitMut for Annotate<'_> {
    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        if function.span == self.0.span {
            self.params(function.params.iter_mut().map(|param| &mut param.pat));
        } else {
            function.visit_mut_children_with(self);
        }
    }

    fn visit_mut_arrow_expr(&mut self, arrow: &mut ast::ArrowExpr) {
        if arrow.span == self.0.span {
            self.params(arrow.params.iter_mut());
        } else {
            arrow.visit_mut_children_with(self);
        }
    }
}

/// What `compile_function` takes, kept for later.
pub(crate) struct Deferred {
    pub display: String,
    pub meta: Meta,
    pub inherited: Option<Inherited>,
    pub binds_this: bool,
}

struct Kept {
    text: InText,
    /// Where it is in the unit's tree, while there is one.
    tree: Option<InTree>,
}

/// A part of [Packed]'s texts or bindings.
#[derive(Clone, Copy)]
struct Part {
    start: u32,
    end: u32,
}

impl Part {
    fn of<T>(self, all: &[T]) -> &[T] {
        &all[self.start as usize..self.end as usize]
    }
}

/// The functions a lowered module left, when its tree is gone. Most are never compiled, so
/// they are kept small: all their names in one text, all they capture in one list.
#[derive(Default)]
struct Packed {
    texts: Box<[u8]>,
    bindings: Box<[(NameId, Binding)]>,
    /// In order of their names.
    functions: Box<[PackedFunction]>,
}

/// A [Deferred] and its [InText].
struct PackedFunction {
    name: Part,
    display: Part,
    js_name: Part,
    /// Without its `js_name`.
    meta: Meta,
    inherited: Option<Part>,
    #[cfg(debug_assertions)]
    unseen: std::collections::HashSet<NameId>,
    binds_this: bool,
    text: InText,
    taken: bool,
}

impl Packed {
    /// Packs `deferred`, whose names are of `names`: the others there are forgotten.
    fn new(deferred: HashMap<String, (Deferred, Kept)>, names: &mut Names) -> Self {
        let mut deferred: Vec<_> = deferred.into_iter().collect();
        deferred.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        let (mut texts, mut bindings) = (Vec::new(), Vec::new());
        let mut text = |text: &str| {
            let start = texts.len() as u32;
            texts.extend_from_slice(text.as_bytes());
            Part { start, end: texts.len() as u32 }
        };
        let functions = deferred.into_iter().map(|(name, (deferred, kept))| {
            let Deferred { display, mut meta, inherited, binds_this } = deferred;
            let (name, display_at) = (text(&name), text(&display));
            let js_name = std::mem::take(&mut meta.js_name);
            // Usually the end of `display`.
            let js_name = if display.ends_with(&js_name) {
                Part { start: display_at.end - js_name.len() as u32, end: display_at.end }
            } else {
                text(&js_name)
            };
            PackedFunction {
                name,
                display: display_at,
                js_name,
                meta,
                #[cfg(debug_assertions)]
                unseen: inherited.as_ref().map(|inherited| inherited.unseen.clone()).unwrap_or_default(),
                inherited: inherited.map(|inherited| {
                    let start = bindings.len() as u32;
                    bindings.extend(inherited.bindings);
                    Part { start, end: bindings.len() as u32 }
                }),
                binds_this,
                text: kept.text,
                taken: false,
            }
        });
        #[cfg_attr(not(debug_assertions), allow(unused_mut))]
        let mut functions: Box<[_]> = functions.collect();
        let used = bindings.iter_mut().map(|(name, _)| name);
        #[cfg(not(debug_assertions))]
        names.keep_only(used);
        #[cfg(debug_assertions)]
        {
            let mut unseen: Vec<Vec<NameId>> =
                functions.iter_mut().map(|function| std::mem::take(&mut function.unseen).into_iter().collect()).collect();
            names.keep_only(used.chain(unseen.iter_mut().flatten()));
            for (function, unseen) in functions.iter_mut().zip(unseen) {
                function.unseen = unseen.into_iter().collect();
            }
        }
        Self { texts: texts.into(), bindings: bindings.into(), functions }
    }

    fn text(&self, part: Part) -> &str {
        std::str::from_utf8(part.of(&self.texts)).expect("a whole text")
    }

    /// The function `name`, the first time it is asked for.
    fn take(&mut self, name: &str) -> Option<(Deferred, InText)> {
        let at = self.functions.binary_search_by(|function| self.text(function.name).cmp(name)).ok()?;
        let function = &mut self.functions[at];
        if std::mem::replace(&mut function.taken, true) {
            return None;
        }
        let text = InText { types: std::mem::take(&mut function.text.types), ..function.text };
        let function = &self.functions[at];
        let inherited = function.inherited.map(|part| Inherited {
            bindings: part.of(&self.bindings).to_vec(),
            #[cfg(debug_assertions)]
            unseen: function.unseen.clone(),
        });
        let deferred = Deferred {
            display: self.text(function.display).into(),
            meta: Meta { js_name: self.text(function.js_name).into(), ..function.meta.clone() },
            inherited,
            binds_this: function.binds_this,
        };
        Some((deferred, text))
    }
}

/// The functions a module leaves for later, while it is lowered.
pub(crate) struct Late {
    /// Those that cannot wait, by address.
    now: FxHashSet<usize>,
    deferred: RefCell<HashMap<String, (Deferred, Kept)>>,
    /// The tree being lowered does not stay.
    passing: bool,
}

impl Late {
    pub(crate) fn new(body: &[ast::ModuleItem]) -> Self {
        Self { now: Risks::of(body), deferred: RefCell::default(), passing: false }
    }

    /// Whether `node` can wait. `names`: the module's, which recorded its own functions
    /// (a copy made while lowering does not outlive it, and is not among them) and what
    /// they mention; `found`: those of the mentioned names that are in scope.
    pub(crate) fn can_wait(&self, node: Node<'_>, names: &Names, found: &[(NameId, Binding)]) -> bool {
        // Code the compiler made is nowhere in the text.
        if node.span().is_dummy() || self.now.contains(&node.address()) {
            return false;
        }
        let Some(Some(mentions)) = names.at(node.address()) else {
            return false;
        };
        // A private name no class around declares, `super()` without a parent, or a
        // `super` property without a home: an error.
        mentions.iter().all(|&name| {
            let text = names.text(name);
            !(text.starts_with("%#") || &*text == "%parent" || &*text == "%home")
                || found.iter().any(|&(known, _)| known == name)
        })
    }

    pub(crate) fn defer(&self, name: String, node: Node<'_>, deferred: Deferred) {
        let tree = (!self.passing).then(|| match node {
            Node::Function(node, _) => InTree::Function(node.into()),
            Node::Arrow(node) => InTree::Arrow(node.into()),
        });
        self.deferred.borrow_mut().insert(name, (deferred, Kept { text: InText::of(node), tree }));
    }
}

/// A lowered module with functions left to compile.
pub(crate) struct LateUnit {
    /// Its body is empty, or stays whole and in place: the [InTree] nodes of `late` are
    /// in it.
    source: Source,
    symbols: HashMap<String, Callee>,
    globals: Visible,
    names: Names,
    options: Options,
    late: Late,
    /// Those of `late`, once the tree is gone. What compiling one leaves goes to `late`.
    packed: Packed,
}

impl LateUnit {
    /// `names` is of `source`, and `late` was filled by lowering it. `from_text`: parsing
    /// a function's text gives what is in the tree, which then goes. `None` when nothing was
    /// left.
    pub(crate) fn new(
        source: Source,
        symbols: HashMap<String, Callee>,
        globals: Visible,
        names: Names,
        options: Options,
        late: Late,
        from_text: bool,
    ) -> Option<Self> {
        let mut unit = Self { source, symbols, globals, names, options, late, packed: Packed::default() };
        if unit.late.deferred.get_mut().is_empty() {
            return None;
        }
        if from_text {
            unit.late.passing = true;
            unit.late.now = FxHashSet::default();
            unit.names.forget_functions();
            unit.source.body = Vec::new();
            unit.packed = Packed::new(std::mem::take(unit.late.deferred.get_mut()), &mut unit.names);
            unit.symbols.shrink_to_fit();
            unit.globals.own.shrink_to_fit();
        }
        Some(unit)
    }

    fn compile(&mut self, name: &str) -> Option<Result<Vec<Function>>> {
        let Some((deferred, kept)) = self.late.deferred.get_mut().remove(name) else {
            let (deferred, text) = self.packed.take(name)?;
            return Some(self.compile_text(name, &deferred, &text));
        };
        let Some(node) = kept.tree else {
            return Some(self.compile_text(name, &deferred, &kept.text));
        };
        // SAFETY: `defer` took the node from `source.body` (`can_wait` found its address
        // among the tree's). The body's items and boxes are allocations of their own, which
        // stay put when `source` moves. Only `new` drops them, and leaves no node behind.
        Some(unsafe { self.compile_node(name, &deferred, node) })
    }

    fn compile_text(&mut self, name: &str, deferred: &Deferred, text: &InText) -> Result<Vec<Function>> {
        let body = text.parse(&self.source, deferred.meta.sloppy)?;
        let node = text.find(&body).unwrap_or_else(|| panic!("{}: `{name}` is not where it was", self.source.name));
        self.names.read_again(&body);
        self.late.now = Risks::of(&body);
        // SAFETY: the node is in `body`, which outlives the call. What the call defers is
        // kept as text only (`passing`).
        let functions = unsafe { self.compile_node(name, deferred, node) };
        self.names.forget_functions();
        self.late.now = FxHashSet::default();
        functions
    }

    /// # Safety
    /// `node` must be in a tree that is in memory and unchanged until this returns.
    unsafe fn compile_node(&self, name: &str, deferred: &Deferred, node: InTree) -> Result<Vec<Function>> {
        let context = Context {
            source: &self.source,
            symbols: &self.symbols,
            globals: &self.globals,
            names: &self.names,
            options: self.options,
            prelude: false,
            late: Some(&self.late),
            added: false,
        };
        let Deferred { display, meta, inherited, binds_this } = deferred;
        let (name, display, meta) = (name.to_string(), display.clone(), meta.clone());
        match node {
            InTree::Function(node) => {
                // SAFETY: see above.
                let function = unsafe { node.as_ref() };
                let params: Vec<_> = function.params.iter().map(|parameter| &parameter.pat).collect();
                let body = function.body.as_ref().expect("a function without a body is an error at once");
                compile_function(name, display, meta, &context, inherited.as_ref(), &params, *binds_this, &|child| {
                    child.statements(&body.stmts)
                })
            }
            InTree::Arrow(node) => {
                // SAFETY: see above.
                let arrow = unsafe { node.as_ref() };
                let params: Vec<_> = arrow.params.iter().collect();
                compile_function(name, display, meta, &context, inherited.as_ref(), &params, *binds_this, &|child| {
                    child.arrow_body(arrow)
                })
            }
        }
    }
}

/// A program's lowered modules with functions left to compile.
pub(crate) struct LateUnits {
    pub units: Vec<LateUnit>,
    /// Those of modules whose code was kept, by the modules' ids.
    pub kept: HashMap<String, apart::Stubs>,
    /// A module whose functions are said to be from another file than theirs.
    pub file: Option<(String, String)>,
}

impl FunctionSource for LateUnits {
    fn compile(&mut self, name: &str) -> std::result::Result<Vec<Function>, String> {
        let id = name.split_once(':').map_or("", |(id, _)| id);
        if let Some(kept) = self.kept.get_mut(id) {
            let function = kept.read(name).ok_or_else(|| format!("the code kept of `{name}` does not read"))?;
            return Ok(vec![function]);
        }
        let found = self.units.iter_mut().find_map(|unit| unit.compile(name));
        let mut functions = found
            .ok_or_else(|| format!("no function `{name}` is left to compile"))?
            .map_err(|error| error.to_string())?;
        if let Some((_, file)) = self.file.as_ref().filter(|(module, _)| module == id) {
            for function in functions.iter_mut().filter(|function| !function.file.is_empty()) {
                function.file.clone_from(file);
            }
        }
        Ok(functions)
    }
}

/// Finds the functions lowering might reject: those with code that is an error in some
/// place or form, here or in a function inside. It may name too many, which compiles them
/// at once as everything used to be. It must not miss one, or an error in the file would
/// wait for a call. What the scan for names gives up on (see `Mentions`) is not repeated
/// here: such a function cannot wait either.
///
/// Functions called where they are written are named too, though nothing is wrong with
/// them: waiting would only parse them twice.
#[derive(Default)]
struct Risks {
    found: FxHashSet<usize>,
    /// Of the function being read.
    here: Place,
}

#[derive(Default)]
struct Place {
    risky: bool,
    is_async: bool,
    /// It is a constructor, or an arrow function in one: `super()` can be there.
    constructs: bool,
    /// How many loops are around, and how many loops and switches.
    loops: u32,
    breakable: u32,
    /// The labels around, and whether each is a loop's.
    labels: Vec<(String, bool)>,
    /// The names `desugar` made that it declares, and those read in it.
    made: FxHashSet<String>,
    reads: FxHashSet<String>,
}

impl Risks {
    fn of(body: &[ast::ModuleItem]) -> FxHashSet<usize> {
        let mut risks = Self::default();
        body.visit_with(&mut risks);
        risks.found
    }

    fn risk(&mut self, risky: bool) {
        self.here.risky |= risky;
    }

    /// `value`, if it is a function, is about to be called.
    fn called(&mut self, value: &ast::Expr) {
        match value.unwrap_parens() {
            ast::Expr::Fn(function) => self.found.insert(std::ptr::from_ref(&*function.function).addr()),
            ast::Expr::Arrow(arrow) => self.found.insert(std::ptr::from_ref(arrow).addr()),
            _ => return,
        };
    }

    /// A name declared in the function being read.
    fn declares(&mut self, name: &str) {
        if crate::desugar::is_made(name) {
            self.here.made.insert(name.to_string());
        }
    }

    /// `read` in a function of its own; whether that found a risk, or a name `desugar` made
    /// in a function around it, which its own text does not have.
    fn inside(&mut self, is_async: bool, read: impl FnOnce(&mut Self)) -> bool {
        let outer = std::mem::replace(&mut self.here, Place { is_async, ..Place::default() });
        read(self);
        let mut inner = std::mem::replace(&mut self.here, outer);
        self.risk(inner.risky);
        inner.reads.retain(|name| !inner.made.contains(name));
        let alone = !inner.risky && inner.reads.is_empty();
        self.here.reads.extend(inner.reads);
        !alone
    }

    fn in_loop(&mut self, read: impl FnOnce(&mut Self)) {
        self.here.loops += 1;
        self.here.breakable += 1;
        read(self);
        self.here.loops -= 1;
        self.here.breakable -= 1;
    }

    /// Reads one scope's statements: a name `let`, `const` or `class` declares is declared
    /// once. `around`: names declared in the same scope otherwise. `own`: the scope is a
    /// function's own, where a function may repeat a name.
    fn scope<'s>(
        &mut self,
        statements: impl Iterator<Item = &'s ast::Stmt> + Clone,
        around: impl Iterator<Item = &'s str>,
        own: bool,
    ) {
        let mut once: FxHashSet<&str> = FxHashSet::default();
        let mut functions: Vec<&str> = Vec::new();
        for statement in statements.clone() {
            match statement {
                ast::Stmt::Decl(ast::Decl::Var(declaration)) if declaration.kind != ast::VarDeclKind::Var => {
                    for item in &declaration.decls {
                        if let ast::Pat::Ident(binding) = &item.name
                            && !once.insert(binding.id.sym.as_str())
                        {
                            self.risk(true);
                        }
                    }
                }
                ast::Stmt::Decl(ast::Decl::Class(declaration)) => {
                    let first = once.insert(declaration.ident.sym.as_str());
                    self.risk(!first);
                }
                ast::Stmt::Decl(ast::Decl::Fn(declaration)) => functions.push(declaration.ident.sym.as_str()),
                _ => {}
            }
        }
        if !once.is_empty() {
            for name in around {
                self.risk(once.contains(name));
            }
        }
        for name in functions {
            self.declares(name);
            let repeats = if own { once.contains(name) } else { !once.insert(name) };
            self.risk(repeats);
        }
    }

    fn function_scope<'s>(&mut self, params: impl Iterator<Item = &'s ast::Pat>, statements: &[ast::Stmt]) {
        let mut names: Vec<&str> = Vec::new();
        for param in params {
            let param = match param {
                ast::Pat::Assign(assign) => &*assign.left,
                ast::Pat::Rest(rest) => &*rest.arg,
                param => param,
            };
            let ast::Pat::Ident(binding) = param else {
                return self.risk(true);
            };
            self.declares(&binding.id.sym);
            self.risk(binding.id.sym == "this" || names.contains(&binding.id.sym.as_str()));
            names.push(binding.id.sym.as_str());
        }
        let mut vars = Vec::new();
        crate::var_names(statements, &mut vars);
        names.extend(vars.iter().map(|name| name.sym.as_str()));
        self.scope(statements.iter(), names.into_iter(), true);
    }

    fn head(&mut self, head: &ast::ForHead) {
        match head {
            ast::ForHead::VarDecl(declaration) => {
                if let [ast::VarDeclarator { name: ast::Pat::Ident(binding), .. }] = &declaration.decls[..] {
                    self.declares(&binding.id.sym);
                } else {
                    self.risk(true);
                }
            }
            ast::ForHead::Pat(pattern) => self.risk(!pattern.is_ident()),
            ast::ForHead::UsingDecl(_) => self.risk(true),
        }
    }
}

impl Visit for Risks {
    fn visit_function(&mut self, function: &ast::Function) {
        let risky = self.inside(function.is_async, |this| {
            match &function.body {
                Some(body) => this.function_scope(function.params.iter().map(|parameter| &parameter.pat), &body.stmts),
                None => this.risk(true),
            }
            function.visit_children_with(this);
        });
        if risky {
            self.found.insert(std::ptr::from_ref(function).addr());
        }
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        let constructs = self.here.constructs;
        let risky = self.inside(arrow.is_async, |this| {
            this.here.constructs = constructs;
            this.risk(arrow.is_generator);
            let statements = match &*arrow.body {
                ast::ArrowFunctionBody::FunctionBody(body) => &body.stmts[..],
                ast::ArrowFunctionBody::Expr(_) => &[],
            };
            this.function_scope(arrow.params.iter(), statements);
            arrow.visit_children_with(this);
        });
        if risky {
            self.found.insert(std::ptr::from_ref(arrow).addr());
        }
    }

    fn visit_ident(&mut self, ident: &ast::Ident) {
        if crate::desugar::is_made(&ident.sym) {
            self.here.reads.insert(ident.sym.to_string());
        }
    }

    // The rest of a class is compiled with the code around it, and only its methods wait.
    fn visit_constructor(&mut self, constructor: &ast::Constructor) {
        self.inside(false, |this| {
            this.here.constructs = true;
            let mut params = Vec::new();
            for param in &constructor.params {
                match param {
                    ast::ParamOrTsParamProp::Param(param) => params.push(&param.pat),
                    ast::ParamOrTsParamProp::TsParamProp(_) => this.risk(true),
                }
            }
            match &constructor.body {
                Some(body) => this.function_scope(params.into_iter(), &body.stmts),
                None => this.risk(true),
            }
            constructor.visit_children_with(this);
        });
    }

    fn visit_static_block(&mut self, block: &ast::StaticBlock) {
        self.inside(false, |this| {
            this.function_scope(std::iter::empty(), &block.body.stmts);
            block.visit_children_with(this);
        });
    }

    fn visit_class(&mut self, class: &ast::Class) {
        self.risk(!class.decorators.is_empty());
        class.visit_children_with(self);
    }

    fn visit_auto_accessor(&mut self, _: &ast::AutoAccessor) {
        self.risk(true);
    }

    fn visit_class_prop(&mut self, field: &ast::ClassProp) {
        field.key.visit_with(self);
        self.inside(false, |this| field.value.visit_with(this));
    }

    fn visit_private_prop(&mut self, field: &ast::PrivateProp) {
        self.inside(false, |this| field.value.visit_with(this));
    }

    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.scope(block.stmts.iter(), std::iter::empty(), false);
        block.visit_children_with(self);
    }

    fn visit_catch_clause(&mut self, clause: &ast::CatchClause) {
        match &clause.param {
            None => {}
            Some(ast::Pat::Ident(param)) => {
                self.declares(&param.id.sym);
                self.scope(clause.body.stmts.iter(), std::iter::once(param.id.sym.as_str()), false);
            }
            Some(_) => self.risk(true),
        }
        clause.visit_children_with(self);
    }

    fn visit_try_stmt(&mut self, statement: &ast::TryStmt) {
        self.risk(statement.handler.is_none() && statement.finalizer.is_none());
        statement.block.visit_with(self);
        statement.handler.visit_with(self);
        // Lowered wherever the `try` is left, with other loops around: a jump out of it is
        // a risk.
        if let Some(finalizer) = &statement.finalizer {
            let here = &mut self.here;
            let outer = (std::mem::take(&mut here.loops), std::mem::take(&mut here.breakable), std::mem::take(&mut here.labels));
            finalizer.visit_with(self);
            (self.here.loops, self.here.breakable, self.here.labels) = outer;
        }
    }

    fn visit_switch_stmt(&mut self, statement: &ast::SwitchStmt) {
        statement.discriminant.visit_with(self);
        self.scope(statement.cases.iter().flat_map(|case| &case.cons), std::iter::empty(), false);
        self.here.breakable += 1;
        statement.cases.visit_with(self);
        self.here.breakable -= 1;
    }

    fn visit_while_stmt(&mut self, statement: &ast::WhileStmt) {
        self.in_loop(|this| statement.visit_children_with(this));
    }

    fn visit_do_while_stmt(&mut self, statement: &ast::DoWhileStmt) {
        self.in_loop(|this| statement.visit_children_with(this));
    }

    fn visit_for_stmt(&mut self, statement: &ast::ForStmt) {
        self.in_loop(|this| statement.visit_children_with(this));
    }

    fn visit_for_in_stmt(&mut self, _: &ast::ForInStmt) {
        // Gone before lowering.
        self.risk(true);
    }

    fn visit_expr_stmt(&mut self, statement: &ast::ExprStmt) {
        // The generator start marker is not a name the deferred compile must capture.
        if crate::desugar::is_start_marker(&statement.expr) {
            return;
        }
        statement.visit_children_with(self);
    }

    fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
        self.risk(statement.is_await && !self.here.is_async);
        self.head(&statement.left);
        statement.right.visit_with(self);
        self.in_loop(|this| statement.body.visit_with(this));
    }

    fn visit_labeled_stmt(&mut self, statement: &ast::LabeledStmt) {
        let mut body = &*statement.body;
        while let ast::Stmt::Labeled(inner) = body {
            body = &inner.body;
        }
        let is_loop =
            matches!(body, ast::Stmt::For(_) | ast::Stmt::ForOf(_) | ast::Stmt::While(_) | ast::Stmt::DoWhile(_));
        self.here.labels.push((statement.label.sym.to_string(), is_loop));
        statement.body.visit_with(self);
        self.here.labels.pop();
    }

    fn visit_break_stmt(&mut self, statement: &ast::BreakStmt) {
        let known = match &statement.label {
            Some(label) => self.here.labels.iter().any(|(name, _)| *name == *label.sym),
            None => self.here.breakable > 0,
        };
        self.risk(!known);
    }

    fn visit_continue_stmt(&mut self, statement: &ast::ContinueStmt) {
        let known = match &statement.label {
            Some(label) => self.here.labels.iter().any(|(name, is_loop)| *is_loop && *name == *label.sym),
            None => self.here.loops > 0,
        };
        self.risk(!known);
    }

    fn visit_with_stmt(&mut self, _: &ast::WithStmt) {
        self.risk(true);
    }

    fn visit_using_decl(&mut self, _: &ast::UsingDecl) {
        self.risk(true);
    }

    fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
        for item in &declaration.decls {
            let unset = declaration.kind == ast::VarDeclKind::Const && !declaration.declare && item.init.is_none();
            self.risk(unset || !item.name.is_ident());
            if let ast::Pat::Ident(binding) = &item.name {
                self.declares(&binding.id.sym);
            }
        }
        declaration.visit_children_with(self);
    }

    fn visit_await_expr(&mut self, expression: &ast::AwaitExpr) {
        self.risk(!self.here.is_async);
        expression.visit_children_with(self);
    }

    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        self.risk(!matches!(&*update.arg, ast::Expr::Ident(_) | ast::Expr::Member(_)));
        update.visit_children_with(self);
    }

    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        if unary.op == ast::UnaryOp::Delete {
            self.risk(match unary.arg.unwrap_parens() {
                ast::Expr::Ident(_) => true,
                ast::Expr::Member(member) => member.prop.is_private_name(),
                _ => false,
            });
        }
        unary.visit_children_with(self);
    }

    fn visit_fn_expr(&mut self, function: &ast::FnExpr) {
        // A CommonJS module's body (`modules::wrapped`), which runs when it is loaded.
        if function.ident.as_ref().is_some_and(|name| name.sym == "Object.<anonymous>") {
            self.found.insert(std::ptr::from_ref(&*function.function).addr());
        }
        function.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &call.callee {
            // `(function () {})()`, `(function () {}).call(this)`, and the functions given
            // to one, as a UMD wrapper is given the module.
            let callee = match callee.unwrap_parens() {
                ast::Expr::Member(member)
                    if matches!(&member.prop, ast::MemberProp::Ident(name) if matches!(&*name.sym, "call" | "apply")) =>
                {
                    member.obj.unwrap_parens()
                }
                callee => callee,
            };
            if matches!(callee, ast::Expr::Fn(_) | ast::Expr::Arrow(_)) {
                self.called(callee);
                call.args.iter().for_each(|arg| self.called(&arg.expr));
            }
        }
        self.risk(match &call.callee {
            ast::Callee::Super(_) => !self.here.constructs,
            ast::Callee::Expr(_) => false,
            ast::Callee::Import(_) => true,
        });
        call.visit_children_with(self);
    }

    fn visit_prop_name(&mut self, name: &ast::PropName) {
        self.risk(matches!(name, ast::PropName::BigInt(_)));
        name.visit_children_with(self);
    }

    fn visit_assign_prop(&mut self, _: &ast::AssignProp) {
        self.risk(true);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::Options;
    use crate::lint::repl::{EvalLoader, compile_eval};
    use crate::packages::LoaderConfig;
    use std::collections::HashMap;
    use std::path::Path;
    use vela_ir::{Function, Op};

    thread_local! {
        /// Files run as sloppy code whatever they say, as a file with a `#!` line once did.
        pub(crate) static FORGET_STRICT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// A function the passes disagree about says so, at its own place, when it is called.
    #[test]
    fn strict_code_compiled_as_sloppy_is_told_apart() {
        let text = "#!/usr/bin/env node\n'use strict';\nexports.f = 1;\n  function count(a) { return [a, arguments]; }\nexports.f = count;\n";
        let bugs = || {
            let functions = functions(Path::new("/alone/strict.cjs"), text, true).expect("it compiles");
            functions.values().find_map(|function| {
                let instructions: Vec<_> = function.blocks.iter().flat_map(|block| &block.instructions).collect();
                let at = instructions.iter().find(|made| matches!(&made.op, Op::Native { name, .. } if &**name == "compilerBug"))?;
                let Op::Native { args, .. } = &at.op else { return None };
                let said = instructions.iter().find(|made| args.contains(&made.dst))?;
                let Op::ConstString(said) = &said.op else { return None };
                Some((String::from_utf16_lossy(said), at.loc.line, at.loc.column))
            })
        };
        assert_eq!(bugs(), None);
        FORGET_STRICT.set(true);
        let found = bugs();
        FORGET_STRICT.set(false);
        let said = "internal compiler error: this function is strict code, but was compiled as sloppy code: \
                    the \"use strict\" on line 2 was not applied to it";
        assert_eq!(found, Some((said.to_string(), 4, 3)));
    }

    /// The functions of `text` as a CommonJS module, by name: all compiled with the file,
    /// or each from its own text.
    fn functions(path: &Path, text: &str, alone: bool) -> Result<HashMap<String, Function>, String> {
        let loader = EvalLoader::new(LoaderConfig::default(), Options { use_type_evidence: true });
        let loader = loader.waits_from(if alone { 0 } else { usize::MAX });
        let compiled = compile_eval(path, text, &loader, true).map_err(|error| error.to_string())?;
        let mut late = compiled.late;
        let mut left = compiled.module.functions;
        let mut done = HashMap::new();
        while let Some(function) = left.pop() {
            if !function.blocks.is_empty() {
                done.insert(function.name.clone(), function);
                continue;
            }
            let source = late.as_mut().expect("a stub has a source");
            let mut more = source.compile(&function.name).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let whole = more.pop().expect("the function itself");
            assert_eq!(whole.name, function.name);
            assert!(!whole.blocks.is_empty());
            done.insert(whole.name.clone(), whole);
            left.extend(more);
        }
        Ok(done)
    }

    /// [functions] of a program's main module.
    fn module_functions(path: &Path, text: &str, alone: bool) -> Result<HashMap<String, Function>, String> {
        let (lints, target, loader) = Default::default();
        let waits_from = if alone { 0 } else { usize::MAX };
        let compiled = crate::compile_with(path, Some(text), Options { use_type_evidence: true }, &lints, &target, &loader, None, waits_from);
        let compiled = compiled.map_err(|error| error.to_string())?;
        assert_eq!(compiled.late.is_some(), alone);
        Ok(compiled.whole()?.module.functions.into_iter().map(|function| (function.name.clone(), function)).collect())
    }

    /// How many functions of `text` came out the same both ways; which did not.
    fn compare(path: &Path, text: &str) -> Result<(usize, Vec<String>), String> {
        let functions = if path.extension().is_some_and(|extension| extension == "cjs") { functions } else { module_functions };
        let together = functions(path, text, false)?;
        let alone = functions(path, text, true).expect("the file compiled");
        let mut differ: Vec<String> =
            together.keys().filter(|name| alone.get(*name) != together.get(*name)).cloned().collect();
        differ.extend(alone.keys().filter(|name| !together.contains_key(*name)).cloned());
        differ.sort();
        if let Some(name) = differ.first() {
            let show = |functions: &HashMap<String, Function>| format!("{:#?}", functions.get(name));
            let (a, b) = (show(&together), show(&alone));
            if let Some((a, b)) = a.lines().zip(b.lines()).find(|(a, b)| a != b) {
                eprintln!("{} {name}\n  together {a}\n  alone    {b}", path.display());
            }
        }
        Ok((together.len(), differ))
    }

    const FORMS: &str = r#"
exports.plain = function named(a, b = a) { return () => [a, b, named, this, arguments.length]; };
exports.patterns = ({ a, b: [c = 1, ...d] = [], ...e }, [f] = [2]) => { ({ a, x: exports.y } = e); return () => a + c + d + f; };
/** @param {number} n @param {string} s */
function typed(n, s) { let t = n * 2; for (let i = 0; i < n; i++) t += i; return s + t; }
exports.typed = typed;
exports.object = {
  /** @param {number} n */
  method(n) { const up = () => this.toString() + n * 2; return up(); },
  constructor() { return new.target; },
  static() { return 010; },
  async *[exports.key]() { for await (const x of this) yield* x; },
  get size() { return (() => this.length)(); },
  set size(value) { for (const key in value) (() => key)(); },
  async later() { const one = async x => { await x; }; await one(1); return async () => await one(2); },
  'quoted key'() {}, 12() {}, async() {}, get() {}, set() {},
};
class Base { constructor() { this.kind = new.target; } }
exports.Derived = class Derived extends Base {
  #count = 0; static #made = 1; field = () => this.#count;
  constructor(...all) { const go = () => super(...all); go(); this.f = () => new.target; }
  #add(n) { return () => { this.#count += n; return #count in this; }; }
  static #hidden() { return () => Derived.#made; }
  static static() { return () => super.name; }
  static async *constructor() { yield () => super.x; }
  get count() { return this.#count; } set count(n) { this.#add(n)(); }
  static { exports.made = () => this.#hidden(); }
};
exports.evals = () => { const dir = () => eval('__dirname'); return dir; };
exports.pattern = text => { for (const [, k] of text.matchAll(/(é)\/[/]/gu)) (() => k)(); return `${() => text}`; };
(function (root, factory) { root.x = factory(); })(exports, function () { return () => function inner() { return inner; }; });
exports.labels = async function* (xs) { out: for (const x of xs) { try { if (await x) continue out; } catch { break out; } finally { yield x; } } };
"#;

    #[test]
    fn a_function_read_alone_is_the_same() {
        let (count, differ) = compare(Path::new("/alone/corpus.cjs"), FORMS).expect("it compiles");
        assert_eq!(differ, Vec::<String>::new());
        assert!(count > 50, "{count} functions");

        // Names `desugar` makes in one function and uses in those inside.
        let text = r#"
{ function inBlock() { return 1; } exports.block = () => () => inBlock(); }
exports.mapped = function (a) { arguments[0] = 7; return () => () => a; };
exports.counts = function () { return () => () => arguments.length; };
exports.caught = function () { try { exports.x(); } catch (e) { { function e() {} } return () => () => e; } };
exports.own = function (a = () => () => arguments.length) { let arguments = 2; return a; };
exports.loop = function (xs) { for (const [k, v] of xs) { exports.x(() => () => k + v); } };
"#;
        let (count, differ) = compare(Path::new("/alone/made.cjs"), text).expect("it compiles");
        assert_eq!(differ, Vec::<String>::new());
        assert!(count > 15, "{count} functions");
    }

    /// In a program's modules, JavaScript or with types, JSX or decorators.
    #[test]
    fn a_function_of_a_module_is_the_same() {
        let module = format!("const exports = {{}}; export {{ exports }};{}\nexport function shown() {{ return typed(1, 's') + total; }} export default () => () => total++; export let total = 0; function digit(c) {{ return c >= 48 && c <= 57; }} export const digits = c => {{ const next = d => digit(d + 1); return () => digit(c) && next(c); }};", FORMS.replace("010", "8"));
        let typed = "export class Point { x: number = 1; constructor(private y: number) {} sum(other: Point): number { const add = (a: number) => a + this.y + other.x; return add(this.x); } }
enum Kind { A, B } export const kind = (at: number): string => { const name = <T,>(value: T) => value as string; return name(Kind[at]); }; export function area(w: number, h: number) { return () => w * h; }";
        let decorated = "const seen = (value, context) => { const name = () => context.name; return name() && value; }; export class Made { @seen method() { return () => this; } }";
        let element = "/** @jsxRuntime classic */ const React = { createElement: (...all) => all }; export const Item = ({ name }) => { const inner = () => <b>{name}</b>; return <a title={name}>{inner()}</a>; };";
        for (name, text, least) in [("a.mjs", &*module, 50), ("b.ts", typed, 5), ("c.mjs", decorated, 5), ("d.jsx", element, 3)] {
            let (count, differ) = compare(&Path::new("/alone").join(name), text).expect(name);
            assert_eq!(differ, Vec::<String>::new(), "{name}");
            assert!(count > least, "{name}: {count} functions");
        }
    }

    /// An error in a function that could wait is one of the file.
    #[test]
    fn a_misplaced_super_does_not_wait() {
        let around = |body: &str| format!("class A {{}} exports.B = class extends A {{ {body} }};");
        for body in ["m() { super(); }", "m() { return () => super(); }", "x = () => super();"] {
            assert!(functions(Path::new("/alone/super.cjs"), &around(body), true).is_err(), "{body}");
        }
        assert!(functions(Path::new("/alone/super.cjs"), &around("constructor() { const f = () => super(); f(); }"), true).is_ok());
    }

    /// `import()` links modules of Vela's own in, which are not CommonJS.
    #[test]
    fn a_file_with_dynamic_imports() {
        let text = "exports.load = async name => { const one = () => import(name); return one(); }; exports.other = () => () => 1;";
        let (count, differ) = compare(Path::new("/alone/import.cjs"), text).expect("it compiles");
        assert_eq!(differ, Vec::<String>::new());
        assert!(count > 5, "{count} functions");
    }

    #[test]
    fn functions_at_the_start_of_a_file() {
        for text in ["()=>()=>1", "x=>()=>x", "(()=>()=>2)", "({a(){return()=>1}})", "(class{a(){return()=>1}})"] {
            let (count, differ) = compare(Path::new("/alone/start.cjs"), text).expect("it compiles");
            assert_eq!(differ, Vec::<String>::new(), "{text}");
            assert!(count > 2, "{text}");
        }
    }
}
