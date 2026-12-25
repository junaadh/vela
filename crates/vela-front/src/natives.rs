//! V8's `%Name(…)` calls of the engine's own functions, which `--allow-natives-syntax` allows. The
//! parser knows none: at each `%` it stops at, the code is read again with another byte there, so
//! that what follows is a name and all keeps its place, and the calls are lowered from the tree.

use std::cell::RefCell;
use std::sync::atomic::Ordering;

use swc_common::{BytePos, SourceFile, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::error::Error;
use swc_ecma_visit::{VisitMut, VisitMutWith};

/// The functions there are, in the order of the prelude's `runtimeFunction`, and how many arguments
/// each takes.
const FUNCTIONS: &[(&str, std::ops::RangeInclusive<usize>)] = &[
    ("PrepareFunctionForOptimization", 1..=2),
    ("OptimizeFunctionOnNextCall", 1..=2),
    ("NeverOptimizeFunction", 1..=1),
    ("IsSmi", 1..=1),
    ("HaveSameMap", 2..=2),
    ("CollectGarbage", 1..=1),
    ("DebugPrint", 1..=2),
    ("GetUndetectable", 0..=0),
];

/// Whether the syntax is allowed now: `v8.setFlagsFromString` changes it.
pub(crate) fn allowed() -> bool {
    vela_ir::NATIVES_SYNTAX.load(Ordering::Relaxed)
}

/// Where the names of a file's calls are.
#[derive(Default)]
pub(crate) struct Natives {
    pub allowed: bool,
    names: RefCell<Vec<BytePos>>,
}

impl Natives {
    pub fn new(allowed: bool) -> Self {
        Self { allowed, ..Self::default() }
    }

    /// What `parse` makes of `file`, which may be asked several times.
    pub fn parse<T>(&self, file: &SourceFile, mut parse: impl FnMut(&SourceFile) -> Result<T, Error>) -> Result<T, Error> {
        if !self.allowed {
            return parse(file);
        }
        let mut changed = file.clone();
        self.parse_text(&file.src, file.start_pos, |text| {
            changed.src = text.to_owned().into();
            parse(&changed)
        })
    }

    /// The same of `text`, which starts at `start`.
    pub fn parse_text<T>(&self, text: &str, start: BytePos, mut parse: impl FnMut(&str) -> Result<T, Error>) -> Result<T, Error> {
        let mut result = parse(text);
        if !self.allowed {
            return result;
        }
        let mut names = Vec::new();
        let mut text = text.as_bytes().to_vec();
        while let Err(error) = &result {
            let at = error.span().lo;
            let Some(place) = at.0.checked_sub(start.0).map(|place| place as usize) else { break };
            if text.get(place) != Some(&b'%') || !text.get(place + 1).is_some_and(|next| next.is_ascii_alphabetic() || *next == b'_') {
                break;
            }
            text[place] = b'$';
            names.push(at);
            let Ok(changed) = std::str::from_utf8(&text) else { break };
            result = parse(changed);
        }
        *self.names.borrow_mut() = names;
        result
    }

    /// Lowers the calls in `body`. The error is V8's.
    pub fn lower(&self, body: &mut Vec<ast::ModuleItem>) -> Result<(), (Span, String)> {
        let names = self.names.take();
        if names.is_empty() {
            return Ok(());
        }
        let mut calls = Calls { names, error: None };
        body.visit_mut_with(&mut calls);
        calls.error.map_or(Ok(()), Err)
    }
}

struct Calls {
    names: Vec<BytePos>,
    error: Option<(Span, String)>,
}

impl Calls {
    fn is_native(&self, name: &ast::Expr) -> bool {
        matches!(name, ast::Expr::Ident(name) if self.names.contains(&name.span.lo))
    }

    fn fail(&mut self, span: Span, message: String) {
        self.error.get_or_insert((span, message));
    }
}

impl VisitMut for Calls {
    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        // `new %Name(1)` makes what the call gives.
        if let ast::Expr::New(made) = expr
            && self.is_native(&made.callee)
        {
            let call = ast::CallExpr {
                span: made.span.with_lo(made.callee.span_lo()),
                callee: ast::Callee::Expr(std::mem::take(&mut made.callee)),
                args: made.args.take().unwrap_or_default(),
                ..Default::default()
            };
            made.callee = Box::new(ast::Expr::Call(call));
        }
        expr.visit_mut_children_with(self);
        // One that is not called.
        if self.is_native(expr) {
            self.fail(expr.span(), "Unexpected token '%'".to_owned());
        }
    }

    fn visit_mut_call_expr(&mut self, call: &mut ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &mut call.callee
            && self.is_native(callee)
            && let ast::Expr::Ident(name) = &mut **callee
        {
            let end = Span::new(call.span.hi - BytePos(1), call.span.hi);
            let called = &name.sym[1..];
            match FUNCTIONS.iter().position(|(function, _)| *function == called) {
                _ if call.args.iter().any(|arg| arg.spread.is_some()) => {
                    self.fail(call.span, "Intrinsic calls do not support spread arguments".to_owned());
                }
                None => self.fail(end, format!("{called} is not defined")),
                Some(at) if !FUNCTIONS[at].1.contains(&call.args.len()) => {
                    self.fail(end, "Runtime function given wrong number of arguments".to_owned());
                }
                Some(at) => {
                    name.sym = "%runtime".into();
                    name.span = swc_common::DUMMY_SP;
                    let which = ast::Number { span: swc_common::DUMMY_SP, value: at as f64, raw: None };
                    call.args.insert(0, ast::ExprOrSpread { spread: None, expr: Box::new(ast::Expr::Lit(ast::Lit::Num(which))) });
                }
            }
        }
        call.visit_mut_children_with(self);
    }
}
