//! Direct `eval(code)`, whose code sees the scope of its caller.
//!
//! Where it is written, [calls] makes it, before the other rewrites (see [crate::desugar]),
//!
//! ```text
//! %direct_eval_call(eval, "k,vx,oy,T,", (%i, %w, %v, %u) => ..., code)
//! ```
//!
//! The text says what is legal there and names what the code may use, one entry each; the
//! arrow reads (`%w` 0) or writes (1) entry `%i`. A name is
//! `%w ? x = %v : x`, so whatever else is rewritten there (`with`, mapped `arguments`)
//! holds for the code as well. When the text of the code is known, only what occurs in it is
//! given. The `var`s of sloppy code are its caller's: a function where another part could see
//! them keeps them in an object, `const %vars0 = %eval_vars()`, which the names nothing in it
//! declares ask first, as those in a `with` do (see [crate::with]).
//!
//! The code itself is a script ([code]) in which the names given are properties of an object
//! made from that arrow: `const %scope0 = %eval_scope(["x"], [1])`, and `x` is `%scope0.x`.

use std::borrow::Cow;
use rustc_hash::FxHashSet as HashSet;
use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use swc_common::{DUMMY_SP, Span};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};

use crate::desugar::{
    arg, binding, block_body, call, cond, declaration, declarator, declared_names, hoisted_names, ident, lexical_head, number, param_names,
};
use crate::modules::opens_strict;
use crate::script::Keeps;
use crate::with::{Holder, Names, declare, text};

/// The object the names given to eval code are properties of.
const SCOPE: &str = "%scope0";
/// The `const` of eval code with what gives it those: [read].
const ACCESS: &str = "%given0";
/// The object the caller's function keeps the `var`s of eval code in, in that code.
const OUTER: &str = "%outer0";

/// The scope of an indirect `eval`: its `var`s are the global object's.
pub(crate) const GLOBAL: &str = "g";

/// Whether the program's names are properties of the compiler's variable `name`: an error
/// about one says its name alone.
pub(crate) fn holds_names(name: &str) -> bool {
    name == SCOPE || name == ACCESS || name.starts_with("%object")
}

type Problem = (Span, Cow<'static, str>);

/// What a visible name is to an `eval`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Declared outside the function the `eval` is in.
    Outside,
    /// The function's own: a parameter, a `var` or a function.
    Own,
    /// A `let`, `const` or class in it, which a `var` may not meet.
    Lexical,
    /// The plain parameter of a `catch`, which it may.
    Caught,
}

impl Kind {
    const ALL: [(char, Self); 4] = [('o', Self::Outside), ('v', Self::Own), ('l', Self::Lexical), ('c', Self::Caught)];

    fn letter(self) -> char {
        Self::ALL.iter().find(|(_, kind)| *kind == self).map_or('o', |(letter, _)| *letter)
    }
}

/// Where the `var`s and functions of sloppy eval code go.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Vars {
    /// The global object.
    Global,
    /// The object of this name, which the caller's function has for them.
    Kept(String),
    /// Nothing else sees them: the code keeps them.
    Own,
}

/// What code can do at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    strict: bool,
    new_target: bool,
    super_property: bool,
    super_call: bool,
    /// In a class field's value or a static block, which have no `arguments`.
    field: bool,
    vars: Vars,
}

impl Place {
    fn flags(&self) -> String {
        let all = [
            (self.strict, 's'),
            (self.new_target, 'n'),
            (self.super_property, 'p'),
            (self.super_call, 'c'),
            (self.field, 'f'),
            (self.vars == Vars::Global, 'g'),
            (matches!(self.vars, Vars::Kept(_)), 'k'),
        ];
        all.iter().filter(|(set, _)| *set).map(|(_, letter)| letter).collect()
    }

    fn read(flags: &str) -> Self {
        let has = |letter| flags.contains(letter);
        let vars = match () {
            () if has('g') => Vars::Global,
            () if has('k') => Vars::Kept(OUTER.into()),
            () => Vars::Own,
        };
        Self { strict: has('s'), new_target: has('n'), super_property: has('p'), super_call: has('c'), field: has('f'), vars }
    }
}

/// What eval code is given, as its caller wrote it down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Given<'a> {
    place: Place,
    names: FxHashMap<&'a str, Kind>,
    /// Each entry's number: names, `#private` ones, `this`, `super` and so on.
    entries: FxHashMap<&'a str, usize>,
    /// The objects names are looked up in, innermost first: whether each is a `with`'s.
    objects: Vec<bool>,
}

impl<'a> Given<'a> {
    /// `scope` as [Calls::describe] has it; `objects` has a `w` for each `with`'s object and
    /// a `v` for each function's.
    pub(crate) fn read(scope: &'a str, objects: &str) -> Self {
        let (flags, list) = scope.split_once(',').unwrap_or((scope, ""));
        let (mut names, mut entries) = (FxHashMap::default(), FxHashMap::default());
        let count = list.bytes().filter(|byte| *byte == b',').count();
        names.reserve(count);
        entries.reserve(count);
        for (at, entry) in list.split(',').filter(|entry| !entry.is_empty()).enumerate() {
            let name = match entry {
                "T" => "this",
                "N" => "new.target",
                "P" => "super",
                "C" => "super()",
                "V" => OUTER,
                entry if entry.starts_with('#') => entry,
                entry => {
                    let kind = Kind::ALL.iter().find(|(letter, _)| entry.starts_with(*letter));
                    let Some((_, kind)) = kind else { continue };
                    names.insert(&entry[1..], *kind);
                    &entry[1..]
                }
            };
            entries.insert(name, at);
        }
        Self { place: Place::read(flags), names, entries, objects: objects.chars().map(|kind| kind == 'w').collect() }
    }

    pub(crate) fn strict(&self) -> bool {
        self.place.strict
    }

    pub(crate) fn new_target(&self) -> bool {
        self.place.new_target
    }

    /// Whether `super()` and `super.x` are legal.
    pub(crate) fn supers(&self) -> (bool, bool) {
        (self.place.super_call, self.place.super_property)
    }

    /// The names a function in a block of the code is no `var` for (Annex B.3.2.3).
    pub(crate) fn lexicals(&self) -> Vec<String> {
        self.names.iter().filter(|(_, kind)| **kind == Kind::Lexical).map(|(name, _)| name.to_string()).collect()
    }

    pub(crate) fn kind(&self, name: &str) -> Option<Kind> {
        self.names.get(name).copied()
    }

    /// The names of the objects names are looked up in.
    pub(crate) fn objects(&self) -> impl Iterator<Item = String> {
        (0..self.objects.len()).map(|at| format!("%object{at}"))
    }
}

/// Whose top level a file's is.
pub(crate) enum Top<'a> {
    Module,
    CommonJs,
    /// A classic script; `lexical`: its `let`s are the context's too.
    Script { lexical: bool },
    Eval(&'a Given<'a>),
}

/// The names a CommonJS module's function has besides its own.
const COMMONJS: [&str; 6] = ["exports", "require", "module", "__filename", "__dirname", "arguments"];

/// Rewrites the direct `eval`s in `body`; whether some may read `new.target`.
pub(crate) fn calls(body: &mut Vec<ast::ModuleItem>, top: Top<'_>, strict: bool, map: &swc_common::SourceMap) -> bool {
    let none = Place { strict, new_target: false, super_property: false, super_call: false, field: false, vars: Vars::Own };
    let mut calls = Calls { scopes: Vec::new(), privates: Vec::new(), objects: 0, place: none.clone(), method: None, derived: false, next: 0, new_target: false, map };
    let mut names = module_names(body);
    match top {
        Top::Module => {}
        Top::CommonJs => {
            names.extend(COMMONJS.map(|name| (name.to_string(), Kind::Own)));
            let statements: Vec<&ast::Stmt> = body.iter().filter_map(ast::ModuleItem::as_stmt).collect();
            let kept = !strict && keeps(&statements, &[], &names);
            calls.place = Place { new_target: true, vars: if kept { calls.kept() } else { Vars::Own }, ..none };
            if let Vars::Kept(vars) = &calls.place.vars {
                let at = body.iter().take_while(|item| item.as_stmt().is_some_and(is_directive)).count();
                body.insert(at, ast::ModuleItem::Stmt(marker(vars)));
            }
        }
        Top::Script { lexical } => {
            calls.place.vars = Vars::Global;
            names.retain(|(_, kind)| !lexical && *kind == Kind::Lexical);
        }
        Top::Eval(given) => {
            calls.place = Place { strict, ..given.place.clone() };
            calls.objects = given.objects.len() as u32;
            calls.scopes.push(Scope { names: given.names.iter().map(|(name, kind)| (name.to_string(), *kind)).collect(), function: false });
            calls.privates.push(given.entries.keys().filter_map(|name| name.strip_prefix('#')).map(str::to_string).collect());
            if given.place.vars == Vars::Global && !strict {
                names.retain(|(_, kind)| *kind == Kind::Lexical);
            }
        }
    }
    calls.scoped(names, false, |calls| body.visit_mut_with(calls));
    calls.new_target
}

/// What a module's top level declares, imports too.
fn module_names(body: &[ast::ModuleItem]) -> Vec<(String, Kind)> {
    let mut names = Vec::new();
    for item in body {
        match item {
            ast::ModuleItem::Stmt(statement) => own_names(std::slice::from_ref(statement), &mut names),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => {
                names.extend(import.specifiers.iter().map(|specifier| (specifier.local().sym.to_string(), Kind::Lexical)));
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => match &export.decl {
                ast::Decl::Class(class) => names.push((class.ident.sym.to_string(), Kind::Lexical)),
                ast::Decl::Fn(function) => names.push((function.ident.sym.to_string(), Kind::Own)),
                ast::Decl::Var(declaration) => {
                    names.extend(param_names(declaration.decls.iter().map(|item| &item.name)).into_iter().map(|name| (name, Kind::Lexical)));
                }
                _ => {}
            },
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultDecl(export)) => match &export.decl {
                ast::DefaultDecl::Class(class) => names.extend(class.ident.iter().map(|name| (name.sym.to_string(), Kind::Lexical))),
                ast::DefaultDecl::Fn(function) => names.extend(function.ident.iter().map(|name| (name.sym.to_string(), Kind::Own))),
                ast::DefaultDecl::TsInterfaceDecl(_) => {}
            },
            ast::ModuleItem::ModuleDecl(_) => {}
        }
    }
    names
}

/// What the top level of a function's body, or a script, declares.
fn own_names(statements: &[ast::Stmt], names: &mut Vec<(String, Kind)>) {
    for statement in statements {
        match statement {
            ast::Stmt::Decl(ast::Decl::Var(made)) if made.kind != ast::VarDeclKind::Var => {
                names.extend(param_names(made.decls.iter().map(|item| &item.name)).into_iter().map(|name| (name, Kind::Lexical)));
            }
            ast::Stmt::Decl(ast::Decl::Class(made)) => names.push((made.ident.sym.to_string(), Kind::Lexical)),
            _ => {}
        }
    }
    names.extend(hoisted_names(statements, true).into_iter().map(|name| (name, Kind::Own)));
}

pub(crate) fn is_directive(statement: &ast::Stmt) -> bool {
    matches!(statement, ast::Stmt::Expr(statement) if matches!(&*statement.expr, ast::Expr::Lit(ast::Lit::Str(_))))
}

/// `const %vars0 = %eval_vars()`.
fn marker(vars: &str) -> ast::Stmt {
    declaration(ast::VarDeclKind::Const, vec![declarator(binding(vars), Some(call("%eval_vars", [])), DUMMY_SP)])
}

/// The object `statement` makes for the `var`s of eval code.
fn marked(statement: &ast::Stmt) -> Option<&str> {
    let ast::Stmt::Decl(ast::Decl::Var(made)) = statement else { return None };
    let [ast::VarDeclarator { name: ast::Pat::Ident(name), .. }] = &made.decls[..] else { return None };
    name.id.sym.starts_with("%vars").then_some(name.id.sym.as_str())
}

/// The object a function (or module) whose statements are `body` keeps the `var`s of eval code in.
pub(crate) fn kept_vars<'s>(body: impl IntoIterator<Item = &'s ast::Stmt>) -> Option<String> {
    body.into_iter().find(|statement| !is_directive(statement)).and_then(marked).map(str::to_string)
}

/// Whether the parameters of a function with `body` must be bound in it: an `eval` in the default
/// of one may need the object made there.
pub(crate) fn binds_inside(params: &[&ast::Pat], body: &[ast::Stmt]) -> bool {
    params.iter().any(|param| !param.is_ident()) && body.iter().take(3).any(|statement| marked(statement).is_some())
}

/// Has that object made before the parameters, which are bound in `body` by now.
pub(crate) fn make_first(body: &mut Vec<ast::Stmt>) {
    if let Some(at) = body.iter().take(8).position(|statement| marked(statement).is_some()) {
        let made = body.remove(at);
        body.insert(0, made);
    }
}

/// The words of a text that code may use as names; `None`: not known.
type Words = Option<HashSet<String>>;

/// The words of the code `args` have `eval` run. With an `eval` of its own it may use any.
fn words(args: &[ast::ExprOrSpread]) -> Words {
    let Some(ast::ExprOrSpread { spread: None, expr }) = args.first() else {
        return args.is_empty().then(HashSet::default);
    };
    let text = known_text(expr)?;
    if text.contains("\\u") {
        return None;
    }
    let words = text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '\u{200c}' | '\u{200d}')));
    let words: HashSet<String> = words.filter(|word| !word.is_empty()).map(str::to_string).collect();
    (!words.contains("eval")).then_some(words)
}

/// The text `expr` is, or has the words of: `"quire".replace(/^/, "re")`, which hides a
/// `require` from bundlers (protobufjs), is both of its texts.
fn known_text(expr: &ast::Expr) -> Option<String> {
    if let Some(text) = crate::modules::literal(expr) {
        return Some(text);
    }
    let ast::Expr::Call(ast::CallExpr { callee: ast::Callee::Expr(callee), args, .. }) = expr.unwrap_parens() else { return None };
    let ast::Expr::Member(ast::MemberExpr { obj, prop: ast::MemberProp::Ident(method), .. }) = &**callee else { return None };
    let [ast::ExprOrSpread { spread: None, expr: pattern }, ast::ExprOrSpread { spread: None, expr: start }] = &args[..] else { return None };
    let starts = matches!(&**pattern, ast::Expr::Lit(ast::Lit::Regex(pattern)) if pattern.exp == "^" && pattern.flags.is_empty());
    (starts && method.sym == "replace").then_some(())?;
    Some(crate::modules::literal(start)? + &crate::modules::literal(obj)?)
}

/// Whether `call` is a direct `eval`.
pub(crate) fn is_direct(call: &ast::CallExpr) -> bool {
    matches!(&call.callee, ast::Callee::Expr(callee) if matches!(callee.unwrap_parens(), ast::Expr::Ident(name) if name.sym == "eval"))
}

/// Whether something else in a sloppy function could see what the `eval`s in it declare.
fn keeps(statements: &[&ast::Stmt], params: &[&ast::Pat], own: &[(String, Kind)]) -> bool {
    /// The `eval`s of the function, and not those of functions in it.
    #[derive(Default)]
    struct Evals(Vec<Words>);
    impl Visit for Evals {
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            if is_direct(call) {
                self.0.push(words(&call.args));
            }
            call.visit_children_with(self);
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        // Strict code, which keeps what it declares.
        fn visit_class(&mut self, _: &ast::Class) {}
    }
    let declares = |words: &Words| words.as_ref().is_none_or(|words| words.contains("var") || words.contains("function"));
    let mut evals = Evals::default();
    params.iter().for_each(|param| param.visit_with(&mut evals));
    // Not the body's variables, whatever it has.
    if evals.0.iter().any(declares) {
        return true;
    }
    statements.iter().for_each(|statement| statement.visit_with(&mut evals));
    let mut declared: HashSet<String> = HashSet::default();
    for words in evals.0 {
        let Some(words) = words else { return true };
        if words.contains("var") || words.contains("function") {
            // It may delete them itself.
            if words.contains("delete") {
                return true;
            }
            declared.extend(words);
        }
    }
    if declared.is_empty() {
        return false;
    }
    struct Mentions<'w> {
        declared: &'w HashSet<String>,
        evals: u32,
        found: bool,
    }
    impl Visit for Mentions<'_> {
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            self.evals += u32::from(is_direct(call));
            call.visit_children_with(self);
        }
        fn visit_ident(&mut self, name: &ast::Ident) {
            self.found |= name.sym != "eval" && self.declared.contains(name.sym.as_str());
        }
    }
    for (name, _) in own {
        declared.remove(name);
    }
    let mut mentions = Mentions { declared: &declared, evals: 0, found: false };
    statements.iter().for_each(|statement| statement.visit_with(&mut mentions));
    params.iter().for_each(|param| param.visit_with(&mut mentions));
    mentions.found || mentions.evals > 1
}

struct Scope {
    names: Vec<(String, Kind)>,
    /// A function's: what is around it is outside.
    function: bool,
}

/// Rewrites the calls, with what is visible where each is.
struct Calls<'m> {
    scopes: Vec<Scope>,
    /// The private names of the classes around.
    privates: Vec<Vec<String>>,
    /// How many objects names are looked up in here.
    objects: u32,
    place: Place,
    /// The function visited next is a method: whether `super()` is legal in it.
    method: Option<bool>,
    /// The class around extends another.
    derived: bool,
    next: u32,
    new_target: bool,
    map: &'m swc_common::SourceMap,
}

impl Calls<'_> {
    fn kept(&mut self) -> Vars {
        self.next += 1;
        self.objects += 1;
        Vars::Kept(format!("%vars{}", self.next - 1))
    }

    fn scoped(&mut self, names: Vec<(String, Kind)>, function: bool, visit: impl FnOnce(&mut Self)) {
        self.scopes.push(Scope { names, function });
        visit(self);
        self.scopes.pop();
    }

    fn block(&mut self, names: Vec<String>, visit: impl FnOnce(&mut Self)) {
        self.scoped(names.into_iter().map(|name| (name, Kind::Lexical)).collect(), false, visit);
    }

    /// Visits a function: `params`, then `body`. `own`: it has its own `arguments`.
    fn function(&mut self, mut place: Place, own: bool, params: Vec<&mut ast::Pat>, body: &mut Vec<ast::Stmt>) {
        let arguments = own.then(|| ("arguments".to_string(), Kind::Own));
        let bound = param_names(params.iter().map(|param| &**param));
        let mut names = Vec::new();
        own_names(body, &mut names);
        names.extend(bound.iter().map(|name| (name.clone(), Kind::Own)));
        names.extend(arguments.clone());
        let objects = self.objects;
        place.vars = Vars::Own;
        if !place.strict {
            let statements: Vec<&ast::Stmt> = body.iter().collect();
            let params: Vec<&ast::Pat> = params.iter().map(|param| &**param).collect();
            if keeps(&statements, &params, &names) {
                place.vars = self.kept();
            }
        }
        if let Vars::Kept(vars) = &place.vars {
            let at = body.iter().take_while(|statement| is_directive(statement)).count();
            body.insert(at, marker(vars));
        }
        let outer = std::mem::replace(&mut self.place, place);
        let bound = bound.into_iter().map(|name| (name, Kind::Lexical)).chain(arguments).collect();
        self.scoped(bound, true, |this| params.into_iter().for_each(|param| param.visit_mut_with(this)));
        self.scoped(names, true, |this| body.visit_mut_with(this));
        self.place = outer;
        self.objects = objects;
    }

    /// A class field's value or a static block.
    fn member(&mut self, visit: impl FnOnce(&mut Self)) {
        let place = Place { strict: true, new_target: true, super_property: true, super_call: false, field: true, vars: Vars::Own };
        let outer = std::mem::replace(&mut self.place, place);
        self.scoped(Vec::new(), true, visit);
        self.place = outer;
    }

    fn method(&mut self, function: &mut ast::Function) {
        self.method = Some(false);
        function.visit_mut_with(self);
        self.method = None;
    }

    /// `call` as an expression evaluated in place, when its code reads the same there.
    fn inlined(&self, call: &ast::CallExpr) -> Option<Box<ast::Expr>> {
        let [ast::ExprOrSpread { spread: None, expr }] = &call.args[..] else { return None };
        let code = crate::modules::literal(expr)?;
        let expression = expression(&code, call.span, self.map)?;
        self.plain(&expression).then_some(expression)
    }

    /// Whether `expr` only reads what is there and has a value, so that no error can be of the
    /// code's own place.
    fn plain(&self, expr: &ast::Expr) -> bool {
        match expr {
            ast::Expr::Lit(ast::Lit::Str(_) | ast::Lit::Bool(_) | ast::Lit::Num(_) | ast::Lit::Null(_)) => true,
            // Before `super()` there is none.
            ast::Expr::This(_) => !self.place.super_call,
            // A getter of a `with`'s object may do anything.
            ast::Expr::Ident(name) => self.objects == 0 && matches!(self.kind(&name.sym), Some(Kind::Own | Kind::Caught)),
            ast::Expr::Paren(inner) => self.plain(&inner.expr),
            ast::Expr::Unary(unary) => unary.op == ast::UnaryOp::TypeOf && self.plain(&unary.arg),
            ast::Expr::Cond(cond) => [&cond.test, &cond.cons, &cond.alt].into_iter().all(|expr| self.plain(expr)),
            _ => false,
        }
    }

    /// What `name` was declared as, wherever that is.
    fn kind(&self, name: &str) -> Option<Kind> {
        if name == "arguments" && self.place.field {
            return None;
        }
        self.scopes.iter().rev().flat_map(|scope| &scope.names).find(|(known, _)| known == name).map(|(_, kind)| *kind)
    }

    /// What code with these words can use here, and the arrow that gives it.
    fn describe(&mut self, words: &Words) -> (String, Box<ast::Expr>) {
        let has = |word: &str| words.as_ref().is_none_or(|words| words.contains(word));
        let mut scope = self.place.flags() + ",";
        let mut entries: Vec<Box<ast::Expr>> = Vec::new();
        let mut add = |entry: &str, value: Box<ast::Expr>| {
            scope.push_str(entry);
            scope.push(',');
            entries.push(value);
        };
        // First: the host asks for it by its number.
        if self.objects > 0 {
            add("O", call("%scope_objects", []));
        }
        if let Vars::Kept(vars) = &self.place.vars {
            add("V", ident(vars));
        }
        if has("this") || has("super") {
            add("T", Box::new(ast::Expr::This(ast::ThisExpr { span: DUMMY_SP })));
        }
        if self.place.new_target && has("target") {
            self.new_target = true;
            add("N", Box::new(ast::Expr::MetaProp(ast::MetaPropExpr { span: DUMMY_SP, kind: ast::MetaPropKind::NewTarget })));
        }
        if has("super") {
            if self.place.super_property {
                let member = ast::SuperPropExpr {
                    span: DUMMY_SP,
                    obj: ast::Super { span: DUMMY_SP },
                    prop: ast::SuperProp::Computed(ast::ComputedPropName { span: DUMMY_SP, expr: ident("%v") }),
                };
                let write = assign(ast::SimpleAssignTarget::SuperProp(member.clone()), ident("%u"));
                add("P", cond(ident("%w"), write, Box::new(ast::Expr::SuperProp(member))));
            }
            if self.place.super_call {
                add("C", Box::new(ast::Expr::Call(ast::CallExpr {
                    callee: ast::Callee::Super(ast::Super { span: DUMMY_SP }),
                    args: vec![ast::ExprOrSpread { spread: Some(DUMMY_SP), expr: ident("%v") }],
                    ..Default::default()
                })));
            }
        }
        let mut seen: HashSet<&str> = HashSet::default();
        for name in self.privates.iter().rev().flatten() {
            if has(name) && seen.insert(name) {
                add(&format!("#{name}"), private(name));
            }
        }
        seen.clear();
        let mut outside = false;
        for scope in self.scopes.iter().rev() {
            for (name, kind) in &scope.names {
                let hidden = name.starts_with('%') || name == "arguments" && self.place.field;
                if hidden || !has(name) || !seen.insert(name) {
                    continue;
                }
                let kind = if outside { Kind::Outside } else { *kind };
                let read = ident(name);
                let fixed = self.place.strict && matches!(name.as_str(), "arguments" | "eval");
                let entry = match fixed {
                    true => read,
                    false => cond(ident("%w"), assign(ast::SimpleAssignTarget::Ident(ast::Ident::new_no_ctxt(name.as_str().into(), DUMMY_SP).into()), ident("%v")), read),
                };
                add(&format!("{}{name}", kind.letter()), entry);
            }
            outside |= scope.function;
        }
        let access = match entries.is_empty() {
            true => ident("undefined"),
            false => {
                let arrow = ast::Expr::Arrow(ast::ArrowExpr {
                    params: ["%i", "%w", "%v", "%u"].map(binding).into(),
                    body: Box::new(ast::ArrowFunctionBody::Expr(choose(entries, 0))),
                    ..Default::default()
                });
                // A name of the compiler's own: no frame of a trace.
                call("%named", [text("%access"), Box::new(arrow)])
            }
        };
        (scope, access)
    }
}

/// The one of `entries`, the first of which has number `first`, that `%i` says.
fn choose(mut entries: Vec<Box<ast::Expr>>, first: usize) -> Box<ast::Expr> {
    if entries.len() == 1 {
        return entries.remove(0);
    }
    let middle = entries.len() / 2;
    let rest = entries.split_off(middle);
    let test = Box::new(ast::Expr::Bin(ast::BinExpr { span: DUMMY_SP, op: ast::BinaryOp::Lt, left: ident("%i"), right: number((first + middle) as f64) }));
    cond(test, choose(entries, first), choose(rest, first + middle))
}

/// `%w ? (%w < 2 ? %v.#name = %u : #name in %v) : %v.#name`.
fn private(name: &str) -> Box<ast::Expr> {
    let name = ast::PrivateName { span: DUMMY_SP, name: name.into() };
    let member = ast::MemberExpr { span: DUMMY_SP, obj: ident("%v"), prop: ast::MemberProp::PrivateName(name.clone()) };
    let binary = |op, left, right| Box::new(ast::Expr::Bin(ast::BinExpr { span: DUMMY_SP, op, left, right }));
    let write = assign(ast::SimpleAssignTarget::Member(member.clone()), ident("%u"));
    let there = binary(ast::BinaryOp::In, Box::new(ast::Expr::PrivateName(name)), ident("%v"));
    let other = cond(binary(ast::BinaryOp::Lt, ident("%w"), number(2.0)), write, there);
    cond(ident("%w"), other, Box::new(ast::Expr::Member(member)))
}

fn assign(left: ast::SimpleAssignTarget, right: Box<ast::Expr>) -> Box<ast::Expr> {
    Box::new(ast::Expr::Assign(ast::AssignExpr { span: DUMMY_SP, op: ast::AssignOp::Assign, left: ast::AssignTarget::Simple(left), right }))
}

impl VisitMut for Calls<'_> {
    fn visit_mut_call_expr(&mut self, call: &mut ast::CallExpr) {
        call.visit_mut_children_with(self);
        if !is_direct(call) {
            return;
        }
        let expression = self.inlined(call);
        let ast::Callee::Expr(callee) = &mut call.callee else { return };
        let name = if expression.is_some() { "%direct_eval" } else { "%direct_eval_call" };
        let function = arg(std::mem::replace(callee, ident(name)));
        if let Some(expression) = expression {
            let read = ast::Expr::Arrow(ast::ArrowExpr { body: Box::new(ast::ArrowFunctionBody::Expr(expression)), ..Default::default() });
            call.args.insert(0, function);
            call.args.push(arg(Box::new(read)));
            return;
        }
        let (scope, access) = self.describe(&words(&call.args));
        call.args.splice(0..0, [function, arg(text(&scope)), arg(access)]);
    }

    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        let method = self.method.take();
        let Some(body) = &mut function.body else { return };
        let place = Place {
            strict: self.place.strict || opens_strict(&body.stmts),
            new_target: true,
            super_property: method.is_some(),
            super_call: false,
            field: false,
            vars: Vars::Own,
        };
        let params = function.params.iter_mut().map(|param| &mut param.pat).collect();
        self.function(place, true, params, &mut body.stmts);
    }

    fn visit_mut_constructor(&mut self, constructor: &mut ast::Constructor) {
        let Some(body) = &mut constructor.body else { return };
        let place = Place { strict: true, new_target: true, super_property: true, super_call: self.derived, field: false, vars: Vars::Own };
        let params = constructor.params.iter_mut().filter_map(|param| match param {
            ast::ParamOrTsParamProp::Param(param) => Some(&mut param.pat),
            ast::ParamOrTsParamProp::TsParamProp(_) => None,
        });
        self.function(place, true, params.collect(), &mut body.stmts);
    }

    fn visit_mut_arrow_expr(&mut self, arrow: &mut ast::ArrowExpr) {
        let mut place = self.place.clone();
        // An expression becomes a block only for a declaration in it.
        let returned = |arrow: &ast::ArrowExpr| match &*arrow.body {
            ast::ArrowFunctionBody::Expr(value) => Some(ast::Stmt::Expr(ast::ExprStmt { span: DUMMY_SP, expr: value.clone() })),
            ast::ArrowFunctionBody::FunctionBody(_) => None,
        };
        if !place.strict
            && has_eval(arrow)
            && let Some(value) = returned(arrow)
        {
            let names: Vec<_> = param_names(arrow.params.iter()).into_iter().map(|name| (name, Kind::Own)).collect();
            if keeps(&[&value], &arrow.params.iter().collect::<Vec<_>>(), &names) {
                block_body(arrow);
            }
        }
        match &mut *arrow.body {
            ast::ArrowFunctionBody::FunctionBody(body) => {
                place.strict |= opens_strict(&body.stmts);
                self.function(place, false, arrow.params.iter_mut().collect(), &mut body.stmts);
            }
            ast::ArrowFunctionBody::Expr(value) => {
                place.vars = Vars::Own;
                let names = |kind| move |name| (name, kind);
                let bound = param_names(arrow.params.iter());
                let outer = std::mem::replace(&mut self.place, place);
                self.scoped(bound.iter().cloned().map(names(Kind::Lexical)).collect(), true, |this| arrow.params.visit_mut_with(this));
                self.scoped(bound.into_iter().map(names(Kind::Own)).collect(), true, |this| value.visit_mut_with(this));
                self.place = outer;
            }
        }
    }

    fn visit_mut_fn_expr(&mut self, expression: &mut ast::FnExpr) {
        // The function of a CommonJS module has a name no code can write.
        let name = expression.ident.iter().filter(|name| !name.sym.contains('<')).map(|name| name.sym.to_string()).collect();
        self.block(name, |this| expression.function.visit_mut_with(this));
    }

    fn visit_mut_class_expr(&mut self, expression: &mut ast::ClassExpr) {
        let name = expression.ident.iter().map(|name| name.sym.to_string()).collect();
        self.block(name, |this| expression.class.visit_mut_with(this));
    }

    fn visit_mut_class(&mut self, class: &mut ast::Class) {
        let names = class.body.iter().filter_map(|member| match member {
            ast::ClassMember::PrivateMethod(method) => Some(method.key.name.to_string()),
            ast::ClassMember::PrivateProp(field) => Some(field.key.name.to_string()),
            _ => None,
        });
        let strict = std::mem::replace(&mut self.place.strict, true);
        class.super_class.visit_mut_with(self);
        let derived = std::mem::replace(&mut self.derived, class.super_class.is_some());
        self.privates.push(names.collect());
        class.body.visit_mut_with(self);
        self.privates.pop();
        self.derived = derived;
        self.place.strict = strict;
    }

    fn visit_mut_class_method(&mut self, method: &mut ast::ClassMethod) {
        method.key.visit_mut_with(self);
        self.method(&mut method.function);
    }

    fn visit_mut_private_method(&mut self, method: &mut ast::PrivateMethod) {
        self.method(&mut method.function);
    }

    fn visit_mut_class_prop(&mut self, field: &mut ast::ClassProp) {
        field.key.visit_mut_with(self);
        self.member(|this| field.value.visit_mut_with(this));
    }

    fn visit_mut_private_prop(&mut self, field: &mut ast::PrivateProp) {
        self.member(|this| field.value.visit_mut_with(this));
    }

    fn visit_mut_static_block(&mut self, block: &mut ast::StaticBlock) {
        let mut names = Vec::new();
        own_names(&block.body.stmts, &mut names);
        self.member(|this| this.scoped(names, false, |this| block.body.stmts.visit_mut_with(this)));
    }

    fn visit_mut_prop(&mut self, prop: &mut ast::Prop) {
        let (key, function) = match prop {
            ast::Prop::Method(made) => (&mut made.key, &mut made.function),
            ast::Prop::Getter(made) => (&mut made.key, &mut made.function),
            ast::Prop::Setter(made) => (&mut made.key, &mut made.function),
            _ => return prop.visit_mut_children_with(self),
        };
        key.visit_mut_with(self);
        self.method(function);
    }

    fn visit_mut_with_stmt(&mut self, statement: &mut ast::WithStmt) {
        statement.obj.visit_mut_with(self);
        self.objects += 1;
        statement.body.visit_mut_with(self);
        self.objects -= 1;
    }

    fn visit_mut_block_stmt(&mut self, block: &mut ast::BlockStmt) {
        let names = declared_names(&block.stmts, false);
        self.block(names, |this| block.visit_mut_children_with(this));
    }

    fn visit_mut_catch_clause(&mut self, clause: &mut ast::CatchClause) {
        let kind = if matches!(&clause.param, Some(ast::Pat::Ident(_))) { Kind::Caught } else { Kind::Lexical };
        let names = param_names(clause.param.iter()).into_iter().map(|name| (name, kind)).collect();
        self.scoped(names, false, |this| clause.visit_mut_children_with(this));
    }

    fn visit_mut_switch_stmt(&mut self, statement: &mut ast::SwitchStmt) {
        statement.discriminant.visit_mut_with(self);
        let names = statement.cases.iter().flat_map(|case| declared_names(&case.cons, false)).collect();
        self.block(names, |this| statement.cases.visit_mut_with(this));
    }

    fn visit_mut_for_stmt(&mut self, statement: &mut ast::ForStmt) {
        let names = match &statement.init {
            Some(ast::VarDeclOrExpr::VarDecl(made)) if made.kind != ast::VarDeclKind::Var => param_names(made.decls.iter().map(|item| &item.name)),
            _ => Vec::new(),
        };
        self.block(names, |this| statement.visit_mut_children_with(this));
    }

    fn visit_mut_for_in_stmt(&mut self, statement: &mut ast::ForInStmt) {
        self.block(lexical_head(&statement.left), |this| statement.visit_mut_children_with(this));
    }

    fn visit_mut_for_of_stmt(&mut self, statement: &mut ast::ForOfStmt) {
        self.block(lexical_head(&statement.left), |this| statement.visit_mut_children_with(this));
    }
}

/// Code that is one expression. Bundlers hide a `require` from static analysis so. `None` for
/// any other code, and for what does not parse and might never run.
fn expression(code: &str, span: Span, map: &swc_common::SourceMap) -> Option<Box<ast::Expr>> {
    // Most code is not: no need to parse it here.
    if code.contains([';', '{', '\n']) {
        return None;
    }
    let file = map.new_source_file(swc_common::FileName::Anon.into(), code.to_owned());
    let mut errors = Vec::new();
    let syntax = swc_ecma_parser::Syntax::Es(Default::default());
    let script = swc_ecma_parser::parse_file_as_script(&file, syntax, ast::EsVersion::latest(), None, &mut errors).ok()?;
    let Ok([ast::Stmt::Expr(statement)]) = <[ast::Stmt; 1]>::try_from(script.body) else { return None };
    let mut code = statement.expr;
    // The expression was parsed in a different file. Attribute it to the call.
    struct At(Span);
    impl VisitMut for At {
        fn visit_mut_span(&mut self, span: &mut Span) {
            *span = self.0;
        }
    }
    code.visit_mut_with(&mut At(span));
    errors.is_empty().then_some(code)
}

/// Whether there is an `eval` in an arrow function's parameters or value.
fn has_eval(arrow: &ast::ArrowExpr) -> bool {
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_call_expr(&mut self, call: &ast::CallExpr) {
            self.0 |= is_direct(call);
            call.visit_children_with(self);
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    }
    let mut finder = Finder(false);
    arrow.visit_children_with(&mut finder);
    finder.0
}

/// Rewrites the top level of a direct `eval`'s code: what it declares goes where its caller's
/// `var`s are, and what it is given is read from there. Whether the rest is in a block, so that
/// each run has bindings of its own: not when some are `var`s of the code.
pub(crate) fn code(statements: &mut Vec<ast::Stmt>, given: &Given<'_>, strict: bool) -> Result<bool, Problem> {
    let mut receiver = Receiver { given, inside: false, privates: Vec::new(), error: None };
    statements.visit_mut_with(&mut receiver);
    if let Some(error) = receiver.error {
        return Err(error);
    }
    let keeps = match &given.place.vars {
        _ if strict => Keeps::All,
        Vars::Global => Keeps::Lexicals,
        Vars::Kept(_) => Keeps::Given(given, Some(OUTER)),
        Vars::Own => Keeps::Given(given, None),
    };
    if !strict {
        for name in hoisted_names(statements, false).into_iter().chain(own_functions(statements)) {
            if given.kind(&name) == Some(Kind::Lexical) {
                return Err((DUMMY_SP, format!("SyntaxError: Identifier '{name}' has already been declared").into()));
            }
        }
    }
    crate::script::declare(statements, &keeps)?;
    // Its functions in blocks that are `var`s too have become some by now.
    let mut shadowed = declared_names(statements, false);
    shadowed.extend(hoisted_names(statements, false));
    // Past those of the `with`s in it.
    let mut next = 1 << 20;
    let mut temps = Vec::new();
    let given_names = (!given.names.is_empty()).then(|| (SCOPE.to_string(), Holder::Given(given)));
    let objects = given.objects().zip(&given.objects).map(|(name, with)| (name, if *with { Holder::With } else { Holder::Vars }));
    for (object, holder) in given_names.into_iter().chain(objects) {
        let mut names = Names::inside(object, holder, &mut next);
        temps.extend(names.function(shadowed.clone(), |names| statements.visit_mut_with(names)));
    }
    declare(statements, temps);
    let used = Used::of(statements);
    let mut first = Vec::new();
    if used.reads || used.others.contains_key(OUTER) {
        first.push(declarator(binding(ACCESS), Some(call("%eval_given", [])), DUMMY_SP));
    }
    if !used.given.is_empty() {
        let names = used.given.iter().map(|name| Some(arg(text(name)))).collect();
        let places = used.given.iter().map(|name| Some(arg(number(given.entries.get(name.as_str()).copied().unwrap_or_default() as f64)))).collect();
        let list = |elems| Box::new(ast::Expr::Array(ast::ArrayLit { span: DUMMY_SP, elems }));
        first.push(declarator(binding(SCOPE), Some(call("%eval_scope", [list(names), list(places)])), DUMMY_SP));
    }
    if used.others.contains_key(OUTER)
        && let Some(at) = given.entries.get(OUTER)
    {
        first.push(declarator(binding(OUTER), Some(called(DUMMY_SP, ident(ACCESS), [number(*at as f64), number(0.0)])), DUMMY_SP));
    }
    for (at, name) in given.objects().enumerate().filter(|(_, name)| used.others.contains_key(name)) {
        first.push(declarator(binding(&name), Some(call("%eval_object", [number(at as f64)])), DUMMY_SP));
    }
    if !first.is_empty() {
        let at = statements.iter().take_while(|statement| is_directive(statement)).count();
        statements.insert(at, declaration(ast::VarDeclKind::Const, first));
    }
    if statements.is_empty() || !hoisted_names(statements, false).is_empty() || own_functions(statements).next().is_some() {
        return Ok(false);
    }
    let at = statements.iter().take_while(|statement| is_directive(statement)).count();
    let stmts = statements.split_off(at);
    if stmts.is_empty() {
        return Ok(true);
    }
    statements.push(ast::Stmt::Block(ast::BlockStmt { span: DUMMY_SP, stmts, ..Default::default() }));
    Ok(true)
}

/// The functions declared directly in `statements`.
fn own_functions(statements: &[ast::Stmt]) -> impl Iterator<Item = String> {
    statements.iter().filter_map(|statement| match statement {
        ast::Stmt::Decl(ast::Decl::Fn(made)) => Some(made.ident.sym.to_string()),
        _ => None,
    })
}

/// `%given0(entry, 0, "name")`: `name`, where it is only read. An error reads what it is called
/// from there (`written.rs` of the VM).
pub(crate) fn read(given: &Given<'_>, name: &str, span: Span) -> Box<ast::Expr> {
    let entry = given.entries.get(name).copied().unwrap_or_default();
    called(span, ident(ACCESS), [number(entry as f64), number(0.0), text(name)])
}

/// `%scope0[name]`.
fn scope_member(name: &str, span: Span) -> ast::MemberExpr {
    ast::MemberExpr { span, obj: ident(SCOPE), prop: ast::MemberProp::Ident(ast::IdentName::new(name.into(), span)) }
}

/// What of its scope code uses.
#[derive(Default)]
struct Used {
    /// Those that are more than read.
    given: Vec<String>,
    /// Whether some are only read.
    reads: bool,
    others: BTreeMap<String, ()>,
}

impl Used {
    fn of(statements: &[ast::Stmt]) -> Self {
        let mut used = Self::default();
        statements.visit_with(&mut used);
        used
    }
}

impl Visit for Used {
    fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
        if let (ast::Expr::Ident(object), ast::MemberProp::Ident(name)) = (&*member.obj, &member.prop)
            && object.sym == SCOPE
        {
            if !self.given.iter().any(|known| *known == *name.sym) {
                self.given.push(name.sym.to_string());
            }
            return;
        }
        member.visit_children_with(self);
    }
    fn visit_ident(&mut self, name: &ast::Ident) {
        self.reads |= name.sym == ACCESS;
        if name.sym.starts_with("%o") {
            self.others.insert(name.sym.to_string(), ());
        }
    }
}

/// Has the `this`, `new.target`, `super` and private names of eval code be its caller's.
struct Receiver<'g> {
    given: &'g Given<'g>,
    /// In a function or class member, which has its own but for the private names.
    inside: bool,
    /// The private names the classes around declare.
    privates: Vec<Vec<String>>,
    error: Option<Problem>,
}

impl Receiver<'_> {
    fn within(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.inside, true);
        visit(self);
        self.inside = outer;
    }

    /// The caller's `this`, or without one the global object, in strict code too.
    fn this(&self, span: Span) -> Box<ast::Expr> {
        match self.given.entries.contains_key("this") {
            true => read(self.given, "this", span),
            false => called(span, ident("%sloppy_this"), []),
        }
    }

    /// `%scope0["#x"]` for a private name the code is given.
    fn private(&self, name: &ast::PrivateName) -> Option<Box<ast::Expr>> {
        let own = self.privates.iter().any(|names| names.iter().any(|known| *known == *name.name));
        let entry = format!("#{}", name.name);
        (!own && self.given.entries.contains_key(&*entry)).then(|| Box::new(ast::Expr::Member(scope_member(&entry, name.span))))
    }

    /// `%scope0.super.x` for `super.x`.
    fn super_member(&mut self, member: &mut ast::SuperPropExpr) -> ast::MemberExpr {
        member.visit_mut_children_with(self);
        let prop = match member.prop.clone() {
            ast::SuperProp::Ident(name) => ast::MemberProp::Ident(name),
            ast::SuperProp::Computed(key) => ast::MemberProp::Computed(key),
        };
        ast::MemberExpr { span: member.span, obj: Box::new(ast::Expr::Member(scope_member("super", member.obj.span))), prop }
    }
}

impl VisitMut for Receiver<'_> {
    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        match expr {
            ast::Expr::This(this) if !self.inside => {
                *expr = *self.this(this.span);
                return;
            }
            ast::Expr::MetaProp(meta) if !self.inside && meta.kind == ast::MetaPropKind::NewTarget => {
                *expr = *read(self.given, "new.target", meta.span);
                return;
            }
            ast::Expr::SuperProp(member) if !self.inside => {
                *expr = ast::Expr::Member(self.super_member(member));
                return;
            }
            ast::Expr::Bin(binary) if binary.op == ast::BinaryOp::In => {
                if let ast::Expr::PrivateName(name) = &*binary.left
                    && let Some(place) = self.private(name)
                {
                    binary.right.visit_mut_with(self);
                    let object = std::mem::replace(&mut binary.right, ident("undefined"));
                    *expr = ast::Expr::Member(ast::MemberExpr { span: binary.span, obj: called(binary.span, place, [object]), prop: property("has") });
                    return;
                }
            }
            ast::Expr::Call(call) => {
                if let ast::Callee::Super(parent) = &call.callee
                    && !self.inside
                {
                    call.callee = ast::Callee::Expr(Box::new(ast::Expr::Member(scope_member("super()", parent.span))));
                } else if let ast::Callee::Expr(callee) = &mut call.callee {
                    if let ast::Expr::SuperProp(member) = &mut **callee
                        && !self.inside
                    {
                        let method = Box::new(ast::Expr::Member(self.super_member(member)));
                        let this = self.this(DUMMY_SP);
                        call.args.visit_mut_with(self);
                        call.args.splice(0..0, [arg(method), arg(this)]);
                        call.callee = ast::Callee::Expr(ident("%with_call"));
                        return;
                    }
                    if let ast::Expr::Member(member) = &mut **callee
                        && let ast::MemberProp::PrivateName(name) = &member.prop
                        && let Some(place) = self.private(name)
                    {
                        member.obj.visit_mut_with(self);
                        member.obj = called(member.span, place, [std::mem::replace(&mut member.obj, ident("undefined"))]);
                        member.prop = property("call");
                        call.args.visit_mut_with(self);
                        return;
                    }
                }
            }
            _ => {}
        }
        expr.visit_mut_children_with(self);
    }

    fn visit_mut_simple_assign_target(&mut self, target: &mut ast::SimpleAssignTarget) {
        if let ast::SimpleAssignTarget::SuperProp(member) = target
            && !self.inside
        {
            *target = ast::SimpleAssignTarget::Member(self.super_member(member));
            return;
        }
        target.visit_mut_children_with(self);
    }

    fn visit_mut_member_expr(&mut self, member: &mut ast::MemberExpr) {
        member.visit_mut_children_with(self);
        if let ast::MemberProp::PrivateName(name) = &member.prop
            && let Some(place) = self.private(name)
        {
            member.obj = called(member.span, place, [std::mem::replace(&mut member.obj, ident("undefined"))]);
            member.prop = property("value");
        }
    }

    fn visit_mut_ident(&mut self, name: &mut ast::Ident) {
        if self.given.place.field && !self.inside && name.sym == "arguments" {
            let message = "SyntaxError: 'arguments' is not allowed in class field initializer or static initialization block";
            self.error.get_or_insert((name.span, message.into()));
        }
    }

    fn visit_mut_function(&mut self, function: &mut ast::Function) {
        self.within(|this| function.visit_mut_children_with(this));
    }

    fn visit_mut_constructor(&mut self, constructor: &mut ast::Constructor) {
        self.within(|this| constructor.visit_mut_children_with(this));
    }

    fn visit_mut_class(&mut self, class: &mut ast::Class) {
        class.super_class.visit_mut_with(self);
        let names = class.body.iter().filter_map(|member| match member {
            ast::ClassMember::PrivateMethod(method) => Some(method.key.name.to_string()),
            ast::ClassMember::PrivateProp(field) => Some(field.key.name.to_string()),
            _ => None,
        });
        self.privates.push(names.collect());
        class.body.visit_mut_with(self);
        self.privates.pop();
    }

    fn visit_mut_class_prop(&mut self, field: &mut ast::ClassProp) {
        field.key.visit_mut_with(self);
        self.within(|this| field.value.visit_mut_with(this));
    }

    fn visit_mut_private_prop(&mut self, field: &mut ast::PrivateProp) {
        self.within(|this| field.value.visit_mut_with(this));
    }

    fn visit_mut_static_block(&mut self, block: &mut ast::StaticBlock) {
        self.within(|this| block.visit_mut_children_with(this));
    }
}

fn property(name: &str) -> ast::MemberProp {
    ast::MemberProp::Ident(ast::IdentName::new(name.into(), DUMMY_SP))
}

/// `function(argument)`.
fn called(span: Span, function: Box<ast::Expr>, args: impl IntoIterator<Item = Box<ast::Expr>>) -> Box<ast::Expr> {
    let args = args.into_iter().map(arg).collect();
    Box::new(ast::Expr::Call(ast::CallExpr { span, callee: ast::Callee::Expr(function), args, ..Default::default() }))
}
