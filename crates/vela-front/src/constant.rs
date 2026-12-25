//! Operators whose operands are all written out, worked out while compiling: `60 * 60`,
//! `-1`, `1 << 3`, `"a" + "b"`. Only where the result is exactly the one running it gives.

use swc_ecma_ast as ast;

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
