//! Destructuring, rewritten into plain bindings right after parsing, so the rest of the
//! front end only ever sees identifiers.
//!
//! `const {a, b: [c = 1], ...r} = e` becomes
//! `const %d0 = e, a = %d0.a, %d1 = %d0.b, %d2 = %iter_len(%d1), %d3 = %d1[0],
//! c = %d3 === undefined ? 1 : %d3, r = %rest(%d0, "a", "b")`. Names starting with `%`
//! cannot be written in source, so they never clash with the program's. Patterns in
//! parameters, `catch` and `for...of` heads become an ordinary name plus a `let` (or the
//! head's kind) at the top of the body; assignment patterns become a sequence of
//! assignments through temporaries declared with `var` in the enclosing function.
//!
//! Two calls stand for VM operations: `%iter_len(x)` checks that an array pattern's
//! value is iterable, and `%rest(o, names...)` builds an object rest.
//!
//! Array patterns read elements by index, as `for...of` does: for strings that gives
//! code units, not code points. A rest element copies the value into an array first.
//!
//! `for (k in o)` becomes `for (k of %for_in_keys(o))`. TypeScript `enum`s are rewritten
//! here too: `enum E { A, B = 5 }` becomes
//! `const E = { A: 0, "0": "A", B: 5, "5": "B" }`, its members evaluated at compile time.

use swc_common::{DUMMY_SP, Span, Spanned, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};

/// Rewrites every destructuring pattern in `body`.
pub(crate) fn patterns(body: &mut Vec<ast::ModuleItem>) -> Result<(), (Span, &'static str)> {
    let mut desugar = Desugar {
        next: 0,
        temps: vec![Vec::new()],
        error: None,
    };
    body.visit_mut_with(&mut desugar);
    if let Some(error) = desugar.error {
        return Err(error);
    }
    let temps = desugar.temps.pop().unwrap_or_default();
    if !temps.is_empty() {
        let at = body
            .iter()
            .position(|item| {
                !matches!(
                    item,
                    ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(_))
                )
            })
            .unwrap_or(body.len());
        body.insert(at, ast::ModuleItem::Stmt(var_temps(temps)));
    }
    Ok(())
}

struct Desugar {
    next: u32,
    /// Per enclosing function (the module first): temporaries assignment patterns need.
    temps: Vec<Vec<String>>,
    error: Option<(Span, &'static str)>,
}

/// Where one step of a pattern stores its value.
enum Target {
    /// A binding the pattern declares or assigns.
    Name(ast::Ident),
    /// An assignment pattern's member target, `[o.a] = ...`.
    Member(ast::MemberExpr),
    /// A temporary.
    Temp(String),
}

impl Desugar {
    fn fail(&mut self, span: Span, message: &'static str) {
        self.error.get_or_insert((span, message));
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("%{prefix}{}", self.next - 1)
    }

    /// `src` as a name: itself when it is a temporary already, else a new one.
    fn named(&mut self, src: Box<ast::Expr>, steps: &mut Vec<(Target, Box<ast::Expr>)>) -> String {
        if let ast::Expr::Ident(ident) = &*src
            && ident.sym.starts_with('%')
        {
            return ident.sym.to_string();
        }
        let name = self.fresh("d");
        steps.push((Target::Temp(name.clone()), src));
        name
    }

    /// The steps that bind `pattern` to `src`, in evaluation order.
    fn expand(
        &mut self,
        pattern: &ast::Pat,
        src: Box<ast::Expr>,
        steps: &mut Vec<(Target, Box<ast::Expr>)>,
    ) {
        match pattern {
            ast::Pat::Ident(binding) => steps.push((Target::Name(binding.id.clone()), src)),
            ast::Pat::Expr(target) => match &**target {
                ast::Expr::Member(member) => steps.push((Target::Member(member.clone()), src)),
                ast::Expr::Ident(ident) => steps.push((Target::Name(ident.clone()), src)),
                other => self.fail(other.span(), "unsupported destructuring target"),
            },
            ast::Pat::Assign(assign) => {
                let value = self.defaulted(src, assign.right.clone(), steps);
                self.expand(&assign.left, value, steps);
            }
            ast::Pat::Array(array) => {
                let name = self.named(src, steps);
                // Fails on what is not iterable, as the iterator protocol would.
                let check = self.fresh("d");
                steps.push((Target::Temp(check), call("%iter_len", vec![ident(&name)])));
                for (i, element) in array.elems.iter().enumerate() {
                    match element {
                        None => {}
                        Some(ast::Pat::Rest(rest)) => {
                            // `[...src].slice(i)`: an array, also when `src` is a string.
                            let copy = Box::new(ast::Expr::Array(ast::ArrayLit {
                                span: DUMMY_SP,
                                elems: vec![Some(ast::ExprOrSpread {
                                    spread: Some(DUMMY_SP),
                                    expr: ident(&name),
                                })],
                            }));
                            let slice = Box::new(ast::Expr::Call(ast::CallExpr {
                                span: rest.span,
                                ctxt: SyntaxContext::empty(),
                                callee: ast::Callee::Expr(Box::new(member(
                                    copy,
                                    ast::MemberProp::Ident(ast::IdentName::new(
                                        "slice".into(),
                                        DUMMY_SP,
                                    )),
                                ))),
                                args: vec![arg(number(i as f64))],
                                type_args: None,
                            }));
                            self.expand_named(&rest.arg, slice, steps);
                        }
                        Some(element) => {
                            let value = member(
                                ident(&name),
                                ast::MemberProp::Computed(ast::ComputedPropName {
                                    span: DUMMY_SP,
                                    expr: number(i as f64),
                                }),
                            );
                            self.expand_named(element, Box::new(value), steps);
                        }
                    }
                }
            }
            ast::Pat::Object(object) => {
                let name = self.named(src, steps);
                let mut taken = Vec::new();
                let mut computed = false;
                for prop in &object.props {
                    match prop {
                        ast::ObjectPatProp::KeyValue(prop) => {
                            let key = match &prop.key {
                                ast::PropName::Ident(key) => {
                                    taken.push(key.sym.to_string());
                                    ast::MemberProp::Ident(key.clone())
                                }
                                ast::PropName::Str(key) => {
                                    if let Some(text) = key.value.as_str() {
                                        taken.push(text.to_string());
                                    }
                                    computed_key(ast::Expr::Lit(ast::Lit::Str(key.clone())))
                                }
                                ast::PropName::Num(key) => {
                                    taken.push(number_key(key.value));
                                    computed_key(ast::Expr::Lit(ast::Lit::Num(key.clone())))
                                }
                                ast::PropName::Computed(key) => {
                                    computed = true;
                                    computed_key((*key.expr).clone())
                                }
                                ast::PropName::BigInt(key) => {
                                    self.fail(key.span, "unsupported property name");
                                    return;
                                }
                            };
                            self.expand_named(
                                &prop.value,
                                Box::new(member(ident(&name), key)),
                                steps,
                            );
                        }
                        ast::ObjectPatProp::Assign(prop) => {
                            taken.push(prop.key.id.sym.to_string());
                            let value = Box::new(member(
                                ident(&name),
                                ast::MemberProp::Ident(ast::IdentName::new(
                                    prop.key.id.sym.clone(),
                                    DUMMY_SP,
                                )),
                            ));
                            let value = match &prop.value {
                                Some(default) => self.defaulted(value, default.clone(), steps),
                                None => value,
                            };
                            steps.push((Target::Name(prop.key.id.clone()), value));
                        }
                        ast::ObjectPatProp::Rest(rest) => {
                            if computed {
                                self.fail(
                                    rest.span,
                                    "object rest after a computed key is unsupported",
                                );
                                return;
                            }
                            let mut args = vec![ident(&name)];
                            args.extend(taken.iter().map(|key| {
                                Box::new(ast::Expr::Lit(ast::Lit::Str(ast::Str {
                                    span: DUMMY_SP,
                                    value: key.as_str().into(),
                                    raw: None,
                                })))
                            }));
                            self.expand_named(&rest.arg, call("%rest", args), steps);
                        }
                    }
                }
            }
            ast::Pat::Rest(rest) => self.fail(rest.span, "rest element outside an array pattern"),
            ast::Pat::Invalid(invalid) => self.fail(invalid.span, "invalid pattern"),
        }
    }

    /// Like `expand`, but a nested pattern reads its value once, into a temporary.
    fn expand_named(
        &mut self,
        pattern: &ast::Pat,
        value: Box<ast::Expr>,
        steps: &mut Vec<(Target, Box<ast::Expr>)>,
    ) {
        match pattern {
            ast::Pat::Array(_) | ast::Pat::Object(_) => {
                let name = self.fresh("d");
                steps.push((Target::Temp(name.clone()), value));
                self.expand(pattern, ident(&name), steps);
            }
            _ => self.expand(pattern, value, steps),
        }
    }

    /// `value === undefined ? default : value`, reading `value` once.
    fn defaulted(
        &mut self,
        value: Box<ast::Expr>,
        default: Box<ast::Expr>,
        steps: &mut Vec<(Target, Box<ast::Expr>)>,
    ) -> Box<ast::Expr> {
        let name = self.fresh("d");
        steps.push((Target::Temp(name.clone()), value));
        Box::new(ast::Expr::Cond(ast::CondExpr {
            span: DUMMY_SP,
            test: Box::new(ast::Expr::Bin(ast::BinExpr {
                span: DUMMY_SP,
                op: ast::BinaryOp::EqEqEq,
                left: ident(&name),
                right: Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(
                    "undefined".into(),
                    DUMMY_SP,
                ))),
            })),
            cons: default,
            alt: ident(&name),
        }))
    }

    /// A pattern parameter or head becomes a plain name; the pattern moves into a
    /// declaration of kind `kind`, returned for the top of the body.
    fn lift(&mut self, pattern: &mut ast::Pat, kind: ast::VarDeclKind) -> Option<ast::Stmt> {
        let target = match pattern {
            ast::Pat::Array(_) | ast::Pat::Object(_) => pattern,
            ast::Pat::Assign(assign)
                if matches!(&*assign.left, ast::Pat::Array(_) | ast::Pat::Object(_)) =>
            {
                &mut assign.left
            }
            _ => return None,
        };
        let name = self.fresh("p");
        let span = target.span();
        let lifted = std::mem::replace(target, binding(&name));
        Some(declaration(
            kind,
            vec![declarator(lifted, Some(ident(&name)), span)],
        ))
    }

    /// Lifts every pattern parameter and returns the declarations, in order.
    fn parameters<'p>(&mut self, params: impl Iterator<Item = &'p mut ast::Pat>) -> Vec<ast::Stmt> {
        params
            .filter_map(|param| self.lift(param, ast::VarDeclKind::Let))
            .collect()
    }
}

impl VisitMut for Desugar {
    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        // `for (k in o)` is `for (k of %for_in_keys(o))`: own enumerable keys, which is
        // every key JavaScript would visit (class methods are not enumerable there).
        if let ast::Stmt::ForIn(each) = statement {
            let each = std::mem::replace(each, ast::ForInStmt {
                span: DUMMY_SP,
                left: ast::ForHead::Pat(Box::new(binding("%unused"))),
                right: ident("%unused"),
                body: Box::new(ast::Stmt::Empty(ast::EmptyStmt { span: DUMMY_SP })),
            });
            *statement = ast::Stmt::ForOf(ast::ForOfStmt {
                span: each.span,
                is_await: false,
                left: each.left,
                right: call("%for_in_keys", [each.right]),
                body: each.body,
            });
        }
        statement.visit_mut_children_with(self);
        if let ast::Stmt::Decl(ast::Decl::TsEnum(declaration)) = statement {
            *statement = if declaration.declare {
                ast::Stmt::Empty(ast::EmptyStmt {
                    span: declaration.span,
                })
            } else {
                match enum_object(declaration) {
                    Ok(object) => declaration_with_span(
                        ast::VarDeclKind::Const,
                        vec![declarator(
                            ast::Pat::Ident(declaration.id.clone().into()),
                            Some(Box::new(object)),
                            declaration.span,
                        )],
                        declaration.span,
                    ),
                    Err((span, message)) => {
                        self.fail(span, message);
                        return;
                    }
                }
            };
        }
    }

    fn visit_mut_module_decl(&mut self, declaration: &mut ast::ModuleDecl) {
        if let ast::ModuleDecl::ExportDecl(export) = declaration
            && let ast::Decl::TsEnum(enumeration) = &export.decl
        {
            self.fail(enumeration.span, "exported enums are unsupported");
            return;
        }
        declaration.visit_mut_children_with(self);
    }

    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        // A function that reads `arguments`, or has pattern parameters, takes one rest
        // parameter and binds its own from it, in order: `function f([a], b = a)` becomes
        // `function f(...%params) { let [[a], b = a] = %params; ... }`, so each default
        // sees the parameters before it and finds the ones after it uninitialized.
        if let Some(body) = &mut function.body {
            let name = if uses_arguments(body) {
                Some("arguments".to_string())
            } else if has_patterns(function.params.iter().map(|param| &param.pat)) {
                Some(self.fresh("params"))
            } else {
                None
            };
            if let Some(name) = name {
                let params = std::mem::take(&mut function.params);
                let span = params.first().map_or(DUMMY_SP, |param| param.span);
                let (rest, prologue) =
                    bind_from_rest(params.into_iter().map(|param| param.pat).collect(), &name, span);
                function.params = vec![ast::Param {
                    span,
                    decorators: Vec::new(),
                    pat: rest,
                }];
                body.stmts.insert(0, prologue);
            }
        }
        let prologue = self.parameters(function.params.iter_mut().map(|param| &mut param.pat));
        if let Some(body) = &mut function.body {
            body.stmts.splice(0..0, prologue);
        }
        self.temps.push(Vec::new());
        function.visit_mut_children_with(self);
        let temps = self.temps.pop().unwrap_or_default();
        if let (Some(body), false) = (&mut function.body, temps.is_empty()) {
            body.stmts.insert(0, var_temps(temps));
        }
    }

    fn visit_mut_constructor(&mut self, constructor: &mut ast::Constructor) {
        // As for functions, unless it has parameter properties (which cannot be patterns).
        let plain: Option<Vec<ast::Pat>> = constructor
            .params
            .iter()
            .map(|param| match param {
                ast::ParamOrTsParamProp::Param(param) => Some(param.pat.clone()),
                ast::ParamOrTsParamProp::TsParamProp(_) => None,
            })
            .collect();
        if let (Some(params), Some(body)) = (plain, &mut constructor.body)
            && has_patterns(params.iter())
        {
            let name = self.fresh("params");
            let span = params.first().map_or(DUMMY_SP, |param| param.span());
            let (rest, prologue) = bind_from_rest(params, &name, span);
            constructor.params = vec![ast::ParamOrTsParamProp::Param(ast::Param {
                span,
                decorators: Vec::new(),
                pat: rest,
            })];
            body.stmts.insert(0, prologue);
        }
        let prologue = self.parameters(constructor.params.iter_mut().filter_map(
            |param| match param {
                ast::ParamOrTsParamProp::Param(param) => Some(&mut param.pat),
                ast::ParamOrTsParamProp::TsParamProp(_) => None,
            },
        ));
        if let Some(body) = &mut constructor.body {
            // After nothing: a derived constructor's `super()` may come later, but these
            // declarations do not touch `this`.
            body.stmts.splice(0..0, prologue);
        }
        self.temps.push(Vec::new());
        constructor.visit_mut_children_with(self);
        let temps = self.temps.pop().unwrap_or_default();
        if let (Some(body), false) = (&mut constructor.body, temps.is_empty()) {
            body.stmts.insert(0, var_temps(temps));
        }
    }

    fn visit_mut_arrow_expr(&mut self, arrow: &mut ast::ArrowExpr) {
        if has_patterns(arrow.params.iter()) {
            let name = self.fresh("params");
            let params = std::mem::take(&mut arrow.params);
            let span = params.first().map_or(DUMMY_SP, |param| param.span());
            let (rest, prologue) = bind_from_rest(params, &name, span);
            arrow.params = vec![rest];
            block_body(arrow).insert(0, prologue);
        }
        let prologue = self.parameters(arrow.params.iter_mut());
        if !prologue.is_empty() {
            block_body(arrow).splice(0..0, prologue);
        }
        self.temps.push(Vec::new());
        arrow.visit_mut_children_with(self);
        let temps = self.temps.pop().unwrap_or_default();
        if !temps.is_empty() {
            block_body(arrow).insert(0, var_temps(temps));
        }
    }

    fn visit_mut_catch_clause(&mut self, clause: &mut ast::CatchClause) {
        if let Some(param) = &mut clause.param
            && let Some(declaration) = self.lift(param, ast::VarDeclKind::Let)
        {
            clause.body.stmts.insert(0, declaration);
        }
        clause.visit_mut_children_with(self);
    }

    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        let head = match &mut statement.left {
            ast::ForHead::VarDecl(declaration) if declaration.decls.len() == 1 => {
                let kind = declaration.kind;
                self.lift(&mut declaration.decls[0].name, kind)
            }
            ast::ForHead::Pat(pattern)
                if matches!(&**pattern, ast::Pat::Array(_) | ast::Pat::Object(_)) =>
            {
                // `for ([a, b] of xs)`: a fresh `const` each iteration, assigned to the pattern.
                let name = self.fresh("p");
                let pattern = std::mem::replace(&mut **pattern, binding(&name));
                let target = match pattern {
                    ast::Pat::Array(array) => ast::AssignTargetPat::Array(array),
                    ast::Pat::Object(object) => ast::AssignTargetPat::Object(object),
                    _ => unreachable!("matched above"),
                };
                statement.left = ast::ForHead::VarDecl(Box::new(ast::VarDecl {
                    span: DUMMY_SP,
                    ctxt: SyntaxContext::empty(),
                    kind: ast::VarDeclKind::Const,
                    declare: false,
                    decls: vec![declarator(binding(&name), None, DUMMY_SP)],
                }));
                Some(ast::Stmt::Expr(ast::ExprStmt {
                    span: DUMMY_SP,
                    expr: Box::new(ast::Expr::Assign(ast::AssignExpr {
                        span: DUMMY_SP,
                        op: ast::AssignOp::Assign,
                        left: ast::AssignTarget::Pat(target),
                        right: ident(&name),
                    })),
                }))
            }
            _ => None,
        };
        if let Some(head) = head {
            let body = std::mem::replace(
                &mut *statement.body,
                ast::Stmt::Empty(ast::EmptyStmt { span: DUMMY_SP }),
            );
            *statement.body = ast::Stmt::Block(ast::BlockStmt {
                span: body.span(),
                ctxt: SyntaxContext::empty(),
                stmts: vec![head, body],
            });
        }
        statement.visit_mut_children_with(self);
    }

    fn visit_mut_var_decl(&mut self, declaration: &mut ast::VarDecl) {
        declaration.visit_mut_children_with(self);
        if declaration
            .decls
            .iter()
            .all(|item| matches!(item.name, ast::Pat::Ident(_)))
        {
            return;
        }
        let mut decls = Vec::new();
        for item in std::mem::take(&mut declaration.decls) {
            if let ast::Pat::Ident(_) = item.name {
                decls.push(item);
                continue;
            }
            let Some(init) = item.init else {
                self.fail(
                    item.span,
                    "a destructuring declaration needs an initializer",
                );
                return;
            };
            let mut steps = Vec::new();
            let name = self.named(init, &mut steps);
            self.expand(&item.name, ident(&name), &mut steps);
            for (target, value) in steps {
                let pattern = match target {
                    Target::Name(name) => ast::Pat::Ident(name.into()),
                    Target::Temp(name) => binding(&name),
                    Target::Member(member) => {
                        self.fail(member.span, "unsupported destructuring target");
                        return;
                    }
                };
                decls.push(declarator(pattern, Some(value), item.span));
            }
        }
        declaration.decls = decls;
    }

    fn visit_mut_expr(&mut self, expression: &mut ast::Expr) {
        expression.visit_mut_children_with(self);
        let ast::Expr::Assign(assign) = expression else {
            return;
        };
        let ast::AssignTarget::Pat(pattern) = &assign.left else {
            return;
        };
        if assign.op != ast::AssignOp::Assign {
            self.fail(assign.span, "invalid assignment target");
            return;
        }
        let pattern = match pattern {
            ast::AssignTargetPat::Array(array) => ast::Pat::Array(array.clone()),
            ast::AssignTargetPat::Object(object) => ast::Pat::Object(object.clone()),
            ast::AssignTargetPat::Invalid(invalid) => {
                self.fail(invalid.span, "invalid assignment target");
                return;
            }
        };
        let span = assign.span;
        let mut steps = Vec::new();
        // The value of `(pattern = value)` is `value`.
        let name = self.fresh("d");
        steps.push((Target::Temp(name.clone()), assign.right.clone()));
        self.expand(&pattern, ident(&name), &mut steps);
        let mut exprs = Vec::new();
        for (target, value) in steps {
            let left = match target {
                Target::Name(name) => {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name.into()))
                }
                Target::Member(member) => {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member))
                }
                Target::Temp(temp) => {
                    if let Some(temps) = self.temps.last_mut() {
                        temps.push(temp.clone());
                    }
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(
                        ast::Ident::new_no_ctxt(temp.as_str().into(), DUMMY_SP).into(),
                    ))
                }
            };
            exprs.push(Box::new(ast::Expr::Assign(ast::AssignExpr {
                span,
                op: ast::AssignOp::Assign,
                left,
                right: value,
            })));
        }
        exprs.push(ident(&name));
        *expression = ast::Expr::Paren(ast::ParenExpr {
            span,
            expr: Box::new(ast::Expr::Seq(ast::SeqExpr { span, exprs })),
        });
    }
}

fn ident(name: &str) -> Box<ast::Expr> {
    Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(
        name.into(),
        DUMMY_SP,
    )))
}

fn binding(name: &str) -> ast::Pat {
    ast::Pat::Ident(ast::Ident::new_no_ctxt(name.into(), DUMMY_SP).into())
}

fn number(value: f64) -> Box<ast::Expr> {
    Box::new(ast::Expr::Lit(ast::Lit::Num(ast::Number {
        span: DUMMY_SP,
        value,
        raw: None,
    })))
}

/// The property name a number key denotes, for excluding it from an object rest.
/// Whether any of `params` is a destructuring pattern (with or without a default).
fn has_patterns<'p>(mut params: impl Iterator<Item = &'p ast::Pat>) -> bool {
    params.any(|param| match param {
        ast::Pat::Array(_) | ast::Pat::Object(_) => true,
        ast::Pat::Assign(assign) => !matches!(&*assign.left, ast::Pat::Ident(_)),
        ast::Pat::Rest(rest) => !matches!(&*rest.arg, ast::Pat::Ident(_)),
        _ => false,
    })
}

/// `...name` and `let [params...] = name;`: a parameter list bound from one rest array.
fn bind_from_rest(params: Vec<ast::Pat>, name: &str, span: Span) -> (ast::Pat, ast::Stmt) {
    let rest = ast::Pat::Rest(ast::RestPat {
        span,
        dot3_token: span,
        arg: Box::new(binding(name)),
        type_ann: None,
    });
    let pattern = ast::Pat::Array(ast::ArrayPat {
        span,
        elems: params.into_iter().map(Some).collect(),
        optional: false,
        type_ann: None,
    });
    let prologue = declaration(
        ast::VarDeclKind::Let,
        vec![declarator(pattern, Some(ident(name)), span)],
    );
    (rest, prologue)
}

/// Whether `body` reads `arguments` itself or through an arrow function; other functions
/// have their own.
fn uses_arguments(body: &impl VisitWith<ArgumentsFinder>) -> bool {
    let mut finder = ArgumentsFinder(false);
    body.visit_with(&mut finder);
    finder.0
}

struct ArgumentsFinder(bool);

impl Visit for ArgumentsFinder {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.0 |= ident.sym == "arguments";
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_constructor(&mut self, _: &ast::Constructor) {}
}

/// A member's value, known at compile time.
#[derive(Clone)]
enum Constant {
    Number(f64),
    String(String),
}

/// The object an `enum` stands for: each member by name and, for numeric members, each
/// name by value (the reverse mapping).
fn enum_object(declaration: &ast::TsEnumDecl) -> Result<ast::Expr, (Span, &'static str)> {
    let mut known: Vec<(String, Constant)> = Vec::new();
    let mut props = Vec::new();
    let mut next = Some(0.0);
    for member in &declaration.members {
        let name = match &member.id {
            ast::TsEnumMemberId::Ident(name) => name.sym.to_string(),
            ast::TsEnumMemberId::Str(name) => name.value.to_string_lossy().into_owned(),
        };
        let value = match &member.init {
            Some(init) => constant(init, &declaration.id.sym, &known)
                .ok_or((init.span(), "enum members must be constant expressions"))?,
            None => Constant::Number(
                next.ok_or((member.span, "this enum member needs an initializer"))?,
            ),
        };
        next = match value {
            Constant::Number(value) => Some(value + 1.0),
            Constant::String(_) => None,
        };
        props.push(property(&name, constant_expr(&value)));
        if let Constant::Number(value) = value {
            props.push(property(&number_key(value), string(&name)));
        }
        known.push((name, value));
    }
    Ok(ast::Expr::Object(ast::ObjectLit {
        span: declaration.span,
        props,
    }))
}

/// `expr` evaluated at compile time: literals, earlier members (`A` or `E.A`), and
/// arithmetic, bitwise and `+` operators on them, as TypeScript allows.
fn constant(expr: &ast::Expr, enumeration: &str, known: &[(String, Constant)]) -> Option<Constant> {
    let lookup = |name: &str| {
        known
            .iter()
            .rev()
            .find(|(member, _)| member == name)
            .map(|(_, value)| value.clone())
    };
    let number = |value: &ast::Expr| match constant(value, enumeration, known)? {
        Constant::Number(value) => Some(value),
        Constant::String(_) => None,
    };
    let int32 = |value: f64| -> i32 {
        if value.is_finite() {
            value.trunc().rem_euclid(4294967296.0) as u32 as i32
        } else {
            0
        }
    };
    Some(match expr {
        ast::Expr::Lit(ast::Lit::Num(value)) => Constant::Number(value.value),
        ast::Expr::Lit(ast::Lit::Str(value)) => {
            Constant::String(value.value.to_string_lossy().into_owned())
        }
        ast::Expr::Tpl(template) if template.exprs.is_empty() => Constant::String(
            template.quasis.iter().map(|quasi| quasi.raw.to_string()).collect(),
        ),
        ast::Expr::Paren(inner) => constant(&inner.expr, enumeration, known)?,
        ast::Expr::Ident(name) => lookup(&name.sym)?,
        ast::Expr::Member(member) => match (&*member.obj, &member.prop) {
            (ast::Expr::Ident(object), ast::MemberProp::Ident(name)) if object.sym == enumeration => {
                lookup(&name.sym)?
            }
            _ => return None,
        },
        ast::Expr::Unary(unary) => {
            let value = number(&unary.arg)?;
            Constant::Number(match unary.op {
                ast::UnaryOp::Minus => -value,
                ast::UnaryOp::Plus => value,
                ast::UnaryOp::Tilde => f64::from(!int32(value)),
                _ => return None,
            })
        }
        ast::Expr::Bin(binary) if binary.op == ast::BinaryOp::Add => {
            match (
                constant(&binary.left, enumeration, known)?,
                constant(&binary.right, enumeration, known)?,
            ) {
                (Constant::Number(a), Constant::Number(b)) => Constant::Number(a + b),
                (Constant::String(a), Constant::String(b)) => Constant::String(a + &b),
                // Mixed: TypeScript computes these, but formatting a number as JavaScript
                // does is not worth it here.
                _ => return None,
            }
        }
        ast::Expr::Bin(binary) => {
            let (a, b) = (number(&binary.left)?, number(&binary.right)?);
            let shift = (int32(b) as u32) & 31;
            Constant::Number(match binary.op {
                ast::BinaryOp::Sub => a - b,
                ast::BinaryOp::Mul => a * b,
                ast::BinaryOp::Div => a / b,
                ast::BinaryOp::Mod => a % b,
                ast::BinaryOp::Exp => a.powf(b),
                ast::BinaryOp::BitOr => f64::from(int32(a) | int32(b)),
                ast::BinaryOp::BitAnd => f64::from(int32(a) & int32(b)),
                ast::BinaryOp::BitXor => f64::from(int32(a) ^ int32(b)),
                ast::BinaryOp::LShift => f64::from(int32(a).wrapping_shl(shift)),
                ast::BinaryOp::RShift => f64::from(int32(a) >> shift),
                ast::BinaryOp::ZeroFillRShift => f64::from((int32(a) as u32) >> shift),
                _ => return None,
            })
        }
        _ => return None,
    })
}

fn constant_expr(value: &Constant) -> Box<ast::Expr> {
    match value {
        Constant::Number(value) => number(*value),
        Constant::String(value) => string(value),
    }
}

fn string(value: &str) -> Box<ast::Expr> {
    Box::new(ast::Expr::Lit(ast::Lit::Str(ast::Str {
        span: DUMMY_SP,
        value: value.into(),
        raw: None,
    })))
}

/// `"key": value` in an object literal.
fn property(key: &str, value: Box<ast::Expr>) -> ast::PropOrSpread {
    ast::PropOrSpread::Prop(Box::new(ast::Prop::KeyValue(ast::KeyValueProp {
        key: ast::PropName::Str(ast::Str {
            span: DUMMY_SP,
            value: key.into(),
            raw: None,
        }),
        value,
    })))
}

fn number_key(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

fn member(object: Box<ast::Expr>, prop: ast::MemberProp) -> ast::Expr {
    ast::Expr::Member(ast::MemberExpr {
        span: DUMMY_SP,
        obj: object,
        prop,
    })
}

fn computed_key(key: ast::Expr) -> ast::MemberProp {
    ast::MemberProp::Computed(ast::ComputedPropName {
        span: DUMMY_SP,
        expr: Box::new(key),
    })
}

fn arg(expr: Box<ast::Expr>) -> ast::ExprOrSpread {
    ast::ExprOrSpread { spread: None, expr }
}

fn call(callee: &str, args: impl IntoIterator<Item = Box<ast::Expr>>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Call(ast::CallExpr {
        span: DUMMY_SP,
        ctxt: SyntaxContext::empty(),
        callee: ast::Callee::Expr(ident(callee)),
        args: args.into_iter().map(arg).collect(),
        type_args: None,
    }))
}

fn declarator(name: ast::Pat, init: Option<Box<ast::Expr>>, span: Span) -> ast::VarDeclarator {
    ast::VarDeclarator {
        span,
        name,
        init,
        definite: false,
    }
}

fn declaration(kind: ast::VarDeclKind, decls: Vec<ast::VarDeclarator>) -> ast::Stmt {
    declaration_with_span(kind, decls, DUMMY_SP)
}

fn declaration_with_span(
    kind: ast::VarDeclKind,
    decls: Vec<ast::VarDeclarator>,
    span: Span,
) -> ast::Stmt {
    ast::Stmt::Decl(ast::Decl::Var(Box::new(ast::VarDecl {
        span,
        ctxt: SyntaxContext::empty(),
        kind,
        declare: false,
        decls,
    })))
}

/// `var %d0, %d1;` for an assignment pattern's temporaries.
fn var_temps(temps: Vec<String>) -> ast::Stmt {
    declaration(
        ast::VarDeclKind::Var,
        temps
            .iter()
            .map(|name| declarator(binding(name), None, DUMMY_SP))
            .collect(),
    )
}

/// An arrow's body as a block, converting `=> e` to `=> { return e; }`.
fn block_body(arrow: &mut ast::ArrowExpr) -> &mut Vec<ast::Stmt> {
    if let ast::ArrowFunctionBody::Expr(expr) = &mut *arrow.body {
        let expr = std::mem::replace(expr, ident("undefined"));
        let span = expr.span();
        *arrow.body = ast::ArrowFunctionBody::FunctionBody(ast::FunctionBody {
            span,
            stmts: vec![ast::Stmt::Return(ast::ReturnStmt {
                span,
                arg: Some(expr),
            })],
        });
    }
    match &mut *arrow.body {
        ast::ArrowFunctionBody::FunctionBody(block) => &mut block.stmts,
        ast::ArrowFunctionBody::Expr(_) => unreachable!("converted above"),
    }
}
