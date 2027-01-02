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
    pub lengths: rustc_hash::FxHashMap<swc_common::BytePos, u32>,
    pub iterates: bool,
    /// All of the code is in a block, whose bindings are new each time it runs.
    pub each_run: bool,
    /// A function reads `arguments`, so the module needs the prelude's `argumentsObject`.
    pub arguments: bool,
}

/// A classic script: its top-level names are the context's (see [crate::script]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Script {
    /// So are its `let`, `const` and `class`, which eval code keeps to itself.
    pub lexical: bool,
}

/// Rewrites every destructuring pattern in `body`, and with `iteration`, makes spread
/// and array patterns over anything but an array go through the iterator protocol.
pub(crate) fn patterns(
    source: &crate::Source,
    body: &mut Vec<ast::ModuleItem>,
    iteration: bool,
    strict: bool,
    script: Option<Script>,
    given: Option<&crate::eval::Given<'_>>,
) -> Result<Desugared, (Span, std::borrow::Cow<'static, str>)> {
    let mut desugar = Desugar {
        source,
        parameter_places: Default::default(),
        strict,
        next: 0,
        temps: vec![Vec::new()],
        places: Vec::new(),
        error: None,
        lengths: rustc_hash::FxHashMap::default(),
        iteration,
        iterates: false,
        arguments: false,
    };
    // Sloppy global code's block functions are globals too (Annex B.3.2.2).
    if !strict && body.iter().all(|item| matches!(item, ast::ModuleItem::Stmt(_))) {
        let mut statements: Vec<ast::Stmt> = std::mem::take(body).into_iter().filter_map(|item| item.stmt()).collect();
        let around = given.map(crate::eval::Given::lexicals).unwrap_or_default();
        desugar.block_functions(&mut statements, &around, false);
        *body = statements.into_iter().map(ast::ModuleItem::Stmt).collect();
    }
    let mut each_run = script.is_some();
    if let Some(given) = given {
        let mut statements: Vec<ast::Stmt> = std::mem::take(body).into_iter().filter_map(|item| item.stmt()).collect();
        each_run = crate::eval::code(&mut statements, given, strict)?;
        *body = statements.into_iter().map(ast::ModuleItem::Stmt).collect();
    }
    if let Some(script) = script {
        let mut statements: Vec<ast::Stmt> = std::mem::take(body).into_iter().filter_map(|item| item.stmt()).collect();
        crate::script::lower(&mut statements, script.lexical)?;
        *body = statements.into_iter().map(ast::ModuleItem::Stmt).collect();
    }
    body.visit_mut_with(&mut desugar);
    if let Some((span, message)) = desugar.error {
        return Err((span, message.into()));
    }
    let temps = desugar.temps.pop().unwrap_or_default();
    if let (true, Some(ast::ModuleItem::Stmt(ast::Stmt::Block(run))), false) = (each_run, body.last_mut(), temps.is_empty()) {
        // Each run has its own.
        run.stmts.insert(0, declare_temps(ast::VarDeclKind::Let, temps));
    } else if !temps.is_empty() {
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
        each_run,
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

/// The variable that says how many arguments a function was given, where it reads nothing else of
/// `arguments`: called what it stands for, which no other can be, and errors show.
pub(crate) const COUNT: &str = "arguments.length";

/// What the name of a value starts with that an array pattern, and nothing else, reads.
pub(crate) const PAIR: &str = "%pair";

/// What to call the value that `pattern` takes apart.
fn taken_by(pattern: &ast::Pat) -> &'static str {
    if pattern.is_array() { &PAIR[1..] } else { "p" }
}

struct Desugar<'a> {
    source: &'a crate::Source,
    /// Where a parameter starts iterating, by the array pattern's opening bracket.
    parameter_places: rustc_hash::FxHashMap<swc_common::BytePos, Span>,
    /// The code being rewritten is strict: its functions' `arguments` map nothing.
    strict: bool,
    next: u32,
    /// Per enclosing function (the module first): temporaries assignment patterns need.
    temps: Vec<Vec<String>>,
    /// Where the source has what each temporary of a pattern holds.
    places: Vec<(String, Span)>,
    error: Option<(Span, &'static str)>,
    /// The `length` of functions whose parameters were rewritten, by their start.
    lengths: rustc_hash::FxHashMap<swc_common::BytePos, u32>,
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
    /// An assignment pattern's `super` target, `[super.x] = ...`.
    Super(ast::SuperPropExpr),
    /// A temporary.
    Temp(String),
    /// One of an array pattern's, whose iterator this record of has: it closes when the step
    /// fails (see [Desugar::expand_stepwise]).
    Closing(Box<Target>, String),
}

impl Target {
    /// Where it is, and the records it closes, innermost first.
    fn records(self) -> (Self, Vec<String>) {
        let (mut target, mut records) = (self, Vec::new());
        while let Self::Closing(inner, record) = target {
            records.push(record);
            target = *inner;
        }
        (target, records)
    }
}

/// `value`, which closes the iterators of `records` when it fails. Only what can fail does.
fn closing(value: Box<ast::Expr>, records: &[String]) -> Box<ast::Expr> {
    if records.is_empty() || !may_fail(&value) {
        return value;
    }
    match *value {
        ast::Expr::Cond(either) if !may_fail(&either.test) => cond(either.test, closing(either.cons, records), closing(either.alt, records)),
        value if records.len() == 1 && is_small(&value) => {
            let value = Box::new(value);
            cond(is_null(&records[0]), value.clone(), call("%closing", [ident(&records[0]), value]))
        }
        value => records.iter().fold(Box::new(value), |value, record| call("%closing", [ident(record), value])),
    }
}

/// Whether `value` is worth having twice, for no `try` around the one for a plain array: a
/// property of a name, or a write of one.
fn is_small(value: &ast::Expr) -> bool {
    match value {
        ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Ident(_), .. }) => matches!(&**obj, ast::Expr::Ident(_) | ast::Expr::This(_)),
        ast::Expr::Assign(ast::AssignExpr { left: ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(target)), right, .. }) => {
            !finds(target) && !may_fail(right)
        }
        _ => false,
    }
}

/// `name === null`.
fn is_null(name: &str) -> Box<ast::Expr> {
    Box::new(ast::Expr::Bin(ast::BinExpr {
        span: DUMMY_SP,
        op: ast::BinaryOp::EqEqEq,
        left: ident(name),
        right: Box::new(ast::Expr::Lit(ast::Lit::Null(ast::Null { span: DUMMY_SP }))),
    }))
}

/// Whether `value`, in a step of an array pattern, can throw or wait. What takes the iterator's
/// next step can, but leaves nothing to close.
fn may_fail(value: &ast::Expr) -> bool {
    match value {
        ast::Expr::Lit(_) | ast::Expr::Arrow(_) | ast::Expr::Fn(_) | ast::Expr::This(_) => false,
        ast::Expr::Ident(name) => !name.sym.starts_with('%') && name.sym != "undefined",
        ast::Expr::Paren(inner) => may_fail(&inner.expr),
        ast::Expr::Bin(test) => test.op != ast::BinaryOp::EqEqEq || may_fail(&test.left) || may_fail(&test.right),
        ast::Expr::Cond(either) => may_fail(&either.test) || may_fail(&either.cons) || may_fail(&either.alt),
        // An element of an array the pattern reads by index.
        ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Computed(at), .. }) => !matches!(&*at.expr, ast::Expr::Lit(ast::Lit::Num(_))) || may_fail(obj),
        ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), args, .. }) => match &**callee {
            ast::Expr::Ident(name) if matches!(&*name.sym, "%pattern_step" | "%pattern_rest" | "%elements_after" | "%is_array" | "%spread_array" | "%iter_len") => false,
            ast::Expr::Ident(name) if name.sym == "%named" => args.iter().any(|arg| may_fail(&arg.expr)),
            _ => true,
        },
        _ => true,
    }
}

/// Whether finding the property `member` is runs code of the program's, or can fail.
fn finds(member: &ast::MemberExpr) -> bool {
    let simple = |expr: &ast::Expr| matches!(expr, ast::Expr::Ident(_) | ast::Expr::This(_) | ast::Expr::Lit(_));
    !simple(&member.obj) || matches!(&member.prop, ast::MemberProp::Computed(key) if !simple(&key.expr))
}

impl Desugar<'_> {
    /// V8 starts at the parameter list's opening parenthesis. Reading an
    /// element or property changes the location to its binding target.
    fn parameter_places(&mut self, params: &[ast::Pat]) {
        fn record(places: &mut rustc_hash::FxHashMap<swc_common::BytePos, Span>, at: &mut Span, pat: &ast::Pat) {
            match pat {
                ast::Pat::Array(array) => {
                    places.insert(array.span.lo, *at);
                    for elem in array.elems.iter().flatten() {
                        *at = elem.span();
                        record(places, at, elem);
                    }
                }
                ast::Pat::Object(obj) => {
                    for prop in &obj.props {
                        match prop {
                            ast::ObjectPatProp::KeyValue(pair) => {
                                *at = pair.value.span();
                                record(places, at, &pair.value);
                            }
                            ast::ObjectPatProp::Assign(prop) => *at = prop.key.id.span,
                            ast::ObjectPatProp::Rest(rest) => record(places, at, &rest.arg),
                        }
                    }
                }
                ast::Pat::Assign(assign) => record(places, at, &assign.left),
                ast::Pat::Rest(rest) => record(places, at, &rest.arg),
                _ => {}
            }
        }
        if params.iter().all(|param| param.is_ident()) {
            return;
        }
        let Some(first) = params.first() else { return };
        let start = self.source.file.start;
        let Some(offset) = first.span().lo.0.checked_sub(start.0) else { return };
        let Some(prefix) = self.source.text.get(..offset as usize) else { return };
        let mut at = first.span();
        for (pos, _) in prefix.rmatch_indices('(') {
            let lo = start + swc_common::BytePos(pos as u32);
            let open = Span::new(lo, lo + swc_common::BytePos(1));
            if self.source.token_after(open) == Some(prefix.len()) {
                at = open;
                break;
            }
        }
        for param in params {
            record(&mut self.parameter_places, &mut at, param);
        }
    }

    fn iteration_place(&self, src: &ast::Expr) -> Span {
        match src {
            ast::Expr::Ident(name) if name.sym.starts_with('%') => {
                self.places.iter().rev().find(|(temp, _)| *temp == *name.sym).map_or(name.span, |&(_, span)| span)
            }
            src => read_at(src),
        }
    }

    /// What a spread in an array literal, a call or `new` reads: as `iterable_taking`, but
    /// an array literal is checked too, and the check is `%spread_array`.
    fn spread_value(&mut self, src: Box<ast::Expr>, last_spread: bool) -> Box<ast::Expr> {
        self.chosen(src, None, false, "%spread_array", last_spread)
    }

    /// What an array pattern reads: `src` when it is an array, else what its iterator gives,
    /// collected: `(%t = src, %is_array(%t) ? %t : %iterable(%t))`; only the first `count`
    /// values (then closing it), when given: a pattern without a rest element. Only with
    /// `iteration`. Parameter lists are arrays already.
    fn iterable_taking(&mut self, src: Box<ast::Expr>, count: Option<usize>) -> Box<ast::Expr> {
        // All of it: the rest is copied at once, which only a plain array allows.
        self.chosen(src, count, true, if count.is_some() { "%is_array" } else { "%spread_array" }, false)
    }

    /// `src` when `check` says so, else what its iterator gives. Array patterns skip an
    /// array literal; spread does not.
    fn chosen(&mut self, src: Box<ast::Expr>, count: Option<usize>, skip_array: bool, check: &str, last_spread: bool) -> Box<ast::Expr> {
        if !self.iteration {
            return src;
        }
        match &*src {
            ast::Expr::Array(_) if skip_array => return src,
            // `%params*` is the rest array this function was rewritten to take. `arguments`
            // is not that array: it is an ordinary object whose `Symbol.iterator` is
            // `Array.prototype.values`. Spread and array patterns have to walk it.
            ast::Expr::Ident(name) if name.sym.starts_with("%params") => return src,
            _ => {}
        }
        self.iterates = true;
        let span = self.iteration_place(&src);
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
            test: call(check, [ident(&name)]),
            cons: ident(&name),
            alt: match (count, last_spread) {
                (Some(count), _) => call_at(span, "%iterable", vec![ident(&name), number(count as f64)]),
                (None, true) => {
                    let void_zero = Box::new(ast::Expr::Unary(ast::UnaryExpr {
                        span: DUMMY_SP,
                        op: ast::UnaryOp::Void,
                        arg: number(0.0),
                    }));
                    let yes = Box::new(ast::Expr::Lit(ast::Lit::Bool(ast::Bool {
                        span: DUMMY_SP,
                        value: true,
                    })));
                    call_at(span, "%iterable", vec![ident(&name), void_zero, yes])
                }
                (None, false) => call_at(span, "%iterable", vec![ident(&name)]),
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
        self.places.push((name.clone(), src.span()));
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
        let mut src = src;
        if let ast::Pat::Array(array) = pattern
            && let Some(&span) = self.parameter_places.get(&array.span.lo)
        {
            match &mut *src {
                ast::Expr::Ident(name) => name.span = span,
                ast::Expr::Cond(default) => default.span = span,
                _ => {}
            }
        }
        match pattern {
            ast::Pat::Ident(binding) => steps.push((Target::Name(binding.id.clone()), src)),
            ast::Pat::Expr(target) => match &**target {
                ast::Expr::Member(member) => steps.push((Target::Member(member.clone()), src)),
                ast::Expr::SuperProp(member) => steps.push((Target::Super(member.clone()), src)),
                ast::Expr::Ident(ident) => steps.push((Target::Name(ident.clone()), src)),
                ast::Expr::Paren(paren) if matches!(&*paren.expr, ast::Expr::SuperProp(_)) => {
                    let ast::Expr::SuperProp(member) = &*paren.expr else {
                        unreachable!("matched above")
                    };
                    steps.push((Target::Super(member.clone()), src));
                }
                other => self.fail(other.span(), "unsupported destructuring target"),
            },
            ast::Pat::Assign(assign) => {
                // The property is found before its value is read.
                let found = match &*assign.left {
                    ast::Pat::Expr(target) => match &**target {
                        ast::Expr::Member(member) if finds(member) => Some(self.found(member, steps)),
                        _ => None,
                    },
                    _ => None,
                };
                let default = match &*assign.left {
                    ast::Pat::Ident(name) => crate::with::named(&name.id, assign.right.clone()),
                    _ => assign.right.clone(),
                };
                let value = self.defaulted(src, default, steps);
                match found {
                    Some(member) => steps.push((Target::Member(member), value)),
                    None => self.expand(&assign.left, value, steps),
                }
            }
            ast::Pat::Array(array) if self.iteration && stepwise(array, &src) => self.expand_stepwise(array, src, steps),
            ast::Pat::Array(array) => {
                let rest = array.elems.iter().any(|element| matches!(element, Some(ast::Pat::Rest(_))));
                let src = self.iterable_taking(src, (!rest).then_some(array.elems.len()));
                let name = self.named(src, steps);
                if !self.iteration {
                    // Fails on what is not iterable, as `%iterable` does.
                    let check = self.fresh("d");
                    steps.push((Target::Temp(check), call("%iter_len", vec![ident(&name)])));
                }
                for (i, element) in array.elems.iter().enumerate() {
                    match element {
                        None => {}
                        Some(ast::Pat::Rest(rest)) => {
                            self.expand_named(&rest.arg, elements_after(&name, i, rest.span), steps);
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
                // Reading a property fails on `undefined` and `null`; nothing else does.
                let reads = object.props.first().is_some_and(|prop| match prop {
                    ast::ObjectPatProp::KeyValue(prop) => !matches!(prop.key, ast::PropName::Computed(_)),
                    ast::ObjectPatProp::Assign(_) => true,
                    ast::ObjectPatProp::Rest(_) => false,
                });
                if !reads {
                    // Where V8 places it: at a rest's name.
                    let span = match object.props.first() {
                        Some(ast::ObjectPatProp::Rest(rest)) => rest.arg.span(),
                        _ => object.span,
                    };
                    let check = self.fresh("o");
                    steps.push((Target::Temp(check), call_at(span, "%destructured", [ident(&name)])));
                }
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
                                    let target = match &*prop.value {
                                        ast::Pat::Assign(assign) => &*assign.left,
                                        other => other,
                                    };
                                    let found = matches!(target, ast::Pat::Expr(target) if matches!(&**target, ast::Expr::Member(member) if finds(member)));
                                    if has_rest || found {
                                        let key_temp = self.fresh("k");
                                        steps.push((
                                            Target::Temp(key_temp.clone()),
                                            call("%property_key", vec![key.expr.clone()]),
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
                                    prop.key.id.span,
                                )),
                            ));
                            let value = match &prop.value {
                                Some(default) => self.defaulted(value, crate::with::named(&prop.key.id, default.clone()), steps),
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

    /// `member` with its object and its key in temporaries.
    fn found(&mut self, member: &ast::MemberExpr, steps: &mut Vec<(Target, Box<ast::Expr>)>) -> ast::MemberExpr {
        let object = self.fresh("d");
        steps.push((Target::Temp(object.clone()), member.obj.clone()));
        let prop = match &member.prop {
            ast::MemberProp::Computed(key) if !matches!(&*key.expr, ast::Expr::Lit(_)) => {
                let name = self.fresh("d");
                steps.push((Target::Temp(name.clone()), key.expr.clone()));
                ast::MemberProp::Computed(ast::ComputedPropName { span: key.span, expr: ident(&name) })
            }
            other => other.clone(),
        };
        ast::MemberExpr { span: member.span, obj: ident(&object), prop }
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

    /// An array pattern with defaults, patterns or properties in it, one iterator step per element
    /// as it binds, so each default runs between the steps as in JavaScript (`[a = f()] = it`
    /// calls `next()`, then `f`), and what fails closes the iterator. An array is read by index; anything else goes through
    /// `%pattern_iterator`, `%pattern_step` and `%pattern_rest`, and is closed after
    /// the last element unless done (`%pattern_close`).
    fn expand_stepwise(
        &mut self,
        array: &ast::ArrayPat,
        src: Box<ast::Expr>,
        steps: &mut Vec<(Target, Box<ast::Expr>)>,
    ) {
        self.iterates = true;
        let span = self.iteration_place(&src);
        let source = self.fresh("d");
        steps.push((Target::Temp(source.clone()), src));
        let record = self.fresh("d");
        steps.push((
            Target::Temp(record.clone()),
            cond(
                // The rest is copied at once, which only a plain array allows.
                call(if array.elems.iter().any(|element| matches!(element, Some(ast::Pat::Rest(_)))) { "%spread_array" } else { "%is_array" }, [ident(&source)]),
                Box::new(ast::Expr::Lit(ast::Lit::Null(ast::Null { span: DUMMY_SP }))),
                call_at(span, "%pattern_iterator", [ident(&source)]),
            ),
        ));
        let mut rest = false;
        for (i, element) in array.elems.iter().enumerate() {
            let at = Box::new(member(ident(&source), computed_key(*number(i as f64))));
            let step = cond(is_null(&record), at, call("%pattern_step", [ident(&record)]));
            let from = steps.len();
            match element {
                // A hole still takes a step.
                None => {
                    let skipped = self.fresh("d");
                    steps.push((Target::Temp(skipped), step));
                }
                Some(ast::Pat::Rest(pattern)) => {
                    rest = true;
                    let remaining = cond(is_null(&record), elements_after(&source, i, pattern.span), call("%pattern_rest", [ident(&record)]));
                    self.expand_named(&pattern.arg, remaining, steps);
                }
                Some(element) => self.expand_named(element, step, steps),
            }
            for (target, value) in steps.drain(from..).collect::<Vec<_>>() {
                steps.push((Target::Closing(Box::new(target), record.clone()), value));
            }
        }
        if !rest {
            let closed = self.fresh("d");
            let close = cond(
                is_null(&record),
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
        let name = self.fresh(taken_by(target));
        let span = target.span();
        let lifted = std::mem::replace(target, binding(&name));
        Some(declaration(
            kind,
            vec![declarator(lifted, Some(ident(&name)), span)],
        ))
    }

    /// For a function whose parameters are about to be bound in `body`: what that declares of
    /// the names they have or their defaults read is called something else there.
    /// `f(a = x) { var x, a }` reads the `x` around the function, and the second `a` is another
    /// variable that starts as the first.
    fn apart_from_params(&mut self, params: &[&ast::Pat], arrow: bool, body: &mut Vec<ast::Stmt>) {
        struct Reads(Vec<String>);
        impl Visit for Reads {
            fn visit_ident(&mut self, name: &ast::Ident) {
                self.0.push(name.sym.to_string());
            }
        }
        let mut reads = Reads(Vec::new());
        params.iter().for_each(|param| param.visit_with(&mut reads));
        // Plain ones are the body's own variables.
        if params.iter().all(|param| param.is_ident()) {
            return;
        }
        let bound = param_names(params.iter().copied());
        let mut names = declared_names(body, true);
        names.sort();
        names.dedup();
        names.retain(|name| {
            let class = |statement: &ast::Stmt| matches!(statement, ast::Stmt::Decl(ast::Decl::Class(made)) if made.ident.sym == **name);
            // A function's own `arguments` see to themselves (see [Arguments]).
            reads.0.contains(name) && !name.starts_with('%') && (arrow || name != "arguments") && !body.iter().any(class)
        });
        let mut starts = Vec::new();
        for name in names {
            let hidden = format!("{}:{name}", self.fresh("block"));
            let mut rename = AliasParams { names: std::slice::from_ref(&name), alias: Alias::Rename(&hidden), shadowed: Vec::new() };
            let mut made = false;
            for statement in body.iter_mut() {
                if let ast::Stmt::Decl(ast::Decl::Fn(function)) = statement
                    && function.ident.sym == *name
                {
                    function.ident.sym = hidden.as_str().into();
                    made = true;
                }
                statement.visit_mut_with(&mut rename);
            }
            if !made && bound.contains(&name) {
                starts.push(declarator(binding(&hidden), Some(ident(&name)), DUMMY_SP));
            }
        }
        if !starts.is_empty() {
            body.insert(0, declaration(ast::VarDeclKind::Var, starts));
        }
    }

    /// Bind patterns from individual argument slots. All source bindings stay in
    /// one lexical declaration, so defaults see earlier parameters and the TDZ of
    /// later ones. Keep the list when another operation needs it.
    fn bind_parameters(&mut self, params: Vec<ast::Pat>, list: &str, span: Span, needs_list: bool) -> (Vec<ast::Pat>, ast::Stmt) {
        self.parameter_places(&params);
        if needs_list || params.iter().any(|param| matches!(param, ast::Pat::Rest(_))) {
            let (rest, prologue) = bind_from_rest(params, list, span);
            return (vec![rest], prologue);
        }
        let (slots, decls) = params.into_iter().map(|pattern| {
            let slot = self.fresh("arg");
            let span = pattern.span();
            (binding(&slot), declarator(pattern, Some(ident(&slot)), span))
        }).unzip();
        (slots, declaration(ast::VarDeclKind::Let, decls))
    }

    /// Lifts every pattern parameter and returns the declarations, in order.
    fn parameters<'p>(&mut self, params: impl Iterator<Item = &'p mut ast::Pat>) -> Vec<ast::Stmt> {
        params
            .filter_map(|param| self.lift(param, ast::VarDeclKind::Let))
            .collect()
    }
}

impl VisitMut for Desugar<'_> {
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

    fn visit_mut_class(&mut self, class: &mut ast::Class) {
        let outer = std::mem::replace(&mut self.strict, true);
        class.visit_mut_children_with(self);
        self.strict = outer;
    }

    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        let outer = self.strict;
        self.strict |= function.body.as_ref().is_some_and(|body| crate::modules::opens_strict(&body.stmts));
        // Annex B.3.2.1: a sloppy function's block functions are its `var`s too.
        if !self.strict
            && let Some(body) = &mut function.body
        {
            let params = param_names(function.params.iter().map(|param| &param.pat));
            self.block_functions(&mut body.stmts, &params, true);
        }
        // Parameter rewrites below insert at the front, so this stays after the prologue
        // and before the body: lowering starts the generator here.
        if function.is_generator
            && let Some(body) = &mut function.body
        {
            // Temporaries a default reads as well (see [crate::with]) are made before.
            let directives = body.stmts.iter().take_while(|statement| crate::eval::is_directive(statement)).count();
            let temps = body.stmts[directives..].iter().take_while(|statement| is_temps(statement)).count();
            let mut made: Vec<ast::Stmt> = body.stmts.drain(directives..directives + temps).collect();
            made.push(generator_start());
            body.stmts.splice(0..0, made);
        }
        if !self.strict && self.mapped_arguments(function) {
            self.temps.push(Vec::new());
            function.visit_mut_children_with(self);
            let temps = self.temps.pop().unwrap_or_default();
            if let (Some(body), false) = (&mut function.body, temps.is_empty()) {
                body.stmts.insert(0, var_temps(temps));
            }
            self.strict = outer;
            return;
        }
        self.unmapped_function(function);
        self.strict = outer;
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
        let mut prologue_arguments: Option<ast::Stmt> = None;
        if let (Some(mut params), Some(body)) = (plain, &mut constructor.body)
            && let arguments = self.arguments(params.iter_mut().collect(), body)
            && (arguments.is_some() || has_patterns(params.iter()))
            && let count = arguments.as_ref().and_then(|of| self.count(of, params.iter_mut().collect(), body))
        {
            if let Some(count) = count {
                for (param, pat) in constructor.params.iter_mut().zip(params) {
                    if let ast::ParamOrTsParamProp::Param(param) = param {
                        param.pat = pat;
                    }
                }
                constructor.params.push(ast::ParamOrTsParamProp::Param(ast::Param { span: DUMMY_SP, decorators: Vec::new(), pat: count }));
            } else {
                let name = self.fresh("params");
                self.apart_from_params(&params.iter().collect::<Vec<_>>(), false, &mut body.stmts);
                self.parameter_places(&params);
                self.lengths.insert(constructor.span.lo, param_length(params.iter()));
                let span = params.first().map_or(DUMMY_SP, |param| param.span());
                let (rest, prologue) = bind_from_rest(params, &name, span);
                constructor.params = vec![ast::ParamOrTsParamProp::Param(ast::Param {
                    span,
                    decorators: Vec::new(),
                    pat: rest,
                })];
                body.stmts.insert(0, prologue);
                prologue_arguments = self.arguments_from(arguments, body, &name);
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
            body.stmts.splice(0..0, prologue_arguments);
        }
        self.temps.push(Vec::new());
        constructor.visit_mut_children_with(self);
        let temps = self.temps.pop().unwrap_or_default();
        if let (Some(body), false) = (&mut constructor.body, temps.is_empty()) {
            body.stmts.insert(0, var_temps(temps));
        }
    }

    fn visit_mut_arrow_expr(&mut self, arrow: &mut ast::ArrowExpr) {
        let outer = self.strict;
        self.strict |= matches!(&*arrow.body, ast::ArrowFunctionBody::FunctionBody(body) if crate::modules::opens_strict(&body.stmts));
        if !self.strict
            && let ast::ArrowFunctionBody::FunctionBody(body) = &mut *arrow.body
        {
            let params = param_names(arrow.params.iter());
            self.block_functions(&mut body.stmts, &params, true);
        }
        let kept = matches!(&*arrow.body, ast::ArrowFunctionBody::FunctionBody(body)
            if crate::eval::binds_inside(&arrow.params.iter().collect::<Vec<_>>(), &body.stmts));
        if kept || has_patterns(arrow.params.iter()) {
            self.lengths.insert(arrow.span.lo, param_length(arrow.params.iter()));
            let name = self.fresh("params");
            let params = std::mem::take(&mut arrow.params);
            if let ast::ArrowFunctionBody::FunctionBody(body) = &mut *arrow.body {
                self.apart_from_params(&params.iter().collect::<Vec<_>>(), true, &mut body.stmts);
            }
            let span = params.first().map_or(DUMMY_SP, |param| param.span());
            let (slots, prologue) = self.bind_parameters(params, &name, span, kept);
            arrow.params = slots;
            block_body(arrow).insert(0, prologue);
            if kept {
                crate::eval::make_first(block_body(arrow));
            }
        }
        let prologue = self.parameters(arrow.params.iter_mut());
        if !prologue.is_empty() {
            block_body(arrow).splice(0..0, prologue);
        }
        self.temps.push(Vec::new());
        arrow.visit_mut_children_with(self);
        self.strict = outer;
        let temps = self.temps.pop().unwrap_or_default();
        if !temps.is_empty() {
            block_body(arrow).insert(0, var_temps(temps));
        }
    }

    fn visit_mut_catch_clause(&mut self, clause: &mut ast::CatchClause) {
        // What the block declares is not there for the parameter.
        let own = declared_names(&clause.body.stmts, false);
        let apart = clause.param.as_ref().is_some_and(|param| {
            let bound = param_names([param]);
            !param.is_ident() && own.iter().any(|name| !bound.contains(name) && mentions(param, name))
        });
        if let Some(param) = &mut clause.param
            && let Some(declaration) = self.lift(param, ast::VarDeclKind::Let)
        {
            if apart {
                let block = std::mem::take(&mut clause.body.stmts);
                clause.body.stmts.push(ast::Stmt::Block(ast::BlockStmt { span: clause.body.span, stmts: block, ..Default::default() }));
            }
            clause.body.stmts.insert(0, declaration);
        }
        clause.visit_mut_children_with(self);
    }

    fn visit_mut_prop_name(&mut self, name: &mut ast::PropName) {
        // `{ 1n: v }` is `{ "1": v }`.
        if let ast::PropName::BigInt(key) = name {
            *name = ast::PropName::Str(ast::Str { span: key.span, value: key.value.to_string().as_str().into(), raw: None });
        }
        name.visit_mut_children_with(self);
    }

    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        // What the head declares is there for its value, without one of its own yet.
        let unread = lexical_head(&statement.left);
        let of = match &mut *statement.right {
            ast::Expr::Call(keys) if matches!(&keys.callee, ast::Callee::Expr(callee) if matches!(&**callee, ast::Expr::Ident(name) if name.sym == "%for_in_keys")) => {
                &mut keys.args[0].expr
            }
            _ => &mut statement.right,
        };
        without(of, unread);
        let head = match &mut statement.left {
            ast::ForHead::VarDecl(declaration) if declaration.decls.len() == 1 => {
                let kind = declaration.kind;
                self.lift(&mut declaration.decls[0].name, kind)
            }
            ast::ForHead::Pat(pattern)
                if matches!(&**pattern, ast::Pat::Array(_) | ast::Pat::Object(_)) =>
            {
                // `for ([a, b] of xs)`: a fresh `const` each iteration, assigned to the pattern.
                let name = self.fresh(taken_by(pattern));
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
                let (target, records) = target.records();
                let value = closing(value, &records);
                let pattern = match target {
                    Target::Closing(..) => unreachable!("taken off above"),
                    Target::Name(name) => ast::Pat::Ident(name.into()),
                    Target::Temp(name) => binding(&name),
                    Target::Member(member) => {
                        self.fail(member.span, "unsupported destructuring target");
                        return;
                    }
                    Target::Super(member) => {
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
            let (is_call, spreads): (bool, Vec<&mut ast::ExprOrSpread>) = match expression {
                ast::Expr::Array(array) => (false, array.elems.iter_mut().flatten().collect()),
                ast::Expr::Call(call) => (true, call.args.iter_mut().collect()),
                ast::Expr::New(new) => (true, new.args.iter_mut().flatten().collect()),
                _ => (false, Vec::new()),
            };
            let last_spread = is_call
                && spreads.last().is_some_and(|arg| arg.spread.is_some())
                && spreads[..spreads.len() - 1].iter().all(|arg| arg.spread.is_none());
            for arg in spreads.into_iter().filter(|arg| arg.spread.is_some()) {
                let value = std::mem::replace(&mut arg.expr, ident("%unused"));
                arg.expr = self.spread_value(value, last_spread);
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
            let (target, records) = target.records();
            // Finding a property, and writing it, can fail as well.
            let writes = matches!(target, Target::Member(_) | Target::Super(_));
            let value = if writes { value } else { closing(value, &records) };
            let left = match target {
                Target::Closing(..) => unreachable!("taken off above"),
                Target::Name(name) => {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name.into()))
                }
                Target::Member(member) => {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member))
                }
                Target::Super(member) => {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::SuperProp(member))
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
            let written = Box::new(ast::Expr::Assign(ast::AssignExpr {
                span,
                op: ast::AssignOp::Assign,
                left,
                right: value,
            }));
            exprs.push(if writes { closing(written, &records) } else { written });
        }
        exprs.push(ident(&name));
        *expression = ast::Expr::Paren(ast::ParenExpr {
            span,
            expr: Box::new(ast::Expr::Seq(ast::SeqExpr { span, exprs })),
        });
    }
}

/// Whether an array pattern binds step by step (see `expand_stepwise`): more than names are
/// in it, and its source may be something other than an array.
fn stepwise(array: &ast::ArrayPat, src: &ast::Expr) -> bool {
    let name = |target: &ast::Pat| match target {
        ast::Pat::Ident(_) => true,
        ast::Pat::Expr(target) => matches!(&**target, ast::Expr::Ident(_)),
        // When a default that runs nothing is worked out shows to no one.
        ast::Pat::Assign(assign) => {
            let target = match &*assign.left {
                ast::Pat::Ident(_) => true,
                ast::Pat::Expr(target) => target.is_ident(),
                _ => false,
            };
            target && runs_nothing(&assign.right)
        }
        _ => false,
    };
    let more = array.elems.iter().flatten().any(|element| match element {
        ast::Pat::Rest(rest) => !name(&rest.arg),
        other => !name(other),
    });
    let known_array = match src {
        ast::Expr::Array(_) => true,
        // Same as `iterable_taking`: only the rewritten rest array is known. `arguments`
        // is an object, so a defaulted pattern has to step its iterator.
        ast::Expr::Ident(name) => name.sym.starts_with("%params"),
        _ => false,
    };
    more && !known_array
}

/// Whether working `value` out calls nothing, reads no variable and cannot fail.
fn runs_nothing(value: &ast::Expr) -> bool {
    match value {
        ast::Expr::Lit(value) => !matches!(value, ast::Lit::Regex(_)),
        ast::Expr::Paren(inner) => runs_nothing(&inner.expr),
        ast::Expr::Unary(unary) => matches!((unary.op, &*unary.arg), (ast::UnaryOp::Minus, ast::Expr::Lit(ast::Lit::Num(_))) | (ast::UnaryOp::Void | ast::UnaryOp::Bang, ast::Expr::Lit(_))),
        ast::Expr::Tpl(template) => template.exprs.is_empty(),
        ast::Expr::Array(array) => array.elems.iter().flatten().all(|item| item.spread.is_none() && runs_nothing(&item.expr)),
        ast::Expr::Object(object) => object.props.is_empty(),
        ast::Expr::Arrow(_) | ast::Expr::Fn(_) => true,
        _ => false,
    }
}

/// `test ? cons : alt`.
pub(crate) fn cond(test: Box<ast::Expr>, cons: Box<ast::Expr>, alt: Box<ast::Expr>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Cond(ast::CondExpr {
        span: DUMMY_SP,
        test,
        cons,
        alt,
    }))
}

pub(crate) fn ident(name: &str) -> Box<ast::Expr> {
    Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(
        name.into(),
        DUMMY_SP,
    )))
}

pub(crate) fn binding(name: &str) -> ast::Pat {
    ast::Pat::Ident(ast::Ident::new_no_ctxt(name.into(), DUMMY_SP).into())
}

pub(crate) fn number(value: f64) -> Box<ast::Expr> {
    Box::new(ast::Expr::Lit(ast::Lit::Num(ast::Number {
        span: DUMMY_SP,
        value,
        raw: None,
    })))
}

/// Whether `default` needs a temporary once it is rewritten, which the body has: for a spread, or an
/// assignment to a pattern. The functions in it have their own.
fn needs_temps(default: &ast::Expr) -> bool {
    struct Needs(bool);
    impl Visit for Needs {
        fn visit_expr_or_spread(&mut self, item: &ast::ExprOrSpread) {
            self.0 |= item.spread.is_some();
            item.visit_children_with(self);
        }

        fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
            self.0 |= matches!(assign.left, ast::AssignTarget::Pat(_));
            assign.visit_children_with(self);
        }

        fn visit_function(&mut self, _: &ast::Function) {}

        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    }
    let mut needs = Needs(false);
    default.visit_with(&mut needs);
    needs.0
}

/// Whether the body has to bind `params`: one is a destructuring pattern (with or without a default),
/// has a default that [needs_temps], or is named in a default up to its own: that one may not read it
/// yet, and a function in it reads it later.
fn has_patterns<'p>(mut params: impl Iterator<Item = &'p ast::Pat>) -> bool {
    let mut defaulted: Vec<&ast::Expr> = Vec::new();
    params.any(|param| match param {
        ast::Pat::Array(_) | ast::Pat::Object(_) => true,
        ast::Pat::Assign(assign) => {
            defaulted.push(&assign.right);
            needs_temps(&assign.right) || !matches!(&*assign.left, ast::Pat::Ident(name) if !defaulted.iter().any(|default| mentions(*default, &name.id.sym)))
        }
        // The count of the arguments is there before any default runs.
        ast::Pat::Rest(rest) => !matches!(&*rest.arg, ast::Pat::Ident(name) if &*name.id.sym == COUNT || !defaulted.iter().any(|default| mentions(*default, &name.id.sym))),
        ast::Pat::Ident(name) => defaulted.iter().any(|default| mentions(*default, &name.id.sym)),
        _ => false,
    })
}

/// What looks for a name, and whether it is there.
struct Finder<'n>(&'n str, bool);

/// Whether `code` has `name` as a name, in a function in it too.
fn mentions(code: &impl for<'n> VisitWith<Finder<'n>>, name: &str) -> bool {
    let mut finder = Finder(name, false);
    code.visit_with(&mut finder);
    finder.1
}

impl Visit for Finder<'_> {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.1 |= &*ident.sym == self.0;
    }
}

/// `...name` and `let [params...] = name;`: a parameter list bound from one rest array.
/// The variable a function has its `arguments` object in.
struct Arguments {
    /// `arguments`, but where the body declares another and only the parameters see this one.
    name: String,
    /// `var` where the body has a `var arguments` too: it is the same variable.
    kind: ast::VarDeclKind,
    /// No parameter's default reads it and no direct `eval` may: its elements can be read
    /// from the array of them.
    plain: bool,
}

impl Arguments {
    /// `let arguments = make(...)`, ahead of the parameter bindings.
    fn declare<const N: usize>(&self, make: &str, from: [Box<ast::Expr>; N]) -> ast::Stmt {
        declaration(self.kind, vec![declarator(binding(&self.name), Some(call(make, from)), DUMMY_SP)])
    }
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

/// Moves each `function a() {}` of a body where `a` is one of the parameters `names` to its
/// start, as `a = function a() {};`: where the parameters are bound by statements, it comes after.
fn hoist_parameter_functions(statements: &mut Vec<ast::Stmt>, names: &[String]) {
    let hoisted: Vec<ast::Stmt> = statements
        .extract_if(.., |statement| matches!(statement, ast::Stmt::Decl(ast::Decl::Fn(made)) if names.iter().any(|name| *name == *made.ident.sym)))
        .filter_map(|statement| {
            let ast::Stmt::Decl(ast::Decl::Fn(ast::FnDecl { ident, function, .. })) = statement else { return None };
            let span = function.span;
            let left = ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ast::BindingIdent::from(ident)));
            // Without a name of its own, which would hide the parameter in it: the assignment gives it that.
            let right = Box::new(ast::Expr::Fn(ast::FnExpr { ident: None, function }));
            let expr = Box::new(ast::Expr::Assign(ast::AssignExpr { span, op: ast::AssignOp::Assign, left, right }));
            Some(ast::Stmt::Expr(ast::ExprStmt { span, expr }))
        })
        .collect();
    statements.splice(0..0, hoisted);
}

/// Whether `body` reads `arguments` itself or through an arrow function, as what an `eval` is
/// given does (see [crate::eval]); other functions have their own.
pub(crate) fn uses_arguments(body: &impl VisitWith<ArgumentsFinder>) -> bool {
    let mut finder = ArgumentsFinder(false);
    body.visit_with(&mut finder);
    finder.0
}

/// The elements of `list`, a string or what a pattern reads by index, from `from`: an array of
/// its own.
fn elements_after(list: &str, from: usize, span: Span) -> Box<ast::Expr> {
    let copy = Box::new(ast::Expr::Array(ast::ArrayLit {
        span: DUMMY_SP,
        elems: vec![Some(ast::ExprOrSpread { spread: Some(DUMMY_SP), expr: ident(list) })],
    }));
    call_at(span, "%elements_after", [copy, number(from as f64)])
}

/// What a body does with `arguments`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ArgumentsUse {
    /// It reads its length: that of the array of them is the same, and no object is made.
    Length,
    /// It passes it on too, as `f.apply(t, arguments)`: that takes the array as well, unless
    /// `apply` is not `Function.prototype.apply`.
    Applies,
    /// It reads elements too, and writes none: the array has them, and what it has not
    /// (`%argument_at`) is read from an object made then.
    Elements,
    Other,
}

impl ArgumentsUse {
    fn of(body: &impl VisitWith<UseFinder>) -> Self {
        let mut finder = UseFinder { other: false, applies: false, elements: false, arrows: 0 };
        body.visit_with(&mut finder);
        match finder {
            UseFinder { other: true, .. } => Self::Other,
            UseFinder { applies: true, elements: true, .. } => Self::Other,
            UseFinder { elements: true, .. } => Self::Elements,
            UseFinder { applies: true, .. } => Self::Applies,
            _ => Self::Length,
        }
    }
}

/// Whether `call` is `f.apply(t, arguments)`.
fn applies_arguments(call: &ast::CallExpr) -> bool {
    matches!(&call.callee, ast::Callee::Expr(callee)
        if matches!(&**callee, ast::Expr::Member(member) if matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == "apply")))
        && matches!(&call.args[..], [ast::ExprOrSpread { spread: None, .. }, ast::ExprOrSpread { spread: None, expr }]
            if matches!(&**expr, ast::Expr::Ident(ident) if ident.sym == "arguments"))
}

/// Whether `args` are of an `f.apply(t, arguments)` that [`FromArray`] rewrote: lowering them
/// asks (`%applies()`) what `f.apply` is.
pub(crate) fn asks_what_applies(args: &[ast::ExprOrSpread]) -> bool {
    matches!(args, [_, ast::ExprOrSpread { expr, .. }]
        if matches!(&**expr, ast::Expr::Cond(choice)
            if matches!(&*choice.test, ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), .. })
                if matches!(&**callee, ast::Expr::Ident(name) if name.sym == "%applies"))))
}

/// `arguments` in `arguments.length`.
fn counted(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Ident(prop), .. })
        if prop.sym == "length" && matches!(&**obj, ast::Expr::Ident(ident) if ident.sym == "arguments"))
}

/// The `i` of `arguments[i]`.
fn element(expr: &ast::Expr) -> Option<&ast::Expr> {
    match expr {
        ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Computed(key), .. }) => {
            matches!(&**obj, ast::Expr::Ident(ident) if ident.sym == "arguments").then_some(&*key.expr)
        }
        ast::Expr::Paren(inner) => element(&inner.expr),
        _ => None,
    }
}

/// Finds what [`ArgumentsUse`] says.
struct UseFinder {
    other: bool,
    applies: bool,
    elements: bool,
    /// Arrow functions around: they would need the function's `%callee`.
    arrows: u32,
}

impl UseFinder {
    /// Of an expression whose value is just taken: no error is of it.
    fn taken(&mut self, expr: &ast::Expr) {
        match expr {
            ast::Expr::Paren(inner) => self.taken(&inner.expr),
            ast::Expr::Cond(choice) => [&choice.test, &choice.cons, &choice.alt].into_iter().for_each(|expr| self.taken(expr)),
            ast::Expr::Bin(binary) if matches!(binary.op, ast::BinaryOp::LogicalOr | ast::BinaryOp::LogicalAnd | ast::BinaryOp::NullishCoalescing) => {
                self.taken(&binary.left);
                self.taken(&binary.right);
            }
            _ => match element(expr) {
                Some(key) => {
                    self.elements = true;
                    self.taken(key);
                }
                None => expr.visit_with(self),
            },
        }
    }

    fn given(&mut self, args: &[ast::ExprOrSpread]) {
        for arg in args {
            match arg.spread {
                None => self.taken(&arg.expr),
                Some(_) => arg.visit_with(self),
            }
        }
    }
}

impl Visit for UseFinder {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.other |= ident.sym == "arguments";
    }
    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        self.arrows += 1;
        arrow.visit_children_with(self);
        self.arrows -= 1;
    }
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if self.arrows == 0 && applies_arguments(call) {
            self.applies = true;
            call.callee.visit_with(self);
            call.args[0].visit_with(self);
        } else {
            call.callee.visit_with(self);
            self.given(&call.args);
        }
    }
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        new.callee.visit_with(self);
        self.given(new.args.as_deref().unwrap_or_default());
    }
    fn visit_var_declarator(&mut self, variable: &ast::VarDeclarator) {
        variable.name.visit_with(self);
        match &variable.init {
            Some(init) if variable.name.is_ident() => self.taken(init),
            init => init.visit_with(self),
        }
    }
    fn visit_return_stmt(&mut self, statement: &ast::ReturnStmt) {
        if let Some(value) = &statement.arg {
            self.taken(value);
        }
    }
    fn visit_if_stmt(&mut self, statement: &ast::IfStmt) {
        self.taken(&statement.test);
        statement.cons.visit_with(self);
        statement.alt.visit_with(self);
    }
    /// What is read in a class has no `%callee` there.
    fn visit_class(&mut self, class: &ast::Class) {
        let before = std::mem::take(&mut self.elements);
        class.visit_children_with(self);
        self.other |= self.elements;
        self.elements |= before;
    }
    fn visit_expr(&mut self, expr: &ast::Expr) {
        match expr {
            // An error names what it is of, as in `arguments[0].m()`.
            _ if element(expr).is_some() => self.other = true,
            _ if counted(expr) => {}
            ast::Expr::Bin(binary) if !matches!(binary.op, ast::BinaryOp::In | ast::BinaryOp::InstanceOf | ast::BinaryOp::LogicalOr | ast::BinaryOp::LogicalAnd | ast::BinaryOp::NullishCoalescing) => {
                self.taken(&binary.left);
                self.taken(&binary.right);
            }
            ast::Expr::Unary(unary) if unary.op != ast::UnaryOp::Delete => self.taken(&unary.arg),
            ast::Expr::Assign(assign) if assign.op == ast::AssignOp::Assign && matches!(assign.left, ast::AssignTarget::Simple(_)) => {
                assign.left.visit_with(self);
                self.taken(&assign.right);
            }
            _ => expr.visit_children_with(self),
        }
    }
    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        self.other |= counted(&update.arg) || element(&update.arg).is_some();
        update.visit_children_with(self);
    }
    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        self.other |= unary.op == ast::UnaryOp::Delete && (counted(&unary.arg) || element(&unary.arg).is_some());
        unary.visit_children_with(self);
    }
    fn visit_pat(&mut self, pat: &ast::Pat) {
        self.other |= matches!(pat, ast::Pat::Expr(target) if counted(target) || element(target).is_some());
        pat.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_constructor(&mut self, _: &ast::Constructor) {}
}

/// Reads `arguments.length` from [COUNT].
struct FromCount;

impl VisitMut for FromCount {
    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        if counted(expr) {
            *expr = ast::Expr::Ident(ast::Ident::new_no_ctxt(COUNT.into(), expr.span()));
        } else {
            expr.visit_mut_children_with(self);
        }
    }
    fn visit_mut_function(&mut self, _: &mut ast::Function) {}
    fn visit_mut_constructor(&mut self, _: &mut ast::Constructor) {}
}

/// Reads `arguments` from `list`, the array of them.
struct FromArray<'a> {
    list: &'a str,
    /// A sloppy function's, whose `arguments.callee` is the function.
    sloppy: bool,
    /// Where something is applied to them: the variable with their object, once an `apply` of
    /// the program's own was given one, and what makes it.
    object: Option<(&'a str, Box<ast::Expr>)>,
}

impl FromArray<'_> {
    /// The object if there is one, or else the array.
    fn current(&self) -> Box<ast::Expr> {
        match &self.object {
            Some((name, _)) => either(ident(name), ident(self.list)),
            None => ident(self.list),
        }
    }
}

/// `left ?? right`.
fn either(left: Box<ast::Expr>, right: Box<ast::Expr>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Bin(ast::BinExpr { span: DUMMY_SP, op: ast::BinaryOp::NullishCoalescing, left, right }))
}

impl VisitMut for FromArray<'_> {
    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        if counted(expr)
            && let ast::Expr::Member(member) = expr
        {
            member.obj = self.current();
        } else if let ast::Expr::Member(_) = expr
            && element(expr).is_some()
        {
            expr.visit_mut_children_with(self);
            if let ast::Expr::Member(member) = expr
                && let ast::MemberProp::Computed(key) = &member.prop
            {
                let callee = self.sloppy.then(|| ident("%callee"));
                *expr = *call_at(member.span, "%argument_at", [ident(self.list), key.expr.clone()].into_iter().chain(callee));
            }
        } else {
            expr.visit_mut_children_with(self);
        }
    }
    fn visit_mut_call_expr(&mut self, call: &mut ast::CallExpr) {
        if applies_arguments(call)
            && let Some((name, make)) = &self.object
        {
            let made = Box::new(ast::Expr::Assign(ast::AssignExpr {
                span: DUMMY_SP,
                op: ast::AssignOp::Assign,
                left: ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ast::BindingIdent {
                    id: ast::Ident::new_no_ctxt((*name).into(), DUMMY_SP),
                    type_ann: None,
                })),
                right: make.clone(),
            }));
            call.args[1].expr = cond(call_at(call.args[1].expr.span(), "%applies", []), self.current(), either(ident(name), made));
        }
        call.visit_mut_children_with(self);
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

/// The property name a number key denotes, for excluding it from an object rest.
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

pub(crate) fn arg(expr: Box<ast::Expr>) -> ast::ExprOrSpread {
    ast::ExprOrSpread { spread: None, expr }
}

/// Where V8 places what goes wrong with `value`: a property at its name.
fn read_at(value: &ast::Expr) -> Span {
    match value {
        ast::Expr::Member(member) => member.prop.span(),
        value => value.span(),
    }
}

pub(crate) fn call(callee: &str, args: impl IntoIterator<Item = Box<ast::Expr>>) -> Box<ast::Expr> {
    call_at(DUMMY_SP, callee, args)
}

pub(crate) fn call_at(span: Span, callee: &str, args: impl IntoIterator<Item = Box<ast::Expr>>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Call(ast::CallExpr {
        span,
        ctxt: SyntaxContext::empty(),
        callee: ast::Callee::Expr(ident(callee)),
        args: args.into_iter().map(arg).collect(),
        type_args: None,
    }))
}

pub(crate) fn declarator(name: ast::Pat, init: Option<Box<ast::Expr>>, span: Span) -> ast::VarDeclarator {
    ast::VarDeclarator {
        span,
        name,
        init,
        definite: false,
    }
}

pub(crate) fn declaration(kind: ast::VarDeclKind, decls: Vec<ast::VarDeclarator>) -> ast::Stmt {
    ast::Stmt::Decl(ast::Decl::Var(Box::new(ast::VarDecl {
        span: DUMMY_SP,
        ctxt: SyntaxContext::empty(),
        kind,
        declare: false,
        decls,
    })))
}

/// Whether `name` is one [Desugar::fresh] made: `%params0`, `%block3:f`.
pub(crate) fn is_made(name: &str) -> bool {
    let Some(name) = name.strip_prefix('%') else { return false };
    let count = name.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let rest = count.trim_start_matches(|c: char| c.is_ascii_digit());
    count.len() < name.len() && rest.len() < count.len() && (rest.is_empty() || rest.starts_with(':'))
}

/// `%start_generator`: the generator object is made here, after the parameter prologue.
fn generator_start() -> ast::Stmt {
    ast::Stmt::Expr(ast::ExprStmt {
        span: DUMMY_SP,
        expr: ident("%start_generator"),
    })
}

/// Whether `statement` is the generator start marker [generator_start] writes.
pub(crate) fn is_generator_start(statement: &ast::Stmt) -> bool {
    matches!(statement, ast::Stmt::Expr(statement) if is_start_marker(&statement.expr))
}

/// Whether `expr` is the marker's, which names no variable.
pub(crate) fn is_start_marker(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Ident(ident) if ident.sym == "%start_generator")
}

/// `var %d0, %d1;` for an assignment pattern's temporaries.
pub(crate) fn var_temps(temps: Vec<String>) -> ast::Stmt {
    declare_temps(ast::VarDeclKind::Var, temps)
}

pub(crate) fn declare_temps(kind: ast::VarDeclKind, temps: Vec<String>) -> ast::Stmt {
    declaration(
        kind,
        temps
            .iter()
            .map(|name| declarator(binding(name), None, DUMMY_SP))
            .collect(),
    )
}

/// Whether `statement` is what [var_temps] writes.
fn is_temps(statement: &ast::Stmt) -> bool {
    matches!(statement, ast::Stmt::Decl(ast::Decl::Var(made)) if made.kind == ast::VarDeclKind::Var
        && made.decls.iter().all(|item| item.init.is_none() && matches!(&item.name, ast::Pat::Ident(name) if name.sym.starts_with('%'))))
}

/// An arrow's body as a block, converting `=> e` to `=> { return e; }`.
pub(crate) fn block_body(arrow: &mut ast::ArrowExpr) -> &mut Vec<ast::Stmt> {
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

impl Desugar<'_> {
    /// The `arguments` a function with these parameters and body needs. None when nothing
    /// reads it, or when what reads it finds a parameter, or a `let`, `const`, `class` or
    /// function of the body, by that name.
    fn arguments(&mut self, params: Vec<&mut ast::Pat>, body: &ast::FunctionBody) -> Option<Arguments> {
        let in_params = params.iter().any(|param| uses_arguments(&**param));
        if !in_params && !uses_arguments(body) || param_names(params.iter().map(|param| &**param)).iter().any(|name| name == "arguments") {
            return None;
        }
        let names = ["arguments".to_string()];
        if declared_names(&body.stmts, false).contains(&names[0]) {
            if !in_params {
                return None;
            }
            let name = self.fresh("args");
            for param in params {
                param.visit_mut_with(&mut AliasParams { names: &names, alias: Alias::Rename(&name), shadowed: Vec::new() });
            }
            return Some(Arguments { name, kind: ast::VarDeclKind::Let, plain: false });
        }
        let kind = if redeclares(&body.stmts, &names) { ast::VarDeclKind::Var } else { ast::VarDeclKind::Let };
        let [name] = names;
        let plain = !in_params
            && !crate::eval::binds_inside(&params.iter().map(|param| &**param).collect::<Vec<_>>(), &body.stmts);
        Some(Arguments { name, kind, plain })
    }

    /// The parameter for how many arguments there are, when a function with these parameters and
    /// `body` asks nothing else of its `arguments`, and has it read that. Its own parameters stay.
    fn count(&mut self, arguments: &Arguments, mut params: Vec<&mut ast::Pat>, body: &mut ast::FunctionBody) -> Option<ast::Pat> {
        let simple = |param: &&mut ast::Pat| match &**param {
            ast::Pat::Ident(_) => true,
            ast::Pat::Assign(assign) => assign.left.is_ident(),
            _ => false,
        };
        let only_length = arguments.name == "arguments"
            && params.iter().all(simple)
            && params.iter().all(|param| ArgumentsUse::of(&**param) == ArgumentsUse::Length)
            && ArgumentsUse::of(body) == ArgumentsUse::Length
            // Those are all bound from one array, which has the length.
            && !has_patterns(params.iter().map(|param| &**param))
            && !crate::eval::binds_inside(&params.iter().map(|param| &**param).collect::<Vec<_>>(), &body.stmts);
        if !only_length {
            return None;
        }
        self.apart_from_params(&params.iter().map(|param| &**param).collect::<Vec<_>>(), false, &mut body.stmts);
        params.iter_mut().for_each(|param| param.visit_mut_with(&mut FromCount));
        body.visit_mut_with(&mut FromCount);
        Some(ast::Pat::Rest(ast::RestPat {
            span: DUMMY_SP,
            dot3_token: DUMMY_SP,
            arg: Box::new(binding(COUNT)),
            type_ann: None,
        }))
    }

    /// A sloppy function with plain parameters that uses `arguments`: its `arguments` is
    /// mapped, `callee` the function, and its parameters are that object's elements,
    /// `%view[i]` (see `argumentsView` in the prelude). `function f(a, b)` becomes
    /// `function f(...%p) { let arguments = %mapped_arguments(%p, %callee); let %v =
    /// %arguments_view(arguments, 2); ... }`, every `a` in it `%v[0]`. Where a name
    /// could mean another binding (a `var` or function of the same name),
    /// the parameters stay plain bindings. False when the function is not such.
    fn mapped_arguments(&mut self, function: &mut ast::Function) -> bool {
        let Some(body) = &mut function.body else {
            return false;
        };
        let names: Vec<String> = match function
            .params
            .iter()
            .map(|param| match &param.pat {
                ast::Pat::Ident(binding) => Some(binding.id.sym.to_string()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        {
            Some(names) => names,
            None => return false,
        };
        let Some(arguments) = self.arguments(function.params.iter_mut().map(|param| &mut param.pat).collect(), body) else {
            return false;
        };
        if let Some(pat) = self.count(&arguments, function.params.iter_mut().map(|param| &mut param.pat).collect(), body) {
            function.params.push(ast::Param { span: DUMMY_SP, decorators: Vec::new(), pat });
            return true;
        }
        let name = self.fresh("params");
        // A function declared by a parameter's name is that parameter from the start, in
        // `arguments` too: it is a write of it, ahead of the body.
        hoist_parameter_functions(&mut body.stmts, &names);
        let unique = names.iter().enumerate().all(|(i, name)| !names[..i].contains(name));
        let aliased = !names.is_empty()
            && unique
            && !redeclares(&body.stmts, &names);
        let aliasing = if aliased { aliasing(&*body, &names) } else { Aliasing::None };
        let needs = ArgumentsUse::of(body);
        // A parameter that is written shows in the object, and so does one twice of a name.
        let elements = needs == ArgumentsUse::Elements && arguments.plain && unique && aliasing == Aliasing::None;
        if needs == ArgumentsUse::Length || elements || needs == ArgumentsUse::Applies && aliasing == Aliasing::None {
            // No object, as for any function.
            let object = self.from_array(body, &name, needs, true, "%mapped_arguments", [ident(&name), ident("%callee")]);
            let params = std::mem::take(&mut function.params);
            let span = params.first().map_or(DUMMY_SP, |param| param.span);
            self.lengths.insert(function.span.lo, params.len() as u32);
            let (rest, prologue) = bind_from_rest(params.into_iter().map(|param| param.pat).collect(), &name, span);
            function.params = vec![ast::Param { span, decorators: Vec::new(), pat: rest }];
            body.stmts.splice(0..0, object.into_iter().chain([prologue]));
            return true;
        }
        self.arguments = true;
        let params = std::mem::take(&mut function.params);
        let span = params.first().map_or(DUMMY_SP, |param| param.span);
        self.lengths.insert(function.span.lo, params.len() as u32);
        let rest = ast::Pat::Rest(ast::RestPat {
            span,
            dot3_token: span,
            arg: Box::new(binding(&name)),
            type_ann: None,
        });
        function.params = vec![ast::Param { span, decorators: Vec::new(), pat: rest }];
        let mut prologue = vec![arguments.declare("%mapped_arguments", [ident(&name), ident("%callee")])];
        if aliasing == Aliasing::Forward {
            // A nested function's `arguments` is its own: the writes name this one.
            let args = self.fresh("args");
            body.visit_mut_with(&mut AliasParams { names: &names, alias: Alias::Forward(&args), shadowed: Vec::new() });
            prologue.push(declaration(
                ast::VarDeclKind::Let,
                vec![declarator(binding(&args), Some(ident("arguments")), DUMMY_SP)],
            ));
        }
        if aliasing == Aliasing::Full {
            let view = self.fresh("view");
            body.visit_mut_with(&mut AliasParams { names: &names, alias: Alias::View(&view), shadowed: Vec::new() });
            prologue.push(declaration(
                ast::VarDeclKind::Let,
                vec![declarator(
                    binding(&view),
                    Some(call("%arguments_view", [ident("arguments"), number(names.len() as f64)])),
                    DUMMY_SP,
                )],
            ));
        } else {
            let params = names.iter().map(|name| binding(name)).collect();
            prologue.push(bind_from_rest(params, &name, span).1);
        }
        body.stmts.splice(0..0, prologue);
        true
    }

    /// The statement that makes `arguments` from `list`, the array of them. None when
    /// `body`, which binds the parameters by now, needs no object.
    fn arguments_from(&mut self, arguments: Option<Arguments>, body: &mut ast::FunctionBody, list: &str) -> Option<ast::Stmt> {
        let arguments = arguments?;
        let needs = ArgumentsUse::of(body);
        if arguments.name == "arguments" && needs != ArgumentsUse::Other && (needs != ArgumentsUse::Elements || arguments.plain) {
            return self.from_array(body, list, needs, false, "%arguments_object", [ident(list)]);
        }
        self.arguments = true;
        Some(arguments.declare("%arguments_object", [ident(list)]))
    }

    /// Has `body` read `arguments`, which it uses as `needs` says, from `list`, the array of them.
    /// Gives the declaration of the variable for their object, which `make` makes `from` those,
    /// where it may need one yet.
    fn from_array<const N: usize>(
        &mut self,
        body: &mut ast::FunctionBody,
        list: &str,
        needs: ArgumentsUse,
        sloppy: bool,
        make: &str,
        from: [Box<ast::Expr>; N],
    ) -> Option<ast::Stmt> {
        if needs == ArgumentsUse::Elements {
            // For `%argument_at`.
            self.arguments = true;
        }
        if needs != ArgumentsUse::Applies {
            body.visit_mut_with(&mut FromArray { list, sloppy, object: None });
            return None;
        }
        self.arguments = true;
        let name = self.fresh("args");
        body.visit_mut_with(&mut FromArray { list, sloppy, object: Some((&name, call(make, from))) });
        Some(declaration(ast::VarDeclKind::Let, vec![declarator(binding(&name), None, DUMMY_SP)]))
    }

    fn unmapped_function(&mut self, function: &mut ast::Function) {
        // When a default needs `arguments`, make the object before binding parameters.
        let mut prologue_arguments: Option<ast::Stmt> = None;
        let mut kept = false;
        if let Some(body) = &mut function.body {
            let mut arguments = self.arguments(function.params.iter_mut().map(|param| &mut param.pat).collect(), body);
            if let Some(of) = &arguments
                && let Some(pat) = self.count(of, function.params.iter_mut().map(|param| &mut param.pat).collect(), body)
            {
                function.params.push(ast::Param { span: DUMMY_SP, decorators: Vec::new(), pat });
                arguments = None;
            }
            kept = crate::eval::binds_inside(&function.params.iter().map(|param| &param.pat).collect::<Vec<_>>(), &body.stmts);
            let name = if arguments.is_some() || kept || has_patterns(function.params.iter().map(|param| &param.pat)) {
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
                self.apart_from_params(&params.iter().map(|param| &param.pat).collect::<Vec<_>>(), false, &mut body.stmts);
                hoist_parameter_functions(&mut body.stmts, &param_names(params.iter().map(|param| &param.pat)));
                let span = params.first().map_or(DUMMY_SP, |param| param.span);
                let (slots, prologue) = self.bind_parameters(
                    params.into_iter().map(|param| param.pat).collect(), &name, span, arguments.is_some() || kept,
                );
                function.params = slots.into_iter().map(|pat| ast::Param {
                    span,
                    decorators: Vec::new(),
                    pat,
                }).collect();
                body.stmts.insert(0, prologue);
                prologue_arguments = self.arguments_from(arguments, body, &name);
            }
        }
        let prologue = self.parameters(function.params.iter_mut().map(|param| &mut param.pat));
        if let Some(body) = &mut function.body {
            body.stmts.splice(0..0, prologue);
            body.stmts.splice(0..0, prologue_arguments);
            if kept {
                crate::eval::make_first(&mut body.stmts);
            }
        }
        self.temps.push(Vec::new());
        function.visit_mut_children_with(self);
        let temps = self.temps.pop().unwrap_or_default();
        if let (Some(body), false) = (&mut function.body, temps.is_empty()) {
            body.stmts.insert(0, var_temps(temps));
        }
    }

}

/// Whether `statements` read `%callee`, the function itself, outside nested functions.
pub(crate) fn reads_callee(statements: &[ast::Stmt]) -> bool {
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_ident(&mut self, ident: &ast::Ident) {
            self.0 |= ident.sym == "%callee";
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_class(&mut self, _: &ast::Class) {}
    }
    let mut finder = Finder(false);
    statements.visit_with(&mut finder);
    finder.0
}

/// Whether a function body declares one of `names` with `var` or as a function
/// (anywhere in it but nested functions): the parameter and that are one binding.
fn redeclares(statements: &[ast::Stmt], names: &[String]) -> bool {
    struct Finder<'a>(&'a [String], bool);
    impl Visit for Finder<'_> {
        fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
            if declaration.kind == ast::VarDeclKind::Var {
                for declarator in &declaration.decls {
                    self.1 |= crate::lint::pattern_names(&declarator.name).iter().any(|ident| self.0.iter().any(|name| *name == *ident.sym));
                }
            }
            declaration.visit_children_with(self);
        }
        fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
            self.1 |= self.0.iter().any(|name| *name == *declaration.ident.sym);
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        fn visit_class(&mut self, _: &ast::Class) {}
    }
    let mut finder = Finder(names, false);
    statements.visit_with(&mut finder);
    finder.1
}

/// The names a scope's own declarations bind: `var`s throughout it (not in nested
/// functions) when `vars`, and the `let`, `const`, `class` and function declarations
/// directly in `statements`.
pub(crate) fn declared_names(statements: &[ast::Stmt], vars: bool) -> Vec<String> {
    // Sloppy block functions are function-scoped too (Annex B).
    let mut names = if vars { hoisted_names(statements, true) } else { Vec::new() };
    for statement in statements {
        match statement {
            ast::Stmt::Decl(ast::Decl::Var(declaration)) if declaration.kind != ast::VarDeclKind::Var => {
                for declarator in &declaration.decls {
                    names.extend(crate::lint::pattern_names(&declarator.name).iter().map(|ident| ident.sym.to_string()));
                }
            }
            ast::Stmt::Decl(ast::Decl::Class(class)) => names.push(class.ident.sym.to_string()),
            ast::Stmt::Decl(ast::Decl::Fn(function)) => names.push(function.ident.sym.to_string()),
            _ => {}
        }
    }
    names
}

/// The names `var` declares throughout `statements`, but not in nested functions, and with
/// `functions` those of function declarations.
pub(crate) fn hoisted_names(statements: &[ast::Stmt], functions: bool) -> Vec<String> {
    struct Hoisted {
        names: Vec<String>,
        functions: bool,
    }
    impl Visit for Hoisted {
        fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
            if declaration.kind == ast::VarDeclKind::Var {
                for declarator in &declaration.decls {
                    self.names.extend(crate::lint::pattern_names(&declarator.name).iter().map(|ident| ident.sym.to_string()));
                }
            }
            declaration.visit_children_with(self);
        }
        fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
            if self.functions {
                self.names.push(declaration.ident.sym.to_string());
            }
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        fn visit_class(&mut self, _: &ast::Class) {}
    }
    let mut finder = Hoisted { names: Vec::new(), functions };
    statements.visit_with(&mut finder);
    finder.names
}

/// Rewrites the bindings `names` of one scope where no inner binding of the same
/// name hides them.
struct AliasParams<'a> {
    names: &'a [String],
    alias: Alias<'a>,
    /// The names inner scopes bind, innermost last.
    shadowed: Vec<Vec<String>>,
}

/// What [AliasParams] makes of a name.
#[derive(Clone, Copy)]
enum Alias<'a> {
    /// A mapped function's parameter `i` is `view[i]` (`Aliasing::Full`).
    View(&'a str),
    /// A mapped function's parameters stay plain, and each write is copied to the
    /// `arguments` object this names (`Aliasing::Forward`).
    Forward(&'a str),
    /// The one name is this one (a block function's, Annex B).
    Rename(&'a str),
}

impl AliasParams<'_> {
    fn index(&self, name: &str) -> Option<usize> {
        if self.shadowed.iter().any(|scope| scope.iter().any(|shadow| shadow == name)) {
            return None;
        }
        self.names.iter().position(|param| param == name)
    }

    /// What name `i` reads as, unless the names stay (`Alias::Forward`).
    fn target(&self, i: usize) -> Option<ast::Expr> {
        match self.alias {
            Alias::View(view) => Some(ast::Expr::Member(ast::MemberExpr {
                span: DUMMY_SP,
                obj: ident(view),
                prop: ast::MemberProp::Computed(ast::ComputedPropName { span: DUMMY_SP, expr: number(i as f64) }),
            })),
            Alias::Rename(name) => Some(*ident(name)),
            Alias::Forward(_) => None,
        }
    }

    /// `target` written to by a pattern.
    fn target_pat(&self, i: usize) -> Option<ast::Pat> {
        Some(match self.target(i)? {
            ast::Expr::Ident(name) => ast::Pat::Ident(name.into()),
            other => ast::Pat::Expr(Box::new(other)),
        })
    }

    fn scoped(&mut self, names: Vec<String>, visit: impl FnOnce(&mut Self)) {
        self.shadowed.push(names);
        visit(self);
        self.shadowed.pop();
    }
}

/// The names `params` bind.
pub(crate) fn param_names<'p>(params: impl IntoIterator<Item = &'p ast::Pat>) -> Vec<String> {
    params.into_iter().flat_map(|param| crate::lint::pattern_names(param).into_iter().map(|ident| ident.sym.to_string())).collect()
}

impl VisitMut for AliasParams<'_> {
    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        if let Alias::Forward(args) = self.alias {
            // `a = v`, `a += v`, `a++`: then `arguments[i] = a`, when it was passed.
            expr.visit_mut_children_with(self);
            let written = match expr {
                ast::Expr::Assign(ast::AssignExpr { left: ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)), .. }) => Some(name.id.clone()),
                ast::Expr::Update(ast::UpdateExpr { arg, .. }) => match &**arg {
                    ast::Expr::Ident(name) => Some(name.clone()),
                    _ => None,
                },
                _ => None,
            };
            if let Some(name) = written
                && let Some(i) = self.index(&name.sym)
            {
                let write = std::mem::replace(expr, ast::Expr::Invalid(ast::Invalid { span: DUMMY_SP }));
                *expr = *call(
                    "%sync_parameter",
                    [Box::new(write), ident(args), number(i as f64), Box::new(ast::Expr::Ident(name))],
                );
            }
            return;
        }
        if let ast::Expr::Ident(name) = expr
            && let Some(target) = self.index(&name.sym).and_then(|i| self.target(i))
        {
            *expr = target;
            return;
        }
        expr.visit_mut_children_with(self);
    }
    fn visit_mut_simple_assign_target(&mut self, target: &mut ast::SimpleAssignTarget) {
        if let ast::SimpleAssignTarget::Ident(name) = target
            && let Some(alias) = self.index(&name.id.sym).and_then(|i| self.target(i))
        {
            *target = match alias {
                ast::Expr::Ident(name) => ast::SimpleAssignTarget::Ident(name.into()),
                ast::Expr::Member(member) => ast::SimpleAssignTarget::Member(member),
                _ => unreachable!("an alias is a name or a member"),
            };
            return;
        }
        target.visit_mut_children_with(self);
    }
    // Only an assignment pattern reaches a parameter's name: declarations of it are
    // shadows, or the function is not rewritten.
    fn visit_mut_pat(&mut self, pat: &mut ast::Pat) {
        if let ast::Pat::Ident(name) = pat
            && let Some(target) = self.index(&name.id.sym).and_then(|i| self.target_pat(i))
        {
            *pat = target;
            return;
        }
        pat.visit_mut_children_with(self);
    }
    fn visit_mut_object_pat_prop(&mut self, prop: &mut ast::ObjectPatProp) {
        if let ast::ObjectPatProp::Assign(assign) = prop
            && let Some(target) = self.index(&assign.key.id.sym).and_then(|i| self.target_pat(i))
        {
            let value = match assign.value.take() {
                Some(mut default) => {
                    default.visit_mut_with(self);
                    ast::Pat::Assign(ast::AssignPat { span: DUMMY_SP, left: Box::new(target), right: default })
                }
                None => target,
            };
            *prop = ast::ObjectPatProp::KeyValue(ast::KeyValuePatProp {
                key: ast::PropName::Ident(ast::IdentName::new(assign.key.id.sym.clone(), assign.key.id.span)),
                value: Box::new(value),
            });
            return;
        }
        prop.visit_mut_children_with(self);
    }
    fn visit_mut_prop(&mut self, prop: &mut ast::Prop) {
        if let ast::Prop::Shorthand(name) = prop
            && let Some(target) = self.index(&name.sym).and_then(|i| self.target(i))
        {
            *prop = ast::Prop::KeyValue(ast::KeyValueProp {
                key: ast::PropName::Ident(ast::IdentName::new(name.sym.clone(), name.span)),
                value: Box::new(target),
            });
            return;
        }
        prop.visit_mut_children_with(self);
    }
    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        let mut names = param_names(function.params.iter().map(|param| &param.pat));
        if let Some(body) = &function.body {
            names.extend(declared_names(&body.stmts, true));
            names.push("arguments".into());
        }
        self.scoped(names, |this| function.visit_mut_children_with(this));
    }
    fn visit_mut_fn_expr(&mut self, expression: &mut ast::FnExpr) {
        let names = expression.ident.iter().map(|name| name.sym.to_string()).collect();
        self.scoped(names, |this| expression.function.visit_mut_with(this));
    }
    fn visit_mut_class_expr(&mut self, expression: &mut ast::ClassExpr) {
        let names = expression.ident.iter().map(|name| name.sym.to_string()).collect();
        self.scoped(names, |this| expression.class.visit_mut_with(this));
    }
    fn visit_mut_arrow_expr(&mut self, arrow: &mut ast::ArrowExpr) {
        let mut names = param_names(arrow.params.iter());
        if let ast::ArrowFunctionBody::FunctionBody(body) = &*arrow.body {
            names.extend(declared_names(&body.stmts, true));
        }
        self.scoped(names, |this| arrow.visit_mut_children_with(this));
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
        let statements: Vec<ast::Stmt> = statement.cases.iter().flat_map(|case| case.cons.iter().cloned()).collect();
        let names = declared_names(&statements, false);
        self.scoped(names, |this| statement.cases.visit_mut_with(this));
    }
    fn visit_mut_for_stmt(&mut self, statement: &mut ast::ForStmt) {
        let names = match &statement.init {
            Some(ast::VarDeclOrExpr::VarDecl(declaration)) if declaration.kind != ast::VarDeclKind::Var => {
                param_names(declaration.decls.iter().map(|declarator| &declarator.name))
            }
            _ => Vec::new(),
        };
        self.scoped(names, |this| statement.visit_mut_children_with(this));
    }
    fn visit_mut_for_in_stmt(&mut self, statement: &mut ast::ForInStmt) {
        let names = lexical_head(&statement.left);
        self.scoped(names, |this| statement.visit_mut_children_with(this));
    }
    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        let names = lexical_head(&statement.left);
        self.scoped(names, |this| statement.visit_mut_children_with(this));
    }
}

/// `value`, in which reading one of `names` throws: they have no value yet.
pub(crate) fn without(value: &mut Box<ast::Expr>, mut names: Vec<String>) {
    names.retain(|name| mentions(&**value, name));
    if !names.is_empty() {
        let plain = std::mem::replace(value, ident("%unused"));
        *value = call("%unread", std::iter::once(plain).chain(names.iter().map(|name| ident(name))));
    }
}

/// The names a `for...in` or `for...of` head declares with `let`, `const` or `using`.
pub(crate) fn lexical_head(head: &ast::ForHead) -> Vec<String> {
    match head {
        ast::ForHead::VarDecl(declaration) if declaration.kind != ast::VarDeclKind::Var => {
            param_names(declaration.decls.iter().map(|declarator| &declarator.name))
        }
        ast::ForHead::UsingDecl(using) => param_names(using.decls.iter().map(|declarator| &declarator.name)),
        _ => Vec::new(),
    }
}

/// How much of a mapped `arguments` a function could see.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Aliasing {
    /// Its parameters are never written, and `arguments` only read: they cannot differ.
    None,
    /// Parameters are written (`a = v`, `a += v`, `a++`), `arguments` only read: each
    /// write is copied to `arguments`.
    Forward,
    /// Anything else: `arguments` is written, deleted, redefined or given away, or a
    /// parameter is assigned by a pattern. Parameters are read and written through it.
    Full,
}

/// What a function whose parameters are `names` does that would tell its parameters
/// and its `arguments` apart if they were not one. Reading `arguments` is
/// `arguments.length`, `arguments[i]`, `f.apply(t, arguments)`, `...arguments` and
/// `for (x of arguments)`. Inner functions' own `arguments` do not count; their writes
/// to a name do, even where it is theirs.
fn aliasing(body: &ast::FunctionBody, names: &[String]) -> Aliasing {
    struct Finder<'a> {
        names: &'a [String],
        /// Inside a non-arrow function nested in the body: `arguments` is its own.
        nested: u32,
        /// A parameter written plainly.
        writes: bool,
        /// Anything that needs `Aliasing::Full`.
        shows: bool,
    }
    fn is_arguments(expr: &ast::Expr) -> bool {
        matches!(expr, ast::Expr::Ident(ident) if ident.sym == "arguments")
    }
    impl Finder<'_> {
        fn param(&self, name: &str) -> bool {
            self.names.iter().any(|param| param == name)
        }
        fn ours(&self, expr: &ast::Expr) -> bool {
            self.nested == 0 && is_arguments(expr)
        }
        /// A write to `target`: a parameter, or an element of `arguments`.
        fn written(&mut self, target: &ast::Expr) {
            match target {
                ast::Expr::Ident(ident) => self.writes |= self.param(&ident.sym),
                ast::Expr::Member(member) => self.shows |= self.ours(&member.obj),
                ast::Expr::Paren(inner) => self.written(&inner.expr),
                _ => {}
            }
        }
    }
    impl Visit for Finder<'_> {
        fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
            match &assign.left {
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident)) => self.writes |= self.param(&ident.id.sym),
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => self.shows |= self.ours(&member.obj),
                ast::AssignTarget::Simple(_) => {}
                ast::AssignTarget::Pat(_) => {
                    let mut names = Vec::new();
                    assign.left.visit_with(&mut PatternTargets(&mut names));
                    self.shows |= names.iter().any(|name| self.param(name)) || names.iter().any(|name| name == "arguments");
                }
            }
            assign.visit_children_with(self);
        }
        fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
            self.written(&update.arg);
            update.visit_children_with(self);
        }
        // A target of a pattern that is no name: `[arguments[0]] = [5]`.
        fn visit_pat(&mut self, pat: &ast::Pat) {
            if let ast::Pat::Expr(target) = pat {
                self.written(target);
            }
            pat.visit_children_with(self);
        }
        fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
            if unary.op == ast::UnaryOp::Delete {
                if let ast::Expr::Member(member) = &*unary.arg {
                    self.shows |= self.ours(&member.obj);
                }
            }
            unary.visit_children_with(self);
        }
        fn visit_for_in_stmt(&mut self, statement: &ast::ForInStmt) {
            if let ast::ForHead::Pat(pat) = &statement.left {
                let mut names = Vec::new();
                pat.visit_with(&mut PatternTargets(&mut names));
                self.shows |= names.iter().any(|name| self.param(name));
            }
            statement.visit_children_with(self);
        }
        fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
            if let ast::ForHead::Pat(pat) = &statement.left {
                let mut names = Vec::new();
                pat.visit_with(&mut PatternTargets(&mut names));
                self.shows |= names.iter().any(|name| self.param(name));
            }
            statement.left.visit_with(self);
            if !self.ours(&statement.right) {
                statement.right.visit_with(self);
            }
            statement.body.visit_with(self);
        }
        fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
            if self.ours(&member.obj) {
                member.prop.visit_with(self);
            } else {
                member.visit_children_with(self);
            }
        }
        fn visit_expr_or_spread(&mut self, item: &ast::ExprOrSpread) {
            if item.spread.is_none() || !self.ours(&item.expr) {
                item.visit_children_with(self);
            }
        }
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            let applies = matches!(&call.callee, ast::Callee::Expr(callee)
                if matches!(&**callee, ast::Expr::Member(member) if matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == "apply")))
                && call.args.len() == 2
                && call.args[1].spread.is_none()
                && self.ours(&call.args[1].expr);
            if applies {
                call.callee.visit_with(self);
                call.args[0].visit_with(self);
            } else {
                call.visit_children_with(self);
            }
        }
        fn visit_ident(&mut self, ident: &ast::Ident) {
            // `arguments` anywhere else: it may be written through.
            self.shows |= self.nested == 0 && ident.sym == "arguments";
        }
        fn visit_function(&mut self, function: &ast::Function) {
            self.nested += 1;
            function.visit_children_with(self);
            self.nested -= 1;
        }
    }
    /// The names an assignment pattern assigns.
    struct PatternTargets<'a>(&'a mut Vec<String>);
    impl Visit for PatternTargets<'_> {
        fn visit_binding_ident(&mut self, binding: &ast::BindingIdent) {
            self.0.push(binding.id.sym.to_string());
        }
        fn visit_expr(&mut self, _: &ast::Expr) {}
    }
    let mut finder = Finder { names, nested: 0, writes: false, shows: false };
    body.visit_with(&mut finder);
    match (finder.shows, finder.writes) {
        (true, _) => Aliasing::Full,
        (false, true) => Aliasing::Forward,
        (false, false) => Aliasing::None,
    }
}

impl Desugar<'_> {
    /// Annex B.3.2: in sloppy code a plain function declared in a block (or a `switch`
    /// case, or as an `if` branch) is also a `var` of the enclosing function or script,
    /// unless such a `var` would clash with a `let`, `const`, `class` or parameter
    /// around it. The block's own binding becomes `%blockN:f`, and the declaration's
    /// place gets `var f = %blockN:f;`, which sets the `var` when the declaration runs.
    /// `params` are the function's parameter names.
    /// `function`: the statements are a function's body, not global code.
    fn block_functions(&mut self, statements: &mut [ast::Stmt], params: &[String], function: bool) {
        let mut blocked: Vec<String> = params.to_vec();
        blocked.extend(lexical_names(statements));
        let mut hoister = BlockFunctions { desugar: self, enclosing: vec![blocked], function };
        for statement in statements {
            statement.visit_mut_with(&mut hoister);
        }
    }
}

/// The names `let`, `const` and `class` declarations directly in `statements` bind.
fn lexical_names(statements: &[ast::Stmt]) -> Vec<String> {
    let only: Vec<ast::Stmt> =
        statements.iter().filter(|statement| !matches!(statement, ast::Stmt::Decl(ast::Decl::Fn(_)))).cloned().collect();
    declared_names(&only, false)
}

/// The plain (not generator, not async) function declarations directly in `statements`.
fn plain_functions(statements: &[ast::Stmt]) -> Vec<String> {
    statements
        .iter()
        .filter_map(|statement| match statement {
            ast::Stmt::Decl(ast::Decl::Fn(function)) if !function.function.is_generator && !function.function.is_async => {
                Some(function.ident.sym.to_string())
            }
            _ => None,
        })
        .collect()
}

/// See [Desugar::block_functions]. It stops at nested functions, which get their own.
struct BlockFunctions<'d, 'a> {
    desugar: &'d mut Desugar<'a>,
    /// The names each scope around the current one binds lexically; the first are the
    /// function's parameters and its top-level `let`, `const` and `class`.
    enclosing: Vec<Vec<String>>,
    /// In a function's body: there a function named `arguments` replaces the
    /// `arguments` object rather than declaring a `var`.
    function: bool,
}

impl BlockFunctions<'_, '_> {
    /// One scope's statements (a block's, or a `switch`'s cases'): hoists what may be,
    /// after its inner scopes.
    /// `own`: more names the scope's functions may not take, as a `catch` block's
    /// parameter, which an inner block's may (B.3.4).
    fn scope(&mut self, lists: &mut [&mut Vec<ast::Stmt>], own: Vec<String>) {
        let all: Vec<ast::Stmt> = lists.iter().flat_map(|list| list.iter().cloned()).collect();
        let names = declared_names(&all, false);
        // A `var` may not cross a scope that binds the name lexically, the block's own
        // `let`, `const` and `class` included.
        let mut own = own;
        own.extend(lexical_names(&all));
        let mut hoisted: Vec<String> = Vec::new();
        let plain = plain_functions(&all);
        for name in &plain {
            let clashes = own.contains(name) || self.enclosing.iter().any(|scope| scope.contains(name));
            if !clashes && !hoisted.contains(name) {
                hoisted.push(name.clone());
            }
        }
        // Sloppy code may declare a function twice in one scope, when only plain function
        // declarations use the name: the last one is its value from the start.
        let declared = |name: &String| {
            all.iter().filter(|statement| matches!(statement, ast::Stmt::Decl(ast::Decl::Fn(function)) if function.ident.sym == **name)).count()
        };
        let mut repeated: Vec<String> = Vec::new();
        for name in &plain {
            let times = plain.iter().filter(|other| *other == name).count();
            if times > 1 && times == declared(name) && !own.contains(name) && !repeated.contains(name) {
                repeated.push(name.clone());
            }
        }
        self.enclosing.push(names);
        for list in lists.iter_mut() {
            for statement in list.iter_mut() {
                statement.visit_mut_with(self);
            }
        }
        self.enclosing.pop();
        for name in hoisted {
            let hidden = format!("{}:{name}", self.desugar.fresh("block"));
            let mut rename = AliasParams { names: std::slice::from_ref(&name), alias: Alias::Rename(&hidden), shadowed: Vec::new() };
            for list in lists.iter_mut() {
                let mut at = Vec::new();
                for (i, statement) in list.iter_mut().enumerate() {
                    if let ast::Stmt::Decl(ast::Decl::Fn(function)) = statement
                        && function.ident.sym == *name
                    {
                        function.ident.sym = hidden.as_str().into();
                        at.push(i);
                    }
                    statement.visit_mut_with(&mut rename);
                }
                for i in at.into_iter().rev() {
                    // `arguments` gets no `var` of its own: the declaration sets the
                    // function's `arguments` binding (B.3.2.1).
                    let set = if self.function && name == "arguments" {
                        ast::Stmt::Expr(ast::ExprStmt {
                            span: DUMMY_SP,
                            expr: Box::new(ast::Expr::Assign(ast::AssignExpr {
                                span: DUMMY_SP,
                                op: ast::AssignOp::Assign,
                                left: ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(
                                    ast::Ident::new_no_ctxt(name.as_str().into(), DUMMY_SP).into(),
                                )),
                                right: ident(&hidden),
                            })),
                        })
                    } else {
                        declaration(ast::VarDeclKind::Var, vec![declarator(binding(&name), Some(ident(&hidden)), DUMMY_SP)])
                    };
                    list.insert(i + 1, set);
                }
            }
            if let Some(slot) = repeated.iter_mut().find(|repeat| **repeat == name) {
                *slot = hidden;
            }
        }
        for name in repeated {
            let mut seen = 0;
            let total: usize = lists
                .iter()
                .map(|list| list.iter().filter(|statement| matches!(statement, ast::Stmt::Decl(ast::Decl::Fn(function)) if function.ident.sym == *name)).count())
                .sum();
            for list in lists.iter_mut() {
                list.retain(|statement| {
                    if matches!(statement, ast::Stmt::Decl(ast::Decl::Fn(function)) if function.ident.sym == *name) {
                        seen += 1;
                        return seen == total;
                    }
                    true
                });
            }
        }
    }
}

impl VisitMut for BlockFunctions<'_, '_> {
    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        // Annex B.3.3: `if (x) function f() {}` is `if (x) { function f() {} }`.
        if let ast::Stmt::If(branch) = statement {
            for arm in std::iter::once(&mut branch.cons).chain(branch.alt.as_mut()) {
                if matches!(&**arm, ast::Stmt::Decl(ast::Decl::Fn(_))) {
                    let function = std::mem::replace(&mut **arm, ast::Stmt::Empty(ast::EmptyStmt { span: DUMMY_SP }));
                    **arm = ast::Stmt::Block(ast::BlockStmt { span: function.span(), stmts: vec![function], ..Default::default() });
                }
            }
        }
        statement.visit_mut_children_with(self);
    }
    fn visit_mut_block_stmt(&mut self, block: &mut ast::BlockStmt) {
        self.scope(&mut [&mut block.stmts], Vec::new());
    }
    fn visit_mut_switch_stmt(&mut self, statement: &mut ast::SwitchStmt) {
        let mut lists: Vec<&mut Vec<ast::Stmt>> = statement.cases.iter_mut().map(|case| &mut case.cons).collect();
        self.scope(&mut lists, Vec::new());
    }
    fn visit_mut_for_stmt(&mut self, statement: &mut ast::ForStmt) {
        let names = match &statement.init {
            Some(ast::VarDeclOrExpr::VarDecl(declaration)) if declaration.kind != ast::VarDeclKind::Var => {
                param_names(declaration.decls.iter().map(|declarator| &declarator.name))
            }
            _ => Vec::new(),
        };
        self.enclosing.push(names);
        statement.visit_mut_children_with(self);
        self.enclosing.pop();
    }
    fn visit_mut_for_in_stmt(&mut self, statement: &mut ast::ForInStmt) {
        self.enclosing.push(lexical_head(&statement.left));
        statement.visit_mut_children_with(self);
        self.enclosing.pop();
    }
    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        self.enclosing.push(lexical_head(&statement.left));
        statement.visit_mut_children_with(self);
        self.enclosing.pop();
    }
    fn visit_mut_catch_clause(&mut self, clause: &mut ast::CatchClause) {
        // `catch (e) { { var e } }` is allowed (B.3.4); a destructured parameter is not,
        // nor a function of the block itself (a redeclaration the compiler reports).
        let mut simple = match &clause.param {
            Some(ast::Pat::Ident(name)) => vec![name.id.sym.to_string()],
            _ => Vec::new(),
        };
        // A function of an inner block named as the parameter sets the function's `var`,
        // not the parameter: the parameter takes a name of its own.
        if let [name] = simple.as_slice()
            && !plain_functions(&clause.body.stmts).contains(name)
            && declares_function(&clause.body.stmts, name)
        {
            let hidden = format!("{}:{name}", self.desugar.fresh("catch"));
            let mut rename = AliasParams { names: std::slice::from_ref(name), alias: Alias::Rename(&hidden), shadowed: Vec::new() };
            clause.body.stmts.visit_mut_with(&mut rename);
            if let Some(ast::Pat::Ident(param)) = &mut clause.param {
                param.id.sym = hidden.as_str().into();
            }
            simple.clear();
        }
        let names = match &clause.param {
            Some(ast::Pat::Ident(_)) | None => Vec::new(),
            Some(pattern) => param_names(std::iter::once(pattern)),
        };
        self.enclosing.push(names);
        self.scope(&mut [&mut clause.body.stmts], simple);
        self.enclosing.pop();
    }
    fn visit_mut_function(&mut self, _: &mut ast::Function) {}
    fn visit_mut_arrow_expr(&mut self, _: &mut ast::ArrowExpr) {}
    fn visit_mut_class(&mut self, _: &mut ast::Class) {}
    fn visit_mut_expr(&mut self, _: &mut ast::Expr) {}
}

/// The name a function declaration was written with: a block function's binding may be
/// `%blockN:f` (see [Desugar::block_functions]).
pub(crate) fn declared_name(name: &str) -> &str {
    name.strip_prefix("%block").and_then(|rest| rest.split_once(':')).map_or(name, |(_, name)| name)
}

/// Whether a function declaration named `name` is anywhere in `statements` but nested
/// functions.
fn declares_function(statements: &[ast::Stmt], name: &str) -> bool {
    struct Finder<'a>(&'a str, bool);
    impl Visit for Finder<'_> {
        fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
            self.1 |= declaration.ident.sym == self.0;
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        fn visit_class(&mut self, _: &ast::Class) {}
    }
    let mut finder = Finder(name, false);
    statements.visit_with(&mut finder);
    finder.1
}
