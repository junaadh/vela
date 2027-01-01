//! Operators whose operands are all written out, worked out while compiling: `60 * 60`,
//! `-1`, `1 << 3`, `"a" + "b"`. Only where the result is exactly the one running it gives.

use crate::packages::Files;
use crate::{LoaderConfig, Source};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::path::Path;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Constant {
    Number(f64),
    Boolean(bool),
    String(Vec<u16>),
}

/// How deep an expression is looked into. Each operator of a long sum asks, so a limit
/// keeps that from taking the square of its length.
const DEPTH: u32 = 16;

/// The value of an operator over constants; `None` for every other expression.
pub(crate) fn of_operator(expression: &ast::Expr) -> Option<Constant> {
    match expression {
        ast::Expr::Unary(_) | ast::Expr::Bin(_) => of(expression, DEPTH),
        _ => None,
    }
}

/// Whether `expression` is a constant that counts as true, or as false.
pub(crate) fn truth(expression: &ast::Expr) -> Option<bool> {
    of(expression, DEPTH).map(|value| truthy(&value))
}

fn truthy(value: &Constant) -> bool {
    match value {
        Constant::Number(n) => *n != 0.0 && !n.is_nan(),
        Constant::Boolean(value) => *value,
        Constant::String(units) => !units.is_empty(),
    }
}

fn of(expression: &ast::Expr, depth: u32) -> Option<Constant> {
    let depth = depth.checked_sub(1)?;
    match expression {
        ast::Expr::Paren(inner) => of(&inner.expr, depth),
        ast::Expr::Lit(ast::Lit::Num(value)) => Some(Constant::Number(value.value)),
        ast::Expr::Lit(ast::Lit::Bool(value)) => Some(Constant::Boolean(value.value)),
        ast::Expr::Lit(ast::Lit::Str(value)) => Some(Constant::String(value.value.as_wtf8().to_ill_formed_utf16().collect())),
        ast::Expr::Unary(unary) => unary_of(unary.op, of(&unary.arg, depth)?),
        // The right one first: it is the leaf of a long sum.
        ast::Expr::Bin(binary) => {
            let right = of(&binary.right, depth)?;
            binary_of(binary.op, of(&binary.left, depth)?, right)
        }
        _ => None,
    }
}

/// `n` as a constant, when it is one the bytecode and its cache write down as it is.
fn number(n: f64) -> Option<Constant> {
    (n.is_finite() && (n != 0.0 || n.is_sign_positive())).then_some(Constant::Number(n))
}

fn unary_of(op: ast::UnaryOp, value: Constant) -> Option<Constant> {
    match (op, value) {
        (ast::UnaryOp::Minus, Constant::Number(n)) => number(-n),
        (ast::UnaryOp::Plus, Constant::Number(n)) => number(n),
        (ast::UnaryOp::Tilde, Constant::Number(n)) => number(f64::from(!int32(n))),
        (ast::UnaryOp::Bang, value) => Some(Constant::Boolean(!truthy(&value))),
        _ => None,
    }
}

fn binary_of(op: ast::BinaryOp, left: Constant, right: Constant) -> Option<Constant> {
    use Constant::*;
    use ast::BinaryOp::*;
    match (left, right) {
        (Number(a), Number(b)) => {
            let shift = int32(b) as u32 & 31;
            match op {
                Add => number(a + b),
                Sub => number(a - b),
                Mul => number(a * b),
                Div => number(a / b),
                Mod => number(a % b),
                BitAnd => number(f64::from(int32(a) & int32(b))),
                BitOr => number(f64::from(int32(a) | int32(b))),
                BitXor => number(f64::from(int32(a) ^ int32(b))),
                LShift => number(f64::from(int32(a) << shift)),
                RShift => number(f64::from(int32(a) >> shift)),
                ZeroFillRShift => number(f64::from(int32(a) as u32 >> shift)),
                Lt => Some(Boolean(a < b)),
                LtEq => Some(Boolean(a <= b)),
                Gt => Some(Boolean(a > b)),
                GtEq => Some(Boolean(a >= b)),
                EqEq | EqEqEq => Some(Boolean(a == b)),
                NotEq | NotEqEq => Some(Boolean(a != b)),
                _ => None,
            }
        }
        (Boolean(a), Boolean(b)) => equality(op, a == b),
        (String(a), String(b)) if op == Add => Some(String([a, b].concat())),
        (String(a), String(b)) => equality(op, a == b),
        (String(a), Number(b)) if op == Add => Some(String([a, digits(b)?].concat())),
        (Number(a), String(b)) if op == Add => Some(String([digits(a)?, b].concat())),
        _ => None,
    }
}

fn equality(op: ast::BinaryOp, equal: bool) -> Option<Constant> {
    match op {
        ast::BinaryOp::EqEq | ast::BinaryOp::EqEqEq => Some(Constant::Boolean(equal)),
        ast::BinaryOp::NotEq | ast::BinaryOp::NotEqEq => Some(Constant::Boolean(!equal)),
        _ => None,
    }
}

/// A whole number as text; how JavaScript writes the others is the VM's to know.
fn digits(n: f64) -> Option<Vec<u16>> {
    (n.trunc() == n && n.abs() < 1e15).then(|| (n as i64).to_string().encode_utf16().collect())
}

/// `ToInt32`: the remainder is exact, and small enough for an `i64`.
fn int32(n: f64) -> i32 {
    (n % 4_294_967_296.0) as i64 as i32
}

/// An option's value, or what an expression over them comes to.
#[derive(Clone, Debug)]
enum Known {
    Value(Constant),
    Null,
}

impl Known {
    fn truthy(&self) -> bool {
        match self {
            Known::Value(value) => truthy(value),
            Known::Null => false,
        }
    }

    /// `===`.
    fn is(&self, other: &Known) -> bool {
        match (self, other) {
            (Known::Value(a), Known::Value(b)) => a == b,
            (Known::Null, Known::Null) => true,
            _ => false,
        }
    }
}

/// How the module `vela build` makes of the options begins.
const OPTIONS_HEADER: &str = "// Made by `vela build` from the options";

/// What the options module at `path` exports, `None` if it is not one.
fn options_at(path: &Path) -> Option<HashMap<String, Known>> {
    if !path.ends_with(".vela/gen/options.ts") {
        return None;
    }
    let text = crate::files::read_to_string(path).ok()?;
    if !text.starts_with(OPTIONS_HEADER) {
        return None;
    }
    let source = Source::parse(path, text.into(), None, true).ok()?;
    let mut values = HashMap::default();
    // The parser has taken the `export`s off: the module declares the options and nothing else.
    for item in &source.body {
        let ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Var(var))) = item else { continue };
        for declarator in &var.decls {
            let (ast::Pat::Ident(name), Some(value)) = (&declarator.name, &declarator.init) else { continue };
            if let Some(value) = known(value, &HashMap::default(), DEPTH) {
                values.insert(name.sym.to_string(), value);
            }
        }
    }
    Some(values)
}

/// In a release build (`LoaderConfig::option_constants`), leaves out of the module `source` the code
/// that the options it imports make unreachable: the branches of `if`, `?:`, `&&`, `||` and `??`.
/// Everything else stays as written, and so does what each part of the file is said to be at.
pub(crate) fn leave_out_by_options(source: &mut Source, loader: &LoaderConfig, files: &Files) {
    if !loader.option_constants || source.commonjs || source.synthetic || source.host || source.eval {
        return;
    }
    let mut values = HashMap::default();
    for item in &source.body {
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item else { continue };
        let Some(specifier) = import.src.value.as_str() else { continue };
        if import.type_only {
            continue;
        }
        let Ok(url) = crate::resolve_import(loader, files, specifier, &source.name, Some(None), None) else { continue };
        if !url.starts_with("file:") {
            continue;
        }
        let Some(options) = options_at(&crate::hooked::key(&url).0) else { continue };
        for specifier in &import.specifiers {
            let ast::ImportSpecifier::Named(named) = specifier else { continue };
            let imported = match &named.imported {
                Some(ast::ModuleExportName::Ident(name)) => name.sym.to_string(),
                Some(ast::ModuleExportName::Str(name)) => name.value.to_string_lossy().into_owned(),
                None => named.local.sym.to_string(),
            };
            if let Some(value) = options.get(&imported).filter(|_| !named.is_type_only) {
                values.insert(named.local.sym.to_string(), value.clone());
            }
        }
    }
    if values.is_empty() {
        return;
    }
    // A name that something else in the file declares, or assigns, may be that and not the option.
    let mut declared = Declared::default();
    source.body.visit_with(&mut declared);
    values.retain(|name, _| !declared.0.contains(name));
    let mut out = LeaveOut { values, left: false };
    source.body.visit_mut_with(&mut out);
    // Its functions cannot be compiled from their text alone, which still has what is left out.
    source.rewritten |= out.left;
}

/// Every name that is declared or assigned, but by an `import`.
#[derive(Default)]
struct Declared(HashSet<String>);

impl Visit for Declared {
    fn visit_binding_ident(&mut self, name: &ast::BindingIdent) {
        self.0.insert(name.sym.to_string());
    }

    fn visit_fn_decl(&mut self, function: &ast::FnDecl) {
        self.0.insert(function.ident.sym.to_string());
        function.visit_children_with(self);
    }

    fn visit_fn_expr(&mut self, function: &ast::FnExpr) {
        self.0.extend(function.ident.iter().map(|name| name.sym.to_string()));
        function.visit_children_with(self);
    }

    fn visit_class_decl(&mut self, class: &ast::ClassDecl) {
        self.0.insert(class.ident.sym.to_string());
        class.visit_children_with(self);
    }

    fn visit_ts_enum_decl(&mut self, of: &ast::TsEnumDecl) {
        self.0.insert(of.id.sym.to_string());
        of.visit_children_with(self);
    }

    fn visit_class_expr(&mut self, class: &ast::ClassExpr) {
        self.0.extend(class.ident.iter().map(|name| name.sym.to_string()));
        class.visit_children_with(self);
    }
}

/// What `expression` is, when the options and what is written out decide it: none of it has an effect.
fn known(expression: &ast::Expr, options: &HashMap<String, Known>, depth: u32) -> Option<Known> {
    let depth = depth.checked_sub(1)?;
    let next = |expression: &ast::Expr| known(expression, options, depth);
    match expression {
        ast::Expr::Paren(inner) => next(&inner.expr),
        ast::Expr::TsAs(inner) => next(&inner.expr),
        ast::Expr::TsNonNull(inner) => next(&inner.expr),
        ast::Expr::TsSatisfies(inner) => next(&inner.expr),
        ast::Expr::TsConstAssertion(inner) => next(&inner.expr),
        ast::Expr::TsTypeAssertion(inner) => next(&inner.expr),
        ast::Expr::Ident(name) => options.get(&*name.sym).cloned(),
        ast::Expr::Lit(ast::Lit::Null(_)) => Some(Known::Null),
        ast::Expr::Lit(_) => of(expression, DEPTH).map(Known::Value),
        ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::Bang => Some(Known::Value(Constant::Boolean(!next(&unary.arg)?.truthy()))),
        ast::Expr::Unary(unary) => match next(&unary.arg)? {
            Known::Value(value) => unary_of(unary.op, value).map(Known::Value),
            Known::Null => None,
        },
        ast::Expr::Cond(condition) => next(if next(&condition.test)?.truthy() { &condition.cons } else { &condition.alt }),
        ast::Expr::Bin(binary) => {
            use ast::BinaryOp::*;
            let left = next(&binary.left)?;
            match binary.op {
                LogicalAnd if !left.truthy() => Some(left),
                LogicalOr if left.truthy() => Some(left),
                NullishCoalescing if !matches!(left, Known::Null) => Some(left),
                LogicalAnd | LogicalOr | NullishCoalescing => next(&binary.right),
                EqEqEq | NotEqEq => Some(Known::Value(Constant::Boolean(left.is(&next(&binary.right)?) == (binary.op == EqEqEq)))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The names that `var` declares in code, not in the functions in it: they are the function's
/// around it whether the code runs or not.
#[derive(Default)]
struct Vars(Vec<ast::Ident>);

impl Visit for Vars {
    fn visit_var_decl(&mut self, var: &ast::VarDecl) {
        if var.kind == ast::VarDeclKind::Var {
            for declarator in &var.decls {
                let mut names = Names(&mut self.0);
                declarator.name.visit_with(&mut names);
            }
        }
    }

    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    fn visit_class(&mut self, _: &ast::Class) {}
}

/// The names a pattern binds.
struct Names<'a>(&'a mut Vec<ast::Ident>);

impl Visit for Names<'_> {
    fn visit_binding_ident(&mut self, name: &ast::BindingIdent) {
        if !self.0.iter().any(|known| known.sym == name.sym) {
            self.0.push(name.id.clone());
        }
    }

    // A default's or a computed key's names are not bound.
    fn visit_expr(&mut self, _: &ast::Expr) {}
}

struct LeaveOut {
    values: HashMap<String, Known>,
    left: bool,
}

impl LeaveOut {
    fn known(&self, expression: &ast::Expr) -> Option<Known> {
        known(expression, &self.values, DEPTH)
    }

    /// `branch` in place of the expression at `span` that chose it. Behind a comma it is a value and
    /// no more, as it was: no receiver for a call, no direct `eval`, no name for a function.
    fn only(&self, branch: Box<ast::Expr>, span: swc_common::Span) -> ast::Expr {
        if matches!(*branch, ast::Expr::Lit(_)) {
            return *branch;
        }
        let zero = Box::new(ast::Expr::Lit(ast::Lit::Num(ast::Number { span, value: 0.0, raw: None })));
        ast::Expr::Seq(ast::SeqExpr { span, exprs: vec![zero, branch] })
    }
}

impl VisitMut for LeaveOut {
    fn visit_mut_expr(&mut self, expression: &mut ast::Expr) {
        expression.visit_mut_children_with(self);
        let chosen = match expression {
            ast::Expr::Cond(condition) => self.known(&condition.test).map(|test| (test.truthy(), condition.span)),
            ast::Expr::Bin(binary) => {
                let first = match binary.op {
                    ast::BinaryOp::LogicalAnd => self.known(&binary.left).map(|left| !left.truthy()),
                    ast::BinaryOp::LogicalOr => self.known(&binary.left).map(|left| left.truthy()),
                    ast::BinaryOp::NullishCoalescing => self.known(&binary.left).map(|left| !matches!(left, Known::Null)),
                    _ => None,
                };
                first.map(|first| (first, binary.span))
            }
            _ => None,
        };
        let Some((first, span)) = chosen else { return };
        let branch = match std::mem::replace(expression, ast::Expr::Invalid(ast::Invalid { span })) {
            ast::Expr::Cond(condition) => if first { condition.cons } else { condition.alt },
            ast::Expr::Bin(binary) => if first { binary.left } else { binary.right },
            other => Box::new(other),
        };
        *expression = self.only(branch, span);
        self.left = true;
    }

    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        statement.visit_mut_children_with(self);
        let ast::Stmt::If(branch) = statement else { return };
        let Some(test) = self.known(&branch.test) else { return };
        let span = branch.span;
        let empty = || Box::new(ast::Stmt::Empty(ast::EmptyStmt { span }));
        let cons = std::mem::replace(&mut branch.cons, empty());
        let alt = branch.alt.take();
        let (live, dead) = match test.truthy() {
            true => (cons, alt),
            false => (alt.unwrap_or_else(empty), Some(cons)),
        };
        let mut vars = Vars::default();
        dead.visit_with(&mut vars);
        *statement = if vars.0.is_empty() {
            *live
        } else {
            let decls = vars.0.into_iter()
                .map(|name| ast::VarDeclarator { span, name: ast::Pat::Ident(name.into()), init: None, definite: false })
                .collect();
            let var = ast::VarDecl { span, kind: ast::VarDeclKind::Var, decls, ..Default::default() };
            let stmts = vec![ast::Stmt::Decl(ast::Decl::Var(Box::new(var))), *live];
            ast::Stmt::Block(ast::BlockStmt { span, stmts, ..Default::default() })
        };
        self.left = true;
    }
}
