//! Functions compiled when they are first called.
//!
//! Most of a large file's functions never run. For a file loaded at runtime, lowering
//! leaves a nested function as a stub, a [Function] without blocks, and keeps here what
//! compiling it needs. The VM asks for the rest when the stub is called
//! ([FunctionSource]).
//!
//! A file's errors still come when it loads: a function lowering might reject is never
//! left for later, nor is one around it (see [Risks]).

use crate::names::NameId;
use crate::{
    Binding, Callee, Context, Globals, Inherited, Meta, Options, Result, Source, ast, compile_function,
};
use rustc_hash::FxHashSet;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use swc_ecma_visit::{Visit, VisitWith};
use vela_ir::{Function, FunctionSource};

use crate::names::Names;

/// A function of the module's own tree, where it stands in it.
#[derive(Clone, Copy)]
pub(crate) enum Node {
    Function(NonNull<ast::Function>),
    Arrow(NonNull<ast::ArrowExpr>),
}

impl Node {
    pub(crate) fn address(self) -> usize {
        match self {
            Node::Function(node) => node.addr().get(),
            Node::Arrow(node) => node.addr().get(),
        }
    }
}

impl From<&ast::Function> for Node {
    fn from(node: &ast::Function) -> Self {
        Node::Function(node.into())
    }
}

impl From<&ast::ArrowExpr> for Node {
    fn from(node: &ast::ArrowExpr) -> Self {
        Node::Arrow(node.into())
    }
}

/// What `compile_function` takes, kept for later.
pub(crate) struct Deferred {
    pub display: String,
    pub meta: Meta,
    pub inherited: Option<Inherited>,
    pub binds_this: bool,
    pub node: Node,
}

/// The functions a module leaves for later, while it is lowered.
pub(crate) struct Late {
    risks: FxHashSet<usize>,
    deferred: RefCell<HashMap<String, Deferred>>,
}

impl Late {
    pub(crate) fn new(body: &[ast::ModuleItem], symbols: &HashMap<String, Callee>) -> Self {
        let mut risks = Risks {
            host_calls: symbols.values().any(|callee| matches!(callee, Callee::Host { .. })),
            ..Risks::default()
        };
        body.visit_with(&mut risks);
        Self { risks: risks.found, deferred: RefCell::default() }
    }

    /// Whether `node` can wait. `names`: the module's, which recorded its own functions
    /// (a copy made while lowering does not outlive it, and is not among them) and what
    /// they mention; `found`: those of the mentioned names that are in scope.
    pub(crate) fn can_wait(&self, node: Node, names: &Names, found: &[(NameId, Binding)]) -> bool {
        if self.risks.contains(&node.address()) {
            return false;
        }
        let Some(Some(mentions)) = names.at(node.address()) else {
            return false;
        };
        // A private name no class around declares, or `super` without a parent: an error.
        mentions.iter().all(|&name| {
            let text = names.text(name);
            !(text.starts_with("%#") || &*text == "%parent") || found.iter().any(|&(known, _)| known == name)
        })
    }

    pub(crate) fn defer(&self, name: String, deferred: Deferred) {
        self.deferred.borrow_mut().insert(name, deferred);
    }
}

/// A lowered module with functions left to compile.
pub(crate) struct LateUnit {
    /// Never changed: the nodes of `deferred` are in its tree.
    source: Source,
    symbols: HashMap<String, Callee>,
    globals: Globals,
    names: Names,
    options: Options,
    late: Late,
}

impl LateUnit {
    /// `names` is of `source`, and `late` was filled by lowering it: the nodes in `late` are
    /// read for as long as `source` lives. `None` when nothing was left.
    pub(crate) fn new(
        source: Source,
        symbols: HashMap<String, Callee>,
        globals: Globals,
        names: Names,
        options: Options,
        late: Late,
    ) -> Option<Self> {
        let unit = Self { source, symbols, globals, names, options, late };
        // What `compile` relies on.
        debug_assert!({
            let tree = Names::of(&unit.source.body);
            unit.late.deferred.borrow().values().all(|deferred| tree.at(deferred.node.address()).is_some())
        });
        let left = !unit.late.deferred.borrow().is_empty();
        left.then_some(unit)
    }

    fn compile(&mut self, name: &str) -> Option<Result<Vec<Function>>> {
        let deferred = self.late.deferred.get_mut().remove(name)?;
        let context = Context {
            source: &self.source,
            symbols: &self.symbols,
            globals: &self.globals,
            names: &self.names,
            options: self.options,
            prelude: false,
            late: Some(&self.late),
        };
        let Deferred { display, meta, inherited, binds_this, node } = deferred;
        let (name, inherited) = (name.to_string(), inherited.as_ref());
        // SAFETY: a deferred node is in `source.body` (`can_wait` found its address among
        // the tree's). Its items and boxes are allocations of their own, which stay put when
        // `source` moves, and nothing changes or drops them while `self` has them.
        Some(match node {
            Node::Function(node) => {
                let function = unsafe { node.as_ref() };
                let params: Vec<_> = function.params.iter().map(|parameter| &parameter.pat).collect();
                let body = function.body.as_ref().expect("a function without a body is an error at once");
                compile_function(name, display, meta, &context, inherited, &params, binds_this, &|child| {
                    child.statements(&body.stmts)
                })
            }
            Node::Arrow(node) => {
                let arrow = unsafe { node.as_ref() };
                let params: Vec<_> = arrow.params.iter().collect();
                compile_function(name, display, meta, &context, inherited, &params, binds_this, &|child| {
                    child.arrow_body(arrow)
                })
            }
        })
    }
}

/// A program's lowered modules with functions left to compile.
pub(crate) struct LateUnits {
    pub units: Vec<LateUnit>,
    /// The file their functions are said to be from.
    pub file: String,
}

impl FunctionSource for LateUnits {
    fn compile(&mut self, name: &str) -> std::result::Result<Vec<Function>, String> {
        let found = self.units.iter_mut().find_map(|unit| unit.compile(name));
        let mut functions = found
            .ok_or_else(|| format!("no function `{name}` is left to compile"))?
            .map_err(|error| error.to_string())?;
        for function in &mut functions {
            if !function.file.is_empty() {
                function.file.clone_from(&self.file);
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
#[derive(Default)]
struct Risks {
    found: FxHashSet<usize>,
    host_calls: bool,
    /// Of the function being read.
    here: Place,
}

#[derive(Default)]
struct Place {
    risky: bool,
    is_async: bool,
    /// How many loops are around, and how many loops and switches.
    loops: u32,
    breakable: u32,
    /// The labels around, and whether each is a loop's.
    labels: Vec<(String, bool)>,
}

impl Risks {
    fn risk(&mut self, risky: bool) {
        self.here.risky |= risky;
    }

    /// `read` in a function of its own; whether that found a risk.
    fn inside(&mut self, is_async: bool, read: impl FnOnce(&mut Self)) -> bool {
        let outer = std::mem::replace(&mut self.here, Place { is_async, ..Place::default() });
        read(self);
        let risky = std::mem::replace(&mut self.here, outer).risky;
        self.risk(risky);
        risky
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
                let simple = matches!(&declaration.decls[..], [item] if item.name.is_ident());
                self.risk(!simple);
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
        let risky = self.inside(arrow.is_async, |this| {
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

    // The rest of a class is compiled with the code around it, and only its methods wait.
    fn visit_constructor(&mut self, constructor: &ast::Constructor) {
        self.inside(false, |this| {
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

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        self.risk(match &call.callee {
            ast::Callee::Super(_) => false,
            // A name may be a host function's, which takes no spread.
            ast::Callee::Expr(callee) => {
                self.host_calls && callee.is_ident() && call.args.iter().any(|arg| arg.spread.is_some())
            }
            _ => true,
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
