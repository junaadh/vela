//! Small functions whose calls are lowered as their bodies.
//!
//! `isDigit(c)` costs a call, which is many times what `c >= 48 && c <= 57` does. Where the
//! callee is known (a function declaration nothing assigns to, or a `const`), and starts with
//! tests and results that only read numbers, parameters and variables, a call reads those in
//! place. They have no effects. So where the body goes on to anything else, or a value it takes
//! for a number is none, the ordinary call is made as if nothing had been read, with its
//! conversions, errors and stack.
//!
//! A scope's functions are read when it is hoisted, and kept beside the module's names: the
//! functions compiled later need them too.

use crate::ast;
use crate::names::NameId;
use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The most a body has once those it calls are in it.
const MOST: usize = 64;
/// The most parameters and variables one reads.
const INPUTS: usize = 12;

/// An expression without effects.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pure {
    /// A parameter, or after them a variable of [Body::variables].
    Input(usize),
    Number(f64),
    Boolean(bool),
    Text(Box<[u16]>),
    Null,
    Undefined,
    /// `===`, `==` with `null`, and of numbers the comparisons and arithmetic.
    Binary(ast::BinaryOp, Box<Pure>, Box<Pure>),
    Not(Box<Pure>),
    /// Of a number.
    Negate(Box<Pure>),
    TypeOf(Box<Pure>),
    And(Box<Pure>, Box<Pure>),
    Or(Box<Pure>, Box<Pure>),
    Choose(Box<Pure>, Box<Pure>, Box<Pure>),
    /// `text.charCodeAt(at)`, or `text.codePointAt(at)` when set, as a number; it leaves where that
    /// gives none, or is the program's.
    Unit(bool, Box<Pure>, Box<Pure>),
    /// Anything else: the ordinary call.
    Leave,
}

/// What a function does, as far as it is pure.
#[derive(Debug)]
pub(crate) struct Body {
    pub tree: Pure,
    pub params: usize,
    /// The variables it reads, by the ids of their declarations, and their names.
    pub variables: Vec<(u32, Box<str>)>,
    /// The inputs that must be numbers, a bit each.
    pub numbers: u32,
}

/// The bodies known in a module.
#[derive(Default)]
pub(crate) struct Bodies {
    last: Cell<u32>,
    /// By the id of the function's declaration.
    known: RefCell<FxHashMap<u32, Rc<Body>>>,
    /// The ids of the module's own functions, which are not in a scope.
    module: RefCell<FxHashMap<Box<str>, u32>>,
}

impl Bodies {
    /// An id for a declaration. None is 0.
    pub(crate) fn declare(&self) -> u32 {
        self.last.set(self.last.get() + 1);
        self.last.get()
    }

    pub(crate) fn get(&self, id: u32) -> Option<Rc<Body>> {
        self.known.borrow().get(&id).cloned()
    }

    pub(crate) fn of_module(&self, name: &str) -> Option<Rc<Body>> {
        self.get(self.module_id(name)?)
    }

    pub(crate) fn module_id(&self, name: &str) -> Option<u32> {
        self.module.borrow().get(name).copied()
    }

    /// Reads `functions`, of a module's top level. `declared`: whether the module has the name.
    pub(crate) fn read_module<'t>(&self, functions: impl Iterator<Item = &'t ast::FnDecl>, declared: &dyn Fn(&str) -> bool) {
        let mut found = Vec::new();
        for declaration in functions {
            let name = &*declaration.ident.sym;
            if let Some(code) = Code::of(&declaration.function) {
                let id = self.declare();
                self.module.borrow_mut().insert(name.into(), id);
                found.push((id, code));
            }
        }
        self.read_all(found, &|name| match self.module.borrow().get(name) {
            Some(&id) => Meaning::Function(id),
            None if name == "undefined" && !declared(name) => Meaning::Undefined,
            None => Meaning::Other,
        });
    }

    /// Reads the functions of one scope, which may call each other. `meaning`: of a name there.
    pub(crate) fn read(&self, functions: Vec<Candidate<'_>>, meaning: &dyn Fn(&str) -> Meaning) {
        self.read_all(functions.into_iter().map(|function| (function.id, function.code)).collect(), meaning);
    }

    fn read_all(&self, functions: Vec<(u32, Code<'_>)>, meaning: &dyn Fn(&str) -> Meaning) {
        let ids: Vec<u32> = functions.iter().map(|&(id, _)| id).collect();
        let mut scope = Scope { bodies: self, left: functions.into_iter().collect(), meaning };
        for id in ids {
            scope.body(id);
        }
    }
}

/// What a name is where a function is declared.
pub(crate) enum Meaning {
    /// A function that may have a [Body].
    Function(u32),
    /// A variable that always has a value.
    Variable(u32),
    Undefined,
    Other,
}

/// A function that may have a [Body].
pub(crate) struct Candidate<'t> {
    pub name: NameId,
    pub id: u32,
    pub code: Code<'t>,
}

/// A function's parameters, and what it returns or its statements.
pub(crate) struct Code<'t> {
    params: Vec<&'t str>,
    body: Result<&'t ast::Expr, &'t [ast::Stmt]>,
}

impl<'t> Code<'t> {
    pub(crate) fn of(function: &'t ast::Function) -> Option<Self> {
        let body = function.body.as_ref().filter(|_| !function.is_async && !function.is_generator)?;
        Self::new(function.params.iter().map(|param| &param.pat), Err(&body.stmts))
    }

    /// Of what a `const` is set to.
    pub(crate) fn of_value(value: &'t ast::Expr) -> Option<Self> {
        match value {
            ast::Expr::Paren(inner) => Self::of_value(&inner.expr),
            ast::Expr::Arrow(arrow) if !arrow.is_async && !arrow.is_generator => {
                let body = match &*arrow.body {
                    ast::ArrowFunctionBody::Expr(value) => Ok(&**value),
                    ast::ArrowFunctionBody::FunctionBody(body) => Err(&body.stmts[..]),
                };
                Self::new(arrow.params.iter(), body)
            }
            ast::Expr::Fn(function) if function.ident.is_none() => Self::of(&function.function),
            _ => None,
        }
    }

    fn new(params: impl Iterator<Item = &'t ast::Pat>, body: Result<&'t ast::Expr, &'t [ast::Stmt]>) -> Option<Self> {
        // Most functions start with something else.
        if let Err(statements) = body {
            let first = statements.iter().find(|statement| !is_directive(statement));
            if !matches!(first, Some(ast::Stmt::Return(_) | ast::Stmt::If(_))) {
                return None;
            }
        }
        let params: Option<Vec<_>> = params.map(|param| Some(&*param.as_ident()?.id.sym)).collect();
        params.filter(|params| params.len() <= INPUTS).map(|params| Self { params, body })
    }
}

fn is_directive(statement: &ast::Stmt) -> bool {
    matches!(statement, ast::Stmt::Expr(statement) if matches!(&*statement.expr, ast::Expr::Lit(ast::Lit::Str(_))))
}

struct Scope<'r, 't> {
    bodies: &'r Bodies,
    /// Those not read yet. One being read is not here: a function that calls itself leaves there.
    left: FxHashMap<u32, Code<'t>>,
    meaning: &'r dyn Fn(&str) -> Meaning,
}

impl Scope<'_, '_> {
    fn body(&mut self, id: u32) -> Option<Rc<Body>> {
        let Some(code) = self.left.remove(&id) else {
            return self.bodies.get(id);
        };
        let mut reader = Reader { params: &code.params, variables: Vec::new(), numbers: 0, scope: self };
        let tree = match code.body {
            Ok(value) => reader.expr(value),
            Err(statements) => reader.statements(statements, Pure::Undefined),
        };
        let Reader { variables, numbers, .. } = reader;
        if tree == Pure::Leave || tree.size() > MOST {
            return None;
        }
        let body = Rc::new(Body { tree, params: code.params.len(), variables, numbers });
        self.bodies.known.borrow_mut().insert(id, body.clone());
        Some(body)
    }
}

struct Reader<'r, 's, 'b, 't> {
    params: &'r [&'t str],
    variables: Vec<(u32, Box<str>)>,
    numbers: u32,
    scope: &'s mut Scope<'b, 't>,
}

impl Reader<'_, '_, '_, '_> {
    /// What `statements` return, which is `end` when they end without that.
    fn statements(&mut self, statements: &[ast::Stmt], end: Pure) -> Pure {
        let Some((first, rest)) = statements.split_first() else { return end };
        // What is inside another statement and ends goes on after it, which is not read twice.
        let inner = if rest.is_empty() { end.clone() } else { Pure::Leave };
        match first {
            ast::Stmt::Return(statement) => statement.arg.as_ref().map_or(Pure::Undefined, |value| self.expr(value)),
            ast::Stmt::Block(block) => self.statements(&block.stmts, inner),
            ast::Stmt::If(statement) => {
                let test = self.expr(&statement.test);
                if test == Pure::Leave {
                    return test;
                }
                let yes = self.statements(std::slice::from_ref(&*statement.cons), inner.clone());
                let no = match &statement.alt {
                    Some(other) => self.statements(std::slice::from_ref(&**other), inner),
                    None => self.statements(rest, end),
                };
                Pure::choose(test, yes, no)
            }
            ast::Stmt::Empty(_) => self.statements(rest, end),
            _ if is_directive(first) => self.statements(rest, end),
            _ => Pure::Leave,
        }
    }

    fn expr(&mut self, expression: &ast::Expr) -> Pure {
        use ast::BinaryOp::*;
        match expression {
            ast::Expr::Paren(inner) => self.expr(&inner.expr),
            ast::Expr::TsAs(inner) => self.expr(&inner.expr),
            ast::Expr::TsNonNull(inner) => self.expr(&inner.expr),
            ast::Expr::TsSatisfies(inner) => self.expr(&inner.expr),
            ast::Expr::Lit(ast::Lit::Num(value)) => Pure::Number(value.value),
            ast::Expr::Lit(ast::Lit::Bool(value)) => Pure::Boolean(value.value),
            ast::Expr::Lit(ast::Lit::Str(value)) => Pure::Text(value.value.as_wtf8().to_ill_formed_utf16().collect()),
            ast::Expr::Lit(ast::Lit::Null(_)) => Pure::Null,
            ast::Expr::Ident(name) => self.name(&name.sym),
            ast::Expr::Unary(unary) => {
                let value = self.expr(&unary.arg);
                match (unary.op, value) {
                    (_, Pure::Leave) => Pure::Leave,
                    (ast::UnaryOp::Bang, value) => Pure::not(value),
                    (ast::UnaryOp::Void, _) => Pure::Undefined,
                    (ast::UnaryOp::TypeOf, value) => Pure::TypeOf(value.into()),
                    (ast::UnaryOp::Minus, Pure::Number(value)) => Pure::Number(-value),
                    (ast::UnaryOp::Minus, value) if self.number(&value) => Pure::Negate(value.into()),
                    _ => Pure::Leave,
                }
            }
            ast::Expr::Cond(choice) => {
                let test = self.expr(&choice.test);
                if test == Pure::Leave {
                    return test;
                }
                let (yes, no) = (self.expr(&choice.cons), self.expr(&choice.alt));
                Pure::choose(test, yes, no)
            }
            ast::Expr::Bin(binary) => {
                let left = self.expr(&binary.left);
                if left == Pure::Leave {
                    return left;
                }
                let right = self.expr(&binary.right);
                match binary.op {
                    LogicalAnd => return Pure::and(left, right),
                    LogicalOr => return Pure::or(left, right),
                    _ if right == Pure::Leave => return right,
                    EqEqEq => return Pure::same(left, right),
                    NotEqEq => return Pure::not(Pure::same(left, right)),
                    // Nothing converts for these.
                    EqEq | NotEq if [&left, &right].iter().any(|side| matches!(side, Pure::Null | Pure::Undefined)) => {
                        let equal = Pure::Binary(EqEq, left.into(), right.into());
                        return if binary.op == EqEq { equal } else { Pure::not(equal) };
                    }
                    Lt | LtEq | Gt | GtEq | Add | Sub | Mul | Div | Mod | BitAnd | BitOr | BitXor | LShift | RShift | ZeroFillRShift => {}
                    _ => return Pure::Leave,
                }
                if self.number(&left) && self.number(&right) {
                    Pure::Binary(binary.op, left.into(), right.into())
                } else {
                    Pure::Leave
                }
            }
            ast::Expr::Call(call) => self.unit(call).unwrap_or_else(|| self.call(call)),
            _ => Pure::Leave,
        }
    }

    fn name(&mut self, name: &str) -> Pure {
        // Of two parameters by one name it is the last.
        if let Some(at) = self.params.iter().rposition(|param| *param == name) {
            return Pure::Input(at);
        }
        match (self.scope.meaning)(name) {
            Meaning::Variable(id) => self.variable(id, name),
            Meaning::Undefined => Pure::Undefined,
            _ => Pure::Leave,
        }
    }

    fn variable(&mut self, id: u32, name: &str) -> Pure {
        // Two by one name are not told apart where they are read.
        let at = match self.variables.iter().position(|(_, known)| **known == *name) {
            Some(at) if self.variables[at].0 == id => at,
            Some(_) => return Pure::Leave,
            None => {
                self.variables.push((id, name.into()));
                self.variables.len() - 1
            }
        };
        if self.params.len() + at < INPUTS { Pure::Input(self.params.len() + at) } else { Pure::Leave }
    }

    /// Whether `value` is a number once the inputs it is made of are, which it asks of them.
    fn number(&mut self, value: &Pure) -> bool {
        match value {
            Pure::Input(at) => {
                self.numbers |= 1 << at;
                true
            }
            Pure::Choose(_, yes, no) => self.number(yes) && self.number(no),
            Pure::Number(_) | Pure::Negate(_) | Pure::Unit(..) => true,
            Pure::Binary(..) => !value.is_boolean(),
            _ => false,
        }
    }

    /// A call of `charCodeAt` or `codePointAt`.
    fn unit(&mut self, call: &ast::CallExpr) -> Option<Pure> {
        let member = call.callee.as_expr()?.as_member()?;
        let point = match &*member.prop.as_ident()?.sym {
            "charCodeAt" => false,
            "codePointAt" => true,
            _ => return None,
        };
        let [ast::ExprOrSpread { spread: None, expr }] = &call.args[..] else { return None };
        let (text, at) = (self.expr(&member.obj), self.expr(expr));
        Some(if text.leaves() || at.leaves() { Pure::Leave } else { Pure::Unit(point, text.into(), at.into()) })
    }

    /// The body of a function that has one, with the arguments in it.
    fn call(&mut self, call: &ast::CallExpr) -> Pure {
        let ast::Callee::Expr(callee) = &call.callee else { return Pure::Leave };
        let ast::Expr::Ident(callee) = &**callee else { return Pure::Leave };
        if self.params.contains(&&*callee.sym) {
            return Pure::Leave;
        }
        let Meaning::Function(id) = (self.scope.meaning)(&callee.sym) else { return Pure::Leave };
        let Some(body) = self.scope.body(id) else { return Pure::Leave };
        let mut inputs = Vec::with_capacity(body.params + body.variables.len());
        for arg in &call.args {
            let value = self.expr(&arg.expr);
            // It is evaluated though the body may not read it.
            if arg.spread.is_some() || value.leaves() {
                return Pure::Leave;
            }
            inputs.push(value);
        }
        inputs.resize(body.params, Pure::Undefined);
        for (id, name) in &body.variables {
            inputs.push(self.variable(*id, name));
        }
        for (at, input) in inputs.iter().enumerate() {
            if *input == Pure::Leave || (body.numbers >> at & 1 != 0 && !self.number(input)) {
                return Pure::Leave;
            }
        }
        let tree = body.tree.with(&inputs);
        // One that grows with each level would take long to get here.
        if tree.size() > MOST { Pure::Leave } else { tree }
    }
}

impl Pure {
    fn not(value: Self) -> Self {
        match value {
            Self::Leave => Self::Leave,
            Self::Not(inner) if inner.is_boolean() => *inner,
            value => match value.truth() {
                Some(truth) => Self::Boolean(!truth),
                None => Self::Not(value.into()),
            },
        }
    }

    fn and(left: Self, right: Self) -> Self {
        match left.truth() {
            Some(true) => right,
            Some(false) => left,
            None => Self::And(left.into(), right.into()),
        }
    }

    fn or(left: Self, right: Self) -> Self {
        match left.truth() {
            Some(true) => left,
            Some(false) => right,
            None => Self::Or(left.into(), right.into()),
        }
    }

    fn choose(test: Self, yes: Self, no: Self) -> Self {
        match test.truth() {
            _ if test == Self::Leave || (yes == Self::Leave && no == Self::Leave) => Self::Leave,
            Some(true) => yes,
            Some(false) => no,
            None => Self::Choose(test.into(), yes.into(), no.into()),
        }
    }

    fn same(left: Self, right: Self) -> Self {
        let known = |side: &Self| matches!(side, Self::Number(_) | Self::Boolean(_) | Self::Text(_) | Self::Null | Self::Undefined);
        if known(&left) && known(&right) {
            // As `===` has it, NaN and the zeros included.
            return Self::Boolean(left == right);
        }
        Self::Binary(ast::BinaryOp::EqEqEq, left.into(), right.into())
    }

    /// Whether a constant is truthy.
    pub(crate) fn truth(&self) -> Option<bool> {
        match self {
            Self::Number(value) => Some(*value != 0.0 && !value.is_nan()),
            Self::Boolean(value) => Some(*value),
            Self::Text(text) => Some(!text.is_empty()),
            Self::Null | Self::Undefined => Some(false),
            _ => None,
        }
    }

    pub(crate) fn is_boolean(&self) -> bool {
        use ast::BinaryOp::*;
        match self {
            Self::Boolean(_) | Self::Not(_) => true,
            Self::Binary(op, ..) => matches!(op, EqEqEq | EqEq | Lt | LtEq | Gt | GtEq),
            Self::And(a, b) | Self::Or(a, b) | Self::Choose(_, a, b) => {
                (a.is_boolean() || **a == Self::Leave) && (b.is_boolean() || **b == Self::Leave)
            }
            _ => false,
        }
    }

    /// Whether a test of it, a boolean one or not, can end true and can end false, without leaving.
    pub(crate) fn ends(&self) -> (bool, bool) {
        match self {
            Self::Leave => (false, false),
            Self::Not(a) => {
                let (yes, no) = a.ends();
                (no, yes)
            }
            Self::And(a, b) => {
                let ((a_yes, a_no), (b_yes, b_no)) = (a.ends(), b.ends());
                (a_yes && b_yes, a_no || (a_yes && b_no))
            }
            Self::Or(a, b) => {
                let ((a_yes, a_no), (b_yes, b_no)) = (a.ends(), b.ends());
                (a_yes || (a_no && b_yes), a_no && b_no)
            }
            Self::Choose(test, a, b) => {
                let ((first, second), (a_yes, a_no), (b_yes, b_no)) = (test.ends(), a.ends(), b.ends());
                ((first && a_yes) || (second && b_yes), (first && a_no) || (second && b_no))
            }
            _ => self.truth().map_or((true, true), |truth| (truth, !truth)),
        }
    }

    pub(crate) fn reads(&self, input: usize) -> bool {
        match self {
            Self::Input(at) => *at == input,
            Self::Binary(_, a, b) | Self::And(a, b) | Self::Or(a, b) | Self::Unit(_, a, b) => a.reads(input) || b.reads(input),
            Self::Not(a) | Self::Negate(a) | Self::TypeOf(a) => a.reads(input),
            Self::Choose(a, b, c) => a.reads(input) || b.reads(input) || c.reads(input),
            _ => false,
        }
    }

    fn size(&self) -> usize {
        1 + match self {
            Self::Binary(_, a, b) | Self::And(a, b) | Self::Or(a, b) | Self::Unit(_, a, b) => a.size() + b.size(),
            Self::Not(a) | Self::Negate(a) | Self::TypeOf(a) => a.size(),
            Self::Choose(a, b, c) => a.size() + b.size() + c.size(),
            _ => 0,
        }
    }

    fn leaves(&self) -> bool {
        match self {
            Self::Leave | Self::Unit(..) => true,
            Self::Binary(_, a, b) | Self::And(a, b) | Self::Or(a, b) => a.leaves() || b.leaves(),
            Self::Not(a) | Self::Negate(a) | Self::TypeOf(a) => a.leaves(),
            Self::Choose(a, b, c) => a.leaves() || b.leaves() || c.leaves(),
            _ => false,
        }
    }

    /// The same with `inputs` for its own, and what they decide decided.
    pub(crate) fn with(&self, inputs: &[Self]) -> Self {
        let again = |value: &Self| value.with(inputs);
        match self {
            Self::Input(at) => inputs[*at].clone(),
            Self::Binary(ast::BinaryOp::EqEqEq, a, b) => Self::same(again(a), again(b)),
            Self::Binary(op, a, b) => Self::Binary(*op, again(a).into(), again(b).into()),
            Self::Not(a) => Self::not(again(a)),
            Self::Negate(a) => Self::Negate(again(a).into()),
            Self::Unit(point, a, b) => Self::Unit(*point, again(a).into(), again(b).into()),
            Self::TypeOf(a) => Self::TypeOf(again(a).into()),
            Self::And(a, b) => Self::and(again(a), again(b)),
            Self::Or(a, b) => Self::or(again(a), again(b)),
            Self::Choose(a, b, c) => Self::choose(again(a), again(b), again(c)),
            constant => constant.clone(),
        }
    }
}
