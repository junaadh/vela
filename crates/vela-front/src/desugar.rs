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
//! `for (k in o)` becomes `for (k of %for_in_keys(o))`. (TypeScript's own syntax, enums
//! and namespaces included, is already gone: see `typescript.rs`.)

use swc_common::{DUMMY_SP, Span, Spanned, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};

/// What desugaring tells the compiler: each rewritten function's `length`, by where it
/// starts, and whether the code now calls the prelude's iterator helpers.
pub(crate) struct Desugared {
    pub lengths: std::collections::HashMap<swc_common::BytePos, u32>,
    pub iterates: bool,
    /// A function reads `arguments`, so the module needs the prelude's `argumentsObject`.
    pub arguments: bool,
}

/// Rewrites every destructuring pattern in `body`, and with `iteration`, makes spread
/// and array patterns over anything but an array go through the iterator protocol.
pub(crate) fn patterns(
    body: &mut Vec<ast::ModuleItem>,
    iteration: bool,
) -> Result<Desugared, (Span, &'static str)> {
    let mut desugar = Desugar {
        next: 0,
        temps: vec![Vec::new()],
        error: None,
        lengths: std::collections::HashMap::new(),
        iteration,
        iterates: false,
        arguments: false,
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
    Ok(Desugared {
        lengths: desugar.lengths,
        iterates: desugar.iterates,
        arguments: desugar.arguments,
    })
}

/// A parameter list's `length`: the parameters before the first default or rest.
pub(crate) fn param_length<'p>(params: impl IntoIterator<Item = &'p ast::Pat>) -> u32 {
    params
        .into_iter()
        .take_while(|param| !matches!(param, ast::Pat::Assign(_) | ast::Pat::Rest(_)))
        .count() as u32
}

struct Desugar {
    next: u32,
    /// Per enclosing function (the module first): temporaries assignment patterns need.
    temps: Vec<Vec<String>>,
    error: Option<(Span, &'static str)>,
    /// The `length` of functions whose parameters were rewritten, by their start.
    lengths: std::collections::HashMap<swc_common::BytePos, u32>,
    /// Rewrite iteration into the iterator protocol (not in the prelude).
    iteration: bool,
    /// Something now calls `%iterable`, the prelude's `iterableOf`.
    iterates: bool,
    /// Something now calls `%arguments_object`, the prelude's `argumentsObject`.
    arguments: bool,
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
    /// What spread and array patterns read: `src` when it is an array, else what its
    /// iterator gives, collected: `(%t = src, %is_array(%t) ? %t : %iterable(%t))`.
    /// Only with `iteration`. Parameter lists are arrays already.
    fn iterable(&mut self, src: Box<ast::Expr>) -> Box<ast::Expr> {
        self.iterable_taking(src, None)
    }

    /// `iterable`, reading only the first `count` values from an iterator (then closing
    /// it), when given: an array pattern without a rest element.
    fn iterable_taking(&mut self, src: Box<ast::Expr>, count: Option<usize>) -> Box<ast::Expr> {
        if !self.iteration {
            return src;
        }
        match &*src {
            ast::Expr::Array(_) => return src,
            // `%params*` is the rest array this function was rewritten to take. `arguments`
            // is not that array: it is an ordinary object whose `Symbol.iterator` is
            // `Array.prototype.values`. Spread and array patterns have to walk it.
            ast::Expr::Ident(name) if name.sym.starts_with("%params") => return src,
            _ => {}
        }
        self.iterates = true;
        let (name, assign) = match *src {
            ast::Expr::Ident(name) if name.sym.starts_with('%') => (name.sym.to_string(), None),
            src => {
                let name = self.fresh("t");
                if let Some(temps) = self.temps.last_mut() {
                    temps.push(name.clone());
                }
                let assign = Box::new(ast::Expr::Assign(ast::AssignExpr {
                    span: DUMMY_SP,
                    op: ast::AssignOp::Assign,
                    left: ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(
                        ast::BindingIdent::from(ast::Ident::new_no_ctxt(
                            name.as_str().into(),
                            DUMMY_SP,
                        )),
                    )),
                    right: Box::new(src),
                }));
                (name, Some(assign))
            }
        };
        let choice = Box::new(ast::Expr::Cond(ast::CondExpr {
            span: DUMMY_SP,
            test: call("%is_array", [ident(&name)]),
            cons: ident(&name),
            alt: match count {
                Some(count) => call("%iterable", vec![ident(&name), number(count as f64)]),
                None => call("%iterable", vec![ident(&name)]),
            },
        }));
        match assign {
            None => choice,
            Some(assign) => Box::new(ast::Expr::Seq(ast::SeqExpr {
                span: DUMMY_SP,
                exprs: vec![assign, choice],
            })),
        }
    }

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
            ast::Pat::Array(array) if self.iteration && stepwise(array, &src) => self.expand_stepwise(array, src, steps),
            ast::Pat::Array(array) => {
                let rest = array.elems.iter().any(|element| matches!(element, Some(ast::Pat::Rest(_))));
                let src = self.iterable_taking(src, (!rest).then_some(array.elems.len()));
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
                let has_rest = object
                    .props
                    .iter()
                    .any(|prop| matches!(prop, ast::ObjectPatProp::Rest(_)));
                let mut taken: Vec<Box<ast::Expr>> = Vec::new();
                for prop in &object.props {
                    match prop {
                        ast::ObjectPatProp::KeyValue(prop) => {
                            let key = match &prop.key {
                                ast::PropName::Ident(key) => {
                                    taken.push(Box::new(ast::Expr::Lit(ast::Lit::Str(ast::Str {
                                        span: DUMMY_SP,
                                        value: key.sym.as_str().into(),
                                        raw: None,
                                    }))));
                                    ast::MemberProp::Ident(key.clone())
                                }
                                ast::PropName::Str(key) => {
                                    taken.push(Box::new(ast::Expr::Lit(ast::Lit::Str(key.clone()))));
                                    computed_key(ast::Expr::Lit(ast::Lit::Str(key.clone())))
                                }
                                ast::PropName::Num(key) => {
                                    let num_str = number_key(key.value);
                                    taken.push(Box::new(ast::Expr::Lit(ast::Lit::Str(ast::Str {
                                        span: DUMMY_SP,
                                        value: num_str.as_str().into(),
                                        raw: None,
                                    }))));
                                    computed_key(ast::Expr::Lit(ast::Lit::Num(key.clone())))
                                }
                                ast::PropName::Computed(key) => {
                                    if has_rest {
                                        let key_temp = self.fresh("k");
                                        steps.push((
                                            Target::Temp(key_temp.clone()),
                                            key.expr.clone(),
                                        ));
                                        taken.push(ident(&key_temp));
                                        computed_key(*ident(&key_temp))
                                    } else {
                                        computed_key((*key.expr).clone())
                                    }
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
                            taken.push(Box::new(ast::Expr::Lit(ast::Lit::Str(ast::Str {
                                span: DUMMY_SP,
                                value: prop.key.id.sym.as_str().into(),
                                raw: None,
                            }))));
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
                            let mut args = vec![ident(&name)];
                            args.extend(taken.iter().cloned());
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

    /// An array pattern with defaults, one iterator step per element as it binds, so each
    /// default runs between the steps as in JavaScript (`[a = f()] = it` calls `next()`,
    /// then `f`). An array is read by index; anything else goes through
    /// `%pattern_iterator`, `%pattern_step` and `%pattern_rest`, and is closed after
    /// the last element unless done (`%pattern_close`).
    fn expand_stepwise(
        &mut self,
        array: &ast::ArrayPat,
        src: Box<ast::Expr>,
        steps: &mut Vec<(Target, Box<ast::Expr>)>,
    ) {
        self.iterates = true;
        let source = self.fresh("d");
        steps.push((Target::Temp(source.clone()), src));
        let record = self.fresh("d");
        steps.push((
            Target::Temp(record.clone()),
            cond(
                call("%is_array", [ident(&source)]),
                Box::new(ast::Expr::Lit(ast::Lit::Null(ast::Null { span: DUMMY_SP }))),
                call("%pattern_iterator", [ident(&source)]),
            ),
        ));
        let indexed = |record: &str| {
            Box::new(ast::Expr::Bin(ast::BinExpr {
                span: DUMMY_SP,
                op: ast::BinaryOp::EqEqEq,
                left: ident(record),
                right: Box::new(ast::Expr::Lit(ast::Lit::Null(ast::Null { span: DUMMY_SP }))),
            }))
        };
        let mut rest = false;
        for (i, element) in array.elems.iter().enumerate() {
            let at = Box::new(member(ident(&source), computed_key(*number(i as f64))));
            let step = cond(indexed(&record), at, call("%pattern_step", [ident(&record)]));
            match element {
                // A hole still takes a step.
                None => {
                    let skipped = self.fresh("d");
                    steps.push((Target::Temp(skipped), step));
                }
                Some(ast::Pat::Rest(pattern)) => {
                    rest = true;
                    let copy = Box::new(ast::Expr::Array(ast::ArrayLit {
                        span: DUMMY_SP,
                        elems: vec![Some(ast::ExprOrSpread {
                            spread: Some(DUMMY_SP),
                            expr: ident(&source),
                        })],
                    }));
                    let slice = Box::new(ast::Expr::Call(ast::CallExpr {
                        span: pattern.span,
                        ctxt: SyntaxContext::empty(),
                        callee: ast::Callee::Expr(Box::new(member(
                            copy,
                            ast::MemberProp::Ident(ast::IdentName::new("slice".into(), DUMMY_SP)),
                        ))),
                        args: vec![arg(number(i as f64))],
                        type_args: None,
                    }));
                    let remaining = cond(indexed(&record), slice, call("%pattern_rest", [ident(&record)]));
                    self.expand_named(&pattern.arg, remaining, steps);
                }
                Some(element) => self.expand_named(element, step, steps),
            }
        }
        if !rest {
            let closed = self.fresh("d");
            let close = cond(
                indexed(&record),
                ident(&record),
                call("%pattern_close", [ident(&record)]),
            );
            steps.push((Target::Temp(closed), close));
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
    }

    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        // A function that reads `arguments`, or has pattern parameters, takes one rest
        // parameter and binds its own from it, in order: `function f([a], b = a)` becomes
        // `function f(...%params) { let [[a], b = a] = %params; ... }`, so each default
        // sees the parameters before it and finds the ones after it uninitialized.
        // `arguments` is that list as an object, made before the bindings so a default
        // can read it.
        let uses_args = function.body.as_ref().is_some_and(uses_arguments);
        let mut arguments_from: Option<String> = None;
        if let Some(body) = &mut function.body {
            let name = if uses_args || has_patterns(function.params.iter().map(|param| &param.pat)) {
                Some(self.fresh("params"))
            } else {
                None
            };
            if let Some(name) = name {
                self.lengths.insert(
                    function.span.lo,
                    param_length(function.params.iter().map(|param| &param.pat)),
                );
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
                if uses_args && !only_counts_arguments(body, &name) {
                    arguments_from = Some(name);
                    self.arguments = true;
                }
            }
        }
        let prologue = self.parameters(function.params.iter_mut().map(|param| &mut param.pat));
        if let Some(body) = &mut function.body {
            body.stmts.splice(0..0, prologue);
            if let Some(name) = arguments_from {
                body.stmts.insert(0, arguments_object(&name));
            }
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
        let mut arguments_from: Option<String> = None;
        if let (Some(params), Some(body)) = (plain, &mut constructor.body)
            && (uses_arguments(body) || has_patterns(params.iter()))
        {
            let uses_args = uses_arguments(body);
            let name = self.fresh("params");
            self.lengths.insert(constructor.span.lo, param_length(params.iter()));
            let span = params.first().map_or(DUMMY_SP, |param| param.span());
            let (rest, prologue) = bind_from_rest(params, &name, span);
            constructor.params = vec![ast::ParamOrTsParamProp::Param(ast::Param {
                span,
                decorators: Vec::new(),
                pat: rest,
            })];
            body.stmts.insert(0, prologue);
            if uses_args && !only_counts_arguments(body, &name) {
                arguments_from = Some(name);
                self.arguments = true;
            }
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
            if let Some(name) = arguments_from {
                body.stmts.insert(0, arguments_object(&name));
            }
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
            self.lengths.insert(arrow.span.lo, param_length(arrow.params.iter()));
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
        // Spread over anything but an array goes through the iterator protocol.
        if self.iteration {
            let spreads: Vec<&mut ast::ExprOrSpread> = match expression {
                ast::Expr::Array(array) => array.elems.iter_mut().flatten().collect(),
                ast::Expr::Call(call) => call.args.iter_mut().collect(),
                ast::Expr::New(new) => new.args.iter_mut().flatten().collect(),
                _ => Vec::new(),
            };
            for arg in spreads.into_iter().filter(|arg| arg.spread.is_some()) {
                let value = std::mem::replace(&mut arg.expr, ident("%unused"));
                arg.expr = self.iterable(value);
            }
        }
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

/// Whether an array pattern binds step by step (see `expand_stepwise`): it has a
/// default, and its source may be something other than an array.
fn stepwise(array: &ast::ArrayPat, src: &ast::Expr) -> bool {
    let defaults = array.elems.iter().any(|element| matches!(element, Some(ast::Pat::Assign(_))));
    let known_array = match src {
        ast::Expr::Array(_) => true,
        // Same as `iterable_taking`: only the rewritten rest array is known. `arguments`
        // is an object, so a defaulted pattern has to step its iterator.
        ast::Expr::Ident(name) => name.sym.starts_with("%params"),
        _ => false,
    };
    defaults && !known_array
}

/// `test ? cons : alt`.
fn cond(test: Box<ast::Expr>, cons: Box<ast::Expr>, alt: Box<ast::Expr>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Cond(ast::CondExpr {
        span: DUMMY_SP,
        test,
        cons,
        alt,
    }))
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
/// `let arguments = %arguments_object(name)`, ahead of the parameter bindings.
fn arguments_object(name: &str) -> ast::Stmt {
    declaration(
        ast::VarDeclKind::Let,
        vec![declarator(binding("arguments"), Some(call("%arguments_object", [ident(name)])), DUMMY_SP)],
    )
}

fn bind_from_rest(params: Vec<ast::Pat>, name: &str, span: Span) -> (ast::Pat, ast::Stmt) {
    let rest = ast::Pat::Rest(ast::RestPat {
        span,
        dot3_token: span,
        arg: Box::new(binding(name)),
        type_ann: None,
    });
    // Simple parameters lowered for `arguments` share their bindings
    // with var declarations in the body. Defaults and patterns still
    // need lexical bindings for the parameter initialization TDZ.
    let kind = if params.iter().all(|param| matches!(param, ast::Pat::Ident(_))) {
        ast::VarDeclKind::Var
    } else {
        ast::VarDeclKind::Let
    };
    let pattern = ast::Pat::Array(ast::ArrayPat {
        span,
        elems: params.into_iter().map(Some).collect(),
        optional: false,
        type_ann: None,
    });
    let prologue = declaration(
        kind,
        vec![declarator(pattern, Some(ident(name)), span)],
    );
    (rest, prologue)
}

/// Whether `body` reads `arguments` itself or through an arrow function; other functions
/// have their own.
pub(crate) fn uses_arguments(body: &impl VisitWith<ArgumentsFinder>) -> bool {
    let mut finder = ArgumentsFinder(false);
    body.visit_with(&mut finder);
    finder.0
}

/// Whether `body` does nothing with `arguments` but read its length. Then it reads that of
/// `name`, the array of them, from now on, and no object is made.
fn only_counts_arguments(body: &mut ast::FunctionBody, name: &str) -> bool {
    let mut finder = OtherUses(false);
    body.visit_with(&mut finder);
    if !finder.0 {
        body.visit_mut_with(&mut CountFrom(name));
    }
    !finder.0
}

/// `arguments` in `arguments.length`.
fn counted(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Ident(prop), .. })
        if prop.sym == "length" && matches!(&**obj, ast::Expr::Ident(ident) if ident.sym == "arguments"))
}

/// Finds `arguments` but for reads of its length. Code in `eval` may do anything.
struct OtherUses(bool);

impl Visit for OtherUses {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.0 |= ident.sym == "arguments" || ident.sym == "eval";
    }
    fn visit_expr(&mut self, expr: &ast::Expr) {
        if !counted(expr) {
            expr.visit_children_with(self);
        }
    }
    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        self.0 |= counted(&update.arg);
        update.visit_children_with(self);
    }
    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        self.0 |= unary.op == ast::UnaryOp::Delete && counted(&unary.arg);
        unary.visit_children_with(self);
    }
    fn visit_pat(&mut self, pat: &ast::Pat) {
        self.0 |= matches!(pat, ast::Pat::Expr(target) if counted(target));
        pat.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_constructor(&mut self, _: &ast::Constructor) {}
}

struct CountFrom<'a>(&'a str);

impl VisitMut for CountFrom<'_> {
    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        if counted(expr)
            && let ast::Expr::Member(member) = expr
        {
            member.obj = ident(self.0);
        } else {
            expr.visit_mut_children_with(self);
        }
    }
    fn visit_mut_function(&mut self, _: &mut ast::Function) {}
    fn visit_mut_constructor(&mut self, _: &mut ast::Constructor) {}
}

pub(crate) struct ArgumentsFinder(bool);

impl Visit for ArgumentsFinder {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.0 |= ident.sym == "arguments";
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_constructor(&mut self, _: &ast::Constructor) {}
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

/// A built-in source's (`node:*`) `const { A, B: c } = primordials` as `const A =
/// lazyPrimordial("A"), c = lazyPrimordial("B")`, and `primordials.A` read as
/// `lazyPrimordial("A")`: the prelude makes each copy the first time it is asked for
/// (see builtins/primordials.ts). Any other use of `primordials` is every copy
/// (`allPrimordials()`).
pub(crate) fn lazy_primordials(body: &mut [ast::ModuleItem]) {
    use swc_ecma_visit::{VisitMut, VisitMutWith};

    fn string(value: &str) -> Box<ast::Expr> {
        Box::new(ast::Expr::Lit(ast::Lit::Str(ast::Str {
            span: DUMMY_SP,
            value: value.into(),
            raw: None,
        })))
    }

    /// The declarators `declarator` becomes, when it destructures `primordials` by names.
    fn split(declaration: &ast::VarDeclarator) -> Option<Vec<ast::VarDeclarator>> {
        let ast::Pat::Object(pattern) = &declaration.name else {
            return None;
        };
        let Some(ast::Expr::Ident(source)) = declaration.init.as_deref() else {
            return None;
        };
        if source.sym != "primordials" {
            return None;
        }
        let mut out = Vec::with_capacity(pattern.props.len());
        for prop in &pattern.props {
            let (key, binding) = match prop {
                ast::ObjectPatProp::Assign(ast::AssignPatProp { key, value: None, .. }) => (key.sym.to_string(), key.clone()),
                ast::ObjectPatProp::KeyValue(ast::KeyValuePatProp { key, value }) => {
                    let key = match key {
                        ast::PropName::Ident(name) => name.sym.to_string(),
                        ast::PropName::Str(name) => name.value.to_string_lossy().into_owned(),
                        _ => return None,
                    };
                    let ast::Pat::Ident(binding) = &**value else {
                        return None;
                    };
                    (key, binding.clone())
                }
                _ => return None,
            };
            let span = binding.span;
            out.push(declarator(ast::Pat::Ident(binding), Some(call("lazyPrimordial", [string(&key)])), span));
        }
        Some(out)
    }

    /// Whether the source declares a `primordials` of its own somewhere.
    fn declares(body: &[ast::ModuleItem]) -> bool {
        use swc_ecma_visit::{Visit, VisitWith};
        struct Declares(bool);
        impl Visit for Declares {
            fn visit_binding_ident(&mut self, binding: &ast::BindingIdent) {
                self.0 |= binding.id.sym == "primordials";
            }
            fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
                self.0 |= declaration.ident.sym == "primordials";
                declaration.visit_children_with(self);
            }
            fn visit_class_decl(&mut self, declaration: &ast::ClassDecl) {
                self.0 |= declaration.ident.sym == "primordials";
                declaration.visit_children_with(self);
            }
        }
        let mut found = Declares(false);
        body.visit_with(&mut found);
        found.0
    }

    if declares(body) {
        return;
    }

    struct Lazy;
    impl VisitMut for Lazy {
        fn visit_mut_var_decl(&mut self, declaration: &mut ast::VarDecl) {
            let mut out = Vec::with_capacity(declaration.decls.len());
            for declarator in declaration.decls.drain(..) {
                match split(&declarator) {
                    Some(split) => out.extend(split),
                    None => out.push(declarator),
                }
            }
            declaration.decls = out;
            declaration.visit_mut_children_with(self);
        }

        fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
            if let ast::Expr::Ident(name) = expr
                && name.sym == "primordials"
            {
                *expr = *call("allPrimordials", []);
                return;
            }
            // `primordials.A`, read (a write is an assignment target, not an expression).
            if let ast::Expr::Member(member) = expr
                && let ast::Expr::Ident(object) = &*member.obj
                && object.sym == "primordials"
                && let ast::MemberProp::Ident(name) = &member.prop
            {
                *expr = *call("lazyPrimordial", [string(&name.sym)]);
                return;
            }
            expr.visit_mut_children_with(self);
        }
    }

    for item in body {
        item.visit_mut_with(&mut Lazy);
    }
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
    ast::Stmt::Decl(ast::Decl::Var(Box::new(ast::VarDecl {
        span: DUMMY_SP,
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
