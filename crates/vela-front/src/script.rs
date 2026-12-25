//! The top level of a classic script, whose names are the context's rather than the code's
//! (GlobalDeclarationInstantiation), before destructuring is lowered (see [crate::desugar]):
//!
//! ```text
//! var a = 1; let b = 2; function f() {}
//! ```
//!
//! is
//!
//! ```text
//! %script_declare(["b"], ["f"], ["a"], false), %script_function("f", function () {}, false), %script_vars(["a"], false);
//! a = 1; %script_let("b", 2, true);
//! ```
//!
//! and nothing in the script declares `a`, `b` or `f`, so each read and write of them asks the
//! context, where other scripts see them too. Compiled so, a script keeps nothing between
//! two runs, whatever context each is in.

use std::borrow::Cow;

use swc_common::{DUMMY_SP, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_visit::{VisitMut, VisitMutWith};

use crate::desugar::{arg, binding, call, declaration, declarator, ident};
use crate::eval::{Given, Kind, is_directive};
use crate::with::{named, sequence, text};

/// Rewrites a script's top level. `lexical`: its `let`, `const` and `class` are the
/// context's as well; eval code's are its own, and what it declares may be deleted. What the
/// compiler keeps for the former is a run's own, in a block: the code runs more than once.
pub(crate) fn lower(statements: &mut Vec<ast::Stmt>, lexical: bool) -> Result<(), (Span, Cow<'static, str>)> {
    declare(statements, &if lexical { Keeps::Nothing } else { Keeps::Lexicals })?;
    if lexical {
        let directives = statements.iter().take_while(|statement| is_directive(statement)).count();
        let stmts = statements.split_off(directives);
        if !stmts.is_empty() {
            statements.push(ast::Stmt::Block(ast::BlockStmt { stmts, ..Default::default() }));
        }
    }
    Ok(())
}

/// What of its declarations a script keeps to itself.
pub(crate) enum Keeps<'g> {
    /// All are the context's.
    Nothing,
    /// Its `let`, `const` and `class`: global eval code.
    Lexicals,
    /// Those as well, and the others are the function's whose direct `eval` it is: they are
    /// among the names given, or go to the object of this name. Without one it keeps them.
    Given(&'g Given<'g>, Option<&'g str>),
    /// Strict eval code.
    All,
}

/// Has what the top level declares be where `keeps` says.
pub(crate) fn declare(statements: &mut Vec<ast::Stmt>, keeps: &Keeps<'_>) -> Result<(), (Span, Cow<'static, str>)> {
    let names = Names::of(statements);
    names.check()?;
    let (given, object) = match keeps {
        Keeps::Nothing | Keeps::Lexicals | Keeps::All => (None, None),
        Keeps::Given(given, object) => (Some(*given), *object),
    };
    let own = |name: &str| given.is_some_and(|given| given.kind(name) == Some(Kind::Own));
    let declared = || names.functions.iter().map(|name| &*name.sym).chain(names.vars.iter().map(String::as_str));
    let twice = || {
        let vars = crate::desugar::hoisted_names(statements, false);
        names.functions.iter().any(|made| vars.iter().any(|name| *made.sym == **name))
    };
    let inside = matches!(keeps, Keeps::All | Keeps::Given(..));
    // They stay as they are when nothing of the function's is among them. A `var` that is a
    // function too would be refused there.
    if inside && object.is_none() && !declared().any(own) && !twice() {
        return Ok(());
    }
    let lexical = matches!(keeps, Keeps::Nothing);
    let mut functions: Vec<(ast::Ident, Box<ast::Function>)> = Vec::new();
    for statement in std::mem::take(statements) {
        match statement {
            // The last one of a name is its value from the start.
            ast::Stmt::Decl(ast::Decl::Fn(made)) => {
                functions.retain(|(name, _)| name.sym != made.ident.sym);
                functions.push((made.ident, made.function));
            }
            ast::Stmt::Decl(ast::Decl::Class(made)) if lexical => {
                let class = ast::Expr::Class(ast::ClassExpr { ident: Some(made.ident.clone()), class: made.class });
                statements.push(quiet(vec![initialize(&made.ident, Box::new(class), true)]));
            }
            ast::Stmt::Decl(ast::Decl::Var(made)) if lexical && made.kind != ast::VarDeclKind::Var => {
                let mutable = made.kind == ast::VarDeclKind::Let;
                statements.push(quiet(made.decls.into_iter().map(|item| lexical_write(item, mutable)).collect()));
            }
            mut other => {
                other.visit_mut_with(&mut Vars);
                statements.push(other);
            }
        }
    }
    let deletable = || Box::new(ast::Expr::Lit(ast::Lit::Bool(ast::Bool { span: DUMMY_SP, value: !lexical })));
    let lexicals = names.lexicals.iter().filter(|_| lexical).map(|name| &*name.sym);
    let declared = [list(lexicals), list(functions.iter().map(|(name, _)| &*name.sym)), list(names.vars.iter().map(String::as_str)), deletable()];
    if !lexical && functions.is_empty() && names.vars.is_empty() || names.is_empty() {
        return Ok(());
    }
    if inside {
        let new = |name: &&str| !own(name);
        let vars: Vec<&str> = names.vars.iter().map(String::as_str).filter(new).collect();
        let made: Vec<&str> = functions.iter().map(|(name, _)| &*name.sym).filter(new).collect();
        let mut first = Vec::new();
        if let Some(object) = object
            && !vars.is_empty()
        {
            first.push(call("%eval_declare", [ident(object), list(vars.iter().copied())]));
        }
        let kept: Vec<String> = vars.iter().chain(&made).filter(|_| object.is_none()).map(|name| name.to_string()).collect();
        for (name, function) in functions {
            let value = Box::new(ast::Expr::Fn(ast::FnExpr { ident: None, function }));
            first.push(match object {
                Some(object) if !own(&name.sym) => call("%eval_var", [ident(object), text(&name.sym), named(&name, value)]),
                _ => write(DUMMY_SP, ast::Pat::Ident(name.clone().into()), named(&name, value)),
            });
        }
        if !first.is_empty() {
            statements.insert(0, quiet(first));
        }
        if !kept.is_empty() {
            statements.insert(0, crate::desugar::var_temps(kept));
        }
        return Ok(());
    }
    let mut first = vec![call("%script_declare", declared)];
    for (name, function) in functions {
        let value = named(&name, Box::new(ast::Expr::Fn(ast::FnExpr { ident: None, function })));
        first.push(call("%script_function", [text(&name.sym), value, deletable()]));
    }
    if !names.vars.is_empty() {
        first.push(call("%script_vars", [list(names.vars.iter().map(String::as_str)), deletable()]));
    }
    statements.insert(0, quiet(first));
    Ok(())
}

/// What a script's top level declares.
struct Names {
    lexicals: Vec<ast::Ident>,
    functions: Vec<ast::Ident>,
    /// Without those that are functions too.
    vars: Vec<String>,
}

impl Names {
    fn of(statements: &[ast::Stmt]) -> Self {
        let mut names = Self { lexicals: Vec::new(), functions: Vec::new(), vars: Vec::new() };
        for statement in statements {
            match statement {
                ast::Stmt::Decl(ast::Decl::Fn(made)) => names.functions.push(made.ident.clone()),
                ast::Stmt::Decl(ast::Decl::Class(made)) => names.lexicals.push(made.ident.clone()),
                ast::Stmt::Decl(ast::Decl::Var(made)) if made.kind != ast::VarDeclKind::Var => {
                    names.lexicals.extend(made.decls.iter().flat_map(|item| crate::lint::pattern_names(&item.name)).cloned());
                }
                _ => {}
            }
        }
        // The compiler's own start with `%`.
        names.lexicals.retain(|name| !name.sym.starts_with('%'));
        for name in crate::desugar::hoisted_names(statements, false) {
            if !name.starts_with('%') && !names.vars.contains(&name) && !names.functions.iter().any(|function| *function.sym == *name) {
                names.vars.push(name);
            }
        }
        names
    }

    fn is_empty(&self) -> bool {
        self.lexicals.is_empty() && self.functions.is_empty() && self.vars.is_empty()
    }

    /// A `let`, `const` or `class` may not share its name.
    fn check(&self) -> Result<(), (Span, Cow<'static, str>)> {
        for (at, name) in self.lexicals.iter().enumerate() {
            let twice = self.lexicals[..at].iter().any(|other| other.sym == name.sym);
            let function = self.functions.iter().find(|function| function.sym == name.sym);
            if twice || function.is_some() || self.vars.iter().any(|var| **var == *name.sym) {
                let span = function.map_or(name.span, |function| function.span.max(name.span));
                return Err((span, format!("SyntaxError: Identifier '{}' has already been declared", name.sym).into()));
            }
        }
        Ok(())
    }
}

/// A statement that evaluates `exprs` and leaves the script's completion value alone.
fn quiet(exprs: Vec<Box<ast::Expr>>) -> ast::Stmt {
    let value = ast::Expr::Unary(ast::UnaryExpr { span: DUMMY_SP, op: ast::UnaryOp::Void, arg: Box::new(sequence(DUMMY_SP, exprs)) });
    let kept = declaration(ast::VarDeclKind::Const, vec![declarator(binding("%script0"), Some(Box::new(value)), DUMMY_SP)]);
    ast::Stmt::Block(ast::BlockStmt { stmts: vec![kept], ..Default::default() })
}

fn list<'n>(names: impl Iterator<Item = &'n str>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Array(ast::ArrayLit { span: DUMMY_SP, elems: names.map(|name| Some(arg(text(name)))).collect() }))
}

/// Gives the context's `name` its first value.
fn initialize(name: &ast::Ident, value: Box<ast::Expr>, mutable: bool) -> Box<ast::Expr> {
    let mutable = Box::new(ast::Expr::Lit(ast::Lit::Bool(ast::Bool { span: DUMMY_SP, value: mutable })));
    call("%script_let", [text(&name.sym), value, mutable])
}

/// What `let` or `const` does for one of its patterns.
fn lexical_write(item: ast::VarDeclarator, mutable: bool) -> Box<ast::Expr> {
    let value = item.init.unwrap_or_else(|| ident("undefined"));
    match item.name {
        ast::Pat::Ident(name) => initialize(&name.id, named(&name.id, value), mutable),
        mut pattern => {
            pattern.visit_mut_with(&mut Targets { mutable });
            write(item.span, pattern, value)
        }
    }
}

/// `pattern = value`.
fn write(span: Span, pattern: ast::Pat, value: Box<ast::Expr>) -> Box<ast::Expr> {
    let left = match pattern {
        ast::Pat::Ident(name) => ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name.id.into())),
        ast::Pat::Array(array) => ast::AssignTarget::Pat(ast::AssignTargetPat::Array(array)),
        ast::Pat::Object(object) => ast::AssignTarget::Pat(ast::AssignTargetPat::Object(object)),
        _ => return value,
    };
    Box::new(ast::Expr::Assign(ast::AssignExpr { span, op: ast::AssignOp::Assign, left, right: value }))
}

/// Makes each name a pattern binds one that [initialize]s.
struct Targets {
    mutable: bool,
}

impl Targets {
    /// A property whose setter does.
    fn target(&self, name: &ast::Ident) -> ast::Expr {
        let value = "%value0";
        let write = ast::Expr::Arrow(ast::ArrowExpr {
            params: vec![binding(value)],
            body: Box::new(ast::ArrowFunctionBody::Expr(initialize(name, ident(value), self.mutable))),
            ..Default::default()
        });
        ast::Expr::Member(ast::MemberExpr {
            span: name.span,
            obj: call("%with_target", [Box::new(write)]),
            prop: ast::MemberProp::Ident(ast::IdentName::new("value".into(), DUMMY_SP)),
        })
    }
}

impl VisitMut for Targets {
    fn visit_mut_pat(&mut self, pattern: &mut ast::Pat) {
        if let ast::Pat::Ident(name) = pattern {
            *pattern = ast::Pat::Expr(Box::new(self.target(&name.id)));
            return;
        }
        pattern.visit_mut_children_with(self);
    }

    fn visit_mut_assign_pat(&mut self, pattern: &mut ast::AssignPat) {
        if let ast::Pat::Ident(name) = &*pattern.left {
            let default = std::mem::replace(&mut pattern.right, ident("undefined"));
            pattern.right = named(&name.id, default);
        }
        pattern.visit_mut_children_with(self);
    }

    fn visit_mut_object_pat_prop(&mut self, prop: &mut ast::ObjectPatProp) {
        if let ast::ObjectPatProp::Assign(assigned) = prop {
            let name = assigned.key.id.clone();
            let target = Box::new(ast::Pat::Expr(Box::new(self.target(&name))));
            let value = match assigned.value.take() {
                Some(default) => Box::new(ast::Pat::Assign(ast::AssignPat { span: DUMMY_SP, left: target, right: named(&name, default) })),
                None => target,
            };
            let key = ast::PropName::Ident(ast::IdentName::new(name.sym, name.span));
            *prop = ast::ObjectPatProp::KeyValue(ast::KeyValuePatProp { key, value });
            return;
        }
        prop.visit_mut_children_with(self);
    }

    fn visit_mut_expr(&mut self, _: &mut ast::Expr) {}
}

/// Makes the `var`s of a script, in its blocks and loops too, plain writes.
struct Vars;

impl Vars {
    fn writes(declaration: &mut ast::VarDecl) -> Option<Box<ast::Expr>> {
        let writes: Vec<_> = std::mem::take(&mut declaration.decls)
            .into_iter()
            .filter_map(|item| Some(write(item.span, item.name, item.init?)))
            .collect();
        (!writes.is_empty()).then(|| Box::new(sequence(declaration.span, writes)))
    }

    fn is_var(declaration: &ast::VarDecl) -> bool {
        declaration.kind == ast::VarDeclKind::Var && !declares_temporary(declaration)
    }

    /// The head of a `for...in` or `for...of`, and what `for (var x = 1 in o)` does first.
    fn head(head: &mut ast::ForHead) -> Option<Box<ast::Expr>> {
        let ast::ForHead::VarDecl(declaration) = head else { return None };
        if !Self::is_var(declaration) {
            return None;
        }
        let item = declaration.decls.pop()?;
        let first = item.init.map(|value| write(item.span, item.name.clone(), value));
        *head = ast::ForHead::Pat(Box::new(item.name));
        first
    }
}

/// Whether `declaration` is the compiler's own.
fn declares_temporary(declaration: &ast::VarDecl) -> bool {
    declaration.decls.iter().any(|item| matches!(&item.name, ast::Pat::Ident(name) if name.sym.starts_with('%')))
}

impl VisitMut for Vars {
    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        if let ast::Stmt::Decl(ast::Decl::Var(declaration)) = statement {
            if Self::is_var(declaration) {
                *statement = match Self::writes(declaration) {
                    Some(writes) => quiet(vec![writes]),
                    None => ast::Stmt::Empty(ast::EmptyStmt { span: declaration.span() }),
                };
            }
            return;
        }
        statement.visit_mut_children_with(self);
    }

    fn visit_mut_for_stmt(&mut self, statement: &mut ast::ForStmt) {
        if let Some(ast::VarDeclOrExpr::VarDecl(declaration)) = &mut statement.init
            && Self::is_var(declaration)
        {
            statement.init = Self::writes(declaration).map(ast::VarDeclOrExpr::Expr);
        }
        statement.body.visit_mut_with(self);
    }

    fn visit_mut_for_in_stmt(&mut self, statement: &mut ast::ForInStmt) {
        if let Some(first) = Self::head(&mut statement.left) {
            let right = std::mem::replace(&mut statement.right, ident("undefined"));
            statement.right = Box::new(sequence(right.span(), vec![first, right]));
        }
        statement.body.visit_mut_with(self);
    }

    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        Self::head(&mut statement.left);
        statement.body.visit_mut_with(self);
    }

    fn visit_mut_expr(&mut self, _: &mut ast::Expr) {}
    fn visit_mut_function(&mut self, _: &mut ast::Function) {}
    fn visit_mut_class(&mut self, _: &mut ast::Class) {}
}
