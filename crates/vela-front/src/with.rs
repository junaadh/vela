//! `with (object) body`, before the other rewrites (see [crate::desugar]):
//!
//! ```text
//! { const %with0 = %with_object(object); body }
//! ```
//!
//! where each name of `body` that nothing in it declares asks the object first:
//! `x` is `%with_has(%with0, "x") ? %with0.x : x`, and calls, writes, `typeof` and the
//! rest likewise. An inner `with` is rewritten before the one around it, whose own
//! rewrite then reaches the names the inner object may not have.

use swc_common::{DUMMY_SP, Span, Spanned, util::take::Take};
use swc_ecma_ast as ast;
use swc_ecma_visit::{VisitMut, VisitMutWith};

use crate::desugar::{
    arg, binding, block_body, call, call_at, cond, declaration, declarator, declare_temps, declared_names, ident, lexical_head, param_names, var_temps, without,
};
use crate::eval::{Given, Kind, is_directive, kept_vars};
use crate::modules::opens_strict;

/// Rewrites the `with` statements of sloppy code in `body`; whether there were any. Strict
/// code keeps its own, which the compiler refuses.
pub(crate) fn lower(body: &mut Vec<ast::ModuleItem>, strict: bool) -> bool {
    let mut finder = Lowering { strict, next: 0, found: false };
    body.visit_mut_with(&mut finder);
    // A CommonJS module whose `eval`s declare `var`s: its code is a function's.
    if let Some(vars) = kept_vars(body.iter().map_while(ast::ModuleItem::as_stmt)) {
        let mut statements: Vec<ast::Stmt> = std::mem::take(body).into_iter().filter_map(ast::ModuleItem::stmt).collect();
        let mut names = declared_names(&statements, true);
        names.extend(["exports", "require", "module", "__filename", "__dirname", "arguments"].map(String::from));
        let temps = Names::inside(vars, Holder::Vars, &mut finder.next).function(names, |names| statements.visit_mut_with(names));
        declare(&mut statements, temps);
        *body = statements.into_iter().map(ast::ModuleItem::Stmt).collect();
        finder.found = true;
    }
    finder.found
}

struct Lowering {
    strict: bool,
    next: u32,
    found: bool,
}

impl Lowering {
    fn within(&mut self, strict: bool, visit: impl FnOnce(&mut Self)) {
        let outer = self.strict;
        self.strict |= strict;
        visit(self);
        self.strict = outer;
    }
}

impl VisitMut for Lowering {
    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        let strict = function.body.as_ref().is_some_and(|body| opens_strict(&body.stmts));
        self.within(strict, |this| function.visit_mut_children_with(this));
        // The names it does not declare may be `var`s of an `eval` in it.
        if let Some(vars) = function.body.as_ref().and_then(|body| kept_vars(&body.stmts)) {
            self.found = true;
            Names::inside(vars, Holder::Vars, &mut self.next).visit_mut_function(function);
        }
    }

    fn visit_mut_arrow_expr(&mut self, arrow: &mut ast::ArrowExpr) {
        let strict = matches!(&*arrow.body, ast::ArrowFunctionBody::FunctionBody(body) if opens_strict(&body.stmts));
        self.within(strict, |this| arrow.visit_mut_children_with(this));
        let vars = match &*arrow.body {
            ast::ArrowFunctionBody::FunctionBody(body) => kept_vars(&body.stmts),
            ast::ArrowFunctionBody::Expr(_) => None,
        };
        if let Some(vars) = vars {
            self.found = true;
            Names::inside(vars, Holder::Vars, &mut self.next).visit_mut_arrow_expr(arrow);
        }
    }

    fn visit_mut_class(&mut self, class: &mut ast::Class) {
        self.within(true, |this| class.visit_mut_children_with(this));
    }

    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        statement.visit_mut_children_with(self);
        if self.strict || !matches!(statement, ast::Stmt::With(_)) {
            return;
        }
        let ast::Stmt::With(with) = std::mem::replace(statement, empty()) else { return };
        self.found = true;
        let object = format!("%with{}", self.next);
        self.next += 1;
        let mut names = Names { nested: false, ..Names::inside(object, Holder::With, &mut self.next) };
        let mut body = *with.body;
        body.visit_mut_with(&mut names);
        let made = call_at(with.obj.span(), "%with_object", [with.obj]);
        let mut stmts = vec![declaration(ast::VarDeclKind::Const, vec![declarator(binding(&names.object), Some(made), DUMMY_SP)])];
        let temps = names.temps.pop().unwrap_or_default();
        stmts.extend((!temps.is_empty()).then(|| declare_temps(ast::VarDeclKind::Let, temps)));
        stmts.extend((!names.hoisted.is_empty()).then(|| var_temps(names.hoisted)));
        // Its value is its body's, or `undefined`: not that of what is before it.
        stmts.push(ast::Stmt::Expr(ast::ExprStmt { span: DUMMY_SP, expr: Box::new(void()) }));
        stmts.push(body);
        *statement = ast::Stmt::Block(ast::BlockStmt { span: with.span, stmts, ..Default::default() });
    }
}

/// What the object names are looked up on is.
#[derive(Clone, Copy)]
pub(crate) enum Holder<'g> {
    /// A `with`'s: `this` for the functions called by their names alone.
    With,
    /// The one a function keeps the `var`s of its `eval`s in.
    Vars,
    /// The one with what eval code is given, which has those names for sure.
    Given(&'g Given<'g>),
}

/// Rewrites the names in one `with`'s body, or another code whose names an object may have.
pub(crate) struct Names<'n> {
    /// The `const` that holds the object.
    object: String,
    holder: Holder<'n>,
    next: &'n mut u32,
    /// The names the scopes between the `with` and here bind, innermost last.
    shadowed: Vec<Vec<String>>,
    /// In a function of the body, whose `var`s are its own.
    nested: bool,
    /// What the body declares with `var`: the function's around, but written through the object.
    hoisted: Vec<String>,
    /// Per function (the one around the `with` first): temporaries.
    temps: Vec<Vec<String>>,
}

impl<'n> Names<'n> {
    /// For code whose `var`s are its own.
    pub(crate) fn inside(object: String, holder: Holder<'n>, next: &'n mut u32) -> Self {
        Names { object, holder, next, shadowed: Vec::new(), nested: true, hoisted: Vec::new(), temps: vec![Vec::new()] }
    }
}

impl Names<'_> {
    /// Whether the object is asked for `name`.
    fn asks(&self, name: &ast::Ident) -> bool {
        let known = match self.holder {
            Holder::Given(given) => given.kind(&name.sym).is_some(),
            Holder::With | Holder::Vars => !name.sym.starts_with('%'),
        };
        known && !self.shadowed.iter().any(|scope| scope.iter().any(|shadow| *shadow == *name.sym))
    }

    /// The name `expr` is, if the object is asked for it.
    fn asked(&self, expr: &ast::Expr) -> Option<ast::Ident> {
        match expr.unwrap_parens() {
            ast::Expr::Ident(name) if self.asks(name) => Some(name.clone()),
            _ => None,
        }
    }

    fn scoped(&mut self, names: Vec<String>, visit: impl FnOnce(&mut Self)) {
        self.shadowed.push(names);
        visit(self);
        self.shadowed.pop();
    }

    /// `visit` in a function of its own; the temporaries it needs.
    pub(crate) fn function(&mut self, names: Vec<String>, visit: impl FnOnce(&mut Self)) -> Vec<String> {
        let nested = std::mem::replace(&mut self.nested, true);
        self.temps.push(Vec::new());
        self.scoped(names, visit);
        self.nested = nested;
        self.temps.pop().unwrap_or_default()
    }

    fn temp(&mut self) -> String {
        let name = format!("%held{}", self.next);
        *self.next += 1;
        if let Some(temps) = self.temps.last_mut() {
            temps.push(name.clone());
        }
        name
    }

    fn has(&self, name: &ast::Ident) -> Box<ast::Expr> {
        call("%with_has", [ident(&self.object), text(&name.sym)])
    }

    /// `object.name`.
    fn member(&self, name: &ast::Ident) -> ast::MemberExpr {
        ast::MemberExpr {
            span: name.span,
            obj: ident(&self.object),
            prop: ast::MemberProp::Ident(ast::IdentName::new(name.sym.clone(), name.span)),
        }
    }

    /// `has(name) ? object.name : name`, each as `make` has it.
    fn either(&self, name: &ast::Ident, make: impl Fn(Box<ast::Expr>) -> ast::Expr) -> ast::Expr {
        if let Holder::Given(given) = self.holder {
            return make(crate::eval::read(given, &name.sym, name.span));
        }
        let own = make(Box::new(ast::Expr::Member(self.member(name))));
        *cond(self.has(name), Box::new(own), Box::new(make(Box::new(ast::Expr::Ident(name.clone())))))
    }

    /// A property whose setter writes `name`, where a pattern or a loop's head writes.
    fn target(&self, name: &ast::Ident) -> ast::Expr {
        let value = "%value0";
        let write = ast::Expr::Arrow(ast::ArrowExpr {
            params: vec![binding(value)],
            body: Box::new(ast::ArrowFunctionBody::Expr(self.store(name.span, name, value))),
            ..Default::default()
        });
        ast::Expr::Member(ast::MemberExpr {
            span: name.span,
            obj: call("%with_target", [Box::new(write)]),
            prop: ast::MemberProp::Ident(ast::IdentName::new("value".into(), DUMMY_SP)),
        })
    }

    /// `name = held`.
    fn store(&self, span: Span, name: &ast::Ident, held: &str) -> Box<ast::Expr> {
        let own = assign(span, ast::Expr::Member(self.member(name)), ident(held));
        if let Holder::Given(_) = self.holder {
            return own;
        }
        cond(self.has(name), own, assign(span, ast::Expr::Ident(name.clone()), ident(held)))
    }

    /// `name op= value`. As in V8, the object is asked again for each read and write, and
    /// for a write after the value is there.
    fn write(&mut self, span: Span, op: ast::AssignOp, name: &ast::Ident, value: Box<ast::Expr>) -> ast::Expr {
        if let Holder::Given(_) = self.holder {
            let left = ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(self.member(name)));
            return ast::Expr::Assign(ast::AssignExpr { span, op, left, right: named(name, value) });
        }
        let held = self.temp();
        let store = self.store(span, name, &held);
        let Some(op) = op.to_update() else {
            return sequence(span, vec![set(&held, named(name, value)), store]);
        };
        let left = Box::new(self.either(name, |place| *place));
        if matches!(op, ast::BinaryOp::LogicalAnd | ast::BinaryOp::LogicalOr | ast::BinaryOp::NullishCoalescing) {
            let right = Box::new(sequence(span, vec![set(&held, named(name, value)), store]));
            return ast::Expr::Paren(ast::ParenExpr { span, expr: Box::new(ast::Expr::Bin(ast::BinExpr { span, op, left, right })) });
        }
        let value = Box::new(ast::Expr::Bin(ast::BinExpr { span, op, left, right: value }));
        sequence(span, vec![set(&held, value), store])
    }

    /// `name++` and the like.
    fn update(&mut self, update: &ast::UpdateExpr, name: &ast::Ident) -> ast::Expr {
        if let Holder::Given(_) = self.holder {
            return ast::Expr::Update(ast::UpdateExpr { arg: Box::new(ast::Expr::Member(self.member(name))), ..update.clone() });
        }
        let (held, old) = (self.temp(), self.temp());
        let span = update.span;
        let read = set(&held, Box::new(self.either(name, |place| *place)));
        let step = set(&old, Box::new(ast::Expr::Update(ast::UpdateExpr { arg: ident(&held), ..update.clone() })));
        sequence(span, vec![read, step, self.store(span, name, &held), ident(&old)])
    }

    /// `delete name` in eval code, for a name it is given: only the `var` of another `eval`, or
    /// what a `with` has, goes.
    fn delete_given(&self, given: &Given<'_>, span: Span, name: &ast::Ident) -> ast::Expr {
        let mut value = Box::new(ast::Expr::Lit(ast::Lit::Bool(ast::Bool { span, value: false })));
        if given.kind(&name.sym) == Some(Kind::Outside) {
            for object in given.objects().collect::<Vec<_>>().into_iter().rev() {
                let member = ast::MemberExpr { span, obj: ident(&object), prop: ast::MemberProp::Ident(ast::IdentName::new(name.sym.clone(), name.span)) };
                let gone = ast::Expr::Unary(ast::UnaryExpr { span, op: ast::UnaryOp::Delete, arg: Box::new(ast::Expr::Member(member)) });
                value = cond(call("%with_has", [ident(&object), text(&name.sym)]), Box::new(gone), value);
            }
        }
        *value
    }

    /// `var` declarations of the function around the `with`: their names, and the writes.
    fn hoist(&mut self, declaration: &mut ast::VarDecl) -> Option<Box<ast::Expr>> {
        self.hoisted.extend(param_names(declaration.decls.iter().map(|declarator| &declarator.name)));
        let mut writes = Vec::new();
        for declarator in std::mem::take(&mut declaration.decls) {
            let Some(init) = declarator.init else { continue };
            let left = match declarator.name {
                ast::Pat::Ident(name) => ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ast::Ident::from(name).into())),
                ast::Pat::Array(array) => ast::AssignTarget::Pat(ast::AssignTargetPat::Array(array)),
                ast::Pat::Object(object) => ast::AssignTarget::Pat(ast::AssignTargetPat::Object(object)),
                _ => continue,
            };
            let mut write =
                Box::new(ast::Expr::Assign(ast::AssignExpr { span: declarator.span, op: ast::AssignOp::Assign, left, right: init }));
            write.visit_mut_with(self);
            writes.push(write);
        }
        (!writes.is_empty()).then(|| Box::new(sequence(declaration.span, writes)))
    }

    /// Whether `declaration` binds in the function around the `with`.
    fn hoists(&self, declaration: &ast::VarDecl) -> bool {
        !self.nested && declaration.kind == ast::VarDeclKind::Var
    }

    /// The name a `for...in` or `for...of` head writes to, taken out of it: each value is
    /// held in a `const`, and stored at the start of the body.
    fn head(&mut self, head: &mut ast::ForHead) -> Option<ast::Stmt> {
        if let ast::ForHead::VarDecl(declaration) = head
            && self.hoists(declaration)
            && let [declarator] = declaration.decls.as_slice()
        {
            self.hoisted.extend(param_names([&declarator.name]));
            *head = ast::ForHead::Pat(Box::new(declarator.name.clone()));
        }
        let ast::ForHead::Pat(pattern) = head else { return None };
        let name = match &**pattern {
            ast::Pat::Ident(name) if self.asks(&name.id) => name.id.clone(),
            ast::Pat::Expr(expr) => self.asked(expr)?,
            _ => return None,
        };
        let held = format!("%held{}", self.next);
        *self.next += 1;
        *head = ast::ForHead::VarDecl(Box::new(ast::VarDecl {
            kind: ast::VarDeclKind::Const,
            decls: vec![declarator(binding(&held), None, DUMMY_SP)],
            ..Default::default()
        }));
        Some(ast::Stmt::Expr(ast::ExprStmt { span: name.span, expr: self.store(name.span, &name, &held) }))
    }

    /// `body` after `store`.
    fn stored(store: Option<ast::Stmt>, body: &mut ast::Stmt) {
        if let Some(store) = store {
            let rest = std::mem::replace(body, empty());
            *body = ast::Stmt::Block(ast::BlockStmt { span: rest.span(), stmts: vec![store, rest], ..Default::default() });
        }
    }
}

impl VisitMut for Names<'_> {
    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        match expr {
            ast::Expr::Ident(name) => {
                if self.asks(name) {
                    *expr = self.either(&name.clone(), |place| *place);
                }
                return;
            }
            // `f(x)`: the object is `this` when it has `f`. A direct `eval` stays one.
            ast::Expr::Call(called) => {
                // An `eval` here looks names up on the object as well (see [crate::eval]).
                if let ast::Callee::Expr(callee) = &called.callee
                    && matches!(&**callee, ast::Expr::Ident(name) if name.sym == "%scope_objects")
                {
                    let with = match self.holder {
                        Holder::With => true,
                        Holder::Vars => false,
                        Holder::Given(_) => return,
                    };
                    let with = Box::new(ast::Expr::Lit(ast::Lit::Bool(ast::Bool { span: DUMMY_SP, value: with })));
                    called.args.extend([arg(ident(&self.object)), arg(with)]);
                    return;
                }
                if let ast::Callee::Expr(callee) = &called.callee
                    && let Some(name) = self.asked(callee)
                    && name.sym != "eval"
                {
                    let (function, this) = if let Holder::With = self.holder {
                        let found = self.temp();
                        let own = Box::new(ast::Expr::Member(self.member(&name)));
                        let function = cond(set(&found, self.has(&name)), own, Box::new(ast::Expr::Ident(name)));
                        (function, cond(ident(&found), ident(&self.object), ident("undefined")))
                    } else {
                        (Box::new(self.either(&name, |place| *place)), Box::new(void()))
                    };
                    called.args.visit_mut_with(self);
                    let args = [arg(function), arg(this)].into_iter().chain(std::mem::take(&mut called.args)).collect();
                    called.callee = ast::Callee::Expr(ident("%with_call"));
                    called.args = args;
                    return;
                }
            }
            ast::Expr::TaggedTpl(tagged) => {
                if let Some(name) = self.asked(&tagged.tag) {
                    tagged.tpl.visit_mut_with(self);
                    let tagged = tagged.clone();
                    *expr = self.either(&name, |tag| ast::Expr::TaggedTpl(ast::TaggedTpl { tag, ..tagged.clone() }));
                    return;
                }
            }
            ast::Expr::Unary(unary) if matches!(unary.op, ast::UnaryOp::TypeOf | ast::UnaryOp::Delete) => {
                if let Some(name) = self.asked(&unary.arg) {
                    let (span, op) = (unary.span, unary.op);
                    if let (Holder::Given(given), ast::UnaryOp::Delete) = (self.holder, op) {
                        *expr = self.delete_given(given, span, &name);
                        return;
                    }
                    *expr = self.either(&name, |arg| ast::Expr::Unary(ast::UnaryExpr { span, op, arg }));
                    return;
                }
            }
            ast::Expr::Update(update) => {
                if let Some(name) = self.asked(&update.arg) {
                    *expr = self.update(&update.clone(), &name);
                    return;
                }
            }
            ast::Expr::Assign(written) => {
                let name = match &written.left {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => Some(name.id.clone()),
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(paren)) => self.asked(&paren.expr),
                    _ => None,
                };
                if let Some(name) = name.filter(|name| self.asks(name)) {
                    written.right.visit_mut_with(self);
                    let value = std::mem::replace(&mut written.right, ident("undefined"));
                    *expr = self.write(written.span, written.op, &name, value);
                    return;
                }
            }
            _ => {}
        }
        expr.visit_mut_children_with(self);
    }

    // Declared names are shadows, so only what is assigned gets here.
    fn visit_mut_pat(&mut self, pat: &mut ast::Pat) {
        if let ast::Pat::Ident(name) = pat {
            if self.asks(&name.id) {
                *pat = ast::Pat::Expr(Box::new(self.target(&name.id)));
            }
            return;
        }
        pat.visit_mut_children_with(self);
    }

    fn visit_mut_object_pat_prop(&mut self, prop: &mut ast::ObjectPatProp) {
        if let ast::ObjectPatProp::Assign(assigned) = prop
            && self.asks(&assigned.key.id)
        {
            let name = assigned.key.id.clone();
            let target = Box::new(ast::Pat::Expr(Box::new(self.target(&name))));
            let value = match assigned.value.take() {
                Some(mut default) => {
                    default.visit_mut_with(self);
                    Box::new(ast::Pat::Assign(ast::AssignPat { span: DUMMY_SP, left: target, right: named(&name, default) }))
                }
                None => target,
            };
            let key = ast::PropName::Ident(ast::IdentName::new(name.sym, name.span));
            *prop = ast::ObjectPatProp::KeyValue(ast::KeyValuePatProp { key, value });
            return;
        }
        prop.visit_mut_children_with(self);
    }

    fn visit_mut_prop(&mut self, prop: &mut ast::Prop) {
        if let ast::Prop::Shorthand(name) = prop
            && self.asks(name)
        {
            let key = ast::PropName::Ident(ast::IdentName::new(name.sym.clone(), name.span));
            *prop = ast::Prop::KeyValue(ast::KeyValueProp { key, value: Box::new(self.either(name, |place| *place)) });
            return;
        }
        prop.visit_mut_children_with(self);
    }

    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        if let ast::Stmt::Decl(ast::Decl::Var(declaration)) = statement
            && self.hoists(declaration)
        {
            let span = declaration.span;
            *statement = match self.hoist(declaration) {
                Some(expr) => ast::Stmt::Expr(ast::ExprStmt { span, expr }),
                None => empty(),
            };
            return;
        }
        statement.visit_mut_children_with(self);
    }

    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        let mut names = param_names(function.params.iter().map(|param| &param.pat));
        names.push("arguments".into());
        let temps = self.function(names, |this| {
            function.params.visit_mut_with(this);
            // What the body declares, the parameters do not see.
            let names = function.body.iter().flat_map(|body| declared_names(&body.stmts, true)).collect();
            this.scoped(names, |this| function.body.visit_mut_with(this));
        });
        if let Some(body) = &mut function.body {
            declare(&mut body.stmts, temps);
        }
    }

    fn visit_mut_constructor(&mut self, constructor: &mut ast::Constructor) {
        let mut names = param_names(constructor.params.iter().filter_map(|param| match param {
            ast::ParamOrTsParamProp::Param(param) => Some(&param.pat),
            ast::ParamOrTsParamProp::TsParamProp(_) => None,
        }));
        names.extend(constructor.body.iter().flat_map(|body| declared_names(&body.stmts, true)));
        names.push("arguments".into());
        let temps = self.function(names, |this| constructor.visit_mut_children_with(this));
        if let Some(body) = &mut constructor.body {
            declare(&mut body.stmts, temps);
        }
    }

    fn visit_mut_arrow_expr(&mut self, arrow: &mut ast::ArrowExpr) {
        let temps = self.function(param_names(arrow.params.iter()), |this| {
            arrow.params.visit_mut_with(this);
            let names = match &*arrow.body {
                ast::ArrowFunctionBody::FunctionBody(body) => declared_names(&body.stmts, true),
                ast::ArrowFunctionBody::Expr(_) => Vec::new(),
            };
            this.scoped(names, |this| arrow.body.visit_mut_with(this));
        });
        if !temps.is_empty() {
            declare(block_body(arrow), temps);
        }
    }

    fn visit_mut_fn_expr(&mut self, expression: &mut ast::FnExpr) {
        let names = expression.ident.iter().map(|name| name.sym.to_string()).collect();
        self.scoped(names, |this| expression.function.visit_mut_with(this));
    }

    fn visit_mut_class_expr(&mut self, expression: &mut ast::ClassExpr) {
        let names = expression.ident.iter().map(|name| name.sym.to_string()).collect();
        self.scoped(names, |this| expression.class.visit_mut_with(this));
    }

    fn visit_mut_block_stmt(&mut self, block: &mut ast::BlockStmt) {
        let names = declared_names(&block.stmts, false);
        self.scoped(names, |this| block.visit_mut_children_with(this));
    }

    fn visit_mut_catch_clause(&mut self, clause: &mut ast::CatchClause) {
        let names = param_names(clause.param.iter());
        self.scoped(names, |this| clause.visit_mut_children_with(this));
    }

    fn visit_mut_switch_stmt(&mut self, statement: &mut ast::SwitchStmt) {
        statement.discriminant.visit_mut_with(self);
        let names = statement.cases.iter().flat_map(|case| declared_names(&case.cons, false)).collect();
        self.scoped(names, |this| statement.cases.visit_mut_with(this));
    }

    fn visit_mut_for_stmt(&mut self, statement: &mut ast::ForStmt) {
        let mut names = Vec::new();
        if let Some(ast::VarDeclOrExpr::VarDecl(declaration)) = &mut statement.init {
            if self.hoists(declaration) {
                // Rewritten already, unlike the rest of the statement.
                let init = self.hoist(declaration).map(ast::VarDeclOrExpr::Expr);
                statement.init = None;
                statement.visit_mut_children_with(self);
                statement.init = init;
                return;
            }
            if declaration.kind != ast::VarDeclKind::Var {
                names = param_names(declaration.decls.iter().map(|declarator| &declarator.name));
            }
        }
        self.scoped(names, |this| statement.visit_mut_children_with(this));
    }

    fn visit_mut_for_in_stmt(&mut self, statement: &mut ast::ForInStmt) {
        let store = self.head(&mut statement.left);
        let names = lexical_head(&statement.left);
        self.scoped(names, |this| statement.visit_mut_children_with(this));
        Self::stored(store, &mut statement.body);
    }

    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        let store = self.head(&mut statement.left);
        let names = lexical_head(&statement.left);
        self.scoped(names, |this| statement.visit_mut_children_with(this));
        Self::stored(store, &mut statement.body);
    }
}

/// The name the program calls, when `callee` may be a property of an object of the compiler's.
pub(crate) fn called_name(callee: &ast::Expr) -> Option<&str> {
    match callee {
        ast::Expr::Cond(either) => match &*either.cons {
            ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Ident(name), .. }) => {
                matches!(&**obj, ast::Expr::Ident(object) if object.sym.starts_with('%')).then_some(&*name.sym)
            }
            _ => None,
        },
        _ => None,
    }
}

/// `void 0`: a program may have an `undefined` of its own.
fn void() -> ast::Expr {
    let zero = Box::new(ast::Expr::Lit(ast::Lit::Num(ast::Number { span: DUMMY_SP, value: 0.0, raw: None })));
    ast::Expr::Unary(ast::UnaryExpr { span: DUMMY_SP, op: ast::UnaryOp::Void, arg: zero })
}

fn empty() -> ast::Stmt {
    ast::Stmt::Empty(ast::EmptyStmt { span: DUMMY_SP })
}

/// Declares `temps` in a function's body, after its directives.
pub(crate) fn declare(body: &mut Vec<ast::Stmt>, temps: Vec<String>) {
    if temps.is_empty() {
        return;
    }
    let at = body.iter().position(|statement| !is_directive(statement)).unwrap_or(body.len());
    body.insert(at, var_temps(temps));
}

pub(crate) fn text(value: &str) -> Box<ast::Expr> {
    Box::new(ast::Expr::Lit(ast::Lit::Str(value.into())))
}

pub(crate) fn sequence(span: Span, exprs: Vec<Box<ast::Expr>>) -> ast::Expr {
    ast::Expr::Paren(ast::ParenExpr { span, expr: Box::new(ast::Expr::Seq(ast::SeqExpr { span, exprs })) })
}

/// `place = value`, `place` a name or a member.
fn assign(span: Span, place: ast::Expr, value: Box<ast::Expr>) -> Box<ast::Expr> {
    let left = match place {
        ast::Expr::Ident(name) => ast::SimpleAssignTarget::Ident(name.into()),
        ast::Expr::Member(member) => ast::SimpleAssignTarget::Member(member),
        _ => unreachable!("a name or a member"),
    };
    Box::new(ast::Expr::Assign(ast::AssignExpr { span, op: ast::AssignOp::Assign, left: ast::AssignTarget::Simple(left), right: value }))
}

fn set(temp: &str, value: Box<ast::Expr>) -> Box<ast::Expr> {
    assign(DUMMY_SP, *ident(temp), value)
}

/// Names what `using` declares, before it is rewritten as calls.
pub(crate) struct Used;

impl VisitMut for Used {
    fn visit_mut_using_decl(&mut self, using: &mut ast::UsingDecl) {
        using.visit_mut_children_with(self);
        for item in &mut using.decls {
            if let ast::Pat::Ident(name) = &item.name
                && let Some(value) = item.init.take()
            {
                item.init = Some(named(&name.id, value));
            }
        }
    }

    /// `for (using x of xs) body` is `for (const %used of xs) { using x = %used; body }`: the
    /// transform gives a loop of a file's top level one `var x` for all its turns.
    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        let names = lexical_head(&statement.left);
        if let ast::ForHead::UsingDecl(using) = &mut statement.left {
            let mut using = std::mem::replace(using, Box::new(ast::UsingDecl::dummy()));
            without(&mut statement.right, names);
            for item in &mut using.decls {
                item.init = Some(ident("%used"));
            }
            let head = ast::VarDecl { kind: ast::VarDeclKind::Const, decls: vec![declarator(binding("%used"), None, DUMMY_SP)], ..Default::default() };
            statement.left = ast::ForHead::VarDecl(Box::new(head));
            let body = std::mem::replace(&mut statement.body, Box::new(ast::Stmt::Empty(ast::EmptyStmt { span: DUMMY_SP })));
            let stmts = vec![ast::Stmt::Decl(ast::Decl::Using(using)), *body];
            *statement.body = ast::Stmt::Block(ast::BlockStmt { stmts, ..Default::default() });
        }
        statement.visit_mut_children_with(self);
    }
}

/// `value`, named `name` when it is a function or class without a name.
pub(crate) fn named(name: &ast::Ident, value: Box<ast::Expr>) -> Box<ast::Expr> {
    let anonymous = match value.unwrap_parens() {
        ast::Expr::Arrow(_) => true,
        ast::Expr::Fn(function) => function.ident.is_none(),
        ast::Expr::Class(class) => class.ident.is_none(),
        _ => false,
    };
    if anonymous { call("%named", [text(&name.sym), value]) } else { value }
}
